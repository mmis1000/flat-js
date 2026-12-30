import { type VmExports } from './image';
type AgentImage = {
    agent: number;
    canBlock: boolean;
    heap: Uint8Array;
    sum: string;
    host: unknown;
};
/** Same-build, structured-cloneable group image. Restore only trusted images. */
export interface ParallelSnapshot {
    version: 1;
    build: string;
    pages: number;
    next: number;
    arena: Uint8Array;
    sum: string;
    agents: AgentImage[];
}
type Init = {
    wasm: WebAssembly.Module;
    parallel: ParallelAgent;
};
/** Structured-clone this with the module. Only trusted host workers may see the arena. */
export interface ParallelAgent {
    readonly memory: WebAssembly.Memory;
    readonly group: string;
    readonly agent: number;
    readonly canBlock: boolean;
    readonly heartbeatMs: number;
    /** Only issued during a group restore. */
    readonly resume?: AgentImage;
}
/** A single-use reference to a guest allocation, addressed to one agent. */
export interface SharedParcel {
    readonly group: string;
    readonly recipient: number;
    readonly id: number;
}
export interface ParallelOptions {
    /** Physical pages of 64 KiB, including two pages of metadata. Default 256. */
    pages?: number;
    /** Fail the group if a worker stops reporting progress. Default 30 seconds. */
    watchdogMs?: number;
    onFailure?: (reason: Error) => void;
}
/** Common subset of dedicated browser Workers and node:worker_threads Workers. */
type WorkerHost = {
    terminate(): unknown;
};
export interface ParallelExports extends VmExports {
    vm_arena_init(group: number): number;
    vm_arena_attach(group: number, agent: number): number;
    vm_arena_cancel(agent: number): number;
    vm_arena_cancel_unattached(agent: number): number;
    vm_arena_cancelled(): number;
    vm_arena_stats(): bigint;
    vm_heartbeat(agent: number): number;
    vm_beat(): void;
    vm_free(vm: number): void;
    vm_set_can_block(vm: number, enabled: number): void;
    vm_wait_address(vm: number, index: number): number;
    vm_wait_key(index: number): bigint;
    vm_sync_address(): number;
    vm_sync_deadline(): number;
    vm_expire_sync_wait(now: number): number;
    vm_send_shared(vm: number, index: number, recipient: number): number;
    vm_host_return_shared(vm: number, parcel: number): number;
    vm_release_shared(parcel: number): void;
    vm_try_release_shared(parcel: number): number;
    vm_try_barrier(phase: number): number;
    vm_barrier_address(): number;
    vm_arena_image_len(): number;
    vm_arena_restore(group: number, len: number): number;
    vm_resume_agent(group: number, agent: number): number;
    vm_arena_parcel(index: number): bigint;
    vm_arena_parcel_order(id: number): number;
    vm_post_fork(agent: number, generation: number): number;
}
/** Owns one fixed arena and supervises its workers. Create this on the coordinator thread. */
export declare class ParallelGroup {
    #private;
    readonly restoredParcels: SharedParcel[];
    constructor(wasm: WebAssembly.Module, { pages, watchdogMs, onFailure }?: ParallelOptions);
    /** Send the returned options to the worker with postMessage. */
    add(worker: WorkerHost, { canBlock, signal }?: {
        canBlock?: boolean;
        signal?: AbortSignal;
    }): Init;
    get failure(): Error | undefined;
    get closed(): boolean;
    /** The coordinator never parks on a lock, even when it is running on a browser UI thread. */
    cancel(agent: number): Promise<void>;
    release(parcel: SharedParcel): Promise<void>;
    stats(): Promise<{
        live: number;
        reserved: number;
        capacity: number;
    }>;
    /** Capture a consistent cut. All workers reach a safepoint before any heap is copied. */
    snapshot(): Promise<ParallelSnapshot>;
    /** Start a worker for each saved agent. Supply its inbox before a resumed script can consume a parcel. */
    static restore(wasm: WebAssembly.Module, image: ParallelSnapshot, start: (agent: number, init: Init, parcels: SharedParcel[]) => WorkerHost, options?: ParallelOptions): Promise<ParallelGroup>;
    /** Discard this arena and stop every remaining worker. Never wait on a failed worker's lock. */
    close(): void;
}
/** Worker-side state. Every callback is guarded by the lifetime of the instance. */
export declare class ParallelRuntime {
    #private;
    readonly vm: ParallelExports;
    readonly words: Int32Array;
    readonly agent: ParallelAgent;
    constructor(wasm: WebAssembly.Module, agent: ParallelAgent, onCancel: () => void, forkHeap?: Uint8Array);
    beat(): void;
    /** Install only after the embedding session can serialize its host-side state. */
    enableSnapshots(capture: () => unknown, restoring?: boolean): void;
    /** Runs outside Wasm. This also works when evaluateSync owns the worker's event loop. */
    checkpoint(): void;
    watch(onWake: () => void): void;
    close(trapped: boolean): void;
}
export {};
