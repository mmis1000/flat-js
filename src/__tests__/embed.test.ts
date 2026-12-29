import { readFileSync } from 'node:fs'
import { compiler } from '../embed/compiler'
import {
    createSession, createWorkerCompiler, deserializeBytecode, GuestError, loadWasm, restoreSession, serializeBytecode,
    Session, SessionError, type HostCall, type NodeOptions,
} from '../embed/node'

const { generate, output } = require('../../scripts/build-embed-prelude.cjs')

jest.setTimeout(30_000)

const open: Session[] = []
function start(options?: NodeOptions): Session {
    const session = createSession(options)
    open.push(session)
    return session
}
afterEach(() => {
    for (const session of open.splice(0)) session.close()
    jest.useRealTimers()
})

/** Let virtual time pass. The host's timers decide the order of the guest's, so a test must not depend on real ones. */
const pass = (ms: number) => jest.advanceTimersByTimeAsync(ms)

async function failure(run: () => unknown): Promise<any> {
    try {
        await run()
    } catch (error) {
        return error
    }
    throw new Error('It should have failed')
}

const sleep = (ms: number) => new Promise(resolve => setTimeout(resolve, ms))
async function until(isTrue: () => unknown) {
    while (!isTrue()) await sleep(1)
}

test('sessions start from the same memory, but share nothing', () => {
    const [a, b] = [start({ randomSeed: 1n, globals: ['url'] }), start({ randomSeed: 2n })]
    a.evaluateSync('globalThis.x = 1; Array.prototype.push = null')
    for (const session of [b, start({ randomSeed: 2n })]) {
        expect(session.evaluateSync('[typeof x, typeof URL, typeof Array.prototype.push]')).toEqual(['undefined', 'undefined', 'function'])
    }
    const random = (randomSeed: bigint) => start({ randomSeed }).evaluateSync('Math.random()')
    expect(random(1n)).toBe(a.evaluateSync('Math.random()'))
    expect(random(1n)).not.toBe(random(2n))
})

test('the prelude is current', () => {
    // If this fails, run `npm run build:embed-prelude`
    expect(readFileSync(output, 'utf8').replace(/\r\n/g, '\n')).toBe(generate(require('../compiler'), require('../compiler/module')))
})

/** Both kinds of snapshots */
const kinds: [string, boolean][] = [['raw', false], ['portable', true]]

describe('scripts', () => {
    test('several scripts share their globals', () => {
        const session = start()
        session.evaluateSync('function twice(x) { return x * 2 } let five = 5')
        expect(session.evaluateSync('twice(five)')).toBe(10)
        expect(session.evaluateSync('var three = 3; [twice(three), eval("five + three")]')).toEqual([6, 8])
    })

    test('values keep their types', () => {
        const session = start()
        const text = '[-0, NaN, -Infinity, undefined, null, 10n, "a\\ud800", new Date(5), /a+/g, new Map([[1, { x: new Set([2]) }]]), new Uint16Array([1, 65535]), new Uint8Array([7]).buffer]'
        expect(session.evaluateSync(text)).toEqual([
            -0, NaN, -Infinity, undefined, null, 10n, 'a\ud800', new Date(5), /a+/g, new Map([[1, { x: new Set([2]) }]]),
            new Uint16Array([1, 65535]), new Uint8Array([7]).buffer,
        ])
        const object = session.evaluateSync('({ ["__proto__"]: 1 })') as object
        expect(Object.getPrototypeOf(object)).toBe(Object.prototype)
        expect(Object.keys(object)).toEqual(['__proto__'])
        expect(session.evaluateSync('() => {}')).toBeUndefined()
    })

    test('errors have the stack of the guest', async () => {
        const session = start()
        const error = await failure(() => session.evaluateSync('function boom() {\n  throw new RangeError("bad", { cause: 7 })\n}\nboom()', { name: 'a.js' }))
        expect(error).toBeInstanceOf(GuestError)
        expect([error.name, error.message, error.cause]).toEqual(['RangeError', 'bad', 7])
        expect(error.stack).toBe('RangeError: bad\n    at boom (a.js:2:9)\n    at a.js:4:1')
        expect((await failure(() => session.evaluateSync('throw { code: 5 }'))).value).toEqual({ code: 5 })
        expect((await failure(() => session.evaluateSync('let = ='))).name).toBe('SyntaxError')
        expect((await failure(() => session.evaluateSync('throw { get x() { throw 1 }, toString: null }'))).message).toMatch(/cannot be described/)
    })

    test('nothing of a failed script reaches the next one', () => {
        const session = start()
        expect(() => session.evaluateSync('throw 5')).toThrow()
        expect(session.evaluateSync('function* g() { yield 1 } const [a] = [4]; [...g(), a]')).toEqual([1, 4])
    })

    test('promises are awaited', async () => {
        const session = start()
        await expect(session.evaluate('(async () => { await null; return eval("6 * 7") })()')).resolves.toBe(42)
        await expect(session.evaluate('Promise.reject(new TypeError("no"))')).rejects.toMatchObject({ name: 'TypeError', message: 'no' })
        expect(session.evaluateSync('Promise.resolve(3)')).toBe(3)
        expect(() => session.evaluateSync('new Promise(() => {})')).toThrow(/did not settle/)
    })

    test('unhandled errors are reported once', async () => {
        const errors: string[] = []
        const session = start({ globals: true, onUnhandledError: e => errors.push(e.message) })
        session.evaluateSync(`
            Promise.reject(new Error('lost'))
            const late = Promise.reject(new Error('handled'))
            late.catch(() => {})
            setTimeout(() => { throw new Error('timer') }, 1)
            0
        `)
        await session.idle()
        expect(errors).toEqual(['lost', 'timer'])
    })

    test('user code cannot disturb the bridge', async () => {
        const session = start({ globals: true, onHostCall: call => session.resolveHostCall(call.callId, call.args) })
        session.injectHostFunction('echo')
        session.evaluateSync(`
            const { ownKeys, getOwnPropertyDescriptor } = Reflect
            for (const type of [Array, Map, Promise, String, JSON, Object, Reflect]) {
                for (const target of [type, type.prototype]) {
                    for (const key of target ? ownKeys(target) : []) {
                        if (typeof key === 'string' && key !== 'constructor' && typeof getOwnPropertyDescriptor(target, key).value === 'function') {
                            try { target[key] = () => { throw new Error('replaced ' + key) } } catch {}
                        }
                    }
                }
            }
            Object.prototype.toJSON = String.prototype.toJSON = () => 'replaced'
            Array.prototype[Symbol.iterator] = () => { throw new Error('replaced iterator') }
        `)
        expect(session.evaluateSync('host__echo({ a: [1, "x"] }, new Map())')).toEqual([{ a: [1, 'x'] }, new Map()])
        await expect(session.evaluate('(async () => [1, 2])()')).resolves.toEqual([1, 2])
        expect(session.evaluateSync('typeof __flatjs_host')).toBe('undefined')
    })
})

describe('private state', () => {
    const setup = `(() => {
        const { apply } = Reflect
        const handlers = { __proto__: null }
        let count = 0
        __host__.trigger = args => {
            const results = []
            for (let i = 0; i < count; i++) {
                results[i] = apply(handlers[i], undefined, args)
            }
            return results
        }
        globalThis.onEvent = handler => { handlers[count++] = handler }
    })()`
    const names = '[typeof __host__, typeof __args__, "__host__" in globalThis, "__args__" in globalThis]'

    test('the host can trigger events that the guest cannot', async () => {
        const session = start()
        session.evaluateSync(setup, { privileged: true })
        session.evaluateSync('onEvent(e => { e.n++; return e.n }); onEvent(async (e, x) => x)')
        const event = { n: 1 }
        expect(session.evaluateSync('__host__.trigger(__args__)[0]', { privileged: true, args: [event, 'x'] })).toBe(2)
        expect(event).toEqual({ n: 1 })
        await expect(session.evaluate('__host__.trigger(__args__)[1]', { privileged: true, args: [event, new Map([[1, 2n]])] }))
            .resolves.toEqual(new Map([[1, 2n]]))
    })

    test('other scripts do not see it', async () => {
        const session = start()
        session.evaluateSync('__host__.secret = 1; globalThis.probe = () => (0, eval)("typeof __host__") + new Function("return typeof __host__")()', { privileged: true })
        const hidden = ['undefined', 'undefined', false, false]
        expect(session.evaluateSync(names)).toEqual(hidden)
        expect(session.evaluateSync(names, { args: [1] })).toEqual(['undefined', 'object', false, false])
        expect(session.evaluateSync('probe()', { privileged: true, args: [1] })).toBe('undefinedundefined')
        expect(session.evaluateSync(`function guest() { return ${names} } guest()`)).toEqual(hidden)
        expect(session.evaluateSync('[guest(), eval("typeof __host__"), Object.getPrototypeOf(__host__)]', { privileged: true })).toEqual([hidden, 'object', null])
        await expect(session.evaluate(names)).resolves.toEqual(hidden)
    })

    test('the guest cannot intercept what is stored', () => {
        const session = start()
        session.evaluateSync(`
            globalThis.caught = []
            Object.defineProperty(Object.prototype, 'trigger', { set(v) { caught.push(v) }, configurable: true })
            globalThis.__host__ = { fake: true }
        `)
        session.evaluateSync('__host__.trigger = 5', { privileged: true })
        expect(session.evaluateSync('[__host__.trigger, __host__.fake, caught.length]', { privileged: true })).toEqual([5, undefined, 0])
        expect(session.evaluateSync('__host__')).toEqual({ fake: true })
    })

    test('the guest cannot intercept the arguments of a handler', () => {
        const session = start()
        session.evaluateSync(setup, { privileged: true })
        session.evaluateSync(`
            globalThis.log = []
            onEvent((a, b) => { log[log.length] = a + b })
            Array.prototype[Symbol.iterator] = function () { log[log.length] = 'caught'; return { next: () => ({ done: true }) } }
            Reflect.apply = Function.prototype.apply = Function.prototype.call = () => { log[log.length] = 'called' }
        `)
        session.evaluateSync('__host__.trigger(__args__)', { privileged: true, args: [1, 2] })
        expect(session.evaluateSync('log.join()')).toBe('3')
    })

    test('the guest cannot reach the handlers of others', () => {
        const session = start()
        session.evaluateSync(setup, { privileged: true })
        session.evaluateSync(`
            globalThis.leaks = []
            for (const p of [Array.prototype, Object.prototype]) {
                Object.defineProperty(p, '0', { set(v) { leaks.push('setter') }, configurable: true })
            }
            onEvent(function () { if (this !== globalThis) leaks.push('this') })
            delete Array.prototype[0]
            delete Object.prototype[0]
        `)
        session.evaluateSync('__host__.trigger(__args__)', { privileged: true, args: [] })
        expect(session.evaluateSync('leaks')).toEqual([])
    })

    test('a script that cannot start leaves nothing behind', () => {
        const session = start()
        session.evaluateSync('let taken = 1; Promise.resolve().then(() => { globalThis.seen = (0, eval)("typeof __host__") })')
        expect(() => session.evaluateSync('let taken = 2', { privileged: true })).toThrow(/already been declared/)
        expect(session.evaluateSync('[seen, typeof __host__, (0, eval)("typeof __host__")]')).toEqual(['undefined', 'undefined', 'undefined'])
    })

    test('declarations are still global', () => {
        const session = start()
        session.evaluateSync('let a = __args__[0]; var b = a + 1; function c() { return __args__[0] + b } class D {}', { args: [1] })
        expect(session.evaluateSync('[a, b, c(), globalThis.b, typeof D]')).toEqual([1, 2, 3, 2, 'function'])
        expect(() => session.evaluateSync('__args__ = 1', { args: [] })).toThrow(GuestError)
        expect(() => session.evaluateSync('1', { args: [() => {}] })).toThrow(/Functions cannot be passed/)
        expect(session.evaluateSync('__args__.length', { args: [] })).toBe(0)
    })

    test.each(kinds)('it is part of snapshots, and works with bytecode (%s)', async (_, portable) => {
        const session = new Session({ wasm: loadWasm() })
        open.push(session)
        session.evaluateSync(compiler.script(setup, 'setup.js'), { privileged: true })
        const copy = restoreSession(session.snapshot({ portable }))
        open.push(copy)
        copy.evaluateSync('onEvent(x => x * 2)')
        expect(copy.evaluateSync('__host__.trigger(__args__)', { privileged: true, args: [21] })).toEqual([42])
    })
})

