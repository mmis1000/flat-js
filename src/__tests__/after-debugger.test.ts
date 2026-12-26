import { readFileSync } from 'fs'
import { join } from 'path'
import { compile } from '../compiler'
import { Fields, getExecution } from '../runtime'
import { sourceFile } from '../../web/module-project'
import { createRustSession } from '../../web/rust-host'
import { linkAndLoadRustModules, VM_STATUS } from '../../web/rust-vm-adapter'

const wasm = new WebAssembly.Module(readFileSync(join(__dirname, '../../lib/wasm-lab/core-rust-linear.wasm')))
const DEBUGGER = 'debugger'

/** The text at the place where each stop leaves the program, with `null` for internal code */
function stops(code: string): { js: (string | null)[], rust: (string | null)[] } {
    const lines = code.split('\n')
    const textAt = (info: ReturnType<typeof compile>[1], pc: number) => {
        const [line, start, , end] = info.sourceMap[pc]
        return info.internals[pc] ? null : lines[line].slice(start, end)
    }

    const [program, info] = compile(code, { range: true })
    const js: (string | null)[] = []
    let isStopped = false
    const execution = getExecution(program, 0, globalThis, [], undefined, [], () => () => { isStopped = true }, compile)
    for (let done = false; !done;) {
        done = execution[Fields.step]()[Fields.done]
        if (isStopped) js.push(textAt(info, execution[Fields.ptr]))
        isStopped = false
    }

    const rust: (string | null)[] = []
    const session = createRustSession(wasm, { functions: {}, setup: '() => {}' })
    session.setDebugEnabled(true)
    const { order, progMap } = linkAndLoadRustModules(session, [sourceFile('main.js', code)], 'main.js')
    session.moduleStartEvaluate(order[0].vmModId)
    for (let status: number; (status = session.step(1e5)) !== VM_STATUS.DONE;) {
        expect(status).toBe(VM_STATUS.DEBUGGER_PAUSE)
        rust.push(textAt(progMap.get(session.getCurrentProgId())!.info, session.getCurrentPc()))
    }
    session.dispose()
    return { js, rust }
}

test.each([
    ['the end of a program', 'let a = 1\ndebugger', 1],
    ['the end of a function', 'function f() {\nlet inner = 1\ndebugger\n}\nf()\nf()', 2],
    ['the middle', 'debugger\ndebugger\nlet a = 1', 2],
    ['a block, a loop and finally', 'if (true) debugger\nfor (let i = 0; i < 2; i++) { debugger }\ntry { debugger } finally { debugger }', 5],
])('a program that stops at %s is still at the statement', (_, code, count) => {
    const expected = Array(count).fill(DEBUGGER)
    expect(stops(code)).toEqual({ js: expected, rust: expected })
})
