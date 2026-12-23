import { createModuleLoader, compileModule } from '../index'
import { snapshotModules, restoreModules } from '../serialization'
import { getProgramFunctionSpans } from '../compiler/shared'

function host(sources: Record<string, string>) {
    return { globalThis: Object.create(globalThis), load: (id: string) => sources[id] }
}

test('cyclic modules share hoisted declarations and live bindings', async () => {
    const loader = createModuleLoader(host({
        a: "import { first } from 'b'; export function read(){ return 7 }; export let n = first; export function inc(){ n++ }",
        b: "import { read } from 'a'; export const first = read()",
        c: "export * from 'a'; export * as ns from 'a'",
    }))
    const c = await loader.import('c')
    expect(c.n).toBe(7)
    c.inc()
    expect(c.ns.n).toBe(8)
    expect(c.ns).toBe(await loader.import('a'))
    expect(Reflect.set(c, 'n', 0)).toBe(false)
})

test('module failures occur at their own phase', async () => {
    expect(() => compileModule('export { missing }')).toThrow(SyntaxError)
    const loader = createModuleLoader(host({
        a: "import { missing } from 'b'; throw 0",
        b: "export const x = 1",
        c: "import { d } from 'd'; export let c = d",
        d: "import { c } from 'c'; export let d = c",
    }))
    expect(() => loader.link('a')).toThrow(SyntaxError)
    await expect(loader.import('c')).rejects.toThrow(ReferenceError)
})

test('module scope, import.meta, dynamic import and top-level await', async () => {
    const options = host({
        a: "var hidden = 1; export const self = this; export const meta = import.meta; export default (await import('b')).n",
        b: "export let n = await Promise.resolve(17)",
    })
    const ns = await createModuleLoader(options).import('a')
    expect(ns.self).toBeUndefined()
    expect(ns.meta.url).toBe('a')
    expect(ns.default).toBe(17)
    expect(options.globalThis.hidden).toBeUndefined()
})

test('restoring a module graph preserves shared namespaces, state and closures without rerunning bodies', async () => {
    const options = host({
        a: "export let count = 0; export function inc(){ count++ }",
        b: "import * as a from 'a'; export { a }; a.inc(); export function read(){return a.count}",
    })
    const loader = createModuleLoader(options)
    const original = await loader.import('b')
    original.a.inc()
    const copy = restoreModules(JSON.parse(JSON.stringify(snapshotModules(loader))), options)
    const restored = await copy.import('b')
    expect(restored.a).toBe(await copy.import('a'))
    expect(restored.read()).toBe(2)
    restored.a.inc()
    expect(restored.read()).toBe(3)
    expect(original.read()).toBe(2)
})

test('snapshots reject a pending host promise', async () => {
    const options = host({ a: 'await wait' })
    let finish!: () => void
    options.globalThis.wait = new Promise<void>(resolve => { finish = resolve })
    const loader = createModuleLoader(options)
    const pending = loader.import('a')
    expect(() => snapshotModules(loader)).toThrow(/evaluating/)
    finish()
    await pending
})

test('a linked snapshot resumes before initializers and preserves the host resolver result', async () => {
    const options = host({
        a: "export let x = 40; export function add(){x += 2}",
        b: "import {x, add} from 'a'; add(); export { x }",
    })
    const loader = createModuleLoader(options)
    const root = loader.link('b')
    expect(() => root.namespace.x).toThrow(ReferenceError)
    const snapshot = JSON.parse(JSON.stringify(snapshotModules(loader)))
    const restored = restoreModules(snapshot, { load: () => { throw new Error('unexpected reload') } })
    expect((await restored.import('b')).x).toBe(42)
    expect(() => root.namespace.x).toThrow(ReferenceError)
})

test('link errors remain stable and imports are immutable live bindings', async () => {
    const loader = createModuleLoader(host({
        a: "export let x = 1",
        bad: "import {x, missing} from 'a'",
        write: "import {x} from 'a'; x = 2",
    }))
    expect(() => loader.link('bad')).toThrow(SyntaxError)
    expect(() => loader.link('bad')).toThrow(SyntaxError)
    await expect(loader.import('write')).rejects.toThrow(TypeError)
    expect((await loader.import('a')).x).toBe(1)
})

