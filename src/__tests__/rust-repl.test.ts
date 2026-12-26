import { readFileSync } from 'fs'
import { join } from 'path'
import { compile } from '../compiler'
import { sourceFile } from '../../web/module-project'
import { createRustSession, restoreRustSession, type RustHostApi } from '../../web/rust-host'
import { linkAndLoadRustModules, VM_STATUS, type RustVmSession } from '../../web/rust-vm-adapter'

const wasm = new WebAssembly.Module(readFileSync(join(__dirname, '../../lib/wasm-lab/core-rust-linear.wasm')))
let output: string[]
const api: RustHostApi = {
    functions: { print: ctx => { output.push(ctx.argString(0)) }, other: () => {} },
    setup: '(host, publish) => { const { print } = host; publish("print", text => print(text)) }',
}
beforeEach(() => { output = [] })

const reopen = (session: RustVmSession, isIdle: boolean) => restoreRustSession(wasm, api, session.snapshot(wasm, isIdle))

function run(session: RustVmSession, source: string): string {
    expect(session.loadExtraProgram(compile(source, { evalMode: true })[0])).toBe(VM_STATUS.DONE)
    const status = session.step(1e6)
    if (status === VM_STATUS.THROWN) return session.formatError()
    expect(status).toBe(VM_STATUS.DONE)
    const result = session.formatResult()
    expect(session.drainMicrotasks(1e6)).toBe(VM_STATUS.DONE)
    return result
}

function start(session: RustVmSession, code: string) {
    session.setDebugEnabled(true)
    const { order, progMap } = linkAndLoadRustModules(session, [sourceFile('main.js', code)], 'main.js')
    expect(session.moduleStartEvaluate(order[0].vmModId)).toBe(0)
    return { module: order[0].vmModId, names: [...progMap.values()].map(section => section.name) }
}

test('scripts and the REPL share a VM, and idle snapshots keep it', () => {
    const session = createRustSession(wasm, api, true)
    start(session, 'globalThis.a = [1]; Array.prototype.twice = function () { return this.concat(this) }; print("ran")')
    expect(session.step(1e6)).toBe(VM_STATUS.DONE)
    session.setDebugEnabled(false)
    expect(run(session, 'let b = 2; a.push(b); a.length')).toBe('2')
    const copy = reopen(session, true)
    expect(run(copy, 'print("again"); a.twice().length + b')).toBe('6')
    expect(output).toEqual(['ran', 'again'])
    expect(run(copy, 'typeof other')).toContain('undefined')
})

test('a program that the debugger stopped continues in a restored VM', () => {
    const session = createRustSession(wasm, api, true)
    run(session, 'let before = 5')
    const { module } = start(session, `
        function inner(x) { const y = x * 2; debugger; return y + before }
        const all = [1, 2].map(inner)
        print(all.join())`)
    expect(session.step(1e6)).toBe(VM_STATUS.DEBUGGER_PAUSE)
    const copy = reopen(reopen(session, false), false)
    const frames = copy.getFrames()
    expect(frames[0]).toMatchObject({ name: 'inner', progId: copy.moduleProgId(module) })
    expect(frames).toHaveLength(session.getFrames().length)
    expect(copy.evalInFrame(0, compile('y = 0, x + y', { evalMode: true })[0])).toMatchObject({ ok: false })
    expect(copy.evalInFrame(0, compile('x + y', { evalMode: true })[0])).toEqual({ ok: true, value: '3' })
    expect(copy.step(1e6)).toBe(VM_STATUS.DEBUGGER_PAUSE)
    expect(copy.step(1e6)).toBe(VM_STATUS.DONE)
    expect(output).toEqual(['7,9'])
})

