import { describeProgram, type Bytecode } from './bytecode'
import { bytesToText, decode, decodeThrown, encode, GuestError, textToBytes, type Encoded, type Parcel } from './codec'
import type { Compiler } from './compiler'
import { linkedCompiler } from './native-compiler'
import {
    checksum, damaged, encodeSource, instantiate, instantiateFrom, loadImage, prepare, Program, readIo, findPrivateNames, readSource, readText, saveImage, VM, VmStatus, writeMessage, writeText, writeWords,
    type Prepared, type VmExports,
} from './image'
import { facade, ModuleRegistry, type Graph, type ModuleHooks, type ModuleRecord, type ValueModule } from './modules'
import { isPortable, loadPortable, savePortable } from './portable'
import { prelude } from './prelude'
import { ParallelRuntime, type ParallelAgent, type SharedParcel } from './parallel'

export type GlobalName =
    'console' | 'timers' | 'queueMicrotask' | 'structuredClone' | 'encoding' | 'url' | 'events' | 'performance' | 'crypto'
export type ConsoleLevel = 'debug' | 'log' | 'info' | 'warn' | 'error' | 'trace'

/** The host may call the guest from a host call, which may call the host, and so on this many times. */
const MAX_NESTING = 64
const ALL_GLOBALS: GlobalName[] =
    ['console', 'timers', 'queueMicrotask', 'structuredClone', 'encoding', 'url', 'events', 'performance', 'crypto']

export interface Limits {
    /** Time that one script, module or callback may run, without the time it waits for the host. Default: no limit */
    timeMs?: number
    /** Time that the session may run in total, counted in the same way. Default: no limit */
    totalMs?: number
    /** Bytes that the VM may use in total, about 10 MB of which are its own. Default: 256 MB */
    memoryBytes?: number
    /** How deep calls may nest. The script can catch the error. Default: 10,000 */
    callDepth?: number
    /** Native work of a single operation such as a regular expression match, in units of a few nanoseconds. Default: 4e8 */
    operationUnits?: number
    /** Characters in one source text, also for `eval`. Default: 5,000,000 */
    sourceLength?: number
    /** Bytes in one message to the host, such as the arguments of a host call. Default: 16 MB */
    messageBytes?: number
    /** Deferred host calls, imports and timers that may be pending at a time. Default: 10,000 */
    pending?: number
}

export interface ModuleLoader {
    /** The URL of a module. The default resolves relative specifiers against the referrer. */
    resolve?(specifier: string, referrer: string): string
    /**
     * The source or bytecode of a module. `type` is the import attribute: for `json` and `text` return the text, and
     * for `bytes` a `Uint8Array`.
     */
    load(url: string, type: string): string | Uint8Array | Bytecode | Promise<string | Uint8Array | Bytecode>
}

export interface SessionOptions {
    /** The compiled `flat-js-vm.wasm` */
    wasm: WebAssembly.Module
    /** Worker attachment issued by ParallelGroup.add. */
    parallel?: ParallelAgent
    /** Turns source into bytecode. Without it the session runs only bytecode, and has no `eval`. */
    compiler?: Compiler
    /** Compile in a VM built with the compiler feature. */
    compileInVm?: boolean
    /** Whether guest code may use `eval` and `new Function`. Default: true */
    allowEval?: boolean
    /** Web globals to define. `true` stands for all of them. Default: none */
    globals?: boolean | GlobalName[]
    limits?: Limits
    modules?: ModuleLoader
    /** Clock of the guest in epoch milliseconds. Default: `Date.now` */
    now?: () => number
    /**
     * Time zone of `Date`, `Intl` and `Temporal.Now`, such as 'Europe/Berlin'. Default: 'UTC'. A restored session keeps
     * the one it was saved with.
     */
    timeZone?: string
    /** Seed of `Math.random`. Default: random, or for a restored session the state it was saved with */
    randomSeed?: bigint
    /** Random bytes for the guest's `crypto`. Default: `crypto.getRandomValues` of the host */
    randomBytes?: (length: number) => Uint8Array
    onHostCall?: (call: HostCall) => void
    /** Default: the console of the host */
    onConsole?: (level: ConsoleLevel, args: unknown[]) => void
    /** Called for errors that no caller gets: rejections without a handler, and errors in timers. Default: `console.error` */
    onUnhandledError?: (error: GuestError) => void
}

export interface EvaluateOptions {
    /** Name for error stacks */
    name?: string
    /** Values that the script sees as the array `__args__`. They are copied like arguments of host calls. */
    args?: unknown[]
    /**
     * Let the script see `__host__`, an object that is the same for all privileged scripts of the session. Other
     * scripts cannot reach it, so never set this for untrusted code. Default: false
     */
    privileged?: boolean
}

/** For code that the caller waits for */
export interface AsyncOptions {
    /**
     * Cancels the evaluation. If its code did not start yet, it fails with the reason of the signal. Afterwards the
     * session ends, because the script may have done half of something.
     */
    signal?: AbortSignal
}

export interface HostFunctionOptions {
    /** Return a promise to the guest at once instead of pausing it. Default: false */
    deferred?: boolean
}

export interface HostCall {
    callId: number
    /** For a function of a host module, the name of the module, a slash, and the name of the function */
    name: string
    args: unknown[]
    /** Whether the guest has a promise and goes on, instead of waiting for the answer */
    deferred: boolean
}

export type SessionErrorCode = 'time' | 'memory' | 'work' | 'crash' | 'closed' | 'aborted'

/** The session is over and cannot run anything any more. Other sessions are not affected. */
export class SessionError extends Error {
    readonly code: SessionErrorCode
    constructor(code: SessionErrorCode, message: string, options?: ErrorOptions) {
        super(message, options)
        this.name = 'SessionError'
        this.code = code
    }
}

type Job = {
    /** Identifies who waits for the result */
    id?: number
    /** Milliseconds that it ran so far */
    spent: number
} & (
    | { kind: 'script'; code?: Bytecode; bindings?: Message }
    /** For the dispatcher in `guest/kernel.js` */
    | ({ kind: 'message' } & Message)
    /** Put a loaded graph into the VM, then answer the `import()` with this id or evaluate it */
    | { kind: 'link'; root: string; graph: Graph; importId?: number; realm?: number }
)

/** What the VM does for the current job */
type Stage = 'bindings' | 'main' | 'result' | 'error' | 'drain' | 'rejection'

/** Text for the dispatcher, and the bytes that it refers to */
type Message = { text: string; bytes: Uint8Array[] }
type PendingCall = { name: string; args: Parcel; deferred: boolean }

/** Increase this after a change of `SavedState` or of the compiled modules in it. */
const STATE_VERSION = 1

type SavedState = {
    version: number
    calls: [number, { name: string; args: Encoded; bytes: string[]; deferred: boolean }][]
    timers: [number, { left: number; every?: number }][]
    imports: [number, [string, string, string, number]][]
    records: ModuleRecord[][]
    hostModules: [string, [string, string][]][]
    results: number[]
    nextId: number
    messages: { id?: number; text: string; bytes: string[] }[]
    spent: number
    current?: { id?: number; spent: number }
    stage: Stage
    waiting?: Waiting
}
type Waiting = { kind: 'call'; callId: number } | { kind: 'compile' }

/** Captured at a fuel boundary. Queued bytecode and bindings are structured-cloned. */
type GroupState = {
    kernel: number
    state: SavedState
    queue: Job[]
    binding?: Job
    shared: [number, string][]
    limits: Required<Limits>
    allowEval: boolean
    waitClock: number
    status?: number
}
type Outcome = { resolve(value: unknown): void; reject(error: unknown): void }