describe('uncaught errors', () => {
    const bad = '({ valueOf() { return {} }, toString() { return {} } })'
    test.each([
        `${bad} + 1`, `${bad} == 1`, `-${bad}`, `${bad} < 1`, `({})[${bad}]`, `\`\${${bad}}\``, `var u = ${bad}; u++`, `String(${bad})`,
        `(() => ${bad} + 1)()`, `[1].map(() => ${bad} + 1)`, '({ [Symbol.toPrimitive]: () => ({}) }) + 1',
        '({ get [Symbol.toPrimitive]() { return 1 } }) + 1', 'new Proxy(function () {}, { get() {} }) + 1',
        'var [a] = { [Symbol.iterator]: () => ({ next: () => ({ done: false }), return: () => 1 }) }',
        'class C extends new Proxy(class {}, { get: () => 1 }) {}',
        '1 instanceof { get [Symbol.hasInstance]() { return 1 } }',
    ])('%s ends the script with a TypeError', code => {
        const session = start({ limits: { timeMs: 5000 } })
        expect(() => session.evaluateSync(code)).toThrow(expect.objectContaining({ name: expect.stringContaining('TypeError') }))
        // The session goes on
        expect(session.evaluateSync('1 + 1')).toBe(2)
    })
})

describe('markHTMLDDA', () => {
    const setup = `(() => {
        const page = { __proto__: null, 0: 'html', main: 'div', toString: () => 'all' }
        const all = new Proxy(function () {}, {
            get: (target, key) => page[key],
            apply: (target, self, args) => page[args[0]] ?? null,
        })
        globalThis.wrapper = new Proxy(all, {})
        __host__.markHTMLDDA(all)
        globalThis.document = { all }
    })()`
    const withAll = () => {
        const session = start()
        session.evaluateSync(setup, { privileged: true })
        return session
    }

    test('typeof, truthiness and == take the object for undefined', () => {
        const session = withAll()
        const { all, ...rest } = session.evaluateSync(`const { all } = document; ({
            type: typeof all, not: !all, cond: all ? 1 : 2, or: (all || 3) === 3, and: (all && 3) === all, bool: Boolean(all),
            eq: [all == null, null == all, all == undefined, undefined != all, all == all, all == 0, all == false, all == ''],
            filter: [1, 2].filter(() => all), desc: Object.getOwnPropertyDescriptor(Object.defineProperty({}, 'x', { enumerable: all }), 'x').enumerable,
            all,
        })`) as any
        expect(rest).toEqual({
            type: 'undefined', not: true, cond: 2, or: true, and: true, bool: false,
            eq: [true, true, true, false, true, false, false, false], filter: [], desc: false,
        })
        // The host gets what typeof says
        expect(all).toBeUndefined()
    })

    test('everything else takes it for an object', () => {
        const session = withAll()
        expect(session.evaluateSync(`const { all } = document; [
            all === undefined, all === null, (all ?? 1) === all, all?.main, all[0], all('main'), all('none'),
            ((x = 1) => x === all)(all), (({ a = 1 }) => a === all)({ a: all }), Object.is(all, undefined),
            typeof wrapper, wrapper == null, new WeakMap([[all, 5]]).get(all), Object(all) === all,
            [1, 2].map(all).length, Reflect.apply(all, undefined, [0]), JSON.stringify([all]),
            'a'.replace({ [Symbol.replace]: all }, ''), Array.from({ 0: 'main', length: 1 }, all)[0],
        ]`)).toEqual([
            false, false, true, 'div', 'html', 'div', null, true, true, false,
            'function', false, 5, true, 2, 'html', '[null]', null, 'div',
        ])
    })

    test('only privileged scripts can mark, and only objects', () => {
        const session = withAll()
        expect(session.evaluateSync(`[typeof __flatjs_mark_htmldda, Reflect.ownKeys(globalThis).filter(k => /mark/.test(String(k))).length]`))
            .toEqual(['undefined', 0])
        expect(() => session.evaluateSync('__host__.markHTMLDDA(1)', { privileged: true })).toThrow(/Only an object can be marked/)
        expect(session.evaluateSync('Object.keys(__host__)', { privileged: true })).toEqual([])
    })

    test.each(kinds)('the mark is part of snapshots, and does not pass on to later objects (%s)', (_, portable) => {
        const session = withAll()
        const copy = restoreSession(session.snapshot({ portable }))
        open.push(copy)
        expect(copy.evaluateSync('[typeof document.all, document.all("main")]')).toEqual(['undefined', 'div'])
        // The collector reuses the place of an object that is gone
        expect(copy.evaluateSync(`__host__.markHTMLDDA({}); let wrong = 0
            for (let i = 0; i < 50000; i++) if (!{ i }) wrong++
            wrong`, { privileged: true })).toBe(0)
    })
})

describe('createUncheckedProxy', () => {
    // Stands for a frozen object of the host. The guest has no copy: the traps are the only source.
    const setup = `(() => {
        const { createUncheckedProxy } = __host__
        const frozen = (target, data) => createUncheckedProxy(target, {
            __proto__: null,
            get: (t, key) => data[key],
            has: (t, key) => key in data,
            set: () => false, deleteProperty: () => false, defineProperty: () => false, setPrototypeOf: () => false,
            ownKeys: () => Reflect.ownKeys(data),
            getOwnPropertyDescriptor: (t, key) => Object.hasOwn(data, key)
                ? { value: data[key], writable: false, enumerable: key !== 'length', configurable: false } : undefined,
            getPrototypeOf: () => Object.getPrototypeOf(data), isExtensible: () => false, preventExtensions: () => true,
        })
        const tag = Symbol.for('tag')
        globalThis.point = frozen({}, { x: 1, y: 2, [tag]: 3 })
        globalThis.list = frozen([], Object.freeze([10, 20, 30]))
        // Contradicts a target that cannot change, in every trap
        globalThis.liar = frozen(Object.freeze({ x: 'target', old: 1 }), { x: 1 })
        globalThis.make = createUncheckedProxy
    })()`
    const withProxies = () => {
        const session = start()
        session.evaluateSync(setup, { privileged: true })
        return session
    }

    test('looks like a frozen object although the target is empty', () => {
        const session = withProxies()
        expect(session.evaluateSync(`'use strict'
            const fails = f => { try { f(); return false } catch (e) { return e instanceof TypeError } }
            const { x, ...rest } = point, { [Symbol.for('tag')]: _, ...strings } = point
            const loop = []
            for (const key in point) loop.push(key)
            ;[
                point.x, 'y' in point, 'z' in point, Object.isFrozen(point), Object.isSealed(point), Object.isExtensible(point),
                Object.getOwnPropertyDescriptor(point, 'x'), Object.keys(point), Object.entries(point), { ...point }, rest[Symbol.for('tag')],
                Object.keys(rest), strings, loop, JSON.stringify(point), Object.freeze(Object.create(point)).x, Object.getPrototypeOf(point) === Object.prototype,
                fails(() => { point.x = 2 }), fails(() => { delete point.x }), fails(() => { Object.defineProperty(point, 'x', { value: 1 }) }),
            ]`)).toEqual([
            1, true, false, true, true, false,
            { value: 1, writable: false, enumerable: true, configurable: false }, ['x', 'y'], [['x', 1], ['y', 2]], { x: 1, y: 2 }, 3,
            ['y'], { x: 1, y: 2 }, ['x', 'y'], '{"x":1,"y":2}', 1, true,
            true, true, true,
        ])
        // The host gets a copy of what the traps say
        expect(session.evaluateSync('point')).toEqual({ x: 1, y: 2 })
    })

    test('works for arrays', () => {
        expect(withProxies().evaluateSync(`[
            Array.isArray(list), list.length, [...list], list.map(x => x + 1), JSON.stringify(list), Object.isFrozen(list),
            Object.getOwnPropertyDescriptor(list, 'length'), list.concat(1), list.at(-1), Reflect.ownKeys(list),
        ]`)).toEqual([
            true, 3, [10, 20, 30], [11, 21, 31], '[10,20,30]', true,
            { value: 3, writable: false, enumerable: false, configurable: false }, [10, 20, 30, 1], 30, ['0', '1', '2', 'length'],
        ])
    })

    test('may contradict its target in every trap, unlike a normal proxy', () => {
        const session = withProxies()
        const probe = (create: string) => session.evaluateSync(`(() => {
            const target = Object.freeze({ a: 1 })
            const p = handler => (${create})(target, handler)
            const run = f => { try { return f() } catch (e) { return e.name } }
            const other = { own: 1 }
            return [
                run(() => p({ get: () => 2 }).a),
                run(() => Reflect.get(p({ get: () => 2 }), 'a')),
                run(() => Reflect.set(p({ set: () => true }), 'a', 2)),
                run(() => { 'use strict'; p({ set: () => true }).a = 2; return 'set' }),
                run(() => 'a' in p({ has: () => false })),
                run(() => delete p({ deleteProperty: () => true }).a),
                run(() => Reflect.defineProperty(p({ defineProperty: () => true }), 'b', { value: 1, configurable: false })),
                run(() => Object.getOwnPropertyDescriptor(p({ getOwnPropertyDescriptor: () => undefined }), 'a') === undefined),
                run(() => Object.getOwnPropertyDescriptor(p({ getOwnPropertyDescriptor: () => ({ value: 5 }) }), 'a').value),
                run(() => Reflect.ownKeys(p({ ownKeys: () => ['b'] }))[0]),
                run(() => Object.getPrototypeOf(p({ getPrototypeOf: () => other })) === other),
                run(() => Reflect.setPrototypeOf(p({ setPrototypeOf: () => true }), other)),
                run(() => Object.isExtensible(p({ isExtensible: () => true }))),
                run(() => Reflect.preventExtensions((${create})({}, { preventExtensions: () => true }))),
            ]
        })()`)
        const allowed = [2, 2, true, 'set', false, true, true, true, 5, 'b', true, true, true, true]
        expect(probe('make')).toEqual(allowed)
        expect(probe('(t, h) => new Proxy(t, h)')).toEqual(allowed.map(() => 'TypeError'))
        expect(probe('(t, h) => Proxy.revocable(t, h).proxy')).toEqual(allowed.map(() => 'TypeError'))
        expect(session.evaluateSync('[liar.x, liar.old, Object.keys(liar), "old" in liar, (({ ...r }) => r)(liar)]')).toEqual([1, undefined, ['x'], false, { x: 1 }])
    })

    test('the results of the traps still need the right type', () => {
        expect(withProxies().evaluateSync(`
            const bad = (handler, use, target = {}) => { try { use(make(target, handler)); return 'ok' } catch (e) { return e.name } }
            const rest = p => { const { ...r } = p }
            ;[
                bad({ ownKeys: () => 1 }, Reflect.ownKeys), bad({ ownKeys: () => [1] }, Reflect.ownKeys), bad({ ownKeys: () => ['a', 'a'] }, Reflect.ownKeys),
                bad({ ownKeys: () => ['a', 'a'] }, rest), bad({ ownKeys: () => ['a'], getOwnPropertyDescriptor: () => 1 }, rest),
                bad({ getOwnPropertyDescriptor: () => 1 }, p => Object.getOwnPropertyDescriptor(p, 'a')),
                bad({ getOwnPropertyDescriptor: () => ({ get: 1 }) }, p => Object.getOwnPropertyDescriptor(p, 'a')),
                bad({ getOwnPropertyDescriptor: () => ({ get() {}, value: 1 }) }, p => Object.getOwnPropertyDescriptor(p, 'a')),
                bad({ getPrototypeOf: () => 1 }, Object.getPrototypeOf), bad({ construct: () => 1 }, P => new P(), function () {}),
                bad({ get: 1 }, p => p.a), bad({ apply: () => 1 }, p => p()),
            ]`)).toEqual(Array(12).fill('TypeError'))
    })

    test('traps that are missing use the target, and calls work', () => {
        expect(withProxies().evaluateSync(`
            const plain = make({ a: 1, get self() { return this } }, {})
            const f = make(function () { return new.target ? { made: 1 } : 'called' }, { __proto__: null, get: (t, key) => key, ownKeys: () => [] })
            const nested = new Proxy(make({}, { get: () => 7 }), {})
            ;[plain.a, plain.self === plain, Object.keys(plain), typeof f, f(), new f().made, f.prototype, Object.keys(f), nested.any, (plain.b = 2, plain.b)]
        `)).toEqual([1, true, ['a', 'self'], 'function', 'called', 1, 'prototype', [], 7, 2])
    })

    test('only privileged scripts can create one, from objects', () => {
        const session = start()
        expect(session.evaluateSync('[typeof __flatjs_unchecked_proxy, Reflect.ownKeys(globalThis).filter(k => /unchecked/i.test(String(k))).length]'))
            .toEqual(['undefined', 0])
        for (const args of ['', '{}', '1, {}', '{}, null']) {
            expect(() => session.evaluateSync(`__host__.createUncheckedProxy(${args})`, { privileged: true })).toThrow(/non-object as target or handler/)
        }
    })

    test.each(kinds)('stays unchecked in a snapshot (%s)', (_, portable) => {
        const copy = restoreSession(withProxies().snapshot({ portable }))
        open.push(copy)
        expect(copy.evaluateSync('[liar.x, Object.keys(liar), Object.isFrozen(point), list.length]')).toEqual([1, ['x'], true, 3])
    })
})

