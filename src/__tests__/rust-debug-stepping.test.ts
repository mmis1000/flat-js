import { rustModules, vmBytes as bytes } from './rust-web-modules'
import { runInNewContext } from 'node:vm'
import { compile } from '../compiler'
import { BREAKPOINT, Breakpoints, SourceStops } from '../../web/breakpoints'
import { sourceFile } from '../../web/module-project'
import { createRustSession } from '../../web/rust-host'
import { linkAndLoadRustModules, RustVmSession, VM_STATUS, type VmStepStatus } from '../../web/rust-vm-adapter'

const { wasm } = rustModules

test('arena sessions accept Wasm modules and instances created in another realm', () => {
    const foreign: WebAssembly.Module = runInNewContext('new WebAssembly.Module(bytes)', { bytes })
    const instance: WebAssembly.Instance = runInNewContext('new WebAssembly.Instance(foreign)', { foreign })
    const api = { functions: {}, setup: '(_, publish) => publish("answer", 42)' }
    const a = createRustSession({ ...rustModules, wasm: foreign }, api)
    const b = createRustSession({ ...rustModules, wasm: foreign }, api)
    const c = new RustVmSession(instance)
    try {
        expect(c.exp.memory).toBe(instance.exports.memory)
        expect(a.exp.memory).not.toBe(b.exp.memory)
        for (const session of [a, b, c]) {
            const [words] = compile(session === c ? '6 * 7' : 'answer', { evalMode: true })
            expect(session.loadExtraProgram(words)).toBe(VM_STATUS.DONE)
            expect(session.step(50000)).toBe(VM_STATUS.DONE)
            expect(session.exp.vm_result_f64(session.handle)).toBe(42)
            expect(() => session.snapshot(foreign, true)).toThrow('This VM has no snapshots')
        }
    } finally {
        a.dispose()
        b.dispose()
        c.dispose()
    }
})

test('bare arena sessions retain their own memory and host setup', () => {
    const make = (n: number) => createRustSession(rustModules, {
        functions: { value(ctx) { ctx.returnNumber(n) } },
        setup: '(host, publish) => publish("answer", host.value)',
    })
    const a = make(2)
    const b = make(3)
    try {
        expect(a.exp.memory.buffer).not.toBe(b.exp.memory.buffer)
        expect(() => b.snapshot(wasm, true)).toThrow('This VM has no snapshots')
        const [words] = compile('answer()', { evalMode: true })
        for (const [vm, n] of [[a, 2], [b, 3]] as const) {
            expect(vm.loadExtraProgram(words)).toBe(VM_STATUS.DONE)
            expect(vm.step(50000)).toBe(VM_STATUS.DONE)
            expect(vm.exp.vm_result_f64(vm.handle)).toBe(n)
        }
    } finally {
        a.dispose()
        b.dispose()
    }
})

function project() {
    const files = [
        sourceFile('main.js', `import { double } from './lib.js'
            function* sequence() { yield 1; yield 2; yield 3 }
            let total = 0
            for (const n of sequence()) {
                total += double(n)
                if (n === 2) debugger
            }
            try { throw new Error("expected") } catch (e) { total += e.message.length }
            const values = [1, 2].map(n => n + total)
            total = eval("values[0] + values[1]") + record(5)
            if (typeof Date.now() === "number") record(total)
            const handler = {get apply() {return undefined}}
            const now = new Proxy(Date.now, handler)
            const evaluate = new Proxy(eval, handler)
            if (typeof now() === "number") record(evaluate("6 * 7"))`),
        sourceFile('lib.js', `export function double(x) {
            const result = x * 2
            return result
        }`),
    ]
    files[0].breakpoints = [3, 4, 6]
    files[1].breakpoints = [2]
    const log: number[] = []
    let barrier = false
    const vm = createRustSession(rustModules, {
        functions: {
            report(ctx) {
                const n = ctx.argNumber(0)
                log.push(n)
                barrier = n === 5
                ctx.returnNumber(n)
            },
        },
        setup: '(host, publish) => publish("record", n => host.report(n))',
    })
    vm.setDebugEnabled(true)
    vm.setHostYieldCheck(() => barrier)
    const { order, progMap } = linkAndLoadRustModules(vm, files, 'main.js')
    return { vm, files, order, progMap, log, blocked: () => barrier, resume() { barrier = false } }
}

