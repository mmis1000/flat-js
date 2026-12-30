import type { DebugInfo } from '../src/compiler'
import { getProgramFunctionSpans, getProgramSource } from '../src/compiler/shared'
import { type ParallelAgent, ParallelRuntime } from '../src/embed/parallel'
import { bindRustSession, cloneRustSession, createRustSession, type RustHostApi, type RustModules } from './rust-host'
import { RustVmSession, VM_STATUS, type RustDebugBinding, type RustDebugScope, type RustHostHandler } from './rust-vm-adapter'
import { listFrames, type ListedFrame } from './rust-debug-frames'
import type { SourceFile } from './module-project'

export type PaneState = 'idle' | 'running' | 'waiting' | 'blocked' | 'paused' | 'done' | 'error'
type Range = [number, number, number, number]
type Step = { location: number; depth: number }
type PaneProgram = {
    prog: number
    info: DebugInfo
    prompt?: string
    stepping?: Step
    draining: boolean
}
export type ForkImage = PaneProgram & { bytes: Uint8Array }
export type PaneCheckpoint = PaneProgram & {
    state: 'waiting' | 'blocked' | 'paused' | 'done'
    sourceStop: boolean
    skipStop: boolean
    waitClock: number
}
export type PrivateImage = { bytes: Uint8Array; host: PaneCheckpoint }
type Start = RustModules & {
    type: 'start'
    parallel?: ParallelAgent
    file: SourceFile
    paused: boolean
    image?: ForkImage
    restore?: { local?: PrivateImage; frame: number; elapsed: number }
}
export type PaneCommand =
    | Start
    | { type: 'forked'; pid: number }
    | { type: 'answer'; answer: string }
    | { type: 'step'; into: boolean }
    | { type: 'breakpoints'; lines: number[] }
    | { type: 'frame'; index: number }
    | { type: 'inspect'; ref: number; revision: number }
    | { type: 'pause' | 'resume' | 'clone' | 'close' }

export type PaneEvent =
    | { type: 'ready' | 'closed' }
    | { type: 'output' | 'error'; text: string }
    | { type: 'fork'; image: ForkImage }
    | { type: 'state'; state: PaneState; prompt?: string }
    | { type: 'props'; ref: number; revision: number; bindings: RustDebugBinding[] }
    | { type: 'debug'; frames: ListedFrame[]; scopes: RustDebugScope[]; selected: number; highlight?: Range }

const setup = `(host, publish) => {
    publish('question', (prompt = '') => host.__question(String(prompt)))
    const ForkError = Error
    publish('fork', () => {
        const pid = host.__fork()
        if (pid < 0) throw new ForkError('Fork limit reached or worker could not start')
        return pid
    })
    publish('console', {
        log: (...args) => host.__log(...args),
        warn: (...args) => host.__warn(...args),
        error: (...args) => host.__error(...args),
    })
}`

function printable(text: string) {
    if (text[0] === '"' && text.endsWith('"')) {
        try {
            return JSON.parse(text)
        } catch {
            return text.slice(1, -1)
        }
    }
    return text
}

/** One driver for dedicated workers and the ordinary in-page fallback. */
export class ForkPane {
    private session!: RustVmSession
    private runtime?: ParallelRuntime
    private module!: WebAssembly.Module
    private file!: SourceFile
    private prog!: number
    private info!: DebugInfo
    private state: PaneState = 'idle'
    private prompt?: string
    private stepping?: Step
    private draining = false
    private watching = false
    private skipStop = false
    private sourceStop = false
    private forking = false
    private closed = false
    private scheduled?: ReturnType<typeof setTimeout>
    private output = ''
    private lastDebug = 0
    private sliceEnd = 0

    constructor(private readonly send: (event: PaneEvent) => void) {}

    dispatch(command: PaneCommand) {
        if (this.closed) return
        try {
            switch (command.type) {
                case 'start':
                    return this.start(command)
                case 'close':
                    return this.close()
                case 'breakpoints':
                    this.file.breakpoints = command.lines
                    return this.installStops()
                case 'inspect':
                    return this.send({
                        type: 'props',
                        ref: command.ref,
                        revision: command.revision,
                        bindings: this.session.getObjectProps(command.ref),
                    })
                case 'frame':
                    return this.debug(command.index)
                case 'pause':
                    if (this.state === 'running' && !this.forking) this.update('paused')
                    return
                case 'clone':
                    if (this.state === 'waiting' && !this.forking) this.fork()
                    return
                case 'forked':
                    this.forking = false
                    if (this.prompt !== undefined) return this.send({ type: 'ready' })
                    // Throw in the guest wrapper so Promise jobs reject through the usual path.
                    this.session.resumeHostNumber(command.pid)
                    break
                case 'answer':
                    if (this.state !== 'waiting' || this.forking) return
                    this.prompt = undefined
                    this.session.resumeHostString(command.answer)
                    this.stepping = undefined
                    break
                case 'resume':
                case 'step': {
                    if (this.state !== 'paused') return
                    this.skipStop = this.sourceStop
                    this.sourceStop = false
                    this.stepping = undefined
                    if (command.type === 'step') {
                        const frame = this.session.getFrames().find(f => !f.isNative && f.progId === this.prog)
                        this.stepping = {
                            location: this.session.sourceLocation(
                                this.prog,
                                this.position(frame?.pc ?? this.session.getCurrentPc())
                            ),
                            depth: command.into ? Infinity : frame ? frame.stackIndex + 1 : this.session.getFrameCount(),
                        }
                    }
                    break
                }
            }
            this.run()
        } catch (error) {
            this.fail(error)
        }
    }