describe('host functions', () => {
    test('a sync call returns the answer, or throws the error', () => {
        const session = start()
        session.injectHostFunction('add')
        session.onHostCall(({ name, args: [a, b], callId }) => {
            expect(name).toBe('add')
            if (typeof a !== 'number') throw new RangeError('numbers only')
            session.resolveHostCall(callId, { sum: a + (b as number) })
        })
        session.evaluateSync('(() => { const add = globalThis.host__add; delete globalThis.host__add; globalThis.sum = (a, b) => add(a, b).sum })()')
        expect(session.evaluateSync('[sum(1, 2), typeof host__add]')).toEqual([3, 'undefined'])
        expect(session.evaluateSync('try { sum("a") } catch (e) { [e instanceof RangeError, e.message] }')).toEqual([true, 'numbers only'])
        expect(session.evaluateSync('try { sum(() => {}) } catch (e) { e.message }')).toBe('Functions cannot be passed to the host')
        expect(session.evaluateSync('const loop = {}; loop.a = loop; try { sum(loop) } catch (e) { e.message }')).toMatch(/Circular/)
    })

    test('a sync call may be answered later and pauses the guest', async () => {
        const session = start()
        const calls: HostCall[] = []
        session.injectHostFunction('ask')
        session.onHostCall(call => calls.push(call))
        const result = session.evaluate('let log = []; Promise.resolve().then(() => log.push("callback")); log.push(host__ask()); log')
        await until(() => calls.length)
        expect(session.pendingHostCalls).toEqual(calls)
        expect(session.evaluateSync('1')).toBe(1)
        const next = session.evaluate('log')
        session.resolveHostCall(calls[0].callId, 'answer')
        await expect(result).resolves.toEqual(['answer'])
        await expect(next).resolves.toEqual(['answer', 'callback'])
        expect(() => session.resolveHostCall(calls[0].callId)).toThrow(/no pending host call/)
    })

    test('deferred calls return promises and reach the host in order', async () => {
        const session = start()
        const calls: HostCall[] = []
        session.injectHostFunction('later', { deferred: true })
        session.injectHostFunction('now')
        session.onHostCall(call => {
            calls.push(call)
            if (!call.deferred) session.resolveHostCall(call.callId, calls.length)
        })
        const result = session.evaluate(`
            const order = []
            const a = host__later('a').then(v => order.push(v))
            const b = host__later('b').catch(e => order.push(e.message))
            order.push(host__now())
            Promise.all([a, b]).then(() => order)
        `)
        await until(() => calls.length === 3)
        expect(calls.map(call => call.name)).toEqual(['later', 'later', 'now'])
        session.rejectHostCall(calls[1].callId, new Error('B'))
        session.resolveHostCall(calls[0].callId, 'A')
        await expect(result).resolves.toEqual([3, 'B', 'A'])
        await session.idle()
    })

    test('pending calls survive garbage collection', async () => {
        const session = start()
        session.injectHostFunction('later', { deferred: true })
        session.injectHostFunction('now')
        const calls: HostCall[] = []
        session.onHostCall(call => calls.push(call))
        // Only the pending calls refer to these promises
        session.evaluateSync(`
            globalThis.out = []
            for (let i = 0; i < 20; i++) {
                const tag = { name: 'tag' + i }
                host__later(i).then(v => { out.push([tag.name, v]) }, e => { out.push([tag.name, e.message]) })
            }
            0
        `)
        const collect = '{ let last; for (let i = 0; i < 300000; i++) last = { i, text: "garbage" + i, f() { return i } } }'
        const before = session.memoryUsed
        session.evaluateSync(collect)
        // Far less than was allocated, so the collector ran
        expect(session.memoryUsed - before).toBeLessThan(60e6)
        const paused = session.evaluate('(() => { const local = { text: ["kept"] }; return host__now() + local.text[0] })()')
        await until(() => calls.length === 21)
        session.resolveHostCall(calls[20].callId, 'is ')
        await expect(paused).resolves.toBe('is kept')
        for (const { callId, args: [i] } of calls.slice(0, 20)) {
            if (i as number % 2) session.rejectHostCall(callId, new Error(`no ${i}`))
            else session.resolveHostCall(callId, { i })
            if (i === 10) await session.evaluate(collect)
        }
        await session.idle()
        expect(session.evaluateSync('out')).toEqual(Array.from({ length: 20 }, (_, i) => [`tag${i}`, i % 2 ? `no ${i}` : { i }]))
    })

    test('without a handler calls fail', () => {
        const session = start()
        session.injectHostFunction('x')
        expect(() => session.evaluateSync('host__x()')).toThrow(/does not handle/)
    })
})

