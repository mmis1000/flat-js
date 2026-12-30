import { type VmExports } from './embed/image';
export declare const RUST_VM_STATUS_DONE: 0;
export declare const RUST_VM_STATUS_YIELD_FUEL: 1;
export declare const RUST_VM_STATUS_HOST_CALL: 2;
export declare const RUST_VM_STATUS_THROWN: 3;
export declare const RUST_VM_STATUS_COMPILE_REQUEST: 4;
export declare const RUST_VM_STATUS_TIME_REQUEST: 6;
export declare const RUST_VM_STATUS_ERROR: -1;
export declare function loadRustVmModule(wasmPath?: string): WebAssembly.Module;
/** `describe` supplies the value for strings and objects. */
export declare function decodeNanBoxedPrimitive(bits: bigint, describe?: (isString: boolean) => unknown): unknown;
/** Anything but a number, boolean or null becomes `undefined`. */
export declare function encodeNanBoxedPrimitive(val: unknown): bigint;
export type HostCapabilityFn = (...args: unknown[]) => unknown;
export interface RustVmHostOptions {
    /** Clock behind `Date` and `Temporal.Now`, in epoch ms, called each time JS asks for the time. Default: `Date.now`. */
    now?: () => number;
    /** Seed for `Math.random`. Default: random. A restored session continues its saved sequence unless this is given. */
    randomSeed?: bigint;
}
export declare class RustVmSession {
    private readonly wasmPath?;
    private readonly options;
    readonly exp: VmExports;
    private readonly hostFns;
    /** Names of the host functions, by id */
    private hostNames;
    constructor(wasmPath?: string | undefined, options?: RustVmHostOptions, image?: Uint8Array);
    /** Each session has a WebAssembly instance of its own, which is freed with the session. */
    dispose(): void;
    /**
     * Define a global function that calls `fn`. Its strings, numbers, booleans and null arrive as they are, anything
     * else as `undefined`. If `fn` throws, so does the call.
     */
    defineHostCapability(name: string, fn: HostCapabilityFn): void;
    /** Load a script. Earlier scripts must have finished; what they defined stays. */
    loadSource(source: string): void;
    private describe;
    /** Run for a while and return a status. The caller handles host calls and compile requests. */
    step(fuel?: number): number;
    runToCompletion(fuelPerSlice?: number): unknown;
    /** Run all promise callbacks. */
    drainMicrotasks(fuelPerSlice?: number): number;
    private run;
    private finish;
    /** Do what the VM paused for. Returns false if it did not pause. */
    private answer;
    private callHost;
    private compileEval;
    readResult(): unknown;
    readErrorString(): string;
    /** Save the VM between two steps. The image only works with the same build of the VM. */
    snapshot(): Uint8Array;
    /** Host functions are found by name. */
    static restore(image: Uint8Array, hostFns?: Record<string, HostCapabilityFn>, options?: RustVmHostOptions, wasmPath?: string): RustVmSession;
    gcLiveCount(): number;
}
/** Run a script and its promise callbacks, and return its completion value as a primitive or as text. */
export declare function evalRustVm(source: string, hostCapabilities?: Record<string, HostCapabilityFn>, options?: RustVmHostOptions): unknown;
