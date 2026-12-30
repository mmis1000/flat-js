import { type Bytecode } from './bytecode';
import { GuestError } from './codec';
import type { Compiler } from './compiler';
import { type VmExports } from './image';
import { type ParallelAgent, type SharedParcel } from './parallel';
export type GlobalName = 'console' | 'timers' | 'queueMicrotask' | 'structuredClone' | 'encoding' | 'url' | 'events' | 'performance' | 'crypto';
export type ConsoleLevel = 'debug' | 'log' | 'info' | 'warn' | 'error' | 'trace';
export interface Limits {
    /** Time that one script, module or callback may run, without the time it waits for the host. Default: no limit */
    timeMs?: number;
    /** Time that the session may run in total, counted in the same way. Default: no limit */
    totalMs?: number;
    /** Bytes that the VM may use in total, about 10 MB of which are its own. Default: 256 MB */
    memoryBytes?: number;
    /** How deep calls may nest. The script can catch the error. Default: 10,000 */
    callDepth?: number;
    /** Native work of a single operation such as a regular expression match, in units of a few nanoseconds. Default: 4e8 */
    operationUnits?: number;
    /** Characters in one source text, also for `eval`. Default: 5,000,000 */
    sourceLength?: number;
    /** Bytes in one message to the host, such as the arguments of a host call. Default: 16 MB */
    messageBytes?: number;
    /** Deferred host calls, imports and timers that may be pending at a time. Default: 10,000 */
    pending?: number;
}
export interface ModuleLoader {
    /** The URL of a module. The default resolves relative specifiers against the referrer. */
    resolve?(specifier: string, referrer: string): string;
    /**
     * The source or bytecode of a module. `type` is the import attribute: for `json` and `text` return the text, and
     * for `bytes` a `Uint8Array`.
     */
    load(url: string, type: string): string | Uint8Array | Bytecode | Promise<string | Uint8Array | Bytecode>;
}
export interface SessionOptions {
    /** The compiled `flat-js-vm.wasm` */
    wasm: WebAssembly.Module;
    /** Worker attachment issued by ParallelGroup.add. */
    parallel?: ParallelAgent;
    /** Turns source into bytecode. Without it the session runs only bytecode, and has no `eval`. */
    compiler?: Compiler;
    /** Compile in a VM built with the compiler feature. */
    compileInVm?: boolean;
    /** Whether guest code may use `eval` and `new Function`. Default: true */
    allowEval?: boolean;
    /** Web globals to define. `true` stands for all of them. Default: none */
    globals?: boolean | GlobalName[];
    limits?: Limits;
    modules?: ModuleLoader;
    /** Clock of the guest in epoch milliseconds. Default: `Date.now` */
    now?: () => number;
    /**
     * Time zone of `Date`, `Intl` and `Temporal.Now`, such as 'Europe/Berlin'. Default: 'UTC'. A restored session keeps
     * the one it was saved with.
     */
    timeZone?: string;
    /** Seed of `Math.random`. Default: random, or for a restored session the state it was saved with */
    randomSeed?: bigint;
    /** Random bytes for the guest's `crypto`. Default: `crypto.getRandomValues` of the host */
    randomBytes?: (length: number) => Uint8Array;
    onHostCall?: (call: HostCall) => void;
    /** Default: the console of the host */
    onConsole?: (level: ConsoleLevel, args: unknown[]) => void;
    /** Called for errors that no caller gets: rejections without a handler, and errors in timers. Default: `console.error` */
    onUnhandledError?: (error: GuestError) => void;
}
export interface EvaluateOptions {
    /** Name for error stacks */
    name?: string;
    /** Values that the script sees as the array `__args__`. They are copied like arguments of host calls. */
    args?: unknown[];
    /**
     * Let the script see `__host__`, an object that is the same for all privileged scripts of the session. Other
     * scripts cannot reach it, so never set this for untrusted code. Default: false
     */
    privileged?: boolean;
}
/** For code that the caller waits for */
export interface AsyncOptions {
    /**
     * Cancels the evaluation. If its code did not start yet, it fails with the reason of the signal. Afterwards the
     * session ends, because the script may have done half of something.
     */
    signal?: AbortSignal;
}
export interface HostFunctionOptions {
    /** Return a promise to the guest at once instead of pausing it. Default: false */
    deferred?: boolean;
}
export interface HostCall {
    callId: number;
    /** For a function of a host module, the name of the module, a slash, and the name of the function */
    name: string;
    args: unknown[];
    /** Whether the guest has a promise and goes on, instead of waiting for the answer */
    deferred: boolean;
}
export type SessionErrorCode = 'time' | 'memory' | 'work' | 'crash' | 'closed' | 'aborted';
/** The session is over and cannot run anything any more. Other sessions are not affected. */
export declare class SessionError extends Error {
    readonly code: SessionErrorCode;
    constructor(code: SessionErrorCode, message: string, options?: ErrorOptions);
}
export declare class Session {
    #private;
    /** Results of evaluations that had not finished when a restored session was saved */
    readonly unfinished: Promise<unknown>[];
    constructor(options: SessionOptions, image?: Uint8Array);
    /** Continue from a snapshot. Host functions keep working by name; `pendingHostCalls` lists the calls to answer. */
    static restore(image: Uint8Array, options: SessionOptions): Session;
    /**
     * Run a script and return its completion value. If that is a promise, wait for it. A value that cannot be
     * passed to the host, such as a function, becomes `undefined`.
     */
    evaluate(source: string | Bytecode, options?: EvaluateOptions & AsyncOptions): Promise<unknown>;
    /**
     * Like `evaluate`, but return the value right away. It fails if the script waits for the host: for a sync host
     * call that `onHostCall` did not answer, or for a promise that did not settle.
     *
     * While the guest waits for a sync host call, this runs inside of that call, also from `onHostCall`. Promise jobs
     * then wait until the outer code is done.
     */
    evaluateSync(source: string | Bytecode, options?: EvaluateOptions): unknown;
    /** Run a module, and what it imports through `options.modules`. Resolves once it and its imports ran. */
    evaluateModule(source: string | Bytecode, options?: {
        url?: string;
    } & AsyncOptions): Promise<void>;
    /** Expose host__<name>(sab). Delivery must dispatch synchronously or throw to release the parcel. */
    injectSharedSender(name: string, recipient: number, send: (parcel: SharedParcel) => void): void;
    /** Expose host__<name>() to consume a parcel and construct a guest SharedArrayBuffer. */
    injectSharedReceiver(name: string, receive: () => SharedParcel | undefined): void;
    /**
     * Give the guest `globalThis.host__<name>`. Calls arrive in `onHostCall`. A sync function pauses the guest
     * until the call is answered. A deferred one returns a promise at once.
     *
     * Setup code should take the function and delete the global before untrusted code runs.
     */
    injectHostFunction(name: string, options?: HostFunctionOptions): void;
    /**
     * Let modules import host functions, as in `import { fetch } from 'host:net'`. Nothing becomes global, but every
     * module of the session can import them. The calls of `fetch` arrive with the name `host:net/fetch`.
     */
    injectHostModule(url: string, functions: Record<string, HostFunctionOptions>): void;
    onHostCall(handler: (call: HostCall) => void): void;
    /** Return a value from a sync host function, or resolve the promise of a deferred one. Ignored if the session is over. */
    resolveHostCall(callId: number, result?: unknown): void;
    /** Throw an error from a sync host function, or reject the promise of a deferred one. */
    rejectHostCall(callId: number, error: unknown): void;
    /** Calls that the host has not answered */
    get pendingHostCalls(): HostCall[];
    /** End the session and free its memory. Evaluations that have not finished fail. */
    close(): void;
    get closed(): boolean;
    /** Milliseconds that the session ran so far, as counted by `totalMs` */
    get timeUsed(): number;
    /** Memory in use in bytes */
    get memoryUsed(): number;
    /** Resolves when nothing runs, and no host call, import or timer is pending. */
    idle(): Promise<void>;
    /**
     * Save the whole session, also while it waits for the host. It cannot be saved from inside a handler, or while
     * scripts that did not start yet are queued.
     *
     * A snapshot normally only works with the same build of the VM. A `portable` one also works with others that still have
     * everything that it uses, and is smaller, but takes longer to make and to restore. If it does not fit, restoring throws an
     * error that says why, before any code runs.
     */
    snapshot({ portable }?: {
        portable?: boolean;
    }): Uint8Array;
}
/** The kernel is in the image, and the host has to speak its language. */
export declare function kernelId(): number;
export declare function boot(module: WebAssembly.Module, fresh?: VmExports): VmExports;