describe('globals', () => {
    test('are not defined unless asked for', () => {
        const names = ['console', 'setTimeout', 'queueMicrotask', 'structuredClone', 'TextEncoder', 'atob', 'URL', 'EventTarget', 'AbortController', 'performance', 'crypto']
        const types = `[${names.map(name => `typeof ${name}`)}]`
        expect(start().evaluateSync(types)).toEqual(names.map(() => 'undefined'))
        expect(new Set(start({ globals: true }).evaluateSync(types) as string[])).toEqual(new Set(['object', 'function']))
        expect(start({ globals: ['url'] }).evaluateSync('[typeof URL, typeof console]')).toEqual(['function', 'undefined'])
    })

    test('console', () => {
        const lines: unknown[] = []
        const session = start({ globals: ['console'], onConsole: (level, args) => lines.push([level, ...args]) })
        session.evaluateSync('const loop = { f() {} }; loop.loop = loop; console.log("a", loop, Symbol("s")); console.assert(false, 1); console.assert(true)')
        expect(lines).toEqual([
            ['log', 'a', { f: '[Function: f]', loop: '[Circular]' }, 'Symbol(s)'],
            ['error', 'Assertion failed', 1],
        ])
    })

    test('timers and microtasks', async () => {
        jest.useFakeTimers()
        const session = start({ globals: true })
        const result = session.evaluate(`new Promise(done => {
            const log = []
            const dropped = setTimeout(() => log.push('dropped'), 1)
            clearTimeout(dropped)
            let turns = 0
            const interval = setInterval(() => {
                log.push(++turns)
                if (turns === 2) { clearInterval(interval); setTimeout(done, 5, log) }
            }, 2)
            setTimeout((a, b) => log.push(a + b), 0, 'x', 'y')
            queueMicrotask(() => log.push('micro'))
            log.push('sync')
        })`)
        await pass(20)
        expect(await result).toEqual(['sync', 'micro', 'xy', 1, 2])
        await session.idle()
    })

    test('structuredClone', () => {
        const session = start({ globals: true })
        expect(session.evaluateSync(`
            const a = { list: [1, , 3], map: new Map([[{ k: 1 }, new Date(3)]]), bytes: new Uint8Array([1, 2, 3]).subarray(1), error: new TypeError('t') }
            a.self = a
            const b = structuredClone(a)
            const failure = (() => { try { structuredClone({ f() {} }) } catch (e) { return e.name } })()
            ;[b !== a, b.self === b, 1 in b.list, [...b.map][0], [...b.bytes], b.error instanceof TypeError, failure]
        `)).toEqual([true, true, false, [{ k: 1 }, new Date(3)], [2, 3], true, 'DataCloneError'])
    })

    const agree = (source: string) => {
        const program = `(() => { const out = []; const log = (...items) => out.push(items); ${source}; return JSON.stringify(out) })()`
        const result = JSON.parse(start({ globals: true }).evaluateSync(program) as string)
        expect(result).toEqual(JSON.parse(new Function(`return ${program}`)()))
        return result as unknown[][]
    }

    test('structuredClone of buffers and views agrees with the host', () => {
        expect(agree(`
            const fails = f => { try { f(); return 'no error' } catch (e) { return e.name } }
            const buffer = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]).buffer
            const c = structuredClone({ a: new Uint16Array(buffer, 2, 2), b: new DataView(buffer, 4, 3), buffer })
            log(c.a.buffer === c.buffer, c.b.buffer === c.buffer, c.a.byteOffset, c.a.length, c.b.byteOffset, c.b.byteLength, c.b.getUint8(0))
            c.a[0] = 9
            log([...new Uint8Array(buffer)], [...new Uint8Array(c.buffer)])
            const view = new Uint8Array(buffer, 1, 3)
            const moved = structuredClone({ view }, { transfer: [buffer] })
            log(buffer.byteLength, view.length, [...moved.view], moved.view.byteOffset, moved.view.buffer.byteLength)
            log(fails(() => structuredClone(buffer)), fails(() => structuredClone(1, { transfer: [buffer] })), fails(() => structuredClone(1, { transfer: [{}] })))
            const twice = new ArrayBuffer(1)
            log(fails(() => structuredClone(1, { transfer: [twice, twice] })), fails(() => structuredClone(() => 1, { transfer: [twice] })), twice.byteLength)
            const growing = structuredClone(new ArrayBuffer(2, { maxByteLength: 9 }))
            log(growing.resizable, growing.byteLength, growing.maxByteLength)
        `)).toHaveLength(6)
    })

    test('structuredClone of plain data agrees with the host', () => {
        expect(agree(`
            class Point { x = 1 }
            const shared = { n: 1 }
            const value = { b: 1, a: [shared, shared, , 'text', null, undefined, 5n], 7: 1, point: new Point, [Symbol('s')]: 1, nan: NaN, zero: -0 }
            Object.defineProperty(value, 'hidden', { value: 1 })
            value.self = value
            const c = structuredClone(value)
            log(Object.keys(c), c.a[0] === c.a[1], c.a[0] !== shared, 2 in c.a, c.a.length, String(c.a[6]), c.self === c, Object.is(c.zero, -0))
            log(Object.getPrototypeOf(c.point) === Object.getPrototypeOf(c), 'hidden' in c, Object.getOwnPropertySymbols(c).length)
            let calls = 0
            const read = structuredClone({ list: [1, { get x() { return ++calls } }] })
            log(read, calls, structuredClone(Object.freeze([Object.freeze({ a: 1 })])).push(1))
            let deep = 1
            for (let i = 0; i < 700; i++) deep = [deep]
            let copy = structuredClone(deep), depth = 0
            while (Array.isArray(copy)) { copy = copy[0]; depth++ }
            log(depth)
            const e = structuredClone(new DOMException('m', 'AbortError'))
            log(e.name, e.message, e.code, e instanceof DOMException, structuredClone([, 1]).length)
        `)).toHaveLength(5)
    })

    test('events agree with the host', () => {
        agree(`
            const target = new EventTarget, order = name => () => { log(name) }
            const twice = order('twice')
            target.addEventListener('x', twice); target.addEventListener('x', twice); target.addEventListener('x', twice, true)
            target.addEventListener('x', order('once'), { once: true })
            target.addEventListener('x', { handleEvent(e) { log(this !== target, e.type, e.target === target) } })
            target.addEventListener('x', function (e) { log(this === target); e.preventDefault() })
            target.addEventListener('x', null)
            log(target.dispatchEvent(new Event('x')), target.dispatchEvent(new Event('x', { cancelable: true })))
            target.removeEventListener('x', twice)
            const event = new CustomEvent('x', { detail: { a: 1 }, bubbles: true })
            log(target.dispatchEvent(event), event.detail.a, event.bubbles, event.cancelable, event.defaultPrevented, event.currentTarget, event.eventPhase)
            log(String(event), String(target), Event.AT_TARGET, event.isTrusted, new CustomEvent('y').detail)
            const other = new EventTarget
            other.addEventListener('y', e => { log(1); e.stopImmediatePropagation(); other.addEventListener('y', order('late')) })
            other.addEventListener('y', order('never'))
            other.dispatchEvent(new Event('y'))
            class Mine extends EventTarget { constructor() { super(); this.addEventListener('q', () => log('mine')) } }
            new Mine().dispatchEvent(new Event('q'))
            for (const f of [() => new Event, () => target.dispatchEvent({}), () => target.addEventListener('x', 1), () => new AbortSignal]) {
                try { f(); log('no error') } catch (error) { log(error.name) }
            }
        `)
    })

    test('an event knows where it is', () => {
        expect(start({ globals: true }).evaluateSync(`
            const target = new EventTarget, seen = []
            for (let i = 0; i < 2; i++) target.addEventListener('x', e => { seen.push(e.currentTarget === target, e.eventPhase, e.composedPath().length) }, i === 1)
            target.addEventListener('x', e => { try { target.dispatchEvent(e) } catch (error) { seen.push(error.name) } })
            const e = new Event('x')
            target.dispatchEvent(e)
            ;[...seen, e.currentTarget, e.eventPhase, e.composedPath().length]
        `)).toEqual([true, 2, 1, true, 2, 1, 'InvalidStateError', null, 0, 0])
    })

    test('AbortController agrees with the host', () => {
        agree(`
            const first = new AbortController, last = new AbortController, chain = AbortSignal.any([AbortSignal.any([first.signal]), last.signal])
            chain.addEventListener('abort', () => log('chain', chain.reason))
            last.abort(1); first.abort(2)
            const a = new AbortController, b = new AbortController, target = new EventTarget
            const any = AbortSignal.any([a.signal, b.signal])
            any.onabort = function (e) { log('any', this === any, e.type, any.reason) }
            a.signal.addEventListener('abort', () => { log('a', a.signal.aborted, any.aborted) })
            target.addEventListener('x', () => log('x'), { signal: a.signal })
            target.dispatchEvent(new Event('x'))
            a.signal.throwIfAborted()
            a.abort('first'); a.abort('second'); b.abort()
            target.dispatchEvent(new Event('x'))
            target.addEventListener('x', () => log('x'), { signal: a.signal })
            target.dispatchEvent(new Event('x'))
            log(a.signal.reason, any.reason, b.signal.reason.name, b.signal.reason.code, b.signal.reason instanceof DOMException)
            try { a.signal.throwIfAborted() } catch (e) { log(e) }
            log(AbortSignal.abort().aborted, AbortSignal.abort(3).reason, AbortSignal.any([AbortSignal.abort(4)]).reason, AbortSignal.any([]).aborted)
            log(String(a), String(a.signal), a.signal.onabort)
        `)
    })

    test('the host hears of an error in a listener, and signals can time out', async () => {
        jest.useFakeTimers()
        const errors: unknown[] = []
        const session = start({ globals: true, onUnhandledError: error => errors.push(error.message) })
        const result = session.evaluate(`
            const target = new EventTarget
            target.addEventListener('x', () => { throw new Error('in a listener') })
            target.addEventListener('x', () => { globalThis.isSecondCalled = true })
            target.dispatchEvent(new Event('x'))
            new Promise(done => { const s = AbortSignal.timeout(10); s.onabort = () => done([s.reason.name, isSecondCalled]) })
        `)
        await pass(20)
        expect(await result).toEqual(['TimeoutError', true])
        expect(errors).toEqual(['in a listener'])
    })

    test('performance and crypto', () => {
        let now = 5000
        const asked: number[] = []
        const session = start({ globals: true, now: () => now, randomBytes: length => { asked.push(length); return new Uint8Array(length).fill(255) } })
        session.evaluateSync('0')
        now = 5250
        expect(session.evaluateSync('[performance.now(), performance.timeOrigin]')).toEqual([250, 5000])
        expect(session.evaluateSync('const list = new Uint16Array(4); [crypto.getRandomValues(list.subarray(1, 3)).length, ...list]')).toEqual([2, 0, 65535, 65535, 0])
        expect(session.evaluateSync('crypto.randomUUID()')).toBe('ffffffff-ffff-4fff-bfff-ffffffffffff')
        expect(asked).toEqual([4, 16])
        expect(session.evaluateSync(`[[1], new Float64Array(1), new Uint8Array(65537)].map(value => {
            try { crypto.getRandomValues(value) } catch (error) { return error.name }
        })`)).toEqual(['TypeMismatchError', 'TypeMismatchError', 'QuotaExceededError'])
        const [a, b] = start({ globals: ['crypto'] }).evaluateSync('[crypto.randomUUID(), crypto.randomUUID()]') as string[]
        expect(a).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/)
        expect(a).not.toBe(b)
    })

    test('text and base64 agree with the host', () => {
        const session = start({ globals: true })
        const text = 'aé€😀\ud800z\udc00'
        expect(session.evaluateSync(`new TextEncoder().encode(${JSON.stringify(text)})`)).toEqual(new TextEncoder().encode(text))
        const samples = [[0xef, 0xbb, 0xbf, 97], [0xe2, 0x82], [0xc0, 0x80], [0xf0, 0x9f, 0x98, 0x80], [0xed, 0xa0, 0x80], [0xf0, 0x80, 97], [0xff]]
        for (const bytes of samples) {
            expect(session.evaluateSync(`new TextDecoder().decode(new Uint8Array([${bytes}]))`)).toBe(new TextDecoder().decode(new Uint8Array(bytes)))
        }
        expect(session.evaluateSync(`
            const d = new TextDecoder()
            let out = ''
            for (const b of [0xf0, 0x9f, 0x98, 0x80, 0xe2]) out += d.decode(new Uint8Array([b]), { stream: true })
            const target = new Uint8Array(4)
            ;[out + d.decode(), new TextEncoder().encodeInto('a€€', target), [...target], btoa('hi!?'), atob(' aGkhPw== ')]
        `)).toEqual(['😀\ufffd', { read: 2, written: 4 }, [97, 0xe2, 0x82, 0xac], 'aGkhPw==', 'hi!?'])
        expect(() => session.evaluateSync('new TextDecoder("utf-8", { fatal: true }).decode(new Uint8Array([255]))')).toThrow(/not valid UTF-8/)
        expect(() => session.evaluateSync('atob("a")')).toThrow(/not correctly encoded/)
    })

    test('base64 tails, whitespace and invalid alphabets agree with the host', () => {
        const session = start({ globals: true })
        const input = String.fromCharCode(...Array.from({ length: 256 }, (_, i) => i))
        const encodings = [input, input.slice(1), input.slice(2)].map(text => btoa(text))
        const cases = [
            ...encodings, ...encodings.map(text => text.replace(/=+$/, '')),
            '', 'Y Q\t=\n=', 'Y\fWI=', 'YX\rJj', 'Y\vQ==', 'YQ=', 'YQ===', 'A', 'A=B=', 'A===', '///_', 'é', '漢',
        ]
        const check = `items => items.map(text => {
            try { return btoa(atob(text)) } catch (error) { return error.name }
        })`
        expect(session.evaluateSync(`(${check})(__args__[0])`, { args: [cases] })).toEqual((0, eval)(check)(cases))
    })

    test('decoding in parts and encodeInto agree with the host', () => {
        const session = start({ globals: true })
        const source = `((bytes, text) => {
            const out = []
            for (const fatal of [false, true]) for (const ignoreBOM of [false, true]) {
                for (let size = 1; size < 5; size++) {
                    const decoder = new TextDecoder('utf-8', { fatal, ignoreBOM })
                    try {
                        for (let i = 0; i < bytes.length; i += size) out.push(decoder.decode(bytes.subarray(i, i + size), { stream: true }))
                    } catch (e) { out.push(e.name) }
                    try { out.push(decoder.decode()) } catch (e) { out.push(e.name) }
                }
            }
            for (let room = 0; room < 12; room++) {
                const target = new Uint8Array(room + 2)
                const { read, written } = new TextEncoder().encodeInto(text, target.subarray(1, room + 1))
                out.push([read, written, ...target])
            }
            return out
        })`
        const text = 'a\u00e9\u20ac\ud83d\ude00\ud800z\ude00'
        for (const bytes of [[0xef, 0xbb, 0xbf, 0x41, 0xf0, 0x9f, 0x98, 0x80], [0x41, 0xf0, 0x9f, 0x41, 0xe2, 0x82], [0xc0, 0x80, 0xed, 0xa0, 0x80, 0xff, 0x7a]]) {
            const input = new Uint8Array(bytes)
            expect(session.evaluateSync(`${source}(...__args__)`, { args: [input, text] })).toEqual((0, eval)(source)(input, text))
        }
    })

    test('URL and URLSearchParams', () => {
        const session = start({ globals: true })
        expect(session.evaluateSync(`
            const url = new URL('../x?a=1&b=%20z#h', 'http://me:pw@example.com:81/p/q/r')
            url.searchParams.append('c', 'é&')
            url.searchParams.delete('a')
            const before = [url.href, url.host, url.origin, [...url.searchParams]]
            url.search = '?q=1+2'
            url.hash = ''
            ;[before, String(url), url.searchParams.get('q'), URL.canParse('nope'), URL.parse('nope'), JSON.stringify({ url })]
        `)).toEqual([
            ['http://me:pw@example.com:81/p/x?b=+z&c=%C3%A9%26#h', 'example.com:81', 'http://example.com:81', [['b', ' z'], ['c', 'é&']]],
            'http://me:pw@example.com:81/p/x?q=1+2', '1 2', false, null, '{"url":"http://me:pw@example.com:81/p/x?q=1+2"}',
        ])
        expect(() => session.evaluateSync('new URL("nope")')).toThrow('Invalid URL')
        const init = 'b=2&a=1&a=%zz%E2%82%AC&&=x'
        expect(session.evaluateSync(`const p = new URLSearchParams('${init}'); p.sort(); p.set('a', 'n'); [String(p), p.size, String(new URLSearchParams({ x: 1 }))]`)).toEqual((() => {
            const p = new URLSearchParams(init)
            p.sort()
            p.set('a', 'n')
            return [String(p), p.size, 'x=1']
        })())
    })
})

describe('modules', () => {
    const files: Record<string, string> = {
        'app:/a.js': 'import { b } from "./b.js"; import data from "./data.json" with { type: "json" }; export { b }; export * from "./c.js"; export const a = b + data.n; export default import.meta.url',
        'app:/b.js': 'export let b = await Promise.resolve(20); export const count = globalThis.count = (globalThis.count ?? 0) + 1',
        'app:/c.js': 'export * as inner from "./b.js"; export function c() { return "c" }',
        'app:/data.json': '{ "n": 22, "__proto__": 1 }',
        'app:/cycle1.js': 'import { two } from "./cycle2.js"; export const one = 1; export const sum = () => one + two',
        'app:/cycle2.js': 'import { one } from "./cycle1.js"; export const two = 2; export const early = (() => { try { return one } catch (e) { return e.name } })()',
        'app:/bad.js': 'export const x = ;',
        'app:/throws.js': 'throw new RangeError("at load")',
    }
    const modules = {
        async load(url: string) {
            if (!Object.hasOwn(files, url)) throw new Error(`no ${url}`)
            return files[url]
        },
    }

    test('static and dynamic imports share their modules', async () => {
        const session = start({ modules })
        await session.evaluateModule(`
            import url, * as all from './a.js'
            const again = await import('./a.js')
            globalThis.result = [url, all.a, all.b, all.c(), all.inner.b, again === all, Object.keys(all), count]
        `, { url: 'app:/main.js' })
        expect(session.evaluateSync('result')).toEqual(['app:/a.js', 42, 20, 'c', 20, true, ['a', 'b', 'c', 'default', 'inner'], 1])
        await expect(session.evaluate('import("app:/b.js").then(m => m.count)')).resolves.toBe(1)
        await expect(session.evaluate('import("app:/cycle1.js").then(async m => [m.sum(), (await import("app:/cycle2.js")).early])')).resolves.toEqual([3, 'ReferenceError'])
    })

    test.each(kinds)('data modules are made by the VM, without the compiler (%s)', async (_, portable) => {
        const data: Record<string, string | Uint8Array> = {
            'app:/a.bin': new Uint8Array(200_000).map((_, i) => i),
            'app:/big.json': JSON.stringify(Array.from({ length: 100_000 }, (_, i) => i)),
            'app:/odd.json': '{ "__proto__": [-0, "\\ud800 é"] }',
            'app:/bad.json': '{ a }',
            'app:/a.txt': 'é "quoted"\n\\',
        }
        const code = compiler.module(`
            import bytes from './a.bin' with { type: 'bytes' }
            import big from './big.json' with { type: 'json' }
            import odd from './odd.json' with { type: 'json' }
            import text from './a.txt' with { type: 'text' }
            globalThis.result = [
                bytes instanceof Uint8Array, bytes.length, bytes[256 * 3 + 7], bytes.buffer.immutable,
                big.length, big[99_999], Object.getPrototypeOf(odd) === Object.prototype, Object.keys(odd), odd['__proto__'], text,
            ]
        `, 'app:/main.js')
        const session = start({ compiler: null, modules: { load: url => data[url] } })
        await session.evaluateModule(code)
        const read = compiler.script('result', 'read')
        const expected = [true, 200_000, 7, true, 100_000, 99_999, true, ['__proto__'], [-0, '\ud800 é'], data['app:/a.txt']]
        expect(session.evaluateSync(read)).toEqual(expected)
        expect(restoreSession(session.snapshot({ portable }), { compiler: null }).evaluateSync(read)).toEqual(expected)
        const bad = compiler.script('import("app:/bad.json", { with: { type: "json" } }).catch(e => e.name)', 'bad')
        await expect(session.evaluate(bad)).resolves.toBe('SyntaxError')
    })

    test('errors reach the importer', async () => {
        const session = start({ modules })
        const run = (source: string) => failure(() => session.evaluateModule(source, { url: `app:/${Math.random()}.js` }))
        expect(await run('import "./none.js"')).toMatchObject({ message: 'no app:/none.js' })
        expect(await run('import { nope } from "./b.js"')).toMatchObject({ name: 'SyntaxError', message: "The module './b.js' does not export 'nope'" })
        expect(await run('import "./bad.js"')).toMatchObject({ name: 'SyntaxError' })
        expect(await run('import "./throws.js"')).toMatchObject({ name: 'RangeError', message: 'at load' })
        expect(await run('const x = ;')).toMatchObject({ name: 'SyntaxError' })
        await expect(session.evaluate('import("app:/none.js").catch(e => e.message)')).resolves.toBe('no app:/none.js')
        await expect(start().evaluate('import("x").catch(e => e.message)')).resolves.toMatch(/no module loader/)
    })
})

