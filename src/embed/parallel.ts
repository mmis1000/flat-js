import { VM, type VmExports } from './image'

/** Structured-clone this with the module. Only trusted host workers may see the arena. */
export interface ParallelAgent {
    readonly memory: WebAssembly.Memory
    readonly group: string
    readonly agent: number
    readonly canBlock: boolean
    readonly heartbeatMs: number
}

/** A single-use reference to a guest allocation, addressed to one agent. */
export interface SharedParcel {
    readonly group: string
    readonly recipient: number
    readonly id: number
}

export interface ParallelOptions {
    /** Physical pages of 64 KiB, including two pages of metadata. Default 256. */
    pages?: number
    /** Fail the group if a worker stops reporting progress. Default 30 seconds. */
    watchdogMs?: number
    onFailure?: (reason: Error) => void
}

/** Common subset of dedicated browser Workers and node:worker_threads Workers. */
type WorkerHost = { terminate(): unknown }
type Member = {
    worker: WorkerHost
    detach(): void
    progress: number
    last: number
}

export interface ParallelExports extends VmExports {
    vm_arena_init(group: number): number
    vm_arena_attach(group: number, agent: number): number
    vm_arena_cancel(agent: number): number
    vm_arena_cancel_unattached(agent: number): number
    vm_arena_cancelled(): number
    vm_arena_stats(): bigint
    vm_heartbeat(agent: number): number
    vm_beat(): void
    vm_free(vm: number): void
    vm_set_can_block(vm: number, enabled: number): void
    vm_wait_address(vm: number, index: number): number
    vm_wait_key(index: number): bigint
    vm_sync_address(): number
    vm_sync_deadline(): number
    vm_expire_sync_wait(now: number): number
    vm_send_shared(vm: number, index: number, recipient: number): number
    vm_host_return_shared(vm: number, parcel: number): number
    vm_release_shared(parcel: number): void
    vm_try_release_shared(parcel: number): number
}

function groupId(group: string) {
    return Number.parseInt(group.slice(0, 8), 16)
}

function instance(wasm: WebAssembly.Module, shared: WebAssembly.Memory): ParallelExports {
    const pages = WebAssembly.Module.customSections(wasm, 'flat-js-pages')
    if (pages.length !== 1 || pages[0].byteLength !== 4) throw new TypeError('Expected the parallel flat-js Wasm module')
    const memory = new WebAssembly.Memory({ initial: new DataView(pages[0]).getUint32(0, true) })
    return new WebAssembly.Instance(wasm, { env: { memory, shared } }).exports as unknown as ParallelExports
}

function checkSupport() {
    if (typeof SharedArrayBuffer === 'undefined' || globalThis.crossOriginIsolated === false) {
        throw new Error('Sharing WebAssembly memory requires cross-origin isolation in browsers')
    }
    if (typeof Atomics.waitAsync !== 'function') throw new Error('Parallel sessions require Atomics.waitAsync')
}

/** Owns one fixed arena and supervises its workers. Create this on the coordinator thread. */
export class ParallelGroup {
    readonly #wasm: WebAssembly.Module
    readonly #memory: WebAssembly.Memory
    readonly #group = crypto.randomUUID()
    readonly #vm: ParallelExports
    readonly #members = new Map<number, Member>()
    readonly #heartbeatMs: number
    readonly #timer: ReturnType<typeof setInterval>
    readonly #fail?: (reason: Error) => void
    #next = 1
    #closed = false
    #failure?: Error