test('concurrent imports run top-level await once and cache evaluation failures', async () => {
    const options = host({ a: 'bump(); await 1; throw failure' })
    options.globalThis.bump = jest.fn()
    options.globalThis.failure = new Error('load failed')
    const loader = createModuleLoader(options)
    const results = await Promise.allSettled([loader.import('a'), loader.import('a')])
    expect(results).toEqual(Array(2).fill({ status: 'rejected', reason: options.globalThis.failure }))
    await expect(loader.import('a')).rejects.toBe(options.globalThis.failure)
    expect(options.globalThis.bump).toHaveBeenCalledTimes(1)
})

test('field initializers run per instance and private names are scoped to each evaluation', async () => {
    const loader = createModuleLoader(host({
        a: "export function make(){ return class { #n = 1; field = this.#n; read(){return this.#n} } }",
    }))
    const { make } = await loader.import('a')
    const A = make()
    const B = make()
    expect(new A().field).toBe(1)
    expect(() => A.prototype.read.call(new B())).toThrow(TypeError)
})

test('module completion awaits disposal and exports a decorated class', async () => {
    const options = host({
        a: `
            export const log = []
            await using resource = { async [Symbol.asyncDispose]() { await 0; log.push('closed') } }
            function twice(_, context){ return v => v*2 }
            function decorate(C){ return class extends C { answer = 42 } }
            @decorate export class A { @twice x = 4; accessor y = 1 }
            log.push('body')
        `,
    })
    const ns = await createModuleLoader(options).import('a')
    expect(ns.log).toEqual(['body', 'closed'])
    const a = new ns.A()
    expect([a.x, a.y, a.answer]).toEqual([8, 1, 42])
})

test('restricted globals are checked at script instantiation in the target realm', () => {
    const options = host({})
    const loader = createModuleLoader(options)
    const program = loader.compileScript("let undefined;")
    Object.defineProperty(options.globalThis, 'undefined', { configurable: false, value: undefined })
    expect(() => loader.runScript(program, 'restricted')).toThrow(SyntaxError)
    expect(() => loader.runScript('let Infinity;', 'inherited')).not.toThrow()
})

test('a non-extensible global retains lexical bindings between scripts without creating properties', () => {
    const options = host({})
    const loader = createModuleLoader(options)
    Object.preventExtensions(options.globalThis)
    loader.runScript('let n = 3; const step = 2', 'first')
    expect(loader.runScript('n += step; n', 'second')).toBe(5)
    expect(Object.hasOwn(options.globalThis, 'n')).toBe(false)
    expect(() => loader.runScript('step = 1', 'immutable')).toThrow(TypeError)
    expect(() => loader.runScript('let n', 'duplicate')).toThrow(SyntaxError)
})

test('anonymous default classes with their own scope initialize the default binding', async () => {
    const loader = createModuleLoader(host({
        base: "export default class extends (await Promise.resolve(Array)) { size() { return this.length } }",
        priv: "export default class { #x = 3; get() { return this.#x } }",
    }))
    const { default: Base } = await loader.import('base')
    expect(Base.name).toBe('default')
    expect(new Base(4).size()).toBe(4)
    const { default: Priv } = await loader.import('priv')
    expect(new Priv().get()).toBe(3)
})

test('awaited object literals and new import.meta() parse without moving source positions', async () => {
    const source = [
        'export let count = 0',
        'for (await { a() {} }; await { b() {} }; await { c() {} }) { count++; break }',
        'export let error; try { new import.meta() } catch (e) { error = e }',
        'export const { f } = await { f: function () { return "(" } }; export function after() { return 1 }',
    ].join('\n')
    const ns = await createModuleLoader(host({ a: source })).import('a')
    expect(ns.count).toBe(1)
    expect(ns.error).toBeInstanceOf(TypeError)

    const { program } = compileModule(source)
    const spans = getProgramFunctionSpans(program)!
    const texts = Array.from({ length: spans.length / 3 }, (_, i) => source.slice(spans[i * 3 + 1], spans[i * 3 + 2]))
    expect(texts).toEqual(expect.arrayContaining([
        'a() {}', 'b() {}', 'c() {}', 'function () { return "(" }', 'function after() { return 1 }',
    ]))
})