describe('limits', () => {
    const ends = async (code: string, source: string, limits: NodeOptions['limits']) => {
        const session = start({ limits })
        const other = start()
        const error = await failure(() => session.evaluate(source))
        expect(error).toBeInstanceOf(SessionError)
        expect(error.code).toBe(code)
        expect(session.closed).toBe(true)
        await expect(session.evaluate('1')).rejects.toBe(error)
        expect(other.evaluateSync('1 + 1')).toBe(2)
    }

    test.each([
        ['time', 'while (true);', { timeMs: 50 }],
        ['time', '(function again() { Promise.resolve().then(again) })(); new Promise(() => {})', { timeMs: 50 }],
        ['work', '/^(a+)+$/.test("a".repeat(40) + "b")', { operationUnits: 1e7 }],
        ['work', 'let n = 3n ** 200000n; (n * n * n).toString()', { operationUnits: 1e7 }],
        ['work', 'BigInt("9".repeat(1e6))', {}],
        ['work', '"ab".repeat(2e5).lastIndexOf("ba".repeat(1e5) + "x")', { operationUnits: 1e7 }],
        ['work', 'const o = {}; for (let i = 0; i < 100000; i++) o["k" + i] = 1; ({ ...o })', { operationUnits: 1e5 }],
        ['work', 'new Float64Array(1e6).sort()', { operationUnits: 1e7 }],
        ['work', 'const x = "x".repeat(1e6); Array.from({ length: 300 }, (_, i) => x + i).sort()', { operationUnits: 1e7 }],
        ['memory', 'const all = []; while (true) all.push({ x: all.length })', { memoryBytes: 32e6 }],
        ['memory', 'const all = []; while (true) all.push(new Uint8Array(1e6))', { memoryBytes: 32e6 }],
    ] as const)('%s: %s', (code, source, limits) => ends(code, source, limits))

    test('deep recursion can be caught', () => {
        const session = start({ limits: { callDepth: 500 } })
        expect(session.evaluateSync('let depth = 0; (function f() { depth++; try { f() } catch (e) { globalThis.name = e.name } })(); [name, depth < 501]')).toEqual(['RangeError', true])
        const sources = [
            'JSON.parse("[".repeat(1e5) + "]".repeat(1e5))', 'new RegExp("(".repeat(1e5) + ")".repeat(1e5))',
            'let f = () => 1; for (let i = 0; i < 5000; i++) f = f.bind(); f()',
            'let a = []; for (let i = 0; i < 1e4; i++) a = [a]; String(a)',
        ]
        for (const source of sources) expect(() => session.evaluateSync(`{ ${source} }`)).toThrow(GuestError)
        expect(session.evaluateSync('1')).toBe(1)
    })

    test('eval, source length, messages and pending work', () => {
        expect(() => start({ allowEval: false }).evaluateSync('new Function("return 1")')).toThrow(/does not allow/)
        const session = start({ globals: true, limits: { sourceLength: 100, messageBytes: 1000, pending: 10 }, onConsole() {} })
        expect(() => session.evaluateSync(' '.repeat(101))).toThrow(/too long/)
        expect(() => session.evaluateSync('eval(" ".repeat(101))')).toThrow(/too long/)
        expect(() => session.evaluateSync('console.log("x".repeat(2000))')).toThrow(/too long/)
        expect(() => session.evaluateSync('while (true) setTimeout(() => {}, 1e6)')).toThrow(/pending/)
    })

    test.each(kinds)('totalMs is for all jobs together, also after a restore (%s)', (_, portable) => {
        const limits = { timeMs: 1e6, totalMs: 50 }
        const work = 'for (let i = 0; i < 2000; i++);'
        const first = start({ limits })
        first.evaluateSync(work)
        const { timeUsed } = first
        expect(timeUsed).toBeGreaterThan(0)
        const session = restoreSession(first.snapshot({ portable }), { limits })
        expect(session.timeUsed).toBe(timeUsed)
        let error: any
        for (let i = 0; i < 1e6 && !error; i++) {
            try { session.evaluateSync(work) } catch (e) { error = e }
        }
        expect(error).toMatchObject({ code: 'time', message: 'The session ran too long' })
        expect(session.closed).toBe(true)
    })

    test('a closed session ends its evaluations', async () => {
        const session = start()
        const result = failure(() => session.evaluate('new Promise(() => {})'))
        await sleep(1)
        session.close()
        expect(await result).toMatchObject({ code: 'closed' })
    })
})

describe('bytes', () => {
    const all = Uint8Array.from({ length: 256 }, (_, i) => i)
    const values = () => [
        all.slice(), all.slice().buffer, new Uint16Array([1, 65535]), new Float64Array([-0, NaN, 1.5]), new BigInt64Array([-1n]),
        new DataView(all.slice().buffer), new Uint8Array(0),
    ]

    test('cross in every direction', async () => {
        const session = start({ globals: ['console'], onConsole: (_, args) => seen.push(args) })
        const seen: unknown[] = []
        session.injectHostFunction('echo')
        session.injectHostFunction('later', { deferred: true })
        session.onHostCall(({ callId, args }) => {
            expect(session.pendingHostCalls[0].args).toEqual(args)
            session.resolveHostCall(callId, args[0])
        })
        const args = [{ values: values(), text: 'é\u4e2d' }]
        const expected = { values: values(), text: 'é\u4e2d' }
        expect(session.evaluateSync('__args__[0]', { args })).toEqual(expected)
        expect(session.evaluateSync('host__echo(__args__[0])', { args })).toEqual(expected)
        expect(await session.evaluate('host__later(__args__[0])', { args })).toEqual(expected)
        expect(await session.evaluate('Promise.resolve(__args__[0])', { args })).toEqual(expected)
        session.evaluateSync('console.log(__args__[0], Symbol("s"))', { args })
        expect(seen).toEqual([[expected, 'Symbol(s)']])
        expect(session.evaluateSync('__args__[0].values.map(v => [v.constructor.name, v.byteLength])', { args }))
            .toEqual(values().map(v => [v.constructor.name, v.byteLength]))
    })

    test('are copies of the part that a view shows', () => {
        const session = start()
        const part = all.subarray(10, 13)
        expect(session.evaluateSync('__args__[0].buffer.byteLength', { args: [part] })).toBe(3)
        expect(session.evaluateSync('new Uint8Array([1, 2, 3, 4]).subarray(1, 3)')).toEqual(new Uint8Array([2, 3]))
        session.injectHostFunction('change')
        let kept: unknown
        session.onHostCall(({ callId, args }) => { kept = args[0]; session.resolveHostCall(callId) })
        session.evaluateSync('const own = new Uint8Array([1]); host__change([own, { get x() { own[0] = 2; return own } }]); own[0] = 3')
        expect(kept).toEqual([new Uint8Array([1]), { x: new Uint8Array([2]) }])
    })

    test('can be in what a script throws, and in errors of the host', async () => {
        const session = start()
        expect((await failure(() => session.evaluateSync('throw all = [new Uint8Array([0, 200])]; var all'))).value).toEqual([new Uint8Array([0, 200])])
        expect((await failure(() => session.evaluate('Promise.reject(new Uint8Array([0, 200]))'))).value).toEqual(new Uint8Array([0, 200]))
        session.injectHostFunction('fail')
        session.onHostCall(({ callId }) => session.rejectHostCall(callId, new Error('no', { cause: all })))
        expect(session.evaluateSync('try { host__fail() } catch (error) { error.cause }')).toEqual(all)
    })

    test.each(kinds)('survive a snapshot in both directions (%s)', async (_, portable) => {
        const session = start()
        session.injectHostFunction('ask', { deferred: true })
        session.onHostCall(() => {})
        session.evaluate('host__ask(new Uint8Array([0, 128, 255])).then(v => v.length + v[2])').catch(() => {})
        await until(() => session.pendingHostCalls.length)
        const waiting = restoreSession(session.snapshot({ portable }))
        open.push(waiting)
        const [{ callId, args }] = waiting.pendingHostCalls
        expect(args).toEqual([new Uint8Array([0, 128, 255])])
        waiting.resolveHostCall(callId, new Uint8Array([1, 2, 253]))
        const answered = restoreSession(waiting.snapshot({ portable }))
        open.push(answered)
        await expect(waiting.unfinished[0]).resolves.toBe(256)
        await expect(answered.unfinished[0]).resolves.toBe(256)
    })

    test.each([
        ['"a".repeat(5000)', 'The message to the host is too long'],
        ['new Uint8Array(5000)', 'The message to the host is too long'],
        ['Promise.resolve("a".repeat(5000))', 'The message to the host is too long'],
        ['Promise.resolve(new Uint8Array(5000))', 'The message to the host is too long'],
        ['Promise.reject("a".repeat(5000))', 'The message to the host is too long'],
        ['Promise.reject({ get a() { throw 1 } })', 'The guest threw something that cannot be described'],
    ])('a result that cannot be sent is an error: %s', async (source, message) => {
        const unhandled: unknown[] = []
        const session = start({ limits: { messageBytes: 1000 }, onUnhandledError: error => { unhandled.push(error) } })
        await expect(session.evaluate(source)).rejects.toThrow(message)
        expect(() => session.evaluateSync(source)).toThrow(message)
        expect(session.evaluateSync('1 + 1')).toBe(2)
        expect(unhandled).toEqual([])
    })

    test('the exports of a module are not sent to the host', async () => {
        const session = start({ limits: { messageBytes: 1000 } })
        await expect(session.evaluateModule('export const text = "a".repeat(5000)')).resolves.toBeUndefined()
        await expect(session.evaluateModule('throw new TypeError("no")')).rejects.toThrow('no')
    })

    test('count for the length of messages, and user code cannot get in between', () => {
        const session = start({ limits: { messageBytes: 1000 } })
        session.injectHostFunction('take')
        session.onHostCall(({ callId, args }) => session.resolveHostCall(callId, args.length))
        const run = (size: number) => session.evaluateSync(`try { host__take(new Uint8Array(${size}), new Uint8Array(${size})) } catch (error) { error.message }`)
        expect([run(400), run(600)]).toEqual([2, 'The message to the host is too long'])
        const patched = start()
        patched.evaluateSync(`const bad = () => { throw 'seen' }
            for (const proto of [Uint8Array.prototype, Object.getPrototypeOf(Uint8Array.prototype), ArrayBuffer.prototype, Array.prototype]) {
                for (const key of ['constructor', 'slice', 'set', 'length', '0', 'buffer', 'byteLength']) {
                    try { Object.defineProperty(proto, key, { get: bad, set: bad }) } catch {}
                }
            }`)
        expect(patched.evaluateSync('__args__[0]', { args: [all] })).toEqual(all)
    })
})

describe('AbortSignal', () => {
    const reason = new Error('changed my mind')
    const loop = 'globalThis.ran = true; while (true);'

    test('what did not start is only removed', async () => {
        const session = start({ modules: { load: () => new Promise<string>(() => {}) } })
        session.injectHostFunction('wait')
        session.onHostCall(() => {})
        const first = session.evaluate('host__wait() + 1')
        await until(() => session.pendingHostCalls.length)
        const controller = new AbortController()
        const { signal } = controller
        const waiting = [
            session.evaluate(loop, { signal }), session.evaluateModule(loop, { signal }),
            session.evaluateModule('import "app:/never.js"', { signal }),
        ].map(result => failure(() => result))
        await sleep(5)
        controller.abort(reason)
        expect(await Promise.all(waiting)).toEqual([reason, reason, reason])
        for (const late of [session.evaluate(loop, { signal }), session.evaluateModule(loop, { signal })]) {
            expect(await failure(() => late)).toBe(reason)
        }
        session.resolveHostCall(session.pendingHostCalls[0].callId, 1)
        expect(await first).toBe(2)
        expect(await session.evaluate('typeof ran')).toBe('undefined')
    })

    test.each([
        ['a loop', 'let first = true; while (true) { if (first) { first = false; host__started() } }'],
        ['a host call', 'host__wait()'],
        ['a promise', 'new Promise(() => host__started())'],
    ])('during %s the session ends', async (_, source) => {
        for (const run of ['evaluate', 'evaluateModule'] as const) {
            const session = start()
            let started = false
            session.injectHostFunction('started')
            session.injectHostFunction('wait')
            session.onHostCall(({ name, callId }) => {
                started = true
                if (name === 'started') session.resolveHostCall(callId)
            })
            const controller = new AbortController()
            const code = run === 'evaluate' ? source : source.replace('new', 'await new')
            const result = failure(() => session[run](code, { signal: controller.signal }))
            // Cancelling a queued job has different semantics. Each case
            // signals from inside the operation that will be interrupted.
            await until(() => started)
            controller.abort(reason)
            expect(await result).toMatchObject({ name: 'SessionError', code: 'aborted', cause: reason })
            expect(session.closed).toBe(true)
        }
    })

    test('nothing happens after the result is known', async () => {
        const session = start()
        const controller = new AbortController()
        expect(await session.evaluate('6 * 7', { signal: controller.signal })).toBe(42)
        await session.evaluateModule('globalThis.x = 1', { signal: controller.signal })
        controller.abort()
        expect(await session.evaluate('x')).toBe(1)
    })
})