    private start({ wasm, compiler, parallel, file, paused, image, restore }: Start) {
        this.module = wasm
        this.file = file
        const log =
            (prefix: string): RustHostHandler =>
            ctx => {
                const parts = Array.from({ length: ctx.argc }, (_, i) => printable(ctx.argInspect(i)))
                this.output += prefix + parts.join(' ') + '\n'
            }
        const api: RustHostApi = {
            functions: {
                __log: log(''),
                __warn: log('[warn] '),
                __error: log('[error] '),
                __question: ctx => {
                    this.prompt = ctx.argString(0)
                    ctx.suspend()
                },
                __fork: ctx => {
                    ctx.suspend()
                },
            },
            setup,
        }
        const saved = (parallel?.resume?.host ?? restore?.local?.host) as PaneCheckpoint | undefined
        if (restore && !saved) throw new Error('Missing pane checkpoint')
        // Only a new fork acquires new pins and returns 0. A reload resumes the original agent.
        if (parallel) this.runtime = new ParallelRuntime(wasm, parallel, () => this.close(), image?.bytes)
        const program = saved ?? image
        if (program) {
            this.session = this.runtime
                ? bindRustSession(this.runtime.vm, compiler, api.functions, !!saved)
                : cloneRustSession({ wasm, compiler }, api, (restore?.local ?? image!).bytes, !!saved)
            this.prog = program.prog
            this.info = program.info
            this.prompt = program.prompt
            this.draining = program.draining
            this.stepping = program.stepping
            if (image && image.prompt === undefined) this.session.resumeHostNumber(0)
        } else {
            this.session = createRustSession({ wasm, compiler }, api, true, this.runtime?.vm)
            const [words, info] = this.session.compiler.compile(file.code, { evalMode: true, range: true, preserveRuntimeBindingNames: true })
            this.session.setDebugEnabled(true)
            if (this.session.loadExtraProgram(words, getProgramSource(words), getProgramFunctionSpans(words)) !== VM_STATUS.DONE) {
                throw new Error('Failed to load bytecode')
            }
            this.prog = this.session.getCurrentProgId()
            this.info = info
            if (paused) this.stepping = { location: 0, depth: Infinity }
        }
        this.installStops()
        this.session.setHostYieldCheck(() => this.output.length > 0 || performance.now() >= this.sliceEnd)
        this.runtime?.enableSnapshots(() => this.checkpoint(), !!saved)
        if (saved && restore) {
            this.session.restoreWaitClock(saved.waitClock + restore.elapsed)
            this.sourceStop = saved.sourceStop
            this.skipStop = saved.skipStop
            this.send({ type: 'ready' })
            if (saved.state === 'blocked') {
                return this.runtime!.vm.vm_sync_address() >= 0 ? this.park(restore.frame) : this.drainWaits(restore.frame)
            }
            return this.update(saved.state, restore.frame)
        }
        // Only now can the parent release its pins or continue mutating private state.
        this.send({ type: 'ready' })
        if (this.prompt !== undefined) return this.update('waiting')
        this.run()
    }

    private installStops() {
        this.session.setDebugStops([this.file], new Map([[this.prog, { name: this.file.name, info: this.info }]]))
    }

    private position(pc: number): Range | undefined {
        const { sourceMap, internals } = this.info
        for (let i = Math.min(pc, sourceMap.length - 1); i >= 0; i--) {
            if (sourceMap[i] && !internals[i]) return sourceMap[i]
        }
        return sourceMap.find((pos, i) => pos && !internals[i])
    }

    private debug(index = -1) {
        this.lastDebug = performance.now()
        const frames = this.state === 'done' ? [] : listFrames(this.session.getFrames(), { has: id => id === this.prog })
        const selected = frames.find(f => !f.isBuiltin && f.index === index) ?? frames.find(f => !f.isBuiltin)
        const scopes = selected ? this.session.getScopes(selected.index) : this.session.getGlobalScopes()
        const pos = selected && this.position(selected.pc)
        const highlight = pos?.map(x => x + 1) as Range | undefined
        this.send({ type: 'debug', frames, scopes, selected: selected?.index ?? 0, highlight })
    }

    private update(state: PaneState, frame?: number) {
        this.state = state
        this.send({ type: 'state', state, prompt: this.prompt })
        if (state !== 'running') this.debug(frame)
    }

    private run() {
        this.update('running')
        this.schedule()
    }

