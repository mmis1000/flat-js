import { readFileSync } from 'fs'
import { join } from 'path'
import { compile } from '../compiler'
import { getProgramFunctionSpans, getProgramSource } from '../compiler/shared'
import { createRustSession } from '../../web/rust-host'
import { VM_STATUS } from '../../web/rust-vm-adapter'

const wasm = new WebAssembly.Module(readFileSync(join(__dirname, '../../lib/wasm-lab/core-rust-linear.wasm')))
const printed: string[] = []

function run(code: string) {
    printed.length = 0
    const session = createRustSession(wasm, {
        functions: { log: ctx => { printed.push(Array.from({ length: ctx.argc }, (_, i) => ctx.argInspect(i)).join(' ')) } },
        setup: '({ log }, publish) => { publish("log", log) }',
    })
    session.setDebugEnabled(true)
    const [program] = compile(code, { evalMode: true, range: true })
    session.loadExtraProgram(program, getProgramSource(program), getProgramFunctionSpans(program))
    const status = session.step(1e6)
    return { session, status }
}

function inspect(expression: string): string {
    const { session, status } = run('(' + expression + ')')
    expect(status).toBe(VM_STATUS.DONE)
    const text = session.inspectResult()
    session.dispose()
    return text
}

test('a proxy shows its target and handler, and none of its traps run', () => {
    const { session, status } = run(`
        let calls = 0
        const trap = () => { calls++; throw new Error('a trap ran') }
        const f = new Proxy({ x: 1 }, { get: (...args) => { calls++; log('get', args); return 0 } })
        f.a
        const all = {}
        for (const name of Reflect.ownKeys(Reflect)) if (typeof name === 'string') all[name] = trap
        log(new Proxy(function target() {}, all).constructor === undefined)
    `)
    expect(printed).toEqual(["get [\n  { x: 1 },\n  'a',\n  Proxy { [[Target]]: { x: 1 }, [[Handler]]: { get: ƒ get() } }\n]"])
    expect(status).toBe(VM_STATUS.THROWN)
    expect(session.inspectError()).toMatch(/^Error: a trap ran/)
    session.dispose()

    const quiet = run(`
        var calls = 0
        const trap = () => { calls++; throw new Error('a trap ran') }
        const handler = new Proxy({}, new Proxy({}, { get: trap }))
        log(new Proxy([1], handler), { get getter() { trap() }, set setter(v) {} , toJSON: trap, toString: trap, [Symbol.toPrimitive]: trap })
        const { proxy, revoke } = Proxy.revocable({}, {})
        revoke()
        log(proxy)
        class Tagged { static name = trap; get [Symbol.toStringTag]() { trap() } }
        Object.defineProperty(Tagged.prototype, 'constructor', { get: trap })
        log(new Tagged)
        log(calls)
    `)
    expect(quiet.status).toBe(VM_STATUS.DONE)
    expect(printed.at(-1)).toBe('0')
    expect(printed[0]).toContain('[[Target]]: [ 1 ]')
    expect(printed[0]).toContain('getter: [Getter]')
    expect(printed[1]).toBe('Proxy { <revoked> }')
    quiet.session.dispose()
})

test('the debugger shows the target and handler of a proxy', () => {
    const { session, status } = run('var p = new Proxy({ x: 1 }, { get() { throw 1 } }); debugger')
    expect(status).toBe(VM_STATUS.DEBUGGER_PAUSE)
    const p = session.getScopes().at(-1)!.bindings.find(({ name }) => name === 'p')!
    const [target, handler] = session.getObjectProps(p.refId!)
    expect([target.name, handler.name]).toEqual(['[[Target]]', '[[Handler]]'])
    expect(session.getObjectProps(target.refId!)).toMatchObject([{ name: 'x', preview: '1' }])
    expect(session.getObjectProps(handler.refId!)).toMatchObject([{ name: 'get' }])
    session.dispose()
})

test.each([
    ['1', '1'], ['-0', '-0'], ['0.1 + 0.2', '0.30000000000000004'], ['12n', '12n'], ['"it\'s\\n"', "'it\\'s\\n'"],
    ['null', 'null'], ['undefined', 'undefined'], ['Symbol("s")', 'Symbol(s)'],
    ['{}', '{}'], ['[]', '[]'], ['{ b: 1, 2: "x", 1: [true], "a-b": null, [Symbol("k")]: 0 }', "{ 1: [ true ], 2: 'x', b: 1, 'a-b': null, [Symbol(k)]: 0 }"],
    ['[1, , , 2, ,]', '[ 1, <2 empty>, 2, <1 empty> ]'],
    ['Object.assign([1], { x: 2 })', '[ 1, x: 2 ]'],

    ['(a => (a.self = a, [a]))({})', '[ { self: [Circular] } ]'],
    ['(a => [a, a])({})', '[ {}, {} ]'],
    ['new (class Point { x = 1; #y = 2 })', 'Point { x: 1 }'],
    ['Object.create(null)', '{}'],
    ['[class A {}, class {}, () => {}, Math.max, function f() {}.bind()]', '[ class A, class, ƒ (), ƒ max(), ƒ bound() ]'],
    ['new Map([["a", { b: 1 }]])', "Map(1) { 'a' => { b: 1 } }"], ['new Set([1, "2"])', "Set(2) { 1, '2' }"],
    ['new WeakMap', 'WeakMap { <items unknown> }'],
    ['new Uint8Array([1, 255])', 'Uint8Array(2) [ 1, 255 ]'], ['new Float64Array([1.5, -0])', 'Float64Array(2) [ 1.5, -0 ]'],
    ['new BigInt64Array([-1n])', 'BigInt64Array(1) [ -1n ]'], ['new ArrayBuffer(8)', 'ArrayBuffer(8)'],
    ['/a+/gi', '/a+/gi'], ['new Date(0)', '1970-01-01T00:00:00.000Z'], ['new Date(NaN)', 'Invalid Date'],
    ['Promise.resolve([1])', 'Promise { [ 1 ] }'], ['new Promise(() => {})', 'Promise { <pending> }'],
    ['[new Number(3), new String("s")]', "[ [Number: 3], [String: 's'] ]"],
    ['(function* () {})()', 'Object [Generator] {}'],
    ['(function () { return arguments })(1)', 'Arguments { 0: 1 }'],
])('%s', (expression, text) => {
    expect(inspect(expression)).toBe(text)
})

test('long and deep values', () => {
    expect(inspect('Array(1000).fill(7)')).toContain('… 900 more')
    expect(inspect('{ first: "a".repeat(50), second: { third: "b".repeat(50) } }')).toBe(
        "{\n  first: '" + 'a'.repeat(50) + "',\n  second: { third: '" + 'b'.repeat(50) + "' }\n}")
    const deep = inspect('(() => { let o = {}; for (let i = 0; i < 1000; i++) o = { o }; return o })()')
    expect(deep).toContain('{…}')
    expect(deep.length).toBeLessThan(200)
    // Shared objects: 10 to the power of 6 paths
    expect(inspect('(() => { let o = {}; for (let i = 0; i < 20; i++) o = Array(10).fill(o); return o })()').length).toBeLessThan(200_000)
})

test('console.log keeps top level strings as they are', () => {
    const { session } = run('log("a\'b", "c", ["d"], new TypeError("bad"), function f(x) { return x })')
    expect(printed[0]).toMatch(/^a'b c \[ 'd' \] TypeError: bad[^]*function f\(x\) \{ return x \}$/)
    session.dispose()
})