describe('host modules', () => {
    const open = (options?: NodeOptions) => {
        const session = start(options)
        session.injectHostModule('host:net', { fetch: { deferred: true }, now: {} })
        return session
    }
    const answer = (session: Session) => session.onHostCall(({ callId, name, args }) => session.resolveHostCall(callId, [name, ...args]))

    test('export functions, and nothing is global', async () => {
        const session = open()
        answer(session)
        await session.evaluateModule(`
            import { fetch, now as time } from 'host:net'
            import * as net from 'host:net'
            globalThis.seen = [await fetch('a'), time(1), Object.keys(net), fetch.name, fetch === net.fetch]
            globalThis.names = Object.getOwnPropertyNames(globalThis).filter(name => name.includes('host'))`)
        expect(await session.evaluate('seen')).toEqual([['host:net/fetch', 'a'], ['host:net/now', 1], ['fetch', 'now'], 'fetch', true])
        expect(await session.evaluate('names')).toEqual([])
        expect(await session.evaluate('import("host:net").then(net => net.now(2))')).toEqual(['host:net/now', 2])
    })

    test.each(kinds)('do not ask the loader, need no compiler, and are part of snapshots (%s)', async (_, portable) => {
        const modules = {
            resolve: (specifier: string) => { asked.push(specifier); return specifier },
            load: () => { throw new Error('not found') },
        }
        const asked: string[] = []
        const code = compiler.module('import { now } from "host:net"; globalThis.now = now', 'app:/main.js')
        const copy = restoreSession(open({ modules }).snapshot({ portable }), { compiler: null, modules })
        answer(copy)
        await copy.evaluateModule(code)
        expect(copy.evaluateSync(compiler.script('now(3)', 's'))).toEqual(['host:net/now', 3])
        expect(asked).toEqual([])
        expect(() => copy.injectHostModule('host:net', {})).toThrow('already')
        copy.close()
    })

    test('errors, and ShadowRealms', async () => {
        const session = open({ modules: { load: url => { throw new Error(`no ${url}`) } } })
        expect((await failure(() => session.evaluateModule('import { other } from "host:net"'))).message).toContain("does not export 'other'")
        expect((await failure(() => session.evaluateModule('import "host:net/now"'))).message).toBe('no host:net/now')
        expect((await failure(() => session.evaluate('new ShadowRealm().importValue("host:net", "now")'))).name).toBe('TypeError')
        expect((await failure(() => session.evaluateModule('', { url: 'host:net' }))).message).toContain('module of the host')
    })
})

describe('many keys', () => {
    // With a search from the start for every key, these take minutes.
    test('in Map, Set and objects', () => {
        expect(start().evaluateSync(`
            const n = 100_000, map = new Map, set = new Set, object = {}
            for (let i = 0; i < n; i++) { map.set('k' + i, i); set.add(i / 4); object['k' + i] = i }
            let found = 0
            for (let i = 0; i < n; i++) found += map.get('k' + i) === i && set.has(i / 4) && object['k' + i] === i && !map.has(i)
            for (let i = 0; i < n; i += 2) { map.delete('k' + i); set.delete(i / 4); delete object['k' + i] }
            let visited = 0
            for (const name in object) visited += name === 'k' + (2 * visited + 1)
            ;[found, map.size, set.size, Object.keys(object).length, visited, map.keys().next().value, set.values().next().value]
        `)).toEqual([100_000, 50_000, 50_000, 50_000, 50_000, 'k1', 0.25])
    })

    test('keys that are equal by value', () => {
        expect(start().evaluateSync(`
            const map = new Map
            for (let i = 0; i < 50; i++) map.set(i, 'int').set(BigInt(i) << 70n, 'big').set(-i - 0.5, 'half')
            map.set(-0, 'zero').set(0 / 0, 'nan')
            ;[map.size, map.get(0), Object.is([...map.keys()][0], 0), map.get(NaN), map.get(BigInt(2 ** 40) << 32n), map.get(98 / 2), map.get(1n), map.get('1')]
        `)).toEqual([151, 'zero', true, 'nan', 'big', 'int', undefined, undefined])
    })

    test('a queue in a Map, with iterators that are never finished', () => {
        expect(start().evaluateSync(`
            const queue = new Map
            for (let i = 0; i < 20_000; i++) queue.set(i, i)
            for (let i = 0; i < 100_000; i++) { queue.delete(queue.keys().next().value); queue.set(20_000 + i, i) }
            ;[queue.size, queue.keys().next().value]
        `)).toEqual([20_000, 100_000])
    })

    test.each(kinds)('objects with private fields (%s)', (_, portable) => {
        const session = start()
        expect(session.evaluateSync(`
            class Counter { #count = 0; next() { return ++this.#count } static is(value) { return #count in value } }
            let list = []
            for (let i = 0; i < 100_000; i++) list.push(new Counter)
            let sum = 0
            for (const counter of list) sum += counter.next()
            const kept = list[5]
            list = undefined
            ;[sum, Counter.is(kept), Counter.is({})]
        `)).toEqual([100_000, true, false])
        // The class does not keep its instances
        expect(session.snapshot({ portable }).length).toBeLessThan(8_000_000)
        expect(session.evaluateSync('kept.next()')).toBe(2)
    })
})

describe('the time zone', () => {
    const fields = 'd => [d.getFullYear(), d.getMonth(), d.getDate(), d.getDay(), d.getHours(), d.getMinutes(), d.getTimezoneOffset()]'

    test('is UTC by default', () => {
        expect(start().evaluateSync(`[...(${fields})(new Date(2024, 6, 1, 12)), String(new Date(0)), Temporal.Now.timeZoneId()]`))
            .toEqual([2024, 6, 1, 1, 12, 0, 0, 'Thu Jan 01 1970 00:00:00 GMT+0000 (Coordinated Universal Time)', 'UTC'])
    })

    test.each(kinds)('applies to Date, Intl and Temporal (%s)', (_, portable) => {
        const session = start({ timeZone: 'europe/berlin' })
        const run = (source: string) => session.evaluateSync(source)
        expect(run(`(${fields})(new Date(Date.UTC(2024, 6, 1, 22, 30)))`)).toEqual([2024, 6, 2, 2, 0, 30, -120])
        expect(run('String(new Date(Date.UTC(2024, 0, 1)))')).toBe('Mon Jan 01 2024 01:00:00 GMT+0100 (Europe/Berlin)')
        expect(run('["2024-07-01", "2024-07-01T00:00", "2024-07-01T00:00Z", "Jul 1 2024"].map(text => new Date(text).toISOString())'))
            .toEqual(['2024-07-01T00:00:00.000Z', '2024-06-30T22:00:00.000Z', '2024-07-01T00:00:00.000Z', '2024-06-30T22:00:00.000Z'])
        expect(run('new Date(Date.UTC(2024, 6, 1)).toLocaleString("de")')).toBe('1.7.2024, 02:00:00')
        expect(run('[Intl.DateTimeFormat().resolvedOptions().timeZone, Temporal.Now.timeZoneId(), Temporal.Now.zonedDateTimeISO().timeZoneId]'))
            .toEqual(['Europe/Berlin', 'Europe/Berlin', 'Europe/Berlin'])
        expect(restoreSession(session.snapshot({ portable })).evaluateSync('new Date(0).getHours()')).toBe(1)
    })

    test('changes of the clock', () => {
        const session = start({ timeZone: 'America/New_York' })
        // 2:30 does not exist on March 10, and 1:30 is there twice on November 3
        expect(session.evaluateSync('[new Date(2024, 2, 10, 2, 30), new Date(2024, 10, 3, 1, 30)].map(d => d.toISOString())'))
            .toEqual(['2024-03-10T07:30:00.000Z', '2024-11-03T05:30:00.000Z'])
        expect(session.evaluateSync('const d = new Date(2024, 2, 9, 2, 30); d.setDate(10); [d.getHours(), d.setUTCHours(6), d.getHours(), d.setHours(4), d.toISOString()]'))
            .toEqual([3, Date.UTC(2024, 2, 10, 6, 30), 1, Date.UTC(2024, 2, 10, 8, 30), '2024-03-10T08:30:00.000Z'])
        expect(session.evaluateSync('const e = new Date(NaN); e.setFullYear(2000); [e.getMonth(), e.getDate(), e.getHours()]')).toEqual([0, 1, 0])
    })

    test('an unknown one is refused', () => {
        expect(() => start({ timeZone: 'Mars/Olympus' })).toThrow(RangeError)
    })
})