test('evaluating while a program is paused, or saving it, does not disturb it', () => {
    const code = `function work(list) { const sum = list.reduce((a, b) => { return a + b }, 0); return sum }
        print(String(work([1, 2, 3])))`
    const texts = ['[1, 2, 3].map(x => x)', 'zzz + 1', 'globalThis.jobs = (globalThis.jobs || 0) + 1; Promise.resolve().then(() => { jobs-- })']
    const words = texts.map(text => compile(text, { evalMode: true })[0])
    for (let pauseAt = 1, done = false; !done; pauseAt += 7) {
        output = []
        let session = createRustSession(wasm, api, true)
        start(session, code)
        for (let i = 0; i < pauseAt && !done; i++) done = session.step(1) === VM_STATUS.DONE
        if (done) break
        for (const program of words) {
            session.evalInFrame(0, program)
            session = reopen(session, false)
        }
        expect(session.step(1e6)).toBe(VM_STATUS.DONE)
        expect(output).toEqual(['6'])
        expect(session.drainMicrotasks(1e6)).toBe(VM_STATUS.DONE)
        expect(run(session, 'jobs')).toBe('0')
    }
})

test('what is made on first use is the same with the debugger', () => {
    const session = createRustSession(wasm, api, true)
    start(session, 'Temporal; Intl; globalThis.realm = new ShadowRealm(); realm.evaluate("var a = 1; Temporal; Intl; 0")')
    expect(session.step(1e7)).toBe(VM_STATUS.DONE)
    session.setDebugEnabled(false)
    expect(run(reopen(session, true), 'realm.evaluate("a") + new Intl.NumberFormat("en").format(1234)')).toBe('11,234')
})

test('stopping a program keeps the VM', () => {
    const session = createRustSession(wasm, api, true)
    run(session, 'var count = 0; let kept = { a: 1 }')
    for (const loop of [
        'for (;;) count++',
        'const again = () => { count++; Promise.resolve().then(again) }; again()',
        'const realm = new ShadowRealm(); realm.evaluate("for (;;);")',
        '[1, 2].map(() => { try { for (;;) count++ } finally { count = -1 } })',
    ]) {
        start(session, loop)
        const status = session.step(20000)
        if (status === VM_STATUS.DONE) expect(session.drainMicrotasks(20000)).toBe(VM_STATUS.YIELD_FUEL)
        else expect(status).toBe(VM_STATUS.YIELD_FUEL)
        session.stop()
        session.setDebugEnabled(false)
        expect(run(session, 'const now = count; count = 0; kept.a').replace(/.*Error.*/s, 'error')).toMatch(/^(1|error)$/)
        expect(run(session, 'globalThis.count >= 0 && kept.a')).toBe('1')
    }
    expect(run(reopen(session, true), 'kept.a')).toBe('1')
})

test('code for a paused frame can use what its class and function give it', () => {
    const code = `class Base { hi() { return "base" } }
        class Counter extends Base {
            #count = 3
            static #made = 1
            #twice() { return this.#count * 2 }
            hi() { return "own" }
            read() { return (() => { debugger; return this.#count })() }
        }
        class Other { #other = 1; run(c) { return c.read() } }
        function plain(c) { return new Other().run(c) }
        plain(new Counter)`
    const inputs = ['this.#count', '#count in this', 'this.#twice()', 'Counter.#made', 'super.hi()', 'new.target === undefined', 'this.#count += 4']
    const outputs = ['3', 'true', '6', '1', "'base'", 'true', '7']
    const unknown = /Undeclared private name/

    const session = createRustSession(wasm, api, true)
    start(session, code)
    expect(session.step(1e6)).toBe(VM_STATUS.DEBUGGER_PAUSE)
    const evaluate = (frame: number, text: string) => session.evalInFrame(frame, compile(text, session.frameCompileOptions(frame))[0])
    expect(inputs.map(text => evaluate(0, text))).toEqual(outputs.map(value => ({ ok: true, value })))
    const names = session.getFrames().map(frame => frame.name)
    expect(evaluate(names.indexOf('run'), 'this.#other')).toEqual({ ok: true, value: '1' })
    for (const [frame, text] of [[0, 'this.#other'], [names.indexOf('run'), 'c.#count'], [names.indexOf('plain'), 'c.#count']] as const) {
        expect(() => evaluate(frame, text)).toThrow(unknown)
    }
    expect(() => evaluate(names.length - 1, 'super.hi()')).toThrow(SyntaxError)
})
