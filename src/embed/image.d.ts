/** One WebAssembly instance per VM, and snapshots of a VM as an image of its memory. */
export interface VmExports {
    memory: WebAssembly.Memory;
    vm_new(): number;
    vm_put_words(vm: number, target: number, count: number): number;
    vm_prepare(vm: number, length: number): number;
    vm_prepare_extra(vm: number, length: number): number;
    vm_prepare_private(vm: number, length: number): number;
    vm_set_program_source(vm: number, program: number, sourceLength: number, spanCount: number): void;
    vm_set_program_lines(vm: number, program: number, nameLength: number, count: number): void;
    vm_current_prog_id(vm: number): number;
    vm_set_time_zone(vm: number, nameLength: number): number;
    vm_seed_random(vm: number, seed: bigint): void;
    vm_step(vm: number, fuel: number): number;
    vm_drain_microtasks(vm: number, fuel: number): number;
    vm_result_bits(vm: number): bigint;
    vm_result_f64(vm: number): number;
    vm_format_result(vm: number): number;
    vm_format_error(vm: number): number;
    vm_format_vm_error(vm: number): number;
    vm_internal_compiler?(vm: number, enabled: number, maxUnits: number): void;
    vm_compile_source(vm: number): number;
    vm_compile_flags(vm: number): number;
    vm_compile_body_start(vm: number): number;
    vm_has_private_name(vm: number, length: number): number;
    vm_compile_finish(vm: number, length: number): number;
    vm_compile_fail(vm: number, messageLength: number): number;
    vm_io_buf_ptr(vm: number): number;
    vm_io_buf_alloc(vm: number, length: number): number;
    vm_define_host_global(vm: number, nameLength: number, hostId: number): void;
    vm_define_htmldda_marker(vm: number, nameLength: number): void;
    vm_define_unchecked_proxy(vm: number, nameLength: number): void;
    vm_define_text_tools(vm: number, nameLength: number): void;
    vm_host_call_id(vm: number): number;
    vm_host_call_argc(vm: number): number;
    vm_host_call_arg_bits(vm: number, index: number): bigint;
    vm_host_call_arg_string(vm: number, index: number): number;
    vm_host_call_arg_bytes(vm: number, index: number): number;
    vm_attach_bytes(vm: number, index: number): void;
    vm_host_return_bits(vm: number, bits: bigint): number;
    vm_host_return_string(vm: number, length: number): number;
    vm_host_return_f64(vm: number, value: number): number;
    vm_host_throw(vm: number, classLength: number, messageLength: number): number;
    vm_enter_nested(vm: number): number;
    vm_leave_nested(vm: number): void;
    vm_gc_live_count(vm: number): number;
    vm_set_limits(vm: number, callDepth: number, memoryBytes: number, operationUnits: number): void;
    vm_memory_used(): number;
    vm_compact(vm: number): void;
    vm_allocation_failed(): number;
    vm_work_exceeded(): number;
    vm_track_errors(vm: number, enabled: number): void;
    vm_take_rejection(vm: number): number;
    vm_install_bridge(vm: number): number;
    vm_mark_boot(vm: number): void;
    vm_boot_info(vm: number, what: number, length: number): number;
    vm_portable_input(vm: number, length: number): void;
    vm_portable(vm: number, what: number): number;
    vm_call_dispatcher(vm: number, length: number): number;
    vm_module_alloc(vm: number, urlLength: number): number;
    vm_module_load_bytecode(vm: number, module: number, bodyOffset: number, length: number): number;
    vm_module_set_value(vm: number, module: number, kind: number, length: number): number;
    vm_module_prog_id(vm: number, module: number): number;
    vm_module_bind_import(vm: number, module: number, target: number, localLength: number, exportLength: number): void;
    vm_module_bind_deferred_import(vm: number, module: number, target: number, localLength: number): void;
    vm_module_finish_namespace(vm: number, module: number, count: number): void;
    vm_module_set_deps(vm: number, module: number, hasAwait: number, count: number, asyncCount: number): void;
    vm_switch_realm(vm: number, realm: number): number;
    vm_wait_deadline(vm: number): number;
    vm_expire_waits(vm: number, now: number): number;
}
/** The answer of `vm_step` and `vm_drain_microtasks` */
export declare const VmStatus: {
    readonly Done: 0;
    readonly Yielded: 1;
    readonly HostCall: 2;
    readonly Thrown: 3;
    readonly CompileRequest: 4;
    readonly DebuggerPause: 5;
    readonly TimeRequest: 6;
    readonly Waiting: 7;
    readonly Error: -1;
};
/** Each instance holds exactly one VM, which gets this handle. */
export declare const VM = 0;
export declare function instantiate(module: WebAssembly.Module, remember?: boolean): VmExports;
/** Copy byte arrays into the VM's I/O buffer, one after the other. */
export declare function writeIo(vm: VmExports, ...parts: Uint8Array[]): void;
/** Which program gets the words: `PROGRAM_*` in `bytecode.rs` */
export declare const Program: {
    readonly Main: 0;
    readonly Extra: 1;
    readonly Eval: 2;
};
/** Give the VM the words of a program. They stay doubles, because -0 is not 0. */
export declare function writeWords(vm: Pick<VmExports, 'memory' | 'vm_io_buf_alloc' | 'vm_put_words'>, target: number, words: ArrayLike<number>, handle?: number): void;
/** Write a string into the VM's I/O buffer and return its length in bytes. */
export declare function writeText(vm: VmExports, text: string): number;
export declare function readText(vm: VmExports, length: number): string;
/** Copy bytes that a call left in the I/O buffer. */
export declare function readIo(vm: VmExports, length: number): Uint8Array;
/** Write the text of a message, and the bytes that it refers to. Returns the length of the text in bytes. */
export declare function writeMessage(vm: VmExports, text: string, bytes: Uint8Array[]): number;
/** Everything in a program that looks like a private name, with its `#` and without escapes */
export declare function findPrivateNames(source: string): string[];
/** Like `readText`, for the result of `vm_compile_source` */
export declare function readSource(vm: VmExports, length: number): string;
/** UTF-8 in which lone surrogates are encoded as well: `decode_source` in `bridge.rs` */
export declare function encodeSource(text: string): Uint8Array;
/** Decodes UTF-8 in which lone surrogates are encoded as well. */
export declare function decodeSource(bytes: Uint8Array): string;
/** What an instance wrote into its memory, so that others can start from there instead of doing the same work */
export interface Prepared {
    byteLength: number;
    /** Parts that differ from the memory of a new instance, with their offsets */
    parts: {
        at: number;
        words: Uint32Array;
    }[];
}
/** Every step is a bijection of the state, so any single changed word changes the result. */
export declare function checksum(words: Uint32Array): [number, number];
/** Keep the memory of an instance that is not running. */
export declare function prepare(module: WebAssembly.Module, vm: VmExports): Prepared;
/** A new instance with a prepared memory */
export declare function instantiateFrom(module: WebAssembly.Module, prepared: Prepared): VmExports;
/**
 * Save an instance that is not running. The image has everything: heap, stack, promises, pending calls.
 * `extra` is stored along with it. `host` stands for the version of the code that reads it.
 */
export declare function saveImage(module: WebAssembly.Module, vm: VmExports, extra: string, host?: number): Uint8Array;
export declare const damaged: () => Error;
/** Rebuild an instance from `saveImage`. Images that are damaged or come from another build are refused. */
export declare function loadImage(module: WebAssembly.Module, image: Uint8Array, host?: number): {
    vm: VmExports;
    extra: string;
};
