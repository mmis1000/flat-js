import { readFileSync } from 'fs'
import { join } from 'path'
import { compile } from '../compiler'
import { Fields, getExecution } from '../runtime'
import { Breakpoints } from '../../web/breakpoints'
import { sourceFile } from '../../web/module-project'
import { createRustSession } from '../../web/rust-host'
import { linkAndLoadRustModules, VM_STATUS } from '../../web/rust-vm-adapter'

const wasm = new WebAssembly.Module(readFileSync(join(__dirname, '../../lib/wasm-lab/core-rust-linear.wasm')))

const code = `// About counters
class Counter {
    #count = 0
    /** Adds
     *  something */
    inc(step = 1) {
        this.#count += step
        return this.#count
    }
}
function twice(x) {
    return x + x

}
const c = new Counter()
for (let i = 0; i < 2; i++) {
    c.inc(twice(i)) + twice(twice(1)) + [1, 2].map(n => n + 1).length
}
const all = [1, 2, 3].reduce((a, b) => {
    const sum = a + b
    return sum
}, 0)
try {
    twice(
        c.inc(),
    )
} finally { twice(all) }
if (all) twice(4); else twice(5)
globalThis.end = all
`

/** How often a run arrives at the breakpoint of a line, in the VM in JavaScript and in the one in Rust */
function arrivals(line: number): [number, number] {
    const file = { ...sourceFile('main.js', code), breakpoints: [line] }
    const counts: [number, number] = [0, 0]

    const [program, info] = compile(code, { range: true })
    const execution = getExecution(program, 0, globalThis, [], undefined, [], () => () => {}, compile)
    let breakpoints = new Breakpoints()
    for (let done = false; !done;) {
        const own = execution[Fields.stack].at(-1)?.[Fields.programSection] === program
        if (own && breakpoints.has([file], { name: file.name, info }, execution[Fields.ptr])) counts[0]++
        done = execution[Fields.step]()[Fields.done]
    }

    const session = createRustSession(wasm, { functions: {}, setup: '() => {}' })
    session.setDebugEnabled(true)
    const { order, progMap } = linkAndLoadRustModules(session, [file], file.name)
    session.moduleStartEvaluate(order[0].vmModId)
    breakpoints = new Breakpoints()
    for (let status: number = VM_STATUS.YIELD_FUEL; status !== VM_STATUS.DONE; status = session.step(1)) {
        expect([VM_STATUS.YIELD_FUEL, VM_STATUS.DONE]).toContain(status)
        if (breakpoints.has([file], progMap.get(session.getCurrentProgId()), session.getCurrentPc())) counts[1]++
    }
    session.dispose()
    return counts
}

test('a breakpoint stops once each time that execution arrives at its line', () => {
    const lines = code.split('\n')
    const line = (text: string) => lines.findIndex(item => item.includes(text)) + 1
    // The VM in JavaScript runs a field, and a callback of a built-in of the host, within one step
    const withinStep = ['#count = 0', 'const sum']
    const expected: [string, number][] = [
        ['class Counter', 1],
        ['#count = 0', 1],
        ['inc(step = 1)', 3],
        ['this.#count += step', 3],
        ['return this.#count', 3],
        ['function twice', 9],
        ['return x + x', 9],
        ['const c = new', 1],
        ['for (let i', 1],
        // It calls functions that are elsewhere, comes back between them, and has a callback
        ['c.inc(twice(i))', 2],
        ['.reduce(', 1],
        ['const sum', 3],
        ['twice(\n'.trim(), 1],
        ['c.inc(),', 1],
        ['finally', 1],
        ['if (all)', 1],
        ['globalThis.end', 1],
    ]
    const seen = expected.map(([text]) => [text, ...arrivals(text === 'twice(' ? lines.indexOf('    twice(') + 1 : line(text))])
    expect(seen).toEqual(expected.map(([text, count]) => [text, withinStep.includes(text) ? 0 : count, count]))
    // A line without code: the next one with some
    expect(arrivals(lines.indexOf('') + 1)).toEqual([1, 1])
    expect(arrivals(1)).toEqual([1, 1])
    expect(arrivals(lines.length)).toEqual([0, 0])
})

test('a change of the breakpoints counts at once', () => {
    const [, info] = compile(code, { range: true })
    const breakpoints = new Breakpoints()
    const file = sourceFile('main.js', code)
    const active = () => info.sourceMap.flatMap((_, pc) => breakpoints.has([file], { name: file.name, info }, pc) ? [pc] : [])
    expect(active()).toEqual([])
    file.breakpoints = [2, 3]
    expect(active()).toHaveLength(2)
    file.breakpoints = [3]
    expect(active()).toHaveLength(1)
})