describe('snapshots', () => {
    test.each(kinds)('a host pause keeps the bindings of recursive callers across restore (%s)', async (_, portable) => {
        const session = start()
        session.injectHostFunction('pause')
        session.onHostCall(() => {})
        session.evaluate(`
            function Cell(n) { this.value = n }
            function sum(n, pause) {
                const cell = new Cell(n)
                if (!n) return pause ? host__pause(cell.value) : 0
                const child = sum(n - 1, pause)
                return child + cell.value
            }
            for (let i = 0; i < 5; ++i) sum(4, false)
            sum(24, true)
        `).catch(() => {})
        await until(() => session.pendingHostCalls.length === 1)
        const image = session.snapshot({ portable })
        session.close()
        const copy = restoreSession(image)
        open.push(copy)
        const [{ args, callId }] = copy.pendingHostCalls
        expect(args).toEqual([0])
        copy.resolveHostCall(callId, 7)
        await expect(copy.unfinished[0]).resolves.toBe(307)
        expect(copy.pendingHostCalls).toHaveLength(0)
    })

    test.each(kinds)('restore shared data before and after it outgrows an object layout (%s)', (_, portable) => {
        const session = start()
        session.evaluateSync(`
            const tag = { name: "before" }
            const small = { a: tag, b: 1, c: tag, d: 3 }
            const large = { a: tag }
            for (let i = 1; i <= 63; i++) large["k" + i] = i
            Object.getOwnPropertyDescriptor(small, "c")
            Object.getOwnPropertyDescriptor(large, "k63")
            0
        `)
        const copy = restoreSession(session.snapshot({ portable }))
        open.push(copy)
        expect(copy.evaluateSync(`
            small.e = large.a
            large.k64 = tag
            large.k65 = 65
            small.a.name = "after"
            large.k63++
            delete large.k31
            large.k31 = 123
            ;[small.e === small.c, large.k64 === small.a, large.k64.name,
              Object.getOwnPropertyDescriptor(large, "k63").value, Object.keys(large).slice(-3)]
        `)).toEqual([true, true, 'after', 64, ['k64', 'k65', 'k31']])
        expect(session.evaluateSync('tag.name')).toBe('before')
    })

    test.each(kinds)('property sites read current values after restoring objects and changing prototypes (%s)', (_, portable) => {
        const session = start()
        session.evaluateSync(`
            const proto = { read() { return this.k } }
            const a = { __proto__: proto, k: 2, x: 3 }, b = { __proto__: proto, x: 4, k: 5 }
            function inc(p) { p.k = p.k + 1; return p.read() }
            for (let i = 0; i < 40; ++i) inc(i % 2 ? a : b)
            Object.getOwnPropertyDescriptor(a, "k")
            inc(a)
        `)
        const copy = restoreSession(session.snapshot({ portable }))
        open.push(copy)
        expect(copy.evaluateSync(`
            const before = [inc(a), inc(b)]
            Object.setPrototypeOf(a, { read() { return -this.k } })
            const value = inc(a)
            Object.defineProperty(b, "k", { get() { return 42 } })
            ;[...before, value, Object.keys(a), b.read(), Object.keys(b)]
        `)).toEqual([24, 26, -25, ['k', 'x'], 42, ['x', 'k']])
    })

    test.each(kinds)('shared patterns keep independent match state (%s)', (_, portable) => {
        const session = start()
        session.evaluateSync(`
            function make() { return /(?<letter>.)/dgu }
            const first = make(), second = make()
            first.test("😀a")
            second.label = 42
            0
        `)
        const copy = restoreSession(session.snapshot({ portable }))
        open.push(copy)
        expect(copy.evaluateSync(`
            const captured = RegExp.$1
            const match = first.exec("😀a")
            ;[captured, match.groups.letter, match.indices.groups.letter, first.lastIndex, second.lastIndex,
                second.label, make().lastIndex]
        `)).toEqual(['😀', 'a', [2, 3], 3, 0, 42, 0])
    })

    test.each(kinds)('a merge can pause in a comparator and resume without replay (%s)', async (_, portable) => {
        const session = start()
        session.injectHostFunction('order')
        session.onHostCall(() => {})
        session.evaluate(`
            let n = 0
            const compare = (a, b) => ++n === 4 ? host__order(a.k, b.k) : a.k - b.k
            const items = [3,1,3,0,2,1,0].map((k, i) => ({ k, i }))
            items.sort(compare).map(o => o.i)
        `).catch(() => {})
        await until(() => session.pendingHostCalls.length === 1)
        const image = session.snapshot({ portable })
        session.close()
        const copy = restoreSession(image)
        open.push(copy)
        const [{ callId, args }] = copy.pendingHostCalls
        const [a, b] = args as number[]
        copy.resolveHostCall(callId, a - b)
        await expect(copy.unfinished[0]).resolves.toEqual([3, 6, 1, 5, 4, 0, 2])
        expect(copy.pendingHostCalls).toHaveLength(0)
    })

    test.each(kinds)('keep pending calls, timers, modules and evaluations (%s)', async (_, portable) => {
        jest.useFakeTimers()
        const options: NodeOptions = { globals: true, modules: { load: () => 'export const m = { n: 1 }' } }
        const session = start(options)
        session.injectHostFunction('sleep', { deferred: true })
        session.injectHostFunction('ask')
        session.onHostCall(() => {})
        await session.evaluate('import("app:/m.js").then(({ m }) => { m.n++; setTimeout(() => { m.n += 10 }, 20) })')
        session.evaluate('host__sleep([1, 2]).then(async v => [v, host__ask(), (await import("app:/m.js")).m.n])').catch(() => {})
        session.evaluate('host__ask("sync") + 1').catch(() => {})
        await pass(5)
        const image = session.snapshot({ portable })
        expect(image.length).toBeLessThan(8 * 1024 * 1024)
        session.close()

        for (let round = 0; round < 2; round++) {
            const copy = restoreSession(image, options)
            open.push(copy)
            const [sleeping, asking] = copy.pendingHostCalls
            expect([sleeping, asking]).toMatchObject([
                { name: 'sleep', args: [[1, 2]], deferred: true }, { name: 'ask', args: ['sync'], deferred: false },
            ])
            copy.onHostCall(({ callId }) => copy.resolveHostCall(callId, 'again'))
            copy.resolveHostCall(asking.callId, 41)
            await expect(copy.unfinished[1]).resolves.toBe(42)
            await pass(40)
            copy.resolveHostCall(sleeping.callId, round)
            await expect(copy.unfinished[0]).resolves.toEqual([round, 'again', 12])
        }
    })

    test.each(kinds)('a paused eval is compiled again (%s)', async (_, portable) => {
        let release: (() => void) | undefined
        const slow = { ...compiler, eval: (...args: Parameters<typeof compiler.eval>) => new Promise<void>(done => { release = done }).then(() => compiler.eval(...args)) }
        const session = start({ compiler: slow })
        session.evaluate('class A { #x = 6; get() { return eval("this.#x") } } new A().get() * 7').catch(() => {})
        await until(() => release)
        const copy = restoreSession(session.snapshot({ portable }))
        open.push(copy)
        await expect(copy.unfinished[0]).resolves.toBe(42)
    })

    test.each(kinds)('garbage takes no space (%s)', (_, portable) => {
        const fresh = start().snapshot({ portable }).length
        expect(fresh).toBeLessThan(2e6)
        const session = start()
        session.evaluateSync('globalThis.keep = 7; { const all = []; for (let i = 0; i < 1e5; i++) all.push({ i, text: "x" + i }) } new Uint8Array(3e7).fill(7); 0')
        const image = session.snapshot({ portable })
        expect(image.length).toBeLessThan(5e6) // instead of 50 MB
        for (const one of [session, restoreSession(image)]) {
            open.push(one)
            expect(one.evaluateSync('[keep, Array.from({ length: 1e4 }, (_, i) => ({ i })).at(-1).i, "ab".repeat(2)]')).toEqual([7, 9999, 'abab'])
        }
    })

    test.each(kinds)('damaged ones are refused (%s)', (_, portable) => {
        const image = start().snapshot({ portable })
        for (let i = 0; i < 40; i++) {
            const bad = image.slice()
            bad[Math.floor(i * image.length / 40)] ^= 1 << (i % 8)
            expect(() => restoreSession(bad)).toThrow(/snapshot/)
        }
        expect(() => restoreSession(image.slice(0, -4))).toThrow(/damaged/)
        expect(() => restoreSession(new Uint8Array())).toThrow(/damaged/)
    })
})

describe('compilers', () => {
    test('bytecode runs without a compiler', async () => {
        const script = deserializeBytecode(serializeBytecode(compiler.script('function f() { return -0 } [f(), String(f)]', 'f.js')))
        const module = deserializeBytecode(serializeBytecode(compiler.module('export {}; globalThis.done = import.meta.url', 'app:/m.js')))
        const session = new Session({ wasm: loadWasm() })
        open.push(session)
        expect(session.evaluateSync(script)).toEqual([-0, 'function f() { return -0 }'])
        await session.evaluateModule(module)
        expect(() => session.evaluateSync('1')).toThrow(/no compiler/)
        expect(() => session.evaluateSync(compiler.script('eval("1")', 'e.js'))).toThrow(/no compiler/)
    })

    // Uses the built files in lib/
    test('a worker compiles with a time limit', async () => {
        const worker = createWorkerCompiler({ timeoutMs: 1500 })
        try {
            const session = start({ compiler: worker })
            await expect(session.evaluate('eval("20 + 1") * 2')).resolves.toBe(42)
            await expect(session.evaluate('let = =')).rejects.toMatchObject({ name: 'SyntaxError' })
            await expect(session.evaluate(`x${'?1:x'.repeat(200_000)}:2`)).rejects.toThrow()
            await expect(session.evaluate('1 + 1')).resolves.toBe(2)
        } finally {
            worker.close()
        }
        await expect(worker.script('1', 'x')).rejects.toThrow(/closed/)
    })
})

describe('Atomics.waitAsync', () => {
    const wait = (ms: string) => `Atomics.waitAsync(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ${ms}).value`

    test('it times out', async () => {
        jest.useFakeTimers()
        const session = start()
        session.evaluateSync(`globalThis.log = []; for (const ms of [60, 20]) ${wait('ms')}.then(r => log.push(ms, r)); 0`)
        await pass(19)
        expect(session.evaluateSync('log')).toEqual([])
        await pass(1)
        expect(session.evaluateSync('log')).toEqual([20, 'timed-out'])
        await pass(40)
        expect(session.evaluateSync('log')).toEqual([20, 'timed-out', 60, 'timed-out'])
    })

    test('a wait that ends in time does not time out', async () => {
        jest.useFakeTimers()
        const session = start({ globals: ['timers'] })
        const result = session.evaluate(`
            const a = new Int32Array(new SharedArrayBuffer(4))
            const { value } = Atomics.waitAsync(a, 0, 0, 1000)
            setTimeout(() => { globalThis.woken = Atomics.notify(a, 0) }, 5)
            value.then(result => result + woken)
        `)
        await pass(10)
        expect(await result).toBe('ok1')
        await session.idle()
    })

    test('idle() waits for the time but not for a wait without end', async () => {
        const session = start()
        session.evaluateSync(`globalThis.log = []; ${wait('20')}.then(r => log.push(r)); ${wait('Infinity')}.then(r => log.push(r)); 0`)
        await session.idle()
        expect(session.evaluateSync('log.join()')).toBe('timed-out')
    })
})

describe('fields of classes', () => {
    // One of them per level, with the superclass of the first one on top. Node says what is right.
    const tops = ['', 'extends Array', 'extends Promise1', 'extends (class { top = 1; constructor() { this.seen = this.top } })',
        'extends new Proxy(class { top = 1 }, {})', 'extends new Proxy(class { top = 1 }, { construct: (c, a, n) => Reflect.construct(c, a, n) })']
    const levels: ((n: number, call: string) => string)[] = [
        n => `f${n} = 1; #p${n} = 5; get g${n}() { return this.#p${n} }`,
        () => '',
        (n, call) => `f${n} = 2; constructor(...a) { ${call}; this.t${n} = Object.keys(this).join() }`,
        (n, call) => `f${n} = 3; constructor(...a) { const go = () => { ${call} }; go() }`,
        (n, call) => `f${n} = 4; constructor(...a) { ${call}; return { other: ${n} } }`,
    ]
    test.each(tops)('of 1 to 3 levels, class %s', top => {
        const session = start()
        for (let length = 1; length <= 3; length++) {
            for (let i = 0; i < levels.length ** length; i++) {
                const classes = Array.from({ length }, (_, n) => {
                    const parent = n > 0 ? `extends C${n - 1}` : top
                    const level = levels[Math.floor(i / levels.length ** n) % levels.length]
                    return `class C${n} ${parent} { ${level(n, parent ? 'super(...a)' : '')} }`
                }).join('\n')
                const source = `(() => {
                    class Promise1 extends Promise { w = 3; constructor() { super(r => { r() }) } }
                    ${classes}
                    const o = new C${length - 1}(3)
                    const hidden = ['g0', 'g1', 'g2'].map(k => { try { return o[k] } catch (e) { return e.name } })
                    return JSON.stringify([Object.entries(o), o instanceof C0, o instanceof C${length - 1}, hidden])
                })()`
                expect([classes, session.evaluateSync(source)]).toEqual([classes, (0, eval)(source)])
            }
        }
    })

    test.each([
        ['a superclass that is a proxy may give any object', `
            const o = new Proxy({}, {})
            class C extends new Proxy(function () {}, { construct: () => o }) { #a = 1; static read(c) { return c.#a } }
            [new C() === o, C.read(o)]`, [true, 1]],
        ['super() twice', `
            class C extends new Proxy(class {}, {}) { constructor() { super(); try { super() } catch (e) { this.error = e.name } } }
            new C().error`, 'ReferenceError'],
        ['a trap that gives no object', `
            class C extends new Proxy(class {}, { construct: () => 1 }) {}
            try { new C() } catch (e) { e.name }`, 'TypeError'],
    ])('%s', (_, source, expected) => {
        expect(start().evaluateSync(source)).toEqual(expected)
    })
})

describe('instanceof', () => {
    test.each([
        ['asks a proxy on the right', `
            class A {}
            const log = []
            const P = new Proxy(() => {}, { get: (_, key) => { log.push(String(key)); return A[key] } })
            ;[new A() instanceof P, ({}) instanceof P, log.join()]`,
            [true, false, 'Symbol(Symbol.hasInstance),prototype,Symbol(Symbol.hasInstance),prototype']],
        ['asks a proxy on the left', 'function F() {} new Proxy({}, { getPrototypeOf: () => F.prototype }) instanceof F', true],
        ['a function without the method', `
            const f = Object.setPrototypeOf(function () {}, null)
            const o = new Proxy({}, { getPrototypeOf: () => f.prototype })
            ;[new f() instanceof f, o instanceof f, ({}) instanceof f]`, [true, true, false]],
        ['something that cannot be called', 'try { ({}) instanceof Object.create(null) } catch (e) { e.name }', 'TypeError'],
    ])('%s', (_, source, expected) => {
        expect(start().evaluateSync(source)).toEqual(expected)
    })
})

