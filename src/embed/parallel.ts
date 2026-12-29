import { checksum, VM, type VmExports } from './image'

type AgentImage = {
    agent: number
    canBlock: boolean
    heap: Uint8Array
    sum: string
    host: unknown
}

/** Same-build, structured-cloneable group image. Restore only trusted images. */
export interface ParallelSnapshot {
    version: 1
    build: string
    pages: number
    next: number
    arena: Uint8Array
    sum: string
    agents: AgentImage[]
}

type Init = { wasm: WebAssembly.Module; parallel: ParallelAgent }
type Reply = { phase: number; error?: string; image?: AgentImage }
const control = (group: string, id: number) => new BroadcastChannel('flat-js/' + group + '/' + id)
function digest(data: Uint8Array) {
    // A binary serializer may unpack a Uint8Array at an unaligned offset.
    const bytes = data.byteOffset % 4 ? new Uint8Array(data) : data
    return checksum(new Uint32Array(bytes.buffer, bytes.byteOffset, bytes.byteLength / 4)).join('-')
}
const buildId = (wasm: WebAssembly.Module) => {
    const [build] = WebAssembly.Module.customSections(wasm, 'flat-js-build')
    if (!build) throw new Error('Missing parallel Wasm build identifier')
    return new Uint8Array(build).join('-')
}

/** Structured-clone this with the module. Only trusted host workers may see the arena. */
export interface ParallelAgent {
    readonly memory: WebAssembly.Memory
    readonly group: string
    readonly agent: number
    readonly canBlock: boolean
    readonly heartbeatMs: number
    /** Only issued during a group restore. */
    readonly resume?: AgentImage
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
    channel: BroadcastChannel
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
    vm_try_barrier(phase: number): number
    vm_barrier_address(): number
    vm_arena_image_len(): number
    vm_arena_restore(group: number, len: number): number
    vm_resume_agent(group: number, agent: number): number
    vm_arena_parcel(index: number): bigint
    vm_arena_parcel_order(id: number): number
    vm_post_fork(agent: number, generation: number): number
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
    if (typeof BroadcastChannel !== 'function') throw new Error('Parallel sessions require BroadcastChannel')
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
    #busy = false
    #ticket = 1
    #interrupt?: (reason: Error) => void
    readonly #timeout: number
    readonly restoredParcels: SharedParcel[] = []