test.each(['play', 'step', 'step in'])('source stops agree with individual steps during %s', mode => {
    const a = project()
    const b = project()
    const points = new Breakpoints()
    const play = mode === 'play'
    let batches = 0, pauses = 0, hits = 0, waits = 0
    const position = () => {
        const id = a.vm.getCurrentProgId(), pc = a.vm.getCurrentPc()
        const section = a.progMap.get(id)
        const range = section?.info.internals[pc] === false ? section.info.sourceMap[pc] : undefined
        return { id, range, key: range && [id, ...range].join(','), point: points.has(a.files, section, pc) }
    }
    try {
        b.vm.setDebugStops(b.files, b.progMap)
        for (let module = 0; module < a.order.length; module++) {
            for (const x of [a, b]) expect(x.vm.moduleStartEvaluate(x.order[module].vmModId)).toBe(VM_STATUS.DONE)
            for (;;) {
                if (++batches > 10000) throw new Error('did not finish')
                const start = position()
                const token = b.vm.sourceLocation(start.id, start.range)
                const fuel = [37, 7, 1, 2, 50000, 71][batches % 6]
                const depth = mode === 'step' ? a.vm.getFrameCount() : 0xffffffff
                let status: VmStepStatus = VM_STATUS.YIELD_FUEL
                let count = 0
                do {
                    status = a.vm.step(1)
                    count++
                    if (a.blocked() || status !== VM_STATUS.YIELD_FUEL) break
                    const here = position()
                    if (play && here.point) break
                    if (here.key && here.key !== start.key && a.vm.getFrameCount() <= depth) break
                } while (count < fuel)

                let got: VmStepStatus = VM_STATUS.YIELD_FUEL
                let used = 0
                do {
                    got = b.vm.stepUntilStop(fuel - used, token, depth, play)
                    const n = b.vm.stepCount
                    if (n < 1) throw new Error('the debugger made no progress')
                    used += n
                    if (b.blocked() || got !== VM_STATUS.YIELD_FUEL || (play && b.vm.atBreakpoint())) break
                    const here = b.vm.currentLocation()
                    if (here && here !== token && b.vm.getFrameCount() <= depth) break
                } while (used < fuel)

                const here = position()
                expect([got, used, b.vm.getCurrentProgId(), b.vm.getCurrentPc(), b.vm.getFrameCount(), b.blocked()])
                    .toEqual([status, count, a.vm.getCurrentProgId(), a.vm.getCurrentPc(), a.vm.getFrameCount(), a.blocked()])
                if (status === VM_STATUS.DONE) break
                expect([VM_STATUS.DEBUGGER_PAUSE, VM_STATUS.YIELD_FUEL]).toContain(status)
                expect(b.vm.atBreakpoint()).toBe(here.point)
                expect(b.vm.currentLocation()).toBe(b.vm.sourceLocation(here.id, here.range))
                if (here.point) hits++
                if (status === VM_STATUS.DEBUGGER_PAUSE) {
                    pauses++
                    expect(b.vm.getFrames()).toEqual(a.vm.getFrames())
                    for (const x of [a, b]) x.files[0].breakpoints = [8, 10, 11]
                    b.vm.setDebugStops(b.files, b.progMap)
                }
                if (a.blocked()) {
                    waits++
                    a.resume()
                    b.resume()
                }
            }
            for (const x of [a, b]) x.vm.moduleMarkFinished(x.order[module].vmModId, false)
        }
        expect(pauses).toBe(1)
        expect(waits).toBe(1)
        if (play) expect(hits).toBeGreaterThan(2)
        expect(a.log).toEqual([5, 48, 42])
        expect(b.log).toEqual(a.log)
    } finally {
        a.vm.dispose()
        b.vm.dispose()
    }
})

test.each(['extra', 'module'])('a main program replaces debugger locations from a previous %s', kind => {
    const vm = new RustVmSession(wasm, rustModules.compiler)
    const name = 'main.js'
    const source = 'var first = 1;\n++first'
    const files = [sourceFile(name, source)]
    files[0].breakpoints = [2]
    const [words, info] = compile(source, { range: true })
    try {
        vm.setDebugEnabled(true)
        let previous: number
        let previousInfo = info
        if (kind === 'extra') {
            expect(vm.loadExtraProgram(words)).toBe(VM_STATUS.DONE)
            previous = vm.getCurrentProgId()
            vm.setDebugStops(files, new Map([[previous, { name, info }]]))
            expect(vm.step(50000)).toBe(VM_STATUS.DONE)
        } else {
            const { progMap, order } = linkAndLoadRustModules(vm, files, name)
            previous = order[0].progId
            previousInfo = progMap.get(previous)!.info
            vm.setDebugStops(files, progMap)
            vm.moduleStartEvaluate(order[0].vmModId)
            expect(vm.step(50000)).toBe(VM_STATUS.DONE)
            vm.moduleMarkFinished(order[0].vmModId, false)
        }
        const range = previousInfo.sourceMap.find((r, pc) => r && !previousInfo.internals[pc])
        expect(vm.sourceLocation(previous, range)).toBeGreaterThan(0)
        const next = 'var second = 2;\n++second'
        const [main, positions] = compile(next, { range: true })
        expect(vm.loadProgram(main)).toBe(VM_STATUS.DONE)
        vm.setDebugStops([sourceFile(name, next)], new Map([[0, { name, info: positions }]]))
        expect(vm.sourceLocation(previous, range)).toBe(0)
        expect(vm.stepUntilStop(50000, 0)).toBe(VM_STATUS.YIELD_FUEL)
        expect(vm.currentLocation()).toBeGreaterThan(0)
    } finally {
        vm.dispose()
    }
})