const HOST_FUNCTION = 1
/** The VM's representation of `undefined` */
const UNDEFINED = 0xfff8_0003_0000_0000n
const FUEL = 50_000
/** A session gives other work of the host a chance this often. */
const TURN_MS = 10

/** The timer for the first promise of `Atomics.waitAsync` that times out. The guest numbers its own timers from 0. */
const WAIT_TIMER = -1
/** `setTimeout` takes a signed 32 bit integer */
const LONGEST_TIMEOUT = 2 ** 31 - 1

const nextTurn = () => new Promise<void>(resolve => { setTimeout(resolve, 0) })

export class Session {
    #vm: VmExports | undefined
    #parallel?: ParallelRuntime
    readonly #sharedCalls = new Map<number, () => void>()
    readonly #sharedNames = new Map<number, string>()
    #loadingModules = 0
    #parkStart?: number
    #waitOffset = 0
    #parked = false
    /** A sync pump may first run an older asynchronous job with its own AbortSignal. */
    #syncJob?: Job
    #dead: SessionError | undefined
    #linkedCompiler?: Compiler
    readonly #options: SessionOptions
    readonly #limits: Required<Limits>
    /** The modules of each realm: the main one, and one for every `ShadowRealm` that imported something */
    readonly #modules: ModuleRegistry[] = []
    /** The members of each host module: exported name, and the name of the host function */
    readonly #hostModules = new Map<string, Map<string, string>>()
    #onHostCall: ((call: HostCall) => void) | undefined

    #queue: Job[] = []
    #current: Job | undefined
    #stage: Stage = 'main'
    /** What the VM is paused for */
    #waiting: Waiting | undefined
    /** A status to handle before running on */
    #status: number | undefined
    #running = false
    #pumping = false
    /** How many `evaluateSync` run while other code waits for a host call */
    #nesting = 0
    /** Milliseconds that the VM ran so far */
    #spent = 0

    #nextId = 1
    #results = new Map<number, Outcome>()
    #calls = new Map<number, PendingCall>()
    #imports = new Map<number, [specifier: string, type: string, referrer: string, realm: number]>()
    #timers = new Map<number, { handle: ReturnType<typeof setTimeout>; due: number; every?: number }>()
    #idleWaiters: Outcome[] = []

    /** Results of evaluations that had not finished when a restored session was saved */
    readonly unfinished: Promise<unknown>[] = []