describe('object rest', () => {
    // The host is the reference
    const cases: Record<string, string> = {
        'a proxy of an array': '(({ length, ...rest }) => [length, rest])(new Proxy([1, 2], {}))',
        'a proxy of a proxy': '(({ a, ...rest }) => [a, rest])(new Proxy(new Proxy({ a: 1, b: 2, c: 3 }, {}), {}))',
        'a proxy of a function': '(({ ...rest }) => rest)(new Proxy(Object.assign(() => {}, { x: 1 }), {}))',
        'the order of the traps': `(() => {
            const log = []
            const handler = new Proxy({}, { get: (t, name) => (log.push(name), undefined) })
            const { b, ...rest } = new Proxy({ a: 1, b: 2, get c() { return 3 } }, handler)
            return [log, rest]
        })()`,
        'a missing own key': 'attempt(() => { const { ...r } = new Proxy(Object.freeze({ a: 1 }), { ownKeys: () => [] }); return r })',
        'an extra key of a frozen target': 'attempt(() => { const { ...r } = new Proxy(Object.freeze({}), { ownKeys: () => ["x"] }); return r })',
        'a duplicate key': 'attempt(() => { const { ...r } = new Proxy({}, { ownKeys: () => ["x", "x"] }); return r })',
        'a key of a wrong type': 'attempt(() => { const { ...r } = new Proxy({}, { ownKeys: () => [1] }); return r })',
        'a descriptor that contradicts the target': 'attempt(() => { const { ...r } = new Proxy({ a: 1 }, { getOwnPropertyDescriptor: () => ({ value: 1, enumerable: true, configurable: false }) }); return r })',
        'a wrong value of a frozen property': 'attempt(() => { const { ...r } = new Proxy(Object.freeze({ a: 1 }), { get: () => 2 }); return r })',
        'a revoked proxy': 'attempt(() => { const { proxy, revoke } = Proxy.revocable({}, {}); revoke(); const { ...r } = proxy; return r })',
        'a trap that throws': 'attempt(() => { const { ...r } = new Proxy({ a: 1 }, { get() { throw new RangeError("no") } }); return r })',
        'getters': `(() => {
            const log = []
            const { b, ...rest } = { get a() { log.push('a', this.d); return 1 }, get b() { log.push('b'); return 2 }, set c(v) {}, d: 4, 1: 5 }
            return [b, rest, log, Object.getOwnPropertyDescriptor(rest, 'a')]
        })()`,
        'a getter that removes a later property': '(({ ...rest }) => rest)({ get a() { delete this.b; return 1 }, b: 2, c: 3 })',
        'a getter that throws': 'attempt(() => { const { ...r } = { get a() { throw new RangeError("no") } }; return r })',
        'primitives and exotic objects': '[(({ ...r }) => r)("ab"), (({ 0: a, ...r }) => [a, r])([1, 2, 3]), (({ ...r }) => r)(new Uint8Array([4, 5])), (({ ...r }) => r)(5), (function () { const { 0: a, ...r } = arguments; return [a, r] })(6, 7)]',
        'computed names and symbols': '(() => { const s = Symbol(), k = "a"; const { [k]: a, [s]: b, ...r } = new Proxy({ a: 1, [s]: 2, c: 3 }, {}); return [a, b, r, Reflect.ownKeys(r).length] })()',
    }
    const attempt = 'const attempt = f => { try { return f() } catch (e) { return e.name } };\n'
    test.each(Object.entries(cases))('%s', (_, source) => {
        const text = `(() => { ${attempt} return ${source} })()`
        expect(start().evaluateSync(text)).toEqual((0, eval)(text))
    })
})

describe('weak references', () => {
    // The collector runs on its own once enough was allocated
    const churn = 'for (let i = 0; i < 60000; i++) ({ i });'

    test('a WeakRef lets go of its target after the job', () => {
        const session = start()
        session.evaluateSync('globalThis.held = {}; globalThis.a = new WeakRef({}); globalThis.b = new WeakRef(held); 0')
        session.evaluateSync(churn)
        expect(session.evaluateSync('[a.deref(), b.deref() === held]')).toEqual([undefined, true])
    })

    test('a target stays during the job that has seen it', () => {
        const session = start()
        expect(session.evaluateSync(`const made = new WeakRef({}); ${churn} typeof made.deref()`)).toBe('object')
        expect(session.evaluateSync(`globalThis.seen = new WeakRef({}); Promise.resolve().then(() => { ${churn} return seen.deref() === undefined })`)).toBe(true)
    })

    test('a FinalizationRegistry calls back once for each object that is gone', () => {
        const session = start()
        session.evaluateSync(`
            globalThis.log = []; globalThis.kept = {}; globalThis.token = {}
            globalThis.registry = new FinalizationRegistry(function (held) { log.push([held, this === undefined, arguments.length]) })
            registry.register({}, 'gone')
            registry.register({}, 'removed', token)
            registry.register(kept, 'kept')
            registry.register(Symbol('s'), 'symbol')
            registry.register({}, 'also gone', {})
            0`)
        expect(session.evaluateSync('[registry.unregister(token), registry.unregister(token)]')).toEqual([true, false])
        session.evaluateSync(churn)
        session.evaluateSync(churn)
        // It is "use strict" that decides about `this`
        expect((session.evaluateSync('log') as unknown[][]).map(([held, , count]) => [held, count])).toEqual([['gone', 1], ['also gone', 1]])
        session.evaluateSync('delete globalThis.kept; 0')
        session.evaluateSync(churn)
        session.evaluateSync(churn)
        expect(session.evaluateSync('log.map(entry => entry[0])')).toEqual(['gone', 'also gone', 'kept'])
    })

    test('unregister finds each of many tokens once', () => {
        const session = start()
        expect(session.evaluateSync(`
            const registry = new FinalizationRegistry(() => {}), tokens = []
            for (let i = 0; i < 20000; i++) { const token = {}; tokens[i] = token; registry.register(token, i, token); registry.register(token, -i, token) }
            let found = 0
            for (const token of tokens) if (registry.unregister(token) && !registry.unregister(token)) found++
            found`)).toBe(20000)
    })

    test('a callback that throws is reported, and the others still run', () => {
        const errors: string[] = []
        const session = start({ onUnhandledError: error => errors.push(error.message) })
        session.evaluateSync(`globalThis.log = []
            globalThis.registry = new FinalizationRegistry(held => { log.push(held); throw new Error('bad ' + held) })
            for (const n of [1, 2]) registry.register({}, n); 0`)
        session.evaluateSync(churn)
        session.evaluateSync(churn)
        expect(session.evaluateSync('log')).toEqual([1, 2])
        expect(errors).toEqual(['bad 1', 'bad 2'])
    })

    test.each(kinds)('a snapshot keeps them (%s)', (_, portable) => {
        const session = start()
        session.evaluateSync(`globalThis.log = []; globalThis.ref = new WeakRef({})
            globalThis.registry = new FinalizationRegistry(held => log.push(held)); registry.register({}, 'x'); 0`)
        const copy = restoreSession(session.snapshot({ portable }))
        open.push(copy)
        copy.evaluateSync(churn)
        copy.evaluateSync(churn)
        expect(copy.evaluateSync('[ref.deref(), log]')).toEqual([undefined, ['x']])
    })

    test('a WeakMap finds its entries among many, and forgets dead keys', () => {
        const session = start()
        expect(session.evaluateSync(`
            const map = new WeakMap(), set = new WeakSet(), keys = Array.from({ length: 5000 }, (_, i) => i % 7 ? { i } : Symbol(i))
            keys.forEach((key, i) => { map.set(key, i); set.add(key) })
            for (let i = 0; i < 20000; i++) map.set({}, { i })
            keys.forEach((key, i) => { if (i % 3 === 0) { map.delete(key); set.delete(key) } })
            ${churn}
            keys.filter((key, i) => map.has(key) !== (i % 3 !== 0) || set.has(key) !== map.has(key) || map.get(key) !== (i % 3 ? i : undefined)).length
        `)).toBe(0)
    })

    test('a chain through a WeakMap stays alive', () => {
        const session = start()
        session.evaluateSync(`globalThis.map = new WeakMap(); globalThis.first = {}
            { let key = first; for (let i = 0; i < 3000; i++) { const next = {}; map.set(key, next); key = next } } 0`)
        session.evaluateSync(churn)
        expect(session.evaluateSync('let n = 0, key = first; while (key = map.get(key)) n++; n')).toBe(3000)
    })
})

describe('the guest during a sync host call', () => {
    function nested(handler: (session: Session, call: HostCall) => unknown, options?: NodeOptions) {
        const session = start(options)
        session.injectHostFunction('call')
        session.onHostCall(call => session.resolveHostCall(call.callId, handler(session, call)))
        return session
    }

    test('the host can call the guest before it answers', () => {
        const session = nested((s, { args }) => s.evaluateSync('callback(...__args__) + 1', { args }))
        session.evaluateSync('globalThis.callback = (a, b) => a * b; 0')
        expect(session.evaluateSync('const local = [5]; function f(x) { return x + host__call(3, 4) + local[0] } [f(100), f(200)]')).toEqual([118, 218])
    })

    test('calls nest, up to a limit', () => {
        const session = nested((s, { args: [n] }) => s.evaluateSync('down(__args__[0])', { args: [n] }))
        session.evaluateSync('globalThis.down = n => n === 0 ? 0 : 1 + host__call(n - 1); 0')
        expect(session.evaluateSync('down(50)')).toBe(50)
        expect(session.evaluateSync('try { down(1000) } catch (e) { e.name }')).toBe('RangeError')
        expect(session.evaluateSync('down(50)')).toBe(50)
    })

    test('the outer code survives a collection', () => {
        const session = nested(s => s.evaluateSync('for (let i = 0; i < 60000; i++) ({ i }); ({ n: 1 })'))
        expect(session.evaluateSync(`
            function* g() { const o = { a: [1] }; yield [o, host__call(), o.a] }
            [{ x: 1 }, ...g(), [2].map(v => { const o = { v }; host__call(); return o })]
        `)).toEqual([{ x: 1 }, [{ a: [1] }, { n: 1 }, [1]], [{ v: 2 }]])
    })

    test('errors pass through', () => {
        const session = nested(s => s.evaluateSync('throw new TypeError("inner")'))
        expect(session.evaluateSync('try { host__call() } catch (e) { [e.name, e.message] }')).toEqual(['TypeError', 'inner'])
        expect(() => session.evaluateSync('host__call()')).toThrow('inner')
    })

    test('promise jobs wait for the outer code', () => {
        const session = nested(s => s.evaluateSync('log.push("inner"); Promise.resolve().then(() => log.push("job")); 7'))
        session.evaluateSync('globalThis.log = []; Promise.resolve().then(() => log.push("first")); host__call(); log.push("outer")')
        expect(session.evaluateSync('log')).toEqual(['inner', 'outer', 'first', 'job'])
    })

    test('a promise cannot settle inside', () => {
        const session = nested(s => s.evaluateSync('Promise.resolve(1)'))
        expect(() => session.evaluateSync('host__call()')).toThrow(/did not settle/)
        expect(session.evaluateSync('1')).toBe(1)
    })

    test.each(kinds)('it also works while a call is answered later (%s)', async (_, portable) => {
        const session = start()
        session.injectHostFunction('wait')
        const calls: HostCall[] = []
        session.onHostCall(call => { calls.push(call) })
        const result = session.evaluate('globalThis.n = 1; const got = host__wait(); [got, n]')
        await until(() => calls.length)
        expect(session.evaluateSync('++n')).toBe(2)
        // There is nobody to answer this one later
        expect(() => session.evaluateSync('host__wait()')).toThrow(/right away/)
        expect(session.pendingHostCalls.map(call => call.callId)).toEqual([calls[0].callId])
        const copy = restoreSession(session.snapshot({ portable }))
        open.push(copy)
        expect(copy.evaluateSync('++n')).toBe(3)
        session.resolveHostCall(calls[0].callId, 'x')
        expect(await result).toEqual(['x', 2])
        copy.resolveHostCall(calls[0].callId, 'y')
        expect(await copy.unfinished[0]).toEqual(['y', 3])
    })

    test('it works in a promise job and in another realm', () => {
        const session = nested(s => s.evaluateSync('[1, 2, 3].length'))
        expect(session.evaluateSync('Promise.resolve(4).then(x => x + host__call()).then(x => x * 2)')).toBe(14)
    })

    test('an outer call cannot be answered from inside', () => {
        const session = start()
        session.injectHostFunction('call')
        let outer: number | undefined
        session.onHostCall(({ callId }) => {
            if (outer === undefined) {
                outer = callId
                session.resolveHostCall(callId, session.evaluateSync('try { host__call() } catch (e) { e.message }'))
            } else {
                session.resolveHostCall(outer, 1)
            }
        })
        expect(session.evaluateSync('host__call()')).toMatch(/cannot be answered/)
    })

    test('other handlers cannot, and a snapshot has to wait', () => {
        const errors: string[] = []
        const note = (run: () => unknown) => { try { run() } catch (error) { errors.push((error as Error).message) } }
        const session: Session = nested(s => { note(() => s.snapshot()); return s.evaluateSync('console.log(1); 2') }, {
            globals: ['console'],
            onConsole: () => note(() => session.evaluateSync('1')),
        })
        expect(session.evaluateSync('host__call()')).toBe(2)
        expect(errors).toEqual(['The session is running', 'The session is busy; use evaluate()'])
    })

    test('the limits cover both', () => {
        const session = nested(s => s.evaluateSync('for (;;);'), { limits: { timeMs: 100 } })
        expect(() => session.evaluateSync('try { host__call() } catch {} 1')).toThrow(expect.objectContaining({ code: 'time' }))
        expect(session.closed).toBe(true)
        const deep = nested(s => s.evaluateSync('(function f(n) { try { return f(n + 1) } catch { return n } })(0)'), { limits: { callDepth: 100 } })
        expect(deep.evaluateSync('const g = n => n ? g(n - 1) : host__call(); g(60)')).toBeLessThan(45)
        expect(deep.evaluateSync('g(0)')).toBeGreaterThan(90)
    })

    test('the handler can close the session inside', () => {
        let depth = 0
        const session = start()
        session.injectHostFunction('call')
        session.onHostCall(({ callId }) => {
            if (depth++) return session.close()
            session.resolveHostCall(callId, session.evaluateSync('host__call()'))
        })
        expect(() => session.evaluateSync('host__call()')).toThrow(expect.objectContaining({ code: 'closed' }))
    })
})