    private schedule(delay = 0) {
        clearTimeout(this.scheduled)
        this.scheduled = setTimeout(() => {
            if (this.closed || this.state !== 'running' || this.forking) return
            try {
                this.tick()
            } catch (error) {
                this.fail(error)
            }
        }, delay)
    }

    private tick() {
        const vm = this.session
        this.runtime?.beat()
        this.sliceEnd = performance.now() + 10
        // A source step ends on a new visible range at the requested depth.
        // Bound every slice even when all remaining instructions are internal.
        const checking = this.stepping || this.file.breakpoints.length
        for (let fuel = 5000; fuel > 0; fuel--) {
            if (checking && !this.skipStop) {
                const step = this.stepping
                const location = vm.currentLocation()
                if (step ? location && location !== step.location && vm.getFrameCount() <= step.depth : vm.atBreakpoint()) {
                    this.sourceStop = true
                    return this.update('paused')
                }
            }
            const skip = this.skipStop
            this.skipStop = false
            const budget = checking || skip ? 1 : fuel
            const status = this.draining ? vm.drainMicrotasks(budget) : vm.step(budget)
            if (this.output) {
                this.send({ type: 'output', text: this.output })
                this.output = ''
            }
            switch (status) {
                case VM_STATUS.YIELD_FUEL:
                    if (checking && performance.now() < this.sliceEnd) continue
                    break
                case VM_STATUS.DEBUGGER_PAUSE:
                    if (skip) continue
                    return this.update('paused')
                case VM_STATUS.HOST_CALL:
                    if (this.prompt !== undefined) return this.update('waiting')
                    return this.fork()
                case VM_STATUS.WAITING:
                    return this.park()
                case VM_STATUS.DONE:
                    if (this.draining) return this.drainWaits()
                    this.draining = true
                    continue
                case VM_STATUS.THROWN:
                    throw new Error('Uncaught: ' + vm.inspectError())
                default:
                    throw new Error('VM Error: ' + vm.formatVmError())
            }
            break
        }
        if (performance.now() - this.lastDebug >= 80) this.debug()
        this.schedule()
    }

    private program(): PaneProgram {
        const { info, prog, prompt, stepping, draining } = this
        return { info, prog, prompt, stepping, draining }
    }

    private checkpoint(): PaneCheckpoint {
        const { state, sourceStop, skipStop } = this
        if (this.closed || this.forking || state === 'idle' || state === 'running' || state === 'error') {
            throw new Error('The pane is still changing')
        }
        return { ...this.program(), state, sourceStop, skipStop, waitClock: this.session.waitNow() }
    }

    snapshotPrivate(): PrivateImage {
        if (this.runtime) throw new Error('Shared workers need a group snapshot')
        return { host: this.checkpoint(), bytes: this.session.snapshotImage(this.module) }
    }

    private fork() {
        this.forking = true
        const bytes = this.runtime ? new Uint8Array(this.runtime.vm.memory.buffer).slice() : this.session.snapshotImage(this.module)
        this.send({ type: 'fork', image: { ...this.program(), bytes } })
    }

    private park(frame?: number) {
        if (!this.runtime) throw new Error('A synchronous wait needs shared workers')
        const runtime = this.runtime
        const { vm, words } = runtime
        const address = vm.vm_sync_address()
        if (address < 0) throw new Error('Missing waiter')
        this.update('blocked', frame)
        const arm = () => {
            const timeout = Math.max(0, vm.vm_sync_deadline() - this.session.waitNow())
            const wait = Atomics.waitAsync(words, address / 4, 1, timeout)
            if (wait.async) void wait.value.then(resume)
            else queueMicrotask(resume)
        }
        const resume = () => {
            if (this.closed) return
            // A barrier wakes the host wait while the guest keeps its original FIFO slot.
            runtime.checkpoint()
            vm.vm_expire_sync_wait(this.session.waitNow())
            if (vm.vm_sync_address() >= 0) return arm()
            this.run()
        }
        arm()
    }

    private drainWaits(frame?: number) {
        const vm = this.runtime?.vm
        if (!vm || vm.vm_wait_deadline(0) < 0) return this.update('done')
        this.watching = true
        this.update('blocked', frame)
        const resume = () => {
            if (this.closed || !this.watching) return
            this.watching = false
            vm.vm_expire_waits(0, this.session.waitNow())
            this.run()
        }
        this.runtime!.watch(resume)
        const deadline = vm.vm_wait_deadline(0)
        if (Number.isFinite(deadline)) {
            this.scheduled = setTimeout(resume, Math.max(0, Math.min(2147483647, Math.ceil(deadline - this.session.waitNow()))))
        }
    }

    private fail(error: unknown) {
        this.send({ type: 'error', text: error instanceof Error ? error.message : String(error) })
        if (error instanceof WebAssembly.RuntimeError) this.runtime?.close(true)
        this.close()
    }

    private close() {
        if (this.closed) return
        this.closed = true
        clearTimeout(this.scheduled)
        if (this.runtime) this.runtime.close(false)
        else this.session?.dispose()
        this.send({ type: 'closed' })
    }
}
