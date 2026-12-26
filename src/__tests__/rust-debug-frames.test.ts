import { readFileSync } from 'fs'
import { join } from 'path'
import { sourceFile } from '../../web/module-project'
import { listFrames } from '../../web/rust-debug-frames'
import { createRustSession } from '../../web/rust-host'
import { linkAndLoadRustModules, VM_STATUS } from '../../web/rust-vm-adapter'

const wasm = new WebAssembly.Module(readFileSync(join(__dirname, '../../lib/wasm-lab/core-rust-linear.wasm')))
const FUEL = 1e6

function pause(code: string) {
    const session = createRustSession(wasm, { functions: {}, setup: '() => {}' })
    session.setDebugEnabled(true)
    const { order, progMap } = linkAndLoadRustModules(session, [sourceFile('main.js', code)], 'main.js')
    session.moduleStartEvaluate(order[0].vmModId)
    const status = session.step(FUEL)
    expect(status === VM_STATUS.DONE ? session.drainMicrotasks(FUEL) : status).toBe(VM_STATUS.DEBUGGER_PAUSE)
    return { session, progMap }
}

/** Built-ins are in brackets */
function stackOf(code: string) {
    const { session, progMap } = pause(code)
    const names = listFrames(session.getFrames(), progMap).map(frame => frame.isBuiltin ? `[${frame.name}]` : frame.name)
    session.dispose()
    return names.join(' ')
}

const inF = (code: string) => `function f() { ${code} }\nf()`

test.each([
    // Built-ins with code of their own, which have more functions than the one that is called
    ['[2, 1].sort(function cb() { debugger; return 0 })', 'cb [sort] f entry'],
    ['[1].map(function a() { [1].forEach(function b() { debugger }) })', 'b [forEach] a [map] f entry'],
    ['"a".replace(/a/, function cb() { debugger; return "" })', 'cb [replace] f entry'],
    ['JSON.stringify({ toJSON() { debugger } })', 'toJSON [stringify] f entry'],
    // Work of the VM itself, for which the function under it must not be missing
    ['new class { x = g() }; function g() { debugger }', 'g anonymous [class fields] f entry'],
    ['`${{ toString() { debugger; return "" } }}`', 'toString [convert to primitive] f entry'],
    ['1 instanceof { [Symbol.hasInstance]() { debugger } }', '[Symbol.hasInstance] [instanceof] f entry'],
    ['[...{ *[Symbol.iterator]() { debugger } }]', '[Symbol.iterator] [spread] f entry'],
    ['function d() { debugger } @d class C {}', 'd [decorators] f entry'],
    ['const o = { get x() { debugger; return 1 } }; o.x++', 'get x [++] f entry'],
    ['using x = { [Symbol.dispose]() { debugger } }', '[Symbol.dispose] [using] f entry'],
    ['new Promise(function run() { debugger })', 'run [Promise] f entry'],
    ['new Proxy({}, { get() { debugger; return 0 } }).a', 'get [proxy get] f entry'],
    ['new Proxy(Object.freeze({ a: 1 }), { get() { debugger; return 1 } }).a', 'get [proxy get] f entry'],
    ['new Proxy({}, { set() { debugger; return true } }).a = 1', 'set [proxy set] f entry'],
    ['delete new Proxy({}, { deleteProperty() { debugger; return true } }).a', 'deleteProperty [proxy delete] f entry'],
    // Generators keep who called them in another place
    ['function* g() { debugger } g().next()', 'g f entry'],
    ['function* a() { debugger } function* b() { yield* a() } for (const x of b());', 'a [yield*] b f entry'],
    // No built-in is between these
    ['(function cb() { debugger }).call(1)', 'cb f entry'],
])('the stack of %s', (code, expected) => {
    expect(stackOf(inF(code))).toBe(expected)
})

test('a promise job has nothing under it', () => {
    expect(stackOf('Promise.resolve(1).then(function cb() { debugger })')).toBe('cb')
    expect(stackOf('(async function f() { await 1; debugger })()')).toBe('f')
})

test('the function under a built-in has its place and its variables', () => {
    const code = 'function f() {\nlet mine = 1\nreturn `${{ toString() { let inner = 2; debugger } }}`\n}\nf()'
    const { session, progMap } = pause(code)
    const f = session.getFrames().find(frame => frame.name === 'f')!
    expect(progMap.get(f.progId)!.info.sourceMap[f.pc][0]).toBe(2)
    expect(session.getScopes(f.index)[0].bindings.map(binding => binding.name)).toEqual(['mine', 'arguments'])
    session.dispose()
})

test('the depth counts a function also if native code is above it', () => {
    const { session } = pause('function f() { return [...{ *[Symbol.iterator]() { debugger } }] }\nf()')
    expect(session.getFrameCount()).toBe(3)
    expect(session.getFrames()[0].stackIndex).toBe(2)
    session.dispose()
})
