/**
 * TypeScript host adapter for the `flat-js-vm` Rust linear-memory WebAssembly VM
 * including its native ES module FFI, debugger introspection, and REPL evaluation protocol.
 */
import type { CompileOptions, DebugInfo } from '../src/compiler';
import { type VmExports } from '../src/embed/image';
import type { CompiledModule } from '../src/compiler/module';
import { type SourceFile } from './module-project';
export declare const VM_STATUS: {
    readonly DONE: 0;
    readonly YIELD_FUEL: 1;
    readonly HOST_CALL: 2;
    readonly THROWN: 3;
    readonly COMPILE_REQUEST: 4;
    readonly DEBUGGER_PAUSE: 5;
    readonly TIME_REQUEST: 6;
    readonly WAITING: 7;
    readonly ERROR: -1;
};
export type VmStepStatus = typeof VM_STATUS[keyof typeof VM_STATUS];
export interface RustDebugValueDesc {
    type: string;
    preview: string;
    uninitialized: boolean;
    expandable: boolean;
    refId: number | null;
}
export interface RustDebugBinding extends RustDebugValueDesc {
    name: string;
}
export interface RustDebugScope {
    id: number;
    isGlobal: boolean;
    envKind: number;
    bindings: RustDebugBinding[];
}
export interface RustDebugFrame {
    index: number;
    stackIndex: number;
    progId: number;
    pc: number;
    scopeId: number;
    active: boolean;
    isTopLevel: boolean;
    /** Native code that works for the function under it. It has no code of its own. */
    isNative: boolean;
    name: string;
}
export interface RustVmExports {
    memory: WebAssembly.Memory;
    vm_new(): number;
    vm_free(handle: number): void;
    vm_stop(handle: number): void;
    vm_put_words(handle: number, target: number, count: number): number;
    vm_prepare(handle: number, end: number): number;
    vm_prepare_extra(handle: number, end: number): number;
    vm_set_program_source(handle: number, progId: number, srcLen: number, spanCount: number): void;
    vm_seed_random(handle: number, seed: bigint): void;
    vm_step(handle: number, fuel: number): number;
    vm_set_debug_stops(handle: number, progId: number, count: number): number;
    vm_step_until_stop(handle: number, fuel: number, location: number, maxDepth: number, breakpoints: number): number;
    vm_debug_step_count(handle: number): number;
    vm_debug_stop_word(handle: number): number;
    vm_drain_microtasks(handle: number, fuel: number): number;
    vm_result_bits(handle: number): bigint;
    vm_result_f64(handle: number): number;
    vm_format_result(handle: number): number;
    vm_format_error(handle: number): number;
    vm_format_vm_error(handle: number): number;
    vm_inspect_result(handle: number): number;
    vm_inspect_error(handle: number): number;
    vm_inspect_arg(handle: number, i: number): number;
    vm_compile_source(handle: number): number;
    vm_compile_flags(handle: number): number;
    vm_compile_body_start(handle: number): number;
    vm_has_private_name(handle: number, len: number): number;
    vm_compile_finish(handle: number, end: number): number;
    vm_compile_fail(handle: number, msgLen: number): number;
    vm_io_buf_ptr(handle: number): number;
    vm_io_buf_alloc(handle: number, len: number): number;
    vm_define_host_global(handle: number, nameLen: number, hostId: number): void;
    vm_host_call_id(handle: number): number;
    vm_host_call_argc(handle: number): number;
    vm_host_call_arg_bits(handle: number, idx: number): bigint;
    vm_host_call_arg_string(handle: number, idx: number): number;
    vm_host_return_bits(handle: number, bits: bigint): number;
    vm_host_return_string(handle: number, len: number): number;
    vm_host_return_f64(handle: number, v: number): number;
    vm_host_throw(handle: number, classLen: number, msgLen: number): number;
    vm_host_return_new_realm_global(handle: number): number;
    vm_gc_live_count(handle: number): number;
    vm_module_alloc(handle: number, urlLen: number): number;
    vm_module_load_bytecode(handle: number, modId: number, bodyOffset: number, end: number): number;
    vm_module_prog_id(handle: number, modId: number): number;
    vm_module_bind_import(handle: number, modId: number, targetModId: number, localLen: number, exportLen: number): void;
    vm_module_finish_namespace(handle: number, modId: number, count: number): void;
    vm_module_start_evaluate(handle: number, modId: number): number;
    vm_module_mark_finished(handle: number, modId: number, failed: number): void;
    vm_module_set_deps(handle: number, modId: number, hasTla: number, depCount: number, asyncCount: number): void;
    vm_module_bind_deferred_import(handle: number, modId: number, targetModId: number, localLen: number): void;
    vm_set_debug_enabled(handle: number, enabled: number): void;
    vm_current_prog_id(handle: number): number;
    vm_current_pc(handle: number): number;
    vm_frame_count(handle: number): number;
    vm_debug_frames_json(handle: number): number;
    vm_debug_scopes_json(handle: number, frameIndex: number): number;
    vm_debug_object_props_json(handle: number, objId: number): number;
    vm_debug_eval_flags(handle: number, frameIndex: number): number;
    vm_debug_has_private_name(handle: number, frameIndex: number, len: number): number;
    vm_debug_eval_enter(handle: number, frameIndex: number, end: number): number;
    vm_debug_eval_exit(handle: number): void;
}
export declare function decodeNanBoxPrimitive(rawBits: bigint): number | boolean | null | undefined;
export type RustHostHandler = (ctx: {
    hostId: number;
    argc: number;
    argBits(i: number): bigint;
    argNumber(i: number): number;
    argString(i: number): string;
    /** Text as in the console of a browser. No code of the program runs for it, as a getter or a trap of a proxy. */
    argInspect(i: number): string;
    returnUndefined(): void;
    returnBoolean(b: boolean): void;
    returnNumber(v: number): void;
    returnString(s: string): void;
    returnBits(bits: bigint): void;
    /** Leave the host call unanswered so the VM stays suspended until `resumeHost*` is called. */
    suspend(): void;
}) => void;
export interface RustVmCompileRequest {
    source: string;
    flags: number;
}
export declare class RustVmSession {
    readonly exp: RustVmExports;
    readonly handle: number;
    private readonly hostHandlers;
    private nextHostId;
    private readonly sourceCompiler?;
    private hostYieldCheck;
    private readonly stops;
    private readonly snapshotVm?;
    private waitOffset;
    /** A module reuses the initial image. An empty instance creates its own VM.
     * Only the embedding API's booted exports support portable snapshots. */
    constructor(vm: WebAssembly.Module | WebAssembly.Instance | VmExports, compiler?: WebAssembly.Module, restoringImage?: boolean);
    get compiler(): {
        compile: (source: string, options?: CompileOptions, acceptModule?: (value: CompiledModule) => void) => [number[], DebugInfo];
        compileModule: (source: string, options?: {
            range?: boolean;
        }) => CompiledModule;
    };
    /** Wait deadlines use the worker's monotonic clock. A replacement worker has a new time origin. */
    restoreWaitClock(now: number): void;
    waitNow(): number;
    dispose(): void;
    /** Give up what runs, and the promise jobs that wait. The globals and everything else stay. */
    stop(): void;
    /** Save the VM, if it was made by `boot`. `isIdle` means that no code is paused. */
    snapshot(module: WebAssembly.Module, isIdle: boolean): Uint8Array;
    /** Continue from a snapshot, in a VM that did nothing yet. Host functions need the same order as in the saved one. */
    restore(image: Uint8Array, hostFunctions: RustHostHandler[]): void;
    /** Fast same-build binary image snapshot of the entire VM state, including a suspended host call. */
    snapshotImage(module: WebAssembly.Module): Uint8Array;
    /** Attach host handlers (in original registration order) to a session restored from `loadImage`. */
    bindHostFunctions(hostFunctions: RustHostHandler[]): void;
    /** Answer a previously suspended host call with a string. */
    resumeHostString(s: string): void;
    /** Answer a previously suspended host call with a number. */
    resumeHostNumber(v: number): void;
    /** Answer a previously suspended host call with `undefined`. */
    resumeHostUndefined(): void;
    /** Answer a previously suspended host call by throwing an error in the guest. */
    resumeHostThrow(className: string, message: string): void;
    private readIoString;
    private writeIoString;
    registerHostFunction(name: string, handler: RustHostHandler): number;
    loadProgram(words: number[], source?: string, fnSpans?: Int32Array | number[]): number;
    loadExtraProgram(words: number[], source?: string, fnSpans?: Int32Array | number[]): number;
    moduleAlloc(url: string): number;
    moduleLoadBytecode(modId: number, words: number[], bodyOffset: number, source?: string, fnSpans?: Int32Array | number[]): {
        status: number;
        progId: number;
    };
    moduleProgId(modId: number): number;
    moduleBindImport(modId: number, targetModId: number, localName: string, exportName: string | null): void;
    moduleBindDeferredImport(modId: number, targetModId: number, localName: string): void;
    moduleFinishNamespace(modId: number, entries: Array<{
        exportName: string;
        targetModId: number;
        targetLocalName: string;
    }>): void;
    moduleSetDeps(modId: number, hasTla: boolean, depModIds: number[], asyncModIds: number[]): void;
    moduleStartEvaluate(modId: number): number;
    moduleMarkFinished(modId: number, failed: boolean): void;
    setProgramSource(progId: number, source?: string, fnSpans?: Int32Array | number[]): void;
    setDebugEnabled(enabled: boolean): void;
    getCurrentProgId(): number;
    getCurrentPc(): number;
    getFrameCount(): number;
    getFrames(): RustDebugFrame[];
    getScopes(frameIndex?: number): RustDebugScope[];
    /** The global scope, also while nothing runs */
    getGlobalScopes(): RustDebugScope[];
    getObjectProps(refId: number): RustDebugBinding[];
    formatResult(): string;
    formatError(): string;
    /** Text as in the console of a browser. No code of the program runs for it. */
    inspectResult(): string;
    inspectError(): string;
    formatVmError(): string;
    private handleHostCall;
    /** Gives `THROWN` if the code was refused and nothing in the VM catches the error. The VM must not run on then. */
    private handleCompileRequest;
    /**
     * Step the VM by `fuel` instructions, transparently servicing host calls
     * and dynamic compile requests.
     */
    setHostYieldCheck(fn: (() => boolean) | null): void;
    step(fuel: number): VmStepStatus;
    setDebugStops(files: SourceFile[], programs: LinkedRustProject['progMap']): void;
    sourceLocation(program: number, range: [number, number, number, number] | undefined): number;
    currentLocation(): number;
    atBreakpoint(): boolean;
    get stepCount(): number;
    /** Check the starting breakpoint in the caller. A host service resumes
     * with one instruction, just as it does in the single-step loop. */
    stepUntilStop(fuel: number, location: number, maxDepth?: number, breakpoints?: boolean): VmStepStatus;
    private finishStep;
    drainMicrotasks(fuel: number): VmStepStatus;
    /**
     * The options that code for `evalInFrame` has to be compiled with: the names and the syntax that the frame's class or function
     * gives it, such as `#private`, `super.x` and `new.target`
     */
    frameCompileOptions(frameIndex: number): CompileOptions;
    /**
     * Evaluate a compiled eval program inside a paused frame's lexical scope
     * without disturbing the suspended execution state.
     */
    evalInFrame(frameIndex: number, words: number[]): {
        ok: true;
        value: string;
    } | {
        ok: false;
        error: string;
    };
}
export interface LoadedRustModule {
    id: string;
    vmModId: number;
    progId: number;
    compiled: CompiledModule;
}
export interface LinkedRustProject {
    order: LoadedRustModule[];
    progMap: Map<number, {
        name: string;
        info: DebugInfo;
    }>;
}
/**
 * Compile, link, and instantiate an ES module project natively inside a `RustVmSession`
 * using the VM's `vm_module_*` FFI (live module bindings, exotic namespaces, per-module `progId`).
 */
export declare function linkAndLoadRustModules(session: RustVmSession, files: SourceFile[], entryId: string): LinkedRustProject;
