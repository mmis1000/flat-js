import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { createSession, loadWasm, restoreSession, type NodeOptions } from '../embed/node'
import { loadImage, type VmExports } from '../embed/image'
import { bootChanges, bootGroups, bootPaths, nameAt, wrongFunctions } from '../embed/portable'
import { boot, kernelId, type Session } from '../embed/session'

const wasm = loadWasm()

/** The memory of a session after a script */
function memoryAfter(source: string, options?: NodeOptions, prepare?: (session: Session) => void): VmExports {
    const session = createSession(options)
    prepare?.(session)
    session.evaluateSync(source)
    const { vm } = loadImage(wasm, session.snapshot(), kernelId())
    session.close()
    return vm
}

const path = (text: string) => text.replaceAll('/', '\x1f').replaceAll(' ', '\x1e')
const readable = (text: string | undefined) => text?.replaceAll('\x1f', '/').replaceAll('\x1e', ' ')

/** The changed objects by path, with the names of the changed fields */
function changesOf(vm: VmExports, fresh: VmExports): Record<string, (string | undefined)[]> {
    const paths = bootPaths(fresh)
    return Object.fromEntries(bootChanges(fresh, vm).map(({ name, fields }) => [readable(paths.get(name)), [...fields.keys()].map(readable)]))
}

const allLoaded = 'Intl; Temporal; 0'

describe('paths to the objects from the start', () => {
    test.each([['at the start', '0', ['start']], ['with all globals', allLoaded, ['start', 'Temporal', 'Intl']]])('%s', (_, source, groups) => {
        const vm = memoryAfter(source)
        expect(bootGroups(vm)).toEqual(groups)
        const paths = bootPaths(vm)
        expect(paths.size).toBeGreaterThan(2000)
        expect(new Set(paths.values()).size).toBe(paths.size)
        expect(nameAt(vm, path('global/.nowhere'))).toBeUndefined()
        for (const [name, to] of [...paths].filter((_, i) => i % 7 === 0)) expect(nameAt(vm, to)).toBe(name)
    })

    test('scripts use the shortest ones, and what they cannot reach has one as well', () => {
        const vm = memoryAfter('0')
        const paths = new Set(bootPaths(vm).values())
        for (const known of ['global/.Array/.prototype/.map', 'global/.Map/.prototype/.size get', 'global/.Promise/.all']) {
            expect(paths).toContain(path(known))
        }
        expect([...paths].some(to => to.endsWith('$timers'))).toBe(true)
    })

    test('the order in which globals are made does not matter', () => {
        const mine = 'function mine() {}; let also = {}; '
        const one = memoryAfter(mine + 'Temporal; Intl; 0')
        expect(changesOf(memoryAfter(mine + allLoaded), one)).toEqual({})
    })
})

test('the tables of functions describe all that exist', () => {
    expect(wrongFunctions(memoryAfter(allLoaded, { globals: true }))).toEqual([])
})

describe('changes of the objects from the start', () => {
    const fresh = boot(wasm)

    test('a session that did not change any has none', () => {
        expect(changesOf(memoryAfter('[3, 1].sort().map(x => x + 1); JSON.parse("[1]"); "a1".replace(/\\d/, "b")'), fresh)).toEqual({})
        expect(changesOf(memoryAfter('for (let i = 0; i < 5e4; i++) ({ i }); (async () => { await null })(); 0'), fresh)).toEqual({})
    })

    test('all kinds are found, and nothing else', () => {
        const changed = memoryAfter(`
            Array.prototype.map = 1; delete Math.max; Object.freeze(JSON); Object.setPrototypeOf(Reflect, null)
            Object.defineProperty(Map.prototype, 'size', { get: null ?? undefined }); Set.prototype[Symbol('mine')] = {}; 0`)
        const changes = changesOf(changed, memoryAfter('Object.freeze({}); 0'))
        expect(changes['global/.Array/.prototype']).toEqual(['.map'])
        expect(changes['global/.Math']).toEqual(['.max', '.max flags'])
        expect(changes['global/.JSON']).toContain('object')
        expect(changes['global/.Reflect']).toEqual(['^'])
        expect(changes['global/.Map/.prototype']).toEqual(['.size get'])
        expect(changes['global/.Set/.prototype']).toEqual(['.@#16', '.@#16 flags'])
        expect(Object.keys(changes)).toHaveLength(6)
    })

    test('variables of the kernel, such as pending timers', () => {
        const options: NodeOptions = { globals: ['timers'] }
        const changes = changesOf(memoryAfter('setTimeout(() => {}, 1e6); 0', options), memoryAfter('0', options))
        const [timers] = Object.keys(changes).filter(name => name.endsWith('$timers'))
        expect(changes[timers].some(field => !field?.endsWith('flags'))).toBe(true)
    })
})

describe('portable snapshots', () => {
    const portable = { portable: true }
    const reopen = (session: Session, options?: NodeOptions) => {
        const copy = restoreSession(session.snapshot(portable), options)
        session.close()
        return copy
    }

    test('are small, and saving a copy gives the same bytes', () => {
        const session = createSession({ globals: true })
        expect(session.snapshot(portable).length).toBeLessThan(5000)
        session.evaluateSync(`
            class A { #p = 1; static s = [2]; get p() { return this.#p } }
            var a = new A, m = new Map([[a, 1n], ['x', /b+/g]]), text = ''
            for (let i = 0; i < 1000; i++) text += i
            Array.prototype.last = function () { return this.at(-1) }; delete Math.max
            var day = Temporal.PlainDate.from('2024-02-29'); 0`)
        const image = session.snapshot(portable)
        const copy = restoreSession(image)
        expect(copy.snapshot(portable)).toEqual(image)
        expect(copy.evaluateSync('[a.p, m.get(a), text.length, [1, 2].last(), typeof Math.max, day.add({ years: 1 }).toString()]'))
            .toEqual([1, 1n, 2890, 2, 'undefined', '2025-02-28'])
    })

    test('global functions of scripts are not taken for built-ins', () => {
        const session = createSession()
        session.evaluateSync('function mine() { return 1 } let also = { a: 1 }; Temporal; 0')
        expect(reopen(reopen(session)).evaluateSync('also.a += mine()')).toBe(2)
    })

    test('generators and async functions that finished', () => {
        const session = createSession()
        session.evaluateSync('var g = (function* () { yield 1 })(), all = [...g], out = []; Array.fromAsync([1]).then(v => out.push(...v)); 0')
        expect(reopen(session).evaluateSync('[g.next().done, all[0], out[0]]')).toEqual([true, 1, 1])
    })

    test('one that is cut off is refused', () => {
        const image = createSession().snapshot(portable)
        for (let length = 0; length < image.length; length += 4) {
            expect(() => restoreSession(image.slice(0, length))).toThrow(/damaged/)
        }
    })
})

test('an image does not fit another build that starts with the same memory', () => {
    const bytes = readFileSync(resolve(__dirname, '../../lib/wasm-lab/core-rust-linear.wasm'))
    expect(WebAssembly.Module.customSections(wasm, 'flat-js-build')).toHaveLength(1)
    bytes[bytes.length - 1] ^= 1
    const other = new WebAssembly.Module(bytes)
    const image = createSession().snapshot()
    expect(() => restoreSession(image, { wasm: other })).toThrow('another version')
    expect(restoreSession(image).evaluateSync('1 + 1')).toBe(2)
})