    constructor(wasm: WebAssembly.Module, { pages = 256, watchdogMs = 30000, onFailure }: ParallelOptions = {}) {
        checkSupport()
        if (!Number.isInteger(pages) || pages < 3 || pages > 65535) throw new RangeError('Expected 3 to 65535 shared memory pages')
        if (!Number.isFinite(watchdogMs) || watchdogMs < 100) throw new RangeError('Expected a watchdog interval of at least 100 ms')
        this.#wasm = wasm
        this.#timeout = watchdogMs
        this.#memory = new WebAssembly.Memory({ initial: pages, maximum: pages, shared: true })
        this.#vm = instance(wasm, this.#memory)
        if (!this.#vm.vm_arena_init(groupId(this.#group))) throw new Error('Could not initialize shared memory')
        this.#fail = onFailure
        this.#heartbeatMs = Math.min(1000, Math.floor(watchdogMs / 4))
        this.#timer = setInterval(() => {
            if (this.#busy) return this.#reap()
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
    add(worker: WorkerHost, { canBlock = true, signal }: { canBlock?: boolean; signal?: AbortSignal } = {}): Init {
        this.#open()
        if (this.#busy) throw new Error('Group checkpoint in progress')
        this.#reap()
        signal?.throwIfAborted()
        if (this.#next > 4096) throw new RangeError('The group has issued all 4096 agent IDs')
        for (const m of this.#members.values()) if (m.worker === worker) throw new Error('Worker already registered')
        const agent = this.#next++
        const channel = control(this.#group, agent)
        this.#register(agent, worker, channel, signal)
        return this.#init(agent, canBlock)
    }

    #init(agent: number, canBlock: boolean, resume?: AgentImage): Init {
        return { wasm: this.#wasm, parallel: { memory: this.#memory, agent, group: this.#group, canBlock, heartbeatMs: this.#heartbeatMs, resume } }
    }

    #register(agent: number, worker: WorkerHost, channel: BroadcastChannel, signal?: AbortSignal) {
        unref(channel)
        const exit = () => {
            if (this.#vm.vm_heartbeat(agent) === 3) this.#remove(agent)
            else this.#failed(agent, 'exited without closing its session')
        }
        const error = () => {
            if (this.#vm.vm_heartbeat(agent) === 3) this.#remove(agent)
            else this.#failed(agent, 'reported an error')
        }
        const abort = () => { void this.cancel(agent) }
        const node = worker as import('node:worker_threads').Worker
        const browser = worker as Worker
        if (typeof node.once === 'function') node.once('exit', exit).once('error', error)
        else browser.addEventListener('error', error)
        signal?.addEventListener('abort', abort, { once: true })
        const detach = () => {
            channel.close()
            if (typeof node.off === 'function') node.off('exit', exit).off('error', error)
            else browser.removeEventListener('error', error)
            signal?.removeEventListener('abort', abort)
        }
        this.#members.set(agent, { worker, channel, detach, progress: 0, last: performance.now() })
    }

    #reap() {
        for (const [id] of this.#members) {
            if (this.#vm.vm_heartbeat(id) === 3) this.#remove(id)
        }
    }

    #remove(agent: number) {
        if (this.#members.has(agent)) this.#interrupt?.(new Error('A worker left during the group checkpoint'))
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
            if (this.#busy) {
                this.#interrupt?.(new Error('Group checkpoint cancelled'))
                await retry()
                continue
            }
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
        while (!this.#closed && (this.#busy || !this.#vm.vm_try_release_shared(parcel.id))) await retry()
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

    async #phase(value: number) {
        const until = performance.now() + this.#timeout
        for (;;) {
            this.#open()
            if (this.#vm.vm_try_barrier(value)) return
            if (performance.now() >= until) {
                this.close()
                throw new Error('Shared queue lock unavailable at checkpoint')
            }
            await retry()
        }
    }

    #collect(phase: number, cohort: number[]): Promise<AgentImage[]> {
        this.#open()
        const waiting = new Set(cohort)
        if (waiting.size !== this.#members.size) throw new Error('A worker left during the group checkpoint')
        const images: AgentImage[] = []
        if (!waiting.size) return Promise.resolve(images)
        return new Promise<AgentImage[]>((resolve, reject) => {
            const timer = setTimeout(() => this.#interrupt?.(new Error('Group checkpoint timed out')), this.#timeout)
            const finish = (error?: Error) => {
                clearTimeout(timer)
                this.#interrupt = undefined
                for (const { channel } of this.#members.values()) channel.onmessage = null
                if (error) reject(error)
                else resolve(images)
            }
            this.#interrupt = finish
            for (const [id, { channel }] of this.#members) {
                channel.onmessage = ({ data }: MessageEvent<Reply>) => {
                    if (data.phase !== phase || !waiting.delete(id)) return
                    if (data.error) return finish(new Error(data.error))
                    if (data.image) images.push(data.image)
                    if (!waiting.size) finish()
                }
                if (phase & 1) channel.postMessage(phase)
            }
        })
    }

    async #releaseBarrier() {
        try {
            if (!this.#closed) await this.#phase(0)
        } finally {
            for (const member of this.#members.values()) member.last = performance.now()
            this.#busy = false
        }
    }

    /** Capture a consistent cut. All workers reach a safepoint before any heap is copied. */
    async snapshot(): Promise<ParallelSnapshot> {
        this.#open()
        if (this.#busy) throw new Error('Group checkpoint in progress')
        this.#reap()
        const cohort = [...this.#members.keys()]
        for (const id of cohort) {
            if ((this.#vm.vm_heartbeat(id) & 3) !== 1) throw new Error('All registered workers must be attached before snapshot')
        }
        this.#busy = true
        const ticket = this.#ticket
        this.#ticket += 2
        try {
            await this.#phase(ticket)
            await this.#collect(ticket, cohort)
            await this.#phase(ticket + 1)
            const agents = await this.#collect(ticket + 1, cohort)
            this.#open()
            const length = this.#vm.vm_arena_image_len() >>> 0
            if (!length || agents.length !== cohort.length || cohort.some(id => (this.#vm.vm_heartbeat(id) & 3) !== 1)) {
                throw new Error('Incomplete group checkpoint')
            }
            const arena = new Uint8Array(this.#memory.buffer, 0, length).slice()
            return { version: 1, build: buildId(this.#wasm), next: this.#next, pages: this.#memory.buffer.byteLength / 65536,
                arena, sum: digest(arena), agents: agents.sort((a, b) => a.agent - b.agent) }
        } finally {
            await this.#releaseBarrier()
        }
    }

    /** Start a worker for each saved agent. Supply its inbox before a resumed script can consume a parcel. */
    static async restore(wasm: WebAssembly.Module, image: ParallelSnapshot,
        start: (agent: number, init: Init, parcels: SharedParcel[]) => WorkerHost, options: ParallelOptions = {}): Promise<ParallelGroup> {
        if (image.version !== 1 || image.build !== buildId(wasm)) throw new Error('Parallel snapshot requires the same Wasm build')
        if (image.sum !== digest(image.arena) || image.arena.byteLength > image.pages * 65536 ||
            !Number.isInteger(image.next) || image.next < 1 || image.next > 4097) throw new Error('Damaged parallel snapshot')
        const group = new ParallelGroup(wasm, { ...options, pages: image.pages })
        group.#busy = true
        try {
            new Uint8Array(group.#memory.buffer).set(image.arena)
            const vm = group.#vm
            // Check the roster before clearing ACTIVE or starting any host workers.
            const cohort = new Set<number>()
            for (const saved of image.agents) {
                const id = saved.agent
                if (!Number.isInteger(id) || id < 1 || id >= image.next || cohort.has(id) || typeof saved.canBlock !== 'boolean'
                    || saved.heap.byteLength < vm.memory.buffer.byteLength || saved.heap.byteLength % 65536 || saved.sum !== digest(saved.heap)) {
                    throw new Error('Damaged worker image')
                }
                cohort.add(id)
            }
            for (let id = 1; id <= 4096; id++) {
                const state = vm.vm_heartbeat(id) & 3
                if (cohort.has(id) !== (state === 1) || state === 2 || (id >= image.next && state !== 0)) {
                    throw new Error('Invalid checkpoint worker roster')
                }
            }
            if (!vm.vm_arena_restore(groupId(group.#group), image.arena.byteLength)) throw new Error('Invalid arena image')
            group.#next = image.next
            // A restored branch has its own identity. Its undelivered tokens are valid only on that branch.
            for (let i = 0; ; i++) {
                const parcel = vm.vm_arena_parcel(i)
                if (parcel === -1n) break
                if (parcel) group.restoredParcels.push({ group: group.#group, recipient: Number(parcel >> 32n), id: Number(parcel & 0xffff_ffffn) })
            }
            group.restoredParcels.sort((a, b) => vm.vm_arena_parcel_order(a.id) - vm.vm_arena_parcel_order(b.id))
            const phase = Atomics.load(new Int32Array(group.#memory.buffer), vm.vm_barrier_address() / 4)
            if (phase <= 0 || phase & 1) throw new Error('Invalid checkpoint phase')
            group.#ticket = phase + 1
            for (const saved of image.agents) {
                const id = saved.agent
                const channel = control(group.#group, id)
                try {
                    const worker = start(id, group.#init(id, saved.canBlock, saved), group.restoredParcels.filter(p => p.recipient === id))
                    for (const m of group.#members.values()) if (m.worker === worker) throw new Error('Worker already registered')
                    group.#register(id, worker, channel)
                } catch (error) {
                    channel.close()
                    throw error
                }
            }
            await group.#collect(phase, [...cohort])
            await group.#releaseBarrier()
            return group
        } catch (error) {
            group.close()
            throw error
        }
    }

    /** Discard this arena and stop every remaining worker. Never wait on a failed worker's lock. */
    close(): void {
        if (this.#closed) return
        this.#interrupt?.(new Error('The parallel group was closed'))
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
    readonly #barrier: number
    readonly #channel: BroadcastChannel
    #capture?: () => unknown

    constructor(wasm: WebAssembly.Module, agent: ParallelAgent, onCancel: () => void, forkHeap?: Uint8Array) {
        checkSupport()
        const node = globalThis.process?.getBuiltinModule?.('node:worker_threads')
        if (node ? node.isMainThread : !('DedicatedWorkerGlobalScope' in globalThis)) {
            throw new Error('Attach a parallel session inside a dedicated worker')
        }
        if (attached) throw new Error('This worker already runs a parallel session')
        this.agent = { ...agent, resume: undefined }
        const buffer: ArrayBufferLike = agent.memory.buffer
        if (!(buffer instanceof SharedArrayBuffer)) throw new TypeError('Expected a shared WebAssembly memory')
        this.words = new Int32Array(buffer)
        // Fail here on non-blocking agents, before taking any Wasm metadata lock.
        Atomics.wait(this.words, 0, 0, 0)
        const vm = this.vm = instance(wasm, agent.memory)
        this.#barrier = vm.vm_barrier_address() / 4
        const heap = forkHeap ?? agent.resume?.heap
        if (heap) {
            const extra = heap.byteLength - vm.memory.buffer.byteLength
            if (extra < 0 || extra % 65536) throw new Error('Invalid private memory size')
            if (extra) vm.memory.grow(extra / 65536)
            new Uint8Array(vm.memory.buffer).set(heap)
            const ok = forkHeap ? vm.vm_post_fork(agent.agent, groupId(agent.group)) : vm.vm_resume_agent(groupId(agent.group), agent.agent)
            if (!ok) throw new Error('Cannot bind this private image to the shared arena')
        } else {
            if (!vm.vm_arena_attach(groupId(agent.group), agent.agent)) throw new Error('Invalid or previously attached parallel agent')
            if (vm.vm_new() !== VM) throw new Error('Unexpected parallel VM handle')
        }
        vm.vm_set_can_block(VM, +agent.canBlock)
        this.#channel = control(agent.group, agent.agent)
        this.#channel.onmessage = () => this.checkpoint()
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

    /** Install only after the embedding session can serialize its host-side state. */
    enableSnapshots(capture: () => unknown, restoring = false) {
        this.#capture = capture
        if (restoring) {
            const phase = Atomics.load(this.words, this.#barrier)
            if (phase <= 0 || phase & 1) throw new Error('Worker outside restore barrier')
            this.#channel.postMessage({ phase })
            this.#waitForRelease(phase)
        } else {
            // ACTIVE may have been observed before the control channel opened.
            this.checkpoint()
        }
    }

    #waitForRelease(phase: number) {
        while (Atomics.load(this.words, this.#barrier) === phase) Atomics.wait(this.words, this.#barrier, phase)
    }

    /** Runs outside Wasm. This also works when evaluateSync owns the worker's event loop. */
    checkpoint() {
        if (this.#closed) return
        const request = Atomics.load(this.words, this.#barrier)
        if (!(request & 1)) return
        this.#channel.postMessage({ phase: request })
        this.#waitForRelease(request)
        const phase = request + 1
        if (Atomics.load(this.words, this.#barrier) !== phase) return
        try {
            if (!this.#capture) throw new Error('This worker does not support session snapshots')
            const host = this.#capture()
            const { agent, canBlock } = this.agent
            const heap = new Uint8Array(this.vm.memory.buffer).slice()
            this.#channel.postMessage({ phase, image: { agent, canBlock, host, heap, sum: digest(heap) } })
        } catch (error) {
            this.#channel.postMessage({ phase, error: String(error) })
        }
        this.#waitForRelease(phase)
    }

    watch(onWake: () => void) {
        const vm = this.vm
        const sync = vm.vm_sync_address()
        for (let i = 0; ; i++) {
            const address = vm.vm_wait_address(VM, i)
            if (address < 0) break
            if (address === sync) continue
            const key = vm.vm_wait_key(i)
            if (this.#watching.has(key)) continue
            this.#watching.add(key)
            const arm = () => {
                const result = Atomics.waitAsync(this.words, address / 4, 1)
                if (result.async) void result.value.then(done)
                else queueMicrotask(done)
            }
            const done = () => {
                if (this.#closed) return
                this.checkpoint()
                // A timeout or same-agent notify may already have released this slot.
                if (vm.vm_wait_key(i) !== key) {
                    let j = 0
                    while (vm.vm_wait_key(j) && vm.vm_wait_key(j) !== key) j++
                    if (!vm.vm_wait_key(j)) {
                        this.#watching.delete(key)
                        return
                    }
                }
                // Re-arm only this wait after a checkpoint. Its FIFO entry never moved.
                if (Atomics.load(this.words, address / 4) === 1) return arm()
                this.#watching.delete(key)
                onWake()
            }
            arm()
        }
    }

    close(trapped: boolean) {
        if (this.#closed) return
        this.#closed = true
        this.#channel.close()
        clearInterval(this.#timer)
        this.#watching.clear()
        // A trapped instance may own a lock. The coordinator discards the entire group.
        if (!trapped) {
            this.vm.vm_free(VM)
            attached = false
        }
    }
}
