import { createSession, restoreSession, type NodeOptions, type Session } from '../embed/node'

jest.setTimeout(30_000)

const open: Session[] = []
function start(options?: NodeOptions): Session {
    const session = createSession(options)
    open.push(session)
    return session
}
afterEach(() => { for (const session of open.splice(0)) session.close() })

/** A session with these modules under `https://x.test/` */
const withModules = (files: Record<string, string | Uint8Array>) => {
    const options: NodeOptions = {
        modules: {
            load: url => {
                const file = files[url.replace('https://x.test/', '')]
                if (file === undefined) throw new Error(`No ${url}`)
                return file
            },
        },
    }
    return { options, session: start(options) }
}
const url = 'https://x.test/main.js'

describe('ShadowRealm', () => {
    test('evaluates in its own global object', () => {
        const session = start()
        expect(session.evaluateSync(`
            var x = 1
            const realm = new ShadowRealm()
            realm.evaluate('var x = 2; globalThis.x + 1') + x`)).toBe(4)
        expect(session.evaluateSync(`realm.evaluate('typeof Array') + (realm.evaluate('Array') === Array)`)).toBe('functionfalse')
    })

    test('wraps functions in both directions', () => {
        const session = start()
        expect(session.evaluateSync(`
            const apply = new ShadowRealm().evaluate('(f, x) => f(x) + 1')
            ;[apply(x => x * 2, 5), Object.getPrototypeOf(apply) === Function.prototype]`)).toEqual([11, true])
    })

    test('only lets primitives and functions through', () => {
        const session = start()
        expect(session.evaluateSync(`
            const names = []
            for (const code of ['({})', 'throw new RangeError("no")', 'x =']) {
                try { new ShadowRealm().evaluate(code) } catch (e) { names.push(e instanceof TypeError || e.constructor === SyntaxError) }
            }
            names`)).toEqual([true, true, true])
    })

    test('importValue has its own modules, also in a restored session', async () => {
        const { options, session } = withModules({ 'counter.js': 'let n = 0; export const next = () => ++n' })
        const result = await session.evaluate(`(async () => {
            globalThis.realm = new ShadowRealm()
            const { next } = await import('./counter.js')
            next(); next()
            const other = await realm.importValue('./counter.js', 'next')
            return [next(), other()]
        })()`, { name: url })
        expect(result).toEqual([3, 1])
        const copy = restoreSession(session.snapshot(), options)
        open.push(copy)
        expect(await copy.evaluate(`(async () => {
            const { next } = await import('./counter.js')
            return [next(), (await realm.importValue('./counter.js', 'next'))()]
        })()`, { name: url })).toEqual([4, 2])
    })
})

describe('immutable array buffers', () => {
    test('cannot be written', () => {
        const session = start()
        expect(session.evaluateSync(`
            const bytes = new Uint8Array(new Uint8Array([1, 2]).buffer.transferToImmutable())
            bytes[0] = 9
            const failed = f => { try { f(); return false } catch (e) { return e instanceof TypeError } }
            ;[bytes[0], bytes.buffer.immutable, Reflect.set(bytes, 0, 3), failed(() => bytes.fill(1)),
                failed(() => { 'use strict'; bytes[0] = 1 }), failed(() => bytes.buffer.transfer())]
        `)).toEqual([1, true, false, true, true, true])
    })
})

describe('modules', () => {
    test('import defer evaluates when the namespace is used', async () => {
        const { session } = withModules({
            'setup.js': 'globalThis.log = []',
            'a.js': 'log.push("a"); export const a = 1',
            'wait.js': 'log.push("wait"); await 0; export const w = 1',
            'b.js': 'import "./wait.js"; log.push("b"); export const b = 2',
        })
        await session.evaluateModule(`
            import './setup.js'
            import defer * as a from './a.js'
            import defer * as b from './b.js'
            log.push('main')
            log.push(a.a + b.b, a.a)`, { url })
        // Top-level await cannot be deferred
        expect(session.evaluateSync('log')).toEqual(['wait', 'main', 'a', 'b', 3, 1])
    })

    test('a deferred module throws the same error again', async () => {
        const { session } = withModules({ 'bad.js': 'throw globalThis.reason = new Error("bad"); export let x' })
        expect(await session.evaluate(`(async () => {
            const ns = await import.defer('./bad.js')
            let count = 0
            for (let i = 0; i < 2; i++) try { ns.x } catch (e) { if (e === reason) count++ }
            return count
        })()`, { name: url })).toBe(2)
    })

    test('text and bytes', async () => {
        const { session } = withModules({ 'a.txt': 'a "text"\u2028', 'a.bin': new Uint8Array([1, 255]) })
        expect(await session.evaluate(`(async () => {
            const { default: text } = await import('./a.txt', { with: { type: 'text' } })
            const { default: bytes } = await import('./a.bin', { with: { type: 'bytes' } })
            return [text, [...bytes], bytes.buffer.immutable]
        })()`, { name: url })).toEqual(['a "text"\u2028', [1, 255], true])
    })
})

test('calls inside `with` get the object as `this`', () => {
    expect(start().evaluateSync('var o = { self() { return this === o } }; with (o) { self() }')).toBe(true)
})

test('`super` assignment runs the traps of a proxy receiver', () => {
    expect(start().evaluateSync(`
        const log = []
        const proxy = new Proxy({}, { defineProperty(t, k, d) { log.push(k); return Reflect.defineProperty(t, k, d) } })
        class Base { constructor() { return proxy } }
        class Derived extends Base { constructor() { super(); super.x = 1 } }
        new Derived()
        ;[...log, proxy.x]`)).toEqual(['x', 1])
})
