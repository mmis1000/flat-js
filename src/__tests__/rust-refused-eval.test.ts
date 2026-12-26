import { readFileSync } from 'fs'
import { join } from 'path'
import { compile } from '../compiler'
import { createRustSession } from '../../web/rust-host'
import { VM_STATUS } from '../../web/rust-vm-adapter'

const wasm = new WebAssembly.Module(readFileSync(join(__dirname, '../../lib/wasm-lab/core-rust-linear.wasm')))
const newSession = () => createRustSession(wasm, { functions: {}, setup: '() => {}' })

function start(session: ReturnType<typeof newSession>, code: string) {
    session.loadExtraProgram(compile(code, { range: true, evalMode: true })[0])
    let status: number
    do status = session.step(5000); while (status === VM_STATUS.YIELD_FUEL)
    return status
}

test.each([
    ['a script', `eval('(')`],
    ['a constructor', `class A { constructor() { eval('su' + 'per()') } } new A()`],
    ['a callback of a built-in', `[1].map(() => eval('('))`],
    ['new Function', `new Function('(')`],
])('the pages report text that eval refuses, and the VM goes on: %s', (_, code) => {
    const session = newSession()
    expect(start(session, code)).toBe(VM_STATUS.THROWN)
    expect(session.formatError()).toContain('SyntaxError')
    expect(start(session, '40 + 2')).toBe(VM_STATUS.DONE)
    expect(session.inspectResult()).toBe('42')
    session.dispose()
})

test('super() can be called for a paused constructor', () => {
    const session = newSession()
    session.setDebugEnabled(true)
    expect(start(session, 'class A extends (class { x = 5 }) { constructor() { debugger } } new A().x')).toBe(VM_STATUS.DEBUGGER_PAUSE)
    expect(session.evalInFrame(0, compile('super().x', session.frameCompileOptions(0))[0])).toEqual({ ok: true, value: '5' })
    session.dispose()
})