    constructor(options: SessionOptions, image?: Uint8Array) {
        if (image && options.parallel) throw new Error('Cannot restore a snapshot into a parallel session')
        if (!options.parallel && WebAssembly.Module.customSections(options.wasm, 'flat-js-pages').length) {
            throw new TypeError('The parallel Wasm module requires a worker attachment')
        }
        this.#options = options.parallel?.resume ? { ...options, parallel: { ...options.parallel, resume: undefined } } : options
        this.#onHostCall = options.onHostCall
        this.#limits = {
            timeMs: Infinity,
            totalMs: Infinity,
            memoryBytes: 256 * 1024 * 1024,
            callDepth: 10_000,
            operationUnits: 4e8,
            sourceLength: 5_000_000,
            messageBytes: 16 * 1024 * 1024,
            pending: 10_000,
            ...options.limits,
        }
        if (image) {
            const { vm, state } = load(options.wasm, image)
            this.#restoreState(vm, state)
            this.#restart(state)
        } else {
            if (options.parallel) {
                this.#parallel = new ParallelRuntime(options.wasm, options.parallel, () => this.#cancelParallel())
            }
            try {
                if (options.parallel?.resume) {
                    const saved = options.parallel.resume.host as GroupState
                    if (saved.kernel !== kernelId() || saved.state.version !== STATE_VERSION) throw new Error('Incompatible group snapshot')
                    const runtime = this.#parallel!
                    Object.assign(this.#limits, saved.limits, options.limits)
                    this.#options.allowEval ??= saved.allowEval
                    for (const [id, name] of saved.shared) this.#sharedNames.set(id, name)
                    this.#restoreState(runtime.vm, saved.state)
                    this.#queue = saved.queue
                    if (saved.binding) this.#current = saved.binding
                    if (saved.status !== undefined) this.#status = saved.status
                    runtime.enableSnapshots(() => this.#checkpoint(), true)
                    // A wait may have read the clock but not yet enqueued. Restore the
                    // clock origin so even deadlines on the guest stack stay relative.
                    this.#waitOffset = saved.waitClock - performance.now()
                    this.#restart(saved.state)
                    this.#watchWaits(runtime.vm)
                    return
                }
                this.#vm = boot(options.wasm, this.#parallel?.vm)
                this.#applyLimits(this.#vm)
                this.#vm.vm_seed_random(VM, options.randomSeed ?? crypto.getRandomValues(new BigUint64Array(1))[0])
                const { globals, timeZone } = options
                if (timeZone !== undefined && this.#vm.vm_set_time_zone(VM, writeText(this.#vm, timeZone)) !== 0) {
                    throw new RangeError(`Unknown time zone: ${timeZone}`)
                }
                const names = globals === true ? ALL_GLOBALS : globals || []
                if (names.length > 0) this.#send(['globals', ...names])
                this.#parallel?.enableSnapshots(() => this.#checkpoint())
            } catch (error) {
                this.#parallel?.close(error instanceof WebAssembly.RuntimeError)
                this.#parallel = undefined
                this.#vm = undefined
                throw error
            }
        }
    }

    /** Continue from a snapshot. Host functions keep working by name; `pendingHostCalls` lists the calls to answer. */
    static restore(image: Uint8Array, options: SessionOptions): Session {
        return new Session(options, image)
    }

    // --- Setup ---

    #restoreState(vm: VmExports, state: SavedState) {
        if (state.version !== STATE_VERSION) throw new Error('The snapshot was made by another version of the embedding API')
        this.#vm = vm
        for (const [url, members] of state.hostModules) this.#hostModules.set(url, new Map(members))
        state.records.forEach((records, realm) => { if (records) this.#modules[realm] = new ModuleRegistry(this.#hooksOf(realm), records) })
        this.#applyLimits(vm)
        if (this.#options.randomSeed !== undefined) vm.vm_seed_random(VM, this.#options.randomSeed)
        this.#nextId = state.nextId
        this.#spent = state.spent
        this.#calls = new Map(state.calls.map(([id, { args, bytes, ...call }]) =>
            [id, { ...call, args: { node: args, bytes: bytes.map(textToBytes) } }]))
        for (const id of state.results) {
            const result = this.#outcome(id)
            result.catch(() => {})
            this.unfinished.push(result)
        }
        this.#queue = state.messages.map(({ id, text, bytes }) => ({ kind: 'message', spent: 0, id, text, bytes: bytes.map(textToBytes) }))
        this.#stage = state.stage
        if (state.current) this.#current = { kind: 'message', text: '', bytes: [], ...state.current }
        if (state.waiting?.kind === 'compile') this.#status = VmStatus.CompileRequest
        else this.#waiting = state.waiting
    }

    #applyLimits(vm: VmExports) {
        const { callDepth, memoryBytes, operationUnits } = this.#limits
        if (this.#options.compileInVm) {
            if (!vm.vm_internal_compiler) throw new TypeError('compileInVm requires a VM built with the compiler feature')
            this.#linkedCompiler = linkedCompiler(vm)
        }
        vm.vm_internal_compiler?.(VM, this.#options.compileInVm && this.#options.allowEval !== false ? 1 : 0,
            Math.min(this.#limits.sourceLength, 0xffff_ffff))
        vm.vm_set_limits(VM, callDepth, Math.min(memoryBytes, 0xffff_ffff), operationUnits)
    }

    #restart(state: SavedState) {
        for (const [id, { left, every }] of state.timers) {
            if (!this.#parallel || id !== WAIT_TIMER) this.#startTimer(id, left, every)
        }
        const queued = new Set(this.#queue.flatMap(job => job.kind === 'link' ? [job.importId] : []))
        for (const [id, request] of state.imports) {
            if (queued.has(id)) this.#imports.set(id, request)
            else this.#import(id, ...request)
        }
        this.#schedule()
    }

    // --- Running code ---

    /**
     * Run a script and return its completion value. If that is a promise, wait for it. A value that cannot be
     * passed to the host, such as a function, becomes `undefined`.
     */
    evaluate(source: string | Bytecode, options: EvaluateOptions & AsyncOptions = {}): Promise<unknown> {
        return this.#attempt(() => {
            this.#assertAlive()
            options.signal?.throwIfAborted()
            const job: Job = { kind: 'script', id: this.#nextId++, spent: 0, bindings: bindingsOf(options) }
            const result = this.#outcome(job.id!)
            const fail = (error: unknown) => {
                this.#queue = this.#queue.filter(other => other !== job)
                this.#settle(job.id!, false, asGuestError(error))
                this.#schedule()
            }
            try {
                const code = this.#compile(source, options.name)
                if (isPromise(code)) code.then(done => { job.code = done; this.#schedule() }, fail)
                else job.code = code
                this.#queue.push(job)
            } catch (error) {
                fail(error)
            }
            this.#schedule()
            this.#watchSignal(options.signal, job, result)
            return result
        })
    }

    /** Cancel a job while its result is not known. */
    #watchSignal(signal: AbortSignal | undefined, job: Job, result: Promise<unknown>) {
        if (!signal) return
        const abort = () => {
            if (!this.#results.has(job.id!)) return
            if (this.#queue.includes(job)) {
                this.#queue = this.#queue.filter(other => other !== job)
                this.#settle(job.id, false, signal.reason)
                this.#schedule()
            } else {
                this.#stop(new SessionError('aborted', 'The evaluation was aborted', { cause: signal.reason }))
            }
        }
        const done = () => signal.removeEventListener('abort', abort)
        signal.addEventListener('abort', abort)
        result.then(done, done)
    }

    /**
     * Like `evaluate`, but return the value right away. It fails if the script waits for the host: for a sync host
     * call that `onHostCall` did not answer, or for a promise that did not settle.
     *
     * While the guest waits for a sync host call, this runs inside of that call, also from `onHostCall`. Promise jobs
     * then wait until the outer code is done.
     */
    evaluateSync(source: string | Bytecode, options: EvaluateOptions = {}): unknown {
        this.#assertAlive()
        const isNested = this.#waiting?.kind === 'call'
        if (!isNested && (this.#running || this.#waiting || this.#parked)) throw new Error('The session is busy; use evaluate()')
        if (this.#nesting >= MAX_NESTING) throw new RangeError('Too many nested calls between the host and the guest')
        const bindings = bindingsOf(options)
        let code: Bytecode | Promise<Bytecode>
        try {
            code = this.#compile(source, options.name)
        } catch (error) {
            throw asGuestError(error)
        }
        if (isPromise(code)) {
            code.catch(() => {})
            throw new Error('The compiler is asynchronous; use evaluate()')
        }
        const id = this.#nextId++
        let outcome: { value: unknown } | { error: unknown } | undefined
        this.#results.set(id, {
            resolve: value => { outcome = { value } },
            reject: error => { outcome = { error } },
        })
        const job: Job = { kind: 'script', id, spent: 0, code, bindings }
        if (isNested) {
            this.#runNested(job)
        } else {
            this.#queue.push(job)
            this.#syncJob = job
            try { this.#run(Infinity) } finally { this.#syncJob = undefined }
        }
        if (this.#queue.includes(job)) {
            this.#queue = this.#queue.filter(other => other !== job)
            this.#results.delete(id)
            throw new Error('The session is busy; use evaluate()')
        }
        this.#schedule()
        const settled = outcome as { value: unknown } | { error: unknown } | undefined
        if (!settled) {
            this.#results.set(id, { resolve() {}, reject() {} })
            throw new Error(this.#waiting && !isNested ? 'The script waits for the host; use evaluate()' : 'The promise did not settle; use evaluate()')
        }
        if ('error' in settled) throw settled.error
        return settled.value
    }

    /** Run a module, and what it imports through `options.modules`. Resolves once it and its imports ran. */
    evaluateModule(source: string | Bytecode, options: { url?: string } & AsyncOptions = {}): Promise<void> {
        const { signal } = options
        return this.#attempt(async () => {
            this.#assertAlive()
            signal?.throwIfAborted()
            const url = options.url ?? (typeof source === 'string' ? `flat-js:main/${this.#nextId++}` : source.name)
            if (this.#hostModules.has(url)) throw new Error(`${url} is a module of the host`)
            const id = this.#nextId++
            const result = this.#outcome(id)
            try {
                const load = async () => this.#modulesOf(0).load(url, '', await this.#compileModule(source, url))
                this.#loadingModules++
                const { root, graph } = await Promise.race([
                    untilAborted(load(), signal),
                    result as Promise<never>,
                ]).finally(() => { this.#loadingModules-- })
                this.#assertAlive()
                const job: Job = { kind: 'link', id, spent: 0, root, graph }
                this.#queue.push(job)
                this.#schedule()
                this.#watchSignal(signal, job, result)
                await result
            } catch (error) {
                this.#results.delete(id)
                if (signal?.aborted && error === signal.reason) throw error
                throw error instanceof SessionError ? error : asGuestError(error)
            }
        })
    }

    #compile(source: string | Bytecode, name = 'script'): Bytecode | Promise<Bytecode> {
        if (typeof source !== 'string') return source
        return this.#compilerFor(source).script(source, name)
    }

    #compileModule(source: string | Bytecode, url: string): Bytecode | Promise<Bytecode> {
        if (typeof source !== 'string') return { ...source, name: url }
        return this.#compilerFor(source).module(source, url)
    }

    #compilerFor(source: string): Compiler {
        const compiler = this.#linkedCompiler ?? this.#options.compiler
        if (!compiler) throw new Error('The session has no compiler and only runs bytecode')
        if (source.length > this.#limits.sourceLength) throw new RangeError('The source is too long')
        return compiler
    }

    #hooksOf(realm: number): ModuleHooks {
        const { modules } = this.#options
        return {
            resolve: (specifier, referrer) => {
                if (this.#hostModules.has(specifier) || this.#hostModules.has(referrer)) return specifier
                return (modules?.resolve ?? resolveUrl)(specifier, referrer)
            },
            load: async (url, type) => {
                const members = this.#hostModules.get(url)
                const isMember = type === 'host' && [...this.#hostModules.values()].some(names => [...names.values()].includes(url))
                if (!members && !isMember) return this.#loadModule(url, type)
                // Its functions belong to the main realm, which a ShadowRealm must not reach
                if (realm !== 0) throw new TypeError(`${url} cannot be imported in a ShadowRealm`)
                if (isMember) return { url, type: 'host', data: new TextEncoder().encode(url) }
                if (type !== '') throw new TypeError(`${url} is a module of the host, and not of the type '${type}'`)
                return facade(url, members!)
            },
        }
    }

    async #loadModule(url: string, type: string): Promise<Bytecode | ValueModule> {
        const { modules } = this.#options
        if (!modules) throw new TypeError(`Cannot load ${url}: the session has no module loader`)
        if (!['', 'json', 'text', 'bytes'].includes(type)) throw new TypeError(`Modules of type '${type}' are not supported`)
        const source = await modules.load(url, type)
        if (source instanceof Uint8Array) {
            if (type !== 'bytes') throw new TypeError(`${url} is bytes, but was not imported with the type 'bytes'`)
            return { url, type, data: source }
        }
        if (type === 'bytes') throw new TypeError(`The loader has to return a Uint8Array for ${url}`)
        if (typeof source !== 'string' || type === '') return this.#compileModule(source, url)
        if (source.length > this.#limits.sourceLength) throw new RangeError('The source is too long')
        if (type === 'json') JSON.parse(source) // for its error message
        return { url, type: type as 'json' | 'text', data: encodeSource(source) }
    }

    #attempt<T>(run: () => Promise<T>): Promise<T> {
        try {
            return run()
        } catch (error) {
            return Promise.reject(error)
        }
    }

    #outcome(id: number): Promise<unknown> {
        return new Promise((resolve, reject) => { this.#results.set(id, { resolve, reject }) })
    }

    #settle(id: number | undefined, ok: boolean, value: unknown) {
        const outcome = id === undefined ? undefined : this.#results.get(id)
        if (outcome) {
            this.#results.delete(id!)
            if (ok) outcome.resolve(value)
            else outcome.reject(value)
        } else if (!ok && id === undefined) {
            this.#reportUnhandled(value as GuestError)
        }
    }

    #reportUnhandled(error: GuestError) {
        const report = this.#options.onUnhandledError ?? (e => console.error(e))
        callHandler(() => report(error))
    }

    // --- Host functions ---

    /** Expose host__<name>(sab). Delivery must dispatch synchronously or throw to release the parcel. */
    injectSharedSender(name: string, recipient: number, send: (parcel: SharedParcel) => void): void {
        if (!Number.isInteger(recipient) || recipient < 1 || recipient > 4096) throw new RangeError('Invalid recipient')
        this.#injectShared(name, () => {
            const { vm, agent } = this.#parallel!
            const id = vm.vm_send_shared(VM, 0, recipient)
            if (id <= 0) throw new TypeError('Cannot send this SharedArrayBuffer to the requested agent')
            try {
                send({ group: agent.group, recipient, id })
            } catch (error) {
                vm.vm_release_shared(id)
                throw error
            }
            if (!this.#dead) this.#reply()
        })
    }

    /** Expose host__<name>() to consume a parcel and construct a guest SharedArrayBuffer. */
    injectSharedReceiver(name: string, receive: () => SharedParcel | undefined): void {
        this.#injectShared(name, () => {
            const { vm, agent } = this.#parallel!
            const parcel = receive()
            if (this.#dead) return
            if (!parcel || parcel.group !== agent.group || parcel.recipient !== agent.agent ||
                !Number.isInteger(parcel.id) || parcel.id <= 0 || parcel.id > 0x7fff_ffff ||
                vm.vm_host_return_shared(VM, parcel.id) !== 0) {
                throw new TypeError('Cannot receive this shared parcel')
            }
        })
    }

    #injectShared(name: string, handler: () => void) {
        if (!this.#parallel) throw new Error('Sharing requires a parallel session')
        for (const [id, saved] of this.#sharedNames) {
            if (saved === name && !this.#sharedCalls.has(id)) {
                this.#sharedCalls.set(id, handler)
                return
            }
        }
        const id = HOST_FUNCTION + 1 + this.#sharedNames.size
        this.#guard(vm => vm.vm_define_host_global(VM, writeText(vm, 'host__' + name), id))
        this.#sharedNames.set(id, name)
        this.#sharedCalls.set(id, handler)
    }

    /**
     * Give the guest `globalThis.host__<name>`. Calls arrive in `onHostCall`. A sync function pauses the guest
     * until the call is answered. A deferred one returns a promise at once.
     *
     * Setup code should take the function and delete the global before untrusted code runs.
     */
    injectHostFunction(name: string, options: HostFunctionOptions = {}): void {
        this.#assertAlive()
        this.#send(['inject', name, options.deferred ?? false])
    }

    /**
     * Let modules import host functions, as in `import { fetch } from 'host:net'`. Nothing becomes global, but every
     * module of the session can import them. The calls of `fetch` arrive with the name `host:net/fetch`.
     */
    injectHostModule(url: string, functions: Record<string, HostFunctionOptions>): void {
        this.#assertAlive()
        if (this.#hostModules.has(url) || this.#modulesOf(0).records.has(`:${url}`)) throw new Error(`There is already a module ${url}`)
        this.#hostModules.set(url, new Map(Object.keys(functions).map(name => [name, `${url}/${name}`])))
        for (const [name, { deferred = false }] of Object.entries(functions)) this.#send(['inject', `${url}/${name}`, deferred, name])
    }

    onHostCall(handler: (call: HostCall) => void): void {
        this.#onHostCall = handler
    }

    /** Return a value from a sync host function, or resolve the promise of a deferred one. Ignored if the session is over. */
    resolveHostCall(callId: number, result?: unknown): void {
        this.#answer(callId, true, result)
    }

    /** Throw an error from a sync host function, or reject the promise of a deferred one. */
    rejectHostCall(callId: number, error: unknown): void {
        this.#answer(callId, false, error)
    }

    /** Calls that the host has not answered */
    get pendingHostCalls(): HostCall[] {
        return [...this.#calls].map(([callId, { name, args, deferred }]) =>
            ({ callId, name, args: decode(args) as unknown[], deferred }))
    }

    #answer(callId: number, ok: boolean, value: unknown) {
        // The host may be busy with a call when the session ends
        if (this.#dead) return
        const call = this.#calls.get(callId)
        if (!call) throw new Error(`There is no pending host call ${callId}`)
        if (!call.deferred && !(this.#waiting?.kind === 'call' && this.#waiting.callId === callId)) {
            throw new Error(`The host call ${callId} cannot be answered while evaluateSync runs inside of it`)
        }
        const encoded = encode(value)
        this.#calls.delete(callId)
        if (call.deferred) {
            this.#send(['settle', callId, ok, encoded.node], encoded.bytes)
        } else {
            this.#waiting = undefined
            this.#reply([ok, encoded.node], encoded.bytes)
            this.#schedule()
        }
    }

    /** Answer the message that the VM is paused for. */
    #reply(answer?: Encoded, bytes: Uint8Array[] = []) {
        this.#guard(vm => {
            if (answer === undefined) vm.vm_host_return_bits(VM, UNDEFINED)
            else vm.vm_host_return_string(VM, writeMessage(vm, JSON.stringify(answer), bytes))
        })
    }

    #send(message: Encoded[], bytes: Uint8Array[] = []) {
        this.#queue.push({ kind: 'message', text: JSON.stringify(message), bytes, spent: 0 })
        this.#schedule()
    }

    #receiveCall(vm: VmExports) {
        if (this.#parallel) {
            const id = vm.vm_host_call_id(VM)
            const handler = this.#sharedCalls.get(id)
            if (!handler && this.#sharedNames.has(id)) {
                return this.#throwIntoCall(vm, 'TypeError', 'The host has not rebound ' + this.#sharedNames.get(id))
            }
            if (handler) {
                try { handler() } catch (error) {
                    if (this.#dead) return
                    if (error instanceof WebAssembly.RuntimeError) throw error
                    this.#throwIntoCall(vm, 'TypeError', error instanceof Error ? error.message : String(error))
                }
                return
            }
        }
        const length = vm.vm_host_call_arg_string(VM, 0)
        let total = length
        const text = total > this.#limits.messageBytes ? '' : readText(vm, length)
        const bytes: Uint8Array[] = []
        for (let i = 1; i < vm.vm_host_call_argc(VM) && total <= this.#limits.messageBytes; i++) {
            const size = vm.vm_host_call_arg_bytes(VM, i)
            total += size
            if (total <= this.#limits.messageBytes) bytes.push(readIo(vm, size))
        }
        if (total > this.#limits.messageBytes) {
            const { name: errorName, message: text } = tooLong()
            return this.#throwIntoCall(vm, errorName, text)
        }
        const message = JSON.parse(text) as any[]
        switch (message[0]) {
            case 'call': {
                const [, name, callId, deferred, node] = message
                const args = { node, bytes }
                if (deferred) {
                    if (this.#isFull()) return
                    this.#reply()
                } else {
                    this.#waiting = { kind: 'call', callId }
                }
                this.#calls.set(callId, { name, args, deferred })
                try {
                    if (!this.#onHostCall) throw new Error(`The host does not handle calls of ${name}`)
                    this.#onHostCall({ name, callId, deferred, args: decode(args) as unknown[] })
                } catch (error) {
                    if (this.#dead) return
                    if (this.#calls.has(callId)) this.#answer(callId, false, error instanceof Error ? error : new Error(String(error)))
                }
                return
            }
            case 'settled': {
                const [, id, ok, value] = message
                this.#reply()
                if (!this.#results.has(id)) return
                if (ok === undefined) this.#settle(id, false, tooLong())
                else if (value === undefined) this.#settle(id, false, indescribable())
                else this.#settle(id, ok, (ok ? decode : decodeThrown)({ node: value, bytes }))
                return
            }
            case 'console': {
                const [, level, args] = message
                this.#reply()
                const values = decode({ node: args, bytes }) as unknown[]
                const print = this.#options.onConsole ?? ((l, v) => console[l](...v))
                callHandler(() => print(level, values))
                return
            }
            case 'timer': {
                const [, id, ms, repeat] = message
                if (this.#isFull()) return
                this.#reply()
                this.#startTimer(id, ms, repeat ? ms : undefined)
                return
            }
            case 'clear':
                this.#reply()
                this.#stopTimer(message[1])
                return
            case 'import': {
                const [, id, specifier, type, referrer, realm] = message
                if (this.#isFull()) return
                this.#reply()
                this.#import(id, specifier, type, referrer, realm)
                return
            }
            case 'random': {
                const length = Math.min(Number(message[1]) || 0, 65536)
                const random = (this.#options.randomBytes ?? (n => crypto.getRandomValues(new Uint8Array(n))))(length)
                const { node, bytes } = encode(Uint8Array.from(random))
                this.#reply([true, node], bytes)
                return
            }
            case 'url':
                this.#reply([true, urlParts(() => new URL(message[1], message[2]))])
                return
            case 'url-set':
                this.#reply([true, urlParts(() => {
                    const url = new URL(message[1])
                    ;(url as any)[message[2]] = message[3]
                    return url
                })])
                return
            default:
                this.#reply()
        }
    }

    #throwIntoCall(vm: VmExports, errorName: string, text: string) {
        const [name, message] = [errorName, text].map(s => new TextEncoder().encode(s))
        const bytes = new Uint8Array(name.length + message.length)
        bytes.set(name)
        bytes.set(message, name.length)
        const at = vm.vm_io_buf_alloc(VM, bytes.length)
        new Uint8Array(vm.memory.buffer, at, bytes.length).set(bytes)
        const status = vm.vm_host_throw(VM, name.length, message.length)
        if (status !== VmStatus.Yielded) this.#status = status
    }

    /** Whether the guest has too many things pending. If so, its message was answered with an error. */
    #isFull(): boolean {
        const pending = this.#timers.size + this.#imports.size + this.#calls.size
        if (pending < this.#limits.pending) return false
        this.#reply([false, encode(new RangeError('Too many timers and host calls are pending')).node])
        return true
    }

    #startTimer(id: number, ms: number, every?: number) {
        const fire = () => {
            const timer = this.#timers.get(id)!
            if (every === undefined) {
                this.#timers.delete(id)
            } else {
                timer.due = Date.now() + every
                timer.handle = setTimeout(fire, every)
            }
            // An interval that is slower than its period skips turns
            const text = JSON.stringify(['fire', id])
            if (!this.#queue.some(job => job.kind === 'message' && job.text === text)) this.#send(['fire', id])
        }
        this.#timers.set(id, { handle: setTimeout(fire, ms), due: Date.now() + ms, every })
    }

    #stopTimer(id: number) {
        const timer = this.#timers.get(id)
        if (!timer) return
        clearTimeout(timer.handle)
        this.#timers.delete(id)
    }

    #modulesOf(realm: number): ModuleRegistry {
        return this.#modules[realm] ??= new ModuleRegistry(this.#hooksOf(realm))
    }

    #import(id: number, specifier: string, type: string, referrer: string, realm: number) {
        this.#imports.set(id, [specifier, type, referrer, realm])
        const load = async () => {
            const modules = this.#modulesOf(realm)
            return modules.load(modules.hooks.resolve(specifier, referrer), type)
        }
        load().then(({ root, graph }) => {
            if (this.#dead) return
            this.#queue.push({ kind: 'link', spent: 0, root, graph, importId: id, realm })
            this.#schedule()
        }, error => {
            if (this.#dead) return
            this.#imports.delete(id)
            this.#send(['settle', id, false, encode(error instanceof Error ? error : new Error(String(error))).node])
        })
    }

    // --- The loop ---

    #assertAlive(): VmExports {
        if (this.#dead) throw this.#dead
        return this.#vm!
    }

    /** Run something in the VM. If the VM crashes or exceeds a limit, the session ends. */
    #guard<T>(run: (vm: VmExports) => T): T {
        const vm = this.#assertAlive()
        try {
            return run(vm)
        } catch (error) {
            if (this.#dead) throw this.#dead
            // The engine throws a RangeError if the native stack overflows
            if (error instanceof WebAssembly.RuntimeError || error instanceof RangeError) {
                // Never re-enter a trapped worker for teardown. It may still own a shared lock.
                this.#parallel?.close(true)
                if (vm.vm_allocation_failed()) this.#end('memory', 'The script used too much memory')
                if (vm.vm_work_exceeded()) this.#end('work', 'A single operation did too much work')
                this.#end('crash', `The VM crashed: ${error.message}`)
            }
            throw error
        }
    }

    #end(code: SessionErrorCode, message: string): never {
        this.#stop(new SessionError(code, message))
        throw this.#dead
    }

    #stop(error: SessionError) {
        this.#chargePark()
        this.#dead = error
        this.#parallel?.close(error.code === 'crash')
        this.#parallel = undefined
        this.#sharedCalls.clear()
        this.#vm = undefined
        for (const id of [...this.#timers.keys()]) this.#stopTimer(id)
        this.#queue = []
        this.#current = undefined
        this.#calls.clear()
        this.#imports.clear()
        const outcomes = [...this.#results.values(), ...this.#idleWaiters]
        this.#results.clear()
        this.#idleWaiters = []
        for (const outcome of outcomes) outcome.reject(error)
    }

    /** End the session and free its memory. Evaluations that have not finished fail. */
    close(): void {
        if (!this.#dead) this.#stop(new SessionError('closed', 'The session was closed'))
    }

    get closed(): boolean {
        return this.#dead !== undefined
    }

    /** Milliseconds that the session ran so far, as counted by `totalMs` */
    get timeUsed(): number {
        return this.#spent + (this.#parkStart === undefined ? 0 : performance.now() - this.#parkStart)
    }

    /** Memory in use in bytes */
    get memoryUsed(): number {
        return this.#assertAlive().vm_memory_used()
    }

    /** Resolves when nothing runs, and no host call, import or timer is pending. */
    idle(): Promise<void> {
        return new Promise<void>((resolve, reject) => {
            if (this.#dead) return reject(this.#dead)
            this.#idleWaiters.push({ resolve: () => resolve(), reject })
            this.#checkIdle()
        })
    }

    #checkIdle() {
        if (this.#current || this.#queue.length || this.#calls.size || this.#imports.size || this.#timers.size) return
        const waiters = this.#idleWaiters
        this.#idleWaiters = []
        for (const waiter of waiters) waiter.resolve(undefined)
    }

    #schedule() {
        if (this.#pumping || this.#dead) return
        this.#pumping = true
        void (async () => {
            await Promise.resolve()
            try {
                while (!this.#dead && this.#run(TURN_MS) === 'more') await nextTurn()
            } catch (error) {
                // Whoever waits for a result has been told. Anything else is an error of a handler of the host.
                if (error !== this.#dead) throw error
            } finally {
                this.#pumping = false
                if (!this.#dead) this.#checkIdle()
            }
        })()
    }

    #run(budgetMs: number): 'idle' | 'blocked' | 'more' {
        if (this.#running) return 'blocked'
        this.#running = true
        const end = performance.now() + budgetMs
        try {
            while (!this.#dead) {
                this.#parallel?.checkpoint()
                if (this.#waiting || this.#parked) return 'blocked'
                if (!this.#current) {
                    const next = this.#queue[0]
                    if (!next) return 'idle'
                    // Its source is still being compiled
                    if (next.kind === 'script' && !next.code) return 'blocked'
                    this.#queue.shift()
                    this.#begin(next)
                    continue
                }
                this.#handle(this.#status ?? this.#slice(this.#current))
                if (performance.now() >= end) return 'more'
            }
            return 'idle'
        } catch (error) {
            // For evaluateSync the limit that ended the session is in the outcome
            if (error === this.#dead) return 'idle'
            throw error
        } finally {
            this.#running = false
        }
    }

    /** Run a script while the current job waits for a sync host call. */
    #runNested(job: Job) {
        const outer = this.#current!
        const [stage, waiting, running] = [this.#stage, this.#waiting, this.#running]
        this.#guard(vm => { if (vm.vm_enter_nested(VM) !== 0) throw new Error('The VM is not ready') })
        // One time limit is for all of them together
        job.spent = outer.spent
        this.#current = this.#waiting = undefined
        this.#running = true
        this.#nesting++
        try {
            this.#begin(job)
            // The promise jobs are left to the outer code
            while (!this.#dead && this.#current && this.#stage !== 'drain') {
                this.#parallel?.checkpoint()
                const paused = this.#waiting as Waiting | undefined
                if (paused?.kind === 'call') {
                    const { name } = this.#calls.get(paused.callId)!
                    this.#answer(paused.callId, false, new Error(`The host has to answer ${name} right away, because it called this code synchronously`))
                } else {
                    this.#handle(this.#status ?? this.#slice(job))
                }
            }
        } catch (error) {
            // The limit that ended the session is in the outcome
            if (error !== this.#dead) throw error
        } finally {
            this.#nesting--
            this.#running = running
            if (!this.#dead) {
                this.#guard(vm => vm.vm_leave_nested(VM))
                outer.spent = job.spent
                this.#current = outer
                this.#stage = stage
                this.#waiting = waiting
                this.#status = undefined
            }
        }
    }

    #begin(job: Job) {
        // Also stops jobs that are too short to be interrupted
        this.#checkTotal()
        this.#stage = 'main'
        this.#guard(vm => {
            if (job.kind === 'link') {
                let id: number
                try {
                    const realm = job.realm ?? 0
                    const previous = vm.vm_switch_realm(VM, realm)
                    try {
                        id = this.#modulesOf(realm).instantiate(vm, job.root, job.graph)
                    } finally {
                        vm.vm_switch_realm(VM, previous)
                    }
                } catch (error) {
                    if (error instanceof WebAssembly.RuntimeError) throw error
                    if (job.importId === undefined) return this.#settle(job.id, false, asGuestError(error))
                    this.#imports.delete(job.importId)
                    return this.#dispatch(vm, job, ['settle', job.importId, false, encode(error).node])
                }
                if (job.importId === undefined) return this.#dispatch(vm, job, ['module', id])
                this.#imports.delete(job.importId)
                return this.#dispatch(vm, job, ['settle', job.importId, true, id])
            }
            if (job.kind === 'message') {
                if (job.text === '["fire",-1]') {
                    vm.vm_expire_waits(VM, this.#parallel ? this.#waitClock() : vm.vm_wait_deadline(VM))
                }
                return this.#dispatch(vm, job, job)
            }
            if (!job.bindings) return this.#start(vm, job, job.code!)
            this.#stage = 'bindings'
            this.#dispatch(vm, job, job.bindings)
        })
    }

    /** Start a script. In the stage 'bindings' the VM has just made its private constants. */
    #start(vm: VmExports, job: Job, code: Bytecode) {
        const { words } = code
        writeWords(vm, Program.Extra, words)
        const status = this.#stage === 'bindings' ? vm.vm_prepare_private(VM, words.length) : vm.vm_prepare_extra(VM, words.length)
        if (status !== 0) {
            this.#current = undefined
            return this.#settle(job.id, false, new GuestError('Error', 'This is not valid bytecode', ''))
        }
        this.#stage = 'main'
        describeProgram(vm, vm.vm_current_prog_id(VM), code)
        this.#current = job
    }

    #dispatch(vm: VmExports, job: Job, message: Message | Encoded[]) {
        const { text, bytes } = Array.isArray(message) ? { text: JSON.stringify(message), bytes: [] } : message
        if (vm.vm_call_dispatcher(VM, writeMessage(vm, text, bytes)) !== 0) throw new Error('The VM is not ready')
        this.#current = job
    }

    #slice(job: Job): number {
        return this.#guard(vm => {
            if (this.#parallel) {
                this.#parallel.beat()
                if (this.#parallel.vm.vm_arena_cancelled()) this.#end('aborted', 'The parallel agent was cancelled')
            }
            const start = performance.now()
            const status = this.#stage === 'drain' ? vm.vm_drain_microtasks(VM, FUEL) : vm.vm_step(VM, FUEL)
            const spent = performance.now() - start
            job.spent += spent
            this.#spent += spent
            if (status !== VmStatus.Done) {
                if (job.spent > this.#limits.timeMs) this.#end('time', 'The script ran too long')
                this.#checkTotal()
            }
            return status
        })
    }

    #checkTotal() {
        if (this.#spent > this.#limits.totalMs) this.#end('time', 'The session ran too long')
    }

    #handle(status: number) {
        this.#status = undefined
        const job = this.#current!
        this.#guard(vm => {
            switch (status) {
                case VmStatus.Yielded:
                case VmStatus.DebuggerPause:
                    return
                case VmStatus.TimeRequest:
                    vm.vm_host_return_f64(VM, this.#parallel && vm.vm_host_call_argc(VM) ? this.#waitClock() : (this.#options.now ?? Date.now)())
                    return
                case VmStatus.Waiting:
                    return this.#park(job)
                case VmStatus.HostCall:
                    return this.#receiveCall(vm)
                case VmStatus.CompileRequest:
                    return this.#compileEval(vm)
                case VmStatus.Done:
                    return this.#finishStage(vm, job)
                case VmStatus.Thrown:
                    // Describing the error may itself fail
                    if (this.#stage === 'error' || this.#stage === 'rejection') {
                        return this.#finishError(indescribable())
                    }
                    this.#stage = this.#stage === 'drain' ? 'rejection' : 'error'
                    return this.#dispatch(vm, job, ['error'])
            }
            const reason = readText(vm, vm.vm_format_vm_error(VM))
            if (reason.includes('Work')) this.#end('work', 'A single operation did too much work')
            if (reason.includes('Memory')) this.#end('memory', 'The script used too much memory')
            this.#end('crash', `The VM failed: ${reason}`)
        })
    }

    #finishStage(vm: VmExports, job: Job) {
        switch (this.#stage) {
            case 'bindings':
                if (job.kind === 'script') this.#start(vm, job, job.code!)
                return
            case 'main':
                if (job.id !== undefined) {
                    this.#stage = 'result'
                    this.#dispatch(vm, job, ['result', job.id])
                } else {
                    this.#stage = 'drain'
                }
                return
            case 'result': {
                const node = this.#readMessage(vm)
                // A promise is reported by a message once it settles
                if (node === undefined) this.#settle(job.id, false, tooLong())
                else if (!(Array.isArray(node) && node[0] === 'p')) this.#settle(job.id, true, decode({ node, bytes: [] }))
                this.#stage = 'drain'
                return
            }
            case 'error':
            case 'rejection': {
                const node = this.#readMessage(vm)
                return this.#finishError(node === undefined ? new GuestError('Error', 'The error is too long for the host', '') : decodeThrown({ node, bytes: [] }))
            }
            case 'drain':
                if (vm.vm_take_rejection(VM)) {
                    this.#stage = 'rejection'
                    this.#dispatch(vm, job, ['error'])
                } else {
                    this.#current = undefined
                    this.#watchWaits(vm)
                }
        }
    }

    #cancelParallel() {
        if (!this.#dead) this.#stop(new SessionError('aborted', 'The parallel agent was cancelled'))
    }

    #waitClock() {
        return performance.now() + this.#waitOffset
    }

    #chargePark() {
        if (this.#parkStart === undefined) return
        const duration = performance.now() - this.#parkStart
        this.#parkStart = undefined
        this.#spent += duration
        if (this.#current) this.#current.spent += duration
    }

    /** Suspend only this agent. Asynchronous evaluations keep the worker event loop responsive to cancellation. */
    #park(job: Job) {
        const runtime = this.#parallel!
        const { vm, words, agent } = runtime
        const address = vm.vm_sync_address()
        if (address < 0) this.#end('crash', 'Missing synchronous waiter')
        const start = performance.now()
        const left = Math.min(this.#limits.timeMs - job.spent, this.#limits.totalMs - this.#spent)
        const syncDeadline = vm.vm_sync_deadline()
        const blocking = job === this.#syncJob || this.#nesting > 0
        const timeout = Math.max(0, Math.min(syncDeadline - this.#waitClock(), left, blocking ? agent.heartbeatMs : Infinity))
        this.#parkStart = start
        const resume = () => {
            const now = performance.now()
            this.#chargePark()
            if (this.#dead) return
            this.#parked = false
            if (vm.vm_arena_cancelled()) return this.#cancelParallel()
            if (now - start >= left) return this.#stop(new SessionError('time', 'The script ran too long'))
            this.#guard(() => vm.vm_expire_sync_wait(now + this.#waitOffset))
            this.#schedule()
        }
        if (blocking) {
            Atomics.wait(words, address / 4, 1, timeout)
        } else {
            const result = Atomics.waitAsync(words, address / 4, 1, timeout)
            if (result.async) {
                this.#parked = true
                void result.value.then(resume)
                return
            }
        }
        resume()
    }

    /** Come back when a promise of `Atomics.waitAsync` times out */
    #watchWaits(vm: VmExports) {
        this.#parallel?.watch(() => {
            if (this.#dead) return
            if (this.#parallel!.vm.vm_arena_cancelled()) return this.#cancelParallel()
            const text = JSON.stringify(['fire', WAIT_TIMER])
            if (!this.#queue.some(job => job.kind === 'message' && job.text === text)) this.#send(['fire', WAIT_TIMER])
        })
        const deadline = vm.vm_wait_deadline(VM)
        this.#stopTimer(WAIT_TIMER)
        if (deadline < 0 || deadline === Infinity) return
        const left = Math.max(0, deadline - (this.#parallel ? this.#waitClock() : (this.#options.now ?? Date.now)()))
        if (left <= LONGEST_TIMEOUT) {
            this.#startTimer(WAIT_TIMER, left)
        } else {
            // Look again when the host can count the rest
            this.#timers.set(WAIT_TIMER, { handle: setTimeout(() => this.#guard(vm => this.#watchWaits(vm)), LONGEST_TIMEOUT), due: Date.now() + left })
        }
    }

    #finishError(error: GuestError) {
        const { id } = this.#current!
        const isRejection = this.#stage === 'rejection'
        this.#stage = 'drain'
        this.#settle(isRejection ? undefined : id, false, error)
    }

    /** The JSON that the dispatcher returned, or undefined if it is too long */
    #readMessage(vm: VmExports): Encoded | undefined {
        const length = vm.vm_format_result(VM)
        return length > this.#limits.messageBytes ? undefined : JSON.parse(readText(vm, length))
    }

    #compileEval(vm: VmExports) {
        const source = readSource(vm, vm.vm_compile_source(VM))
        const flags = vm.vm_compile_flags(VM)
        const fail = (vm: VmExports, error: unknown) => {
            const status = vm.vm_compile_fail(VM, writeText(vm, error instanceof Error ? error.message : String(error)))
            if (status !== VmStatus.Yielded) this.#status = status
        }
        const finish = (vm: VmExports, code: Bytecode) => {
            writeWords(vm, Program.Eval, code.words)
            if (vm.vm_compile_finish(VM, code.words.length) !== 0) return fail(vm, new Error('This is not valid bytecode'))
            describeProgram(vm, vm.vm_current_prog_id(VM), code)
        }
        try {
            if (this.#options.allowEval === false) throw new Error('The host does not allow code generation from strings')
            const compiler = this.#compilerFor(source)
            const privateNames = findPrivateNames(source).filter(name => vm.vm_has_private_name(VM, writeText(vm, name)) !== 0)
            const code = compiler.eval(source, { flags, privateNames, bodyStart: vm.vm_compile_body_start(VM) })
            if (!isPromise(code)) return finish(vm, code)
            if (this.#nesting > 0) {
                code.catch(() => {})
                throw new Error('The compiler is asynchronous; eval does not work inside of a sync host call')
            }
            this.#waiting = { kind: 'compile' }
            const go = (next: () => void) => {
                if (this.#dead) return
                this.#waiting = undefined
                try { next() } catch (error) { if (error !== this.#dead) throw error }
                this.#schedule()
            }
            code.then(
                done => go(() => this.#guard(vm => finish(vm, done))),
                error => go(() => this.#guard(vm => fail(vm, error))),
            )
        } catch (error) {
            if (error instanceof WebAssembly.RuntimeError) throw error
            fail(vm, error)
        }
    }

    // --- Snapshots ---

    /**
     * Save the whole session, also while it waits for the host. It cannot be saved from inside a handler, or while
     * scripts that did not start yet are queued.
     *
     * A snapshot normally only works with the same build of the VM. A `portable` one also works with others that still have
     * everything that it uses, and is smaller, but takes longer to make and to restore. If it does not fit, restoring throws an
     * error that says why, before any code runs.
     */
    snapshot({ portable = false }: { portable?: boolean } = {}): Uint8Array {
        const vm = this.#assertAlive()
        if (this.#parallel) throw new Error('Parallel sessions cannot be snapshotted')
        if (this.#running) throw new Error('The session is running')
        if (this.#stage === 'bindings' && this.#current) throw new Error('The session still has scripts to run')
        const messages = this.#queue.flatMap(job => {
            // It is still among the imports, and will be loaded again
            if (job.kind === 'link' && job.importId !== undefined) return []
            if (job.kind !== 'message') throw new Error('The session still has scripts to run')
            return { id: job.id, text: job.text, bytes: job.bytes.map(bytesToText) }
        })
        const state = this.#saveState(messages)
        const { wasm } = this.#options
        const extra = JSON.stringify(state)
        if (!portable) return saveImage(wasm, vm, extra, kernelId())
        return savePortable(wasm, vm, !this.#current && this.#nesting === 0, extra, () => boot(wasm))
    }

    #checkpoint(): GroupState {
        if (this.#nesting || this.#loadingModules || this.#queue.some(job => job.kind === 'script' && !job.code)) {
            throw new Error('A nested host call, compilation or module load is still in progress')
        }
        const state = this.#saveState([])
        const parked = this.timeUsed - this.#spent
        if (state.current) state.current.spent += parked
        state.spent += parked
        return {
            kernel: kernelId(), state, shared: [...this.#sharedNames], limits: this.#limits, status: this.#status,
            queue: this.#queue, waitClock: this.#waitClock(), allowEval: this.#options.allowEval !== false,
            binding: this.#stage === 'bindings' ? this.#current : undefined,
        }
    }

    #saveState(messages: SavedState['messages']): SavedState {
        return {
            version: STATE_VERSION,
            calls: [...this.#calls].map(([id, { args, ...call }]) => [id, { ...call, args: args.node, bytes: args.bytes.map(bytesToText) }]),
            timers: [...this.#timers].map(([id, { due, every }]) => [id, { left: Math.max(0, due - Date.now()), every }]),
            imports: [...this.#imports],
            records: Array.from(this.#modules, modules => [...modules?.records.values() ?? []]),
            hostModules: [...this.#hostModules].map(([url, members]) => [url, [...members]]),
            results: [...this.#results.keys()],
            nextId: this.#nextId,
            messages,
            spent: this.#spent,
            current: this.#current && { id: this.#current.id, spent: this.#current.spent },
            stage: this.#stage,
            waiting: this.#status === VmStatus.CompileRequest ? { kind: 'compile' } : this.#waiting,
        }
    }
}

function load(module: WebAssembly.Module, image: Uint8Array): { vm: VmExports; state: SavedState } {
    if (isPortable(image)) {
        const vm = boot(module)
        return { vm, state: readState(loadPortable(vm, image)) }
    }
    const { vm, extra } = loadImage(module, image, kernelId())
    return { vm, state: readState(extra) }
}

function readState(text: string): SavedState {
    try {
        return JSON.parse(text)
    } catch {
        throw damaged()
    }
}

let kernelHash: number | undefined
/** The kernel is in the image, and the host has to speak its language. */
export function kernelId(): number {
    return kernelHash ??= checksum(Uint32Array.from(prelude.words))[0]
}

/** The memory of a session that ran nothing yet. All sessions of a module start from a copy. */
const booted = new WeakMap<WebAssembly.Module, Prepared>()

export function boot(module: WebAssembly.Module, fresh?: VmExports): VmExports {
    const known = !fresh && booted.get(module)
    if (known) return instantiateFrom(module, known)
    // This path remembers the image after installing the bridge.
    const vm = fresh ?? instantiate(module, false)
    vm.vm_define_host_global(VM, writeText(vm, '__flatjs_host'), HOST_FUNCTION)
    vm.vm_define_htmldda_marker(VM, writeText(vm, '__flatjs_mark_htmldda'))
    vm.vm_define_unchecked_proxy(VM, writeText(vm, '__flatjs_unchecked_proxy'))
    vm.vm_define_text_tools(VM, writeText(vm, '__flatjs_text'))
    const words = Float64Array.from(prelude.words)
    for (const i of prelude.negativeZeros) words[i] = -0
    writeWords(vm, Program.Extra, words)
    let status: number = vm.vm_prepare_extra(VM, prelude.words.length)
    if (status === VmStatus.Done) {
        do status = vm.vm_step(VM, FUEL)
        while (status === VmStatus.Yielded)
    }
    if (status !== VmStatus.Done || vm.vm_install_bridge(VM) !== 0) {
        const reason = status === VmStatus.Thrown ? readText(vm, vm.vm_format_error(VM)) : `status ${status}`
        throw new Error(`The prelude failed: ${reason}`)
    }
    vm.vm_track_errors(VM, 1)
    vm.vm_compact(VM)
    vm.vm_mark_boot(VM)
    if (!fresh) booted.set(module, prepare(module, vm))
    return vm
}

/** An error in a handler is a bug of the host. It must not stop the session half way. */
function callHandler(run: () => void) {
    try {
        run()
    } catch (error) {
        queueMicrotask(() => { throw error })
    }
}

function bindingsOf({ args, privileged = false }: EvaluateOptions): Message | undefined {
    if (!args && !privileged) return undefined
    const { node, bytes } = encode(args ?? [])
    return { text: JSON.stringify(['bind', privileged, node]), bytes }
}

/** For anything that exceeds `messageBytes` */
const tooLong = () => new GuestError('RangeError', 'The message to the host is too long', '')
const indescribable = () => new GuestError('Error', 'The guest threw something that cannot be described', '')

function isPromise<T>(value: T | Promise<T>): value is Promise<T> {
    return value instanceof Promise
}

async function untilAborted<T>(work: Promise<T>, signal: AbortSignal | undefined): Promise<T> {
    if (!signal) return work
    let abort!: () => void
    const aborted = new Promise<never>((_, reject) => { abort = () => reject(signal.reason) })
    signal.addEventListener('abort', abort)
    try {
        return await Promise.race([work, aborted])
    } finally {
        signal.removeEventListener('abort', abort)
    }
}

/** Compile and link errors of the host reach the caller like errors that the guest threw. */
function asGuestError(error: unknown): GuestError {
    if (error instanceof GuestError) return error
    if (error instanceof Error) return new GuestError(error.name, error.message, '', undefined, error.cause)
    return new GuestError('Error', String(error), '', error)
}

function resolveUrl(specifier: string, referrer: string): string {
    if (/^\.{0,2}\//.test(specifier)) return new URL(specifier, referrer).href
    return URL.canParse(specifier) ? new URL(specifier).href : specifier
}

function urlParts(make: () => URL): Encoded {
    let url: URL
    try {
        url = make()
    } catch {
        return null
    }
    const { href, origin, protocol, username, password, host, hostname, port, pathname, search, hash } = url
    return encode({ href, origin, protocol, username, password, host, hostname, port, pathname, search, hash }).node
}