test('failed source stop uploads can be retried or replaced', () => {
    const vm = new RustVmSession(wasm, rustModules.compiler)
    const name = 'test.js'
    const source = '1 + 2'
    const [words, info] = compile(source, { range: true })
    const files = [sourceFile(name, source)]
    const missing = new Map([[47, { name, info }]])
    try {
        expect(vm.loadProgram(words)).toBe(VM_STATUS.DONE)
        for (let n = 0; n < 2; ++n) {
            expect(() => vm.setDebugStops(files, missing)).toThrow('Failed to set Rust debugger source locations')
        }
        vm.setDebugStops(files, new Map([[0, { name, info }]]))
        expect(vm.stepUntilStop(1000, 0)).toBe(VM_STATUS.YIELD_FUEL)
        expect(vm.currentLocation()).toBeGreaterThan(0)
    } finally {
        vm.dispose()
    }
})

test('a rejected breakpoint edit keeps the last accepted stop table until retry', () => {
    const stops = new SourceStops()
    const name = 'test.js'
    const file = sourceFile(name, 'var n = 1;\n++n')
    const [, info] = compile(file.code, { range: true })
    const programs = new Map([[0, { name, info }]])
    const accepted: Uint32Array[] = []
    const upload = (_: number, words: Uint32Array) => { accepted.push(words) }
    stops.update([file], programs, upload)
    file.breakpoints = [2]
    expect(() => stops.update([file], programs, () => { throw new Error('rejected') })).toThrow('rejected')
    stops.update([file], programs, upload)
    expect(accepted).toHaveLength(2)
    expect(accepted.map(words => words.some(word => !!(word & BREAKPOINT)))).toEqual([false, true])
})

test('a breakpoint stops within one range and a new program drops stale locations', () => {
    const vm = createRustSession(rustModules, { functions: {}, setup: '() => {}' })
    const source = 'var x = 3; x++'
    const [words, info] = compile(source, { range: true })
    try {
        vm.setDebugEnabled(true)
        expect(vm.loadProgram(words)).toBe(VM_STATUS.DONE)
        const stops = new Uint32Array(words.length).fill(7)
        stops[4] |= 0x80000000
        const ptr = vm.exp.vm_io_buf_alloc(vm.handle, stops.byteLength)
        new Uint8Array(vm.exp.memory.buffer, ptr, stops.byteLength).set(new Uint8Array(stops.buffer))
        expect(vm.exp.vm_set_debug_stops(vm.handle, 0, stops.length + 1)).toBe(VM_STATUS.ERROR)
        expect(vm.exp.vm_set_debug_stops(vm.handle, 0, stops.length)).toBe(VM_STATUS.DONE)
        expect(vm.stepUntilStop(0, 7, undefined, true)).toBe(VM_STATUS.YIELD_FUEL)
        expect(vm.stepCount).toBe(0)
        expect(vm.stepUntilStop(100, 7, undefined, true)).toBe(VM_STATUS.YIELD_FUEL)
        expect([vm.getCurrentPc(), vm.stepCount, vm.atBreakpoint()]).toEqual([4, 2, true])
        expect(vm.stepUntilStop(1, 7, undefined, true)).toBe(VM_STATUS.YIELD_FUEL)
        expect(vm.atBreakpoint()).toBe(false)
        expect(vm.loadProgram(words)).toBe(VM_STATUS.DONE)
        expect(vm.currentLocation()).toBe(0)
        const programs = new Map([[0, { name: 'test.js', info }]])
        const files = [sourceFile('test.js', source)]
        for (let i = 0; i < 2; ++i) {
            vm.loadProgram(words)
            vm.setDebugStops(files, programs)
            expect(vm.stepUntilStop(1000, 0)).toBe(VM_STATUS.YIELD_FUEL)
            expect(vm.currentLocation()).toBeGreaterThan(0)
        }
    } finally {
        vm.dispose()
    }
})