    constructor(wasm: WebAssembly.Module, { pages = 256, watchdogMs = 30000, onFailure }: ParallelOptions = {}) {
        checkSupport()
        if (!Number.isInteger(pages) || pages < 3 || pages > 65535) throw new RangeError('Expected 3 to 65535 shared memory pages')
        if (!Number.isFinite(watchdogMs) || watchdogMs < 100) throw new RangeError('Expected a watchdog interval of at least 100 ms')
        this.#wasm = wasm
        this.#memory = new WebAssembly.Memory({ initial: pages, maximum: pages, shared: true })
        this.#vm = instance(wasm, this.#memory)
        if (!this.#vm.vm_arena_init(groupId(this.#group))) throw new Error('Could not initialize shared memory')
        this.#fail = onFailure
        this.#heartbeatMs = Math.min(1000, Math.floor(watchdogMs / 4))
        this.#timer = setInterval(() => {
            for (const [id, member] of this.#members) {
                const state = this.#vm.vm_heartbeat(id)
                if (state === 3) {
                    this.#remove(id)
                } else if (state !== member.progress) {
                    member.progress = state
                    member.last = performance.now()
                } else if (performance.now() - member.last >= watchdogMs) {
                    this.#failed(id, 'stopped reporting progress')
                    return
                }
            }
        }, this.#heartbeatMs)
        unref(this.#timer)
    }

    /** Send the returned options to the worker with postMessage. */
    add(worker: WorkerHost, { canBlock = true, signal }: { canBlock?: boolean; signal?: AbortSignal } = {}): { wasm: WebAssembly.Module; parallel: ParallelAgent } {
        this.#open()
        this.#reap()
        signal?.throwIfAborted()
        if (this.#next > 4096) throw new RangeError('The group has issued all 4096 agent IDs')
        for (const m of this.#members.values()) if (m.worker === worker) throw new Error('Worker already registered')
        const agent = this.#next++
        const exit = () => {
            if (this.#vm.vm_heartbeat(agent) === 3) this.#remove(agent)
            else this.#failed(agent, 'exited without closing its session')
        }
        const error = () => this.#failed(agent, 'reported an error')
        const abort = () => { void this.cancel(agent) }
        const node = worker as import('node:worker_threads').Worker
        const browser = worker as Worker
        if (typeof node.once === 'function') node.once('exit', exit).once('error', error)
        else browser.addEventListener('error', error)
        signal?.addEventListener('abort', abort, { once: true })
        const detach = () => {
            if (typeof node.off === 'function') node.off('exit', exit).off('error', error)
            else browser.removeEventListener('error', error)
            signal?.removeEventListener('abort', abort)
        }
        this.#members.set(agent, { worker, detach, progress: 0, last: performance.now() })
        return { wasm: this.#wasm, parallel: { memory: this.#memory, agent, group: this.#group, canBlock, heartbeatMs: this.#heartbeatMs } }
    }

    #reap() {
        for (const [id] of this.#members) {
            if (this.#vm.vm_heartbeat(id) === 3) this.#remove(id)
        }
    }

    #remove(agent: number) {
        this.#members.get(agent)?.detach()
        this.#members.delete(agent)
    }

    #open() {
        if (this.#closed) throw this.#failure ?? new Error('The parallel group is closed')
    }

    #failed(id: number, what: string) {
        if (this.#closed || !this.#members.has(id)) return
        this.#failure = new Error(`Parallel worker ${id} ${what}`)
        this.close()
        this.#fail?.(this.#failure)
    }

    get failure() { return this.#failure }
    get closed() { return this.#closed }

    /** The coordinator never parks on a lock, even when it is running on a browser UI thread. */
    async cancel(agent: number): Promise<void> {
        while (!this.#closed && this.#members.has(agent)) {
            if (this.#vm.vm_heartbeat(agent) === 0) {
                const res = this.#vm.vm_arena_cancel_unattached(agent)
                if (res === 1) {
                    this.#remove(agent)
                    return
                }
                if (res < 0) {
                    await retry()
                    continue
                }
            }
            if (this.#vm.vm_arena_cancel(agent)) return
            await retry()
        }
    }

    async release(parcel: SharedParcel): Promise<void> {
        this.#open()
        if (parcel.group !== this.#group) throw new TypeError('The parcel belongs to another group')
        if (!Number.isInteger(parcel.id) || parcel.id < 1 || parcel.id > 0x7fff_ffff) throw new TypeError('Invalid parcel ID')
        while (!this.#closed && !this.#vm.vm_try_release_shared(parcel.id)) await retry()
    }

    async stats(): Promise<{ live: number; reserved: number; capacity: number }> {
        for (;;) {
            this.#open()
            const bits = this.#vm.vm_arena_stats()
            if (bits !== -1n) return {
                live: Number(BigInt.asUintN(64, bits) >> 32n),
                reserved: Number(bits & 0xffff_ffffn),
                capacity: this.#memory.buffer.byteLength - 131072,
            }
            await retry()
        }
    }

    /** Discard this arena and stop every remaining worker. Never wait on a failed worker's lock. */
    close(): void {
        if (this.#closed) return
        this.#reap()
        this.#closed = true
        clearInterval(this.#timer)
        for (const [id, member] of this.#members) {
            this.#vm.vm_arena_cancel(id)
            this.#remove(id)
            member.worker.terminate()
        }
    }
}

const retry = () => new Promise<void>(resolve => setTimeout(resolve, 1))
function unref(timer: unknown) {
    const handle = timer as { unref?(): void }
    handle.unref?.()
}

let attached = false

/** Worker-side state. Every callback is guarded by the lifetime of the instance. */
export class ParallelRuntime {
    readonly vm: ParallelExports
    readonly words: Int32Array
    readonly agent: ParallelAgent
    readonly #timer: ReturnType<typeof setInterval>
    #lastBeat = performance.now()
    #watching = new Set<bigint>()
    #closed = false

    constructor(wasm: WebAssembly.Module, agent: ParallelAgent, onCancel: () => void) {
        checkSupport()
        const node = globalThis.process?.getBuiltinModule?.('node:worker_threads')
        if (node ? node.isMainThread : !('DedicatedWorkerGlobalScope' in globalThis)) {
            throw new Error('Attach a parallel session inside a dedicated worker')
        }
        if (attached) throw new Error('This worker already runs a parallel session')
        this.agent = agent
        const buffer: ArrayBufferLike = agent.memory.buffer
        if (!(buffer instanceof SharedArrayBuffer)) throw new TypeError('Expected a shared WebAssembly memory')
        this.words = new Int32Array(buffer)
        // Fail here on non-blocking agents, before taking any Wasm metadata lock.
        Atomics.wait(this.words, 0, 0, 0)
        const vm = this.vm = instance(wasm, agent.memory)
        if (!vm.vm_arena_attach(groupId(agent.group), agent.agent)) throw new Error('Invalid or previously attached parallel agent')
        if (vm.vm_new() !== VM) throw new Error('Unexpected parallel VM handle')
        vm.vm_set_can_block(VM, +agent.canBlock)
        attached = true
        // A Node worker whose only pending operation is waitAsync needs an active handle until close.
        this.#timer = setInterval(() => {
            if (this.#closed) return
            if (vm.vm_arena_cancelled()) onCancel()
            else this.beat()
        }, agent.heartbeatMs)
    }

    beat() {
        const now = performance.now()
        if (now - this.#lastBeat >= this.agent.heartbeatMs / 2) {
            this.vm.vm_beat()
            this.#lastBeat = now
        }
    }

    watch(onWake: () => void) {
        const vm = this.vm
        for (let i = 0; ; i++) {
            const address = vm.vm_wait_address(VM, i)
            if (address < 0) break
            const key = vm.vm_wait_key(i)
            if (this.#watching.has(key)) continue
            this.#watching.add(key)
            const result = Atomics.waitAsync(this.words, address / 4, 1)
            const done = () => {
                if (this.#closed || !this.#watching.delete(key)) return
                // A timeout or same-agent notify may already have released this slot.
                for (let j = 0; ; j++) {
                    const current = vm.vm_wait_key(j)
                    if (!current) return
                    if (current === key) return onWake()
                }
            }
            if (result.async) void result.value.then(done)
            else queueMicrotask(done)
        }
    }

    close(trapped: boolean) {
        if (this.#closed) return
        this.#closed = true
        clearInterval(this.#timer)
        this.#watching.clear()
        // A trapped instance may own a lock. The coordinator discards the entire group.
        if (!trapped) {
            this.vm.vm_free(VM)
            attached = false
        }
    }
}
