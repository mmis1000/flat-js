/**
 * TypeScript host adapter for the `flat-js-vm` Rust linear-memory WebAssembly VM
 * including its native ES module FFI, debugger introspection, and REPL evaluation protocol.
 */

import type { CompileOptions, DebugInfo } from '../src/compiler'
import { EvalFlag, getProgramFunctionSpans, getProgramSource } from '../src/compiler/shared'
import { decodeSource, instantiate, loadImage, Program, saveImage, VM, writeWords, type VmExports } from '../src/embed/image'
import { loadPortable, savePortable } from '../src/embed/portable'
import { boot } from '../src/embed/session'
import type { CompiledModule, ModuleRequest } from '../src/compiler/module'
import { nativeCompilerBindings } from '../src/embed/native-compiler'
import { resolveFile, type SourceFile } from './module-project'
import { BREAKPOINT, SourceStops } from './breakpoints'

export const VM_STATUS = {
    DONE: 0,
    YIELD_FUEL: 1,
    HOST_CALL: 2,
    THROWN: 3,
    COMPILE_REQUEST: 4,
    DEBUGGER_PAUSE: 5,
    TIME_REQUEST: 6,
    WAITING: 7,
    ERROR: -1,
} as const

/** `GLOBAL_SCOPE_FRAME` in `debug.rs` */
const GLOBAL_SCOPE_FRAME = 0xffffffff

export type VmStepStatus = typeof VM_STATUS[keyof typeof VM_STATUS]

export interface RustDebugValueDesc {
    type: string
    preview: string
    uninitialized: boolean
    expandable: boolean
    refId: number | null
}

export interface RustDebugBinding extends RustDebugValueDesc {
    name: string
}

export interface RustDebugScope {
    id: number
    isGlobal: boolean
    envKind: number
    bindings: RustDebugBinding[]
}

export interface RustDebugFrame {
    index: number
    stackIndex: number
    progId: number
    pc: number
    scopeId: number
    active: boolean
    isTopLevel: boolean
    /** Native code that works for the function under it. It has no code of its own. */
    isNative: boolean
    name: string
}

export interface RustVmExports {
    memory: WebAssembly.Memory
    vm_new(): number
    vm_free(handle: number): void
    vm_stop(handle: number): void
    vm_put_words(handle: number, target: number, count: number): number
    vm_prepare(handle: number, end: number): number
    vm_prepare_extra(handle: number, end: number): number
    vm_set_program_source(handle: number, progId: number, srcLen: number, spanCount: number): void
    vm_seed_random(handle: number, seed: bigint): void
    vm_step(handle: number, fuel: number): number
    vm_set_debug_stops(handle: number, progId: number, count: number): number
    vm_step_until_stop(handle: number, fuel: number, location: number, maxDepth: number, breakpoints: number): number
    vm_debug_step_count(handle: number): number
    vm_debug_stop_word(handle: number): number
    vm_drain_microtasks(handle: number, fuel: number): number
    vm_result_bits(handle: number): bigint
    vm_result_f64(handle: number): number
    vm_format_result(handle: number): number
    vm_format_error(handle: number): number
    vm_format_vm_error(handle: number): number
    vm_inspect_result(handle: number): number
    vm_inspect_error(handle: number): number
    vm_inspect_arg(handle: number, i: number): number
    vm_compile_source(handle: number): number
    vm_compile_flags(handle: number): number
    vm_compile_body_start(handle: number): number
    vm_has_private_name(handle: number, len: number): number
    vm_compile_finish(handle: number, end: number): number
    vm_compile_fail(handle: number, msgLen: number): number
    vm_io_buf_ptr(handle: number): number
    vm_io_buf_alloc(handle: number, len: number): number
    vm_define_host_global(handle: number, nameLen: number, hostId: number): void
    vm_host_call_id(handle: number): number
    vm_host_call_argc(handle: number): number
    vm_host_call_arg_bits(handle: number, idx: number): bigint
    vm_host_call_arg_string(handle: number, idx: number): number
    vm_host_return_bits(handle: number, bits: bigint): number
    vm_host_return_string(handle: number, len: number): number
    vm_host_return_f64(handle: number, v: number): number
    vm_host_throw(handle: number, classLen: number, msgLen: number): number
    vm_host_return_new_realm_global(handle: number): number
    vm_gc_live_count(handle: number): number
    vm_module_alloc(handle: number, urlLen: number): number
    vm_module_load_bytecode(handle: number, modId: number, bodyOffset: number, end: number): number
    vm_module_prog_id(handle: number, modId: number): number
    vm_module_bind_import(handle: number, modId: number, targetModId: number, localLen: number, exportLen: number): void
    vm_module_finish_namespace(handle: number, modId: number, count: number): void
    vm_module_start_evaluate(handle: number, modId: number): number
    vm_module_mark_finished(handle: number, modId: number, failed: number): void
    vm_module_set_deps(handle: number, modId: number, hasTla: number, depCount: number, asyncCount: number): void
    vm_module_bind_deferred_import(handle: number, modId: number, targetModId: number, localLen: number): void
    vm_set_debug_enabled(handle: number, enabled: number): void
    vm_current_prog_id(handle: number): number
    vm_current_pc(handle: number): number
    vm_frame_count(handle: number): number
    vm_debug_frames_json(handle: number): number
    vm_debug_scopes_json(handle: number, frameIndex: number): number
    vm_debug_object_props_json(handle: number, objId: number): number
    vm_debug_eval_flags(handle: number, frameIndex: number): number
    vm_debug_has_private_name(handle: number, frameIndex: number, len: number): number
    vm_debug_eval_enter(handle: number, frameIndex: number, end: number): number
    vm_debug_eval_exit(handle: number): void
}

const QNAN_TAG_BASE = 0xfff8_0000_0000_0000n
const TAG_INT32_BASE = 0xfff8_0000_0000_0000n
const TAG_FALSE = 0xfff8_0001_0000_0000n
const TAG_TRUE = 0xfff8_0001_0000_0001n
const TAG_NULL = 0xfff8_0002_0000_0000n
const TAG_UNDEFINED = 0xfff8_0003_0000_0000n
const TAG_MASK = 0xffff_ffff_0000_0000n

const dec = new TextDecoder('utf-8', { ignoreBOM: true })
const enc = new TextEncoder()

export function decodeNanBoxPrimitive(rawBits: bigint): number | boolean | null | undefined {
    const bits = BigInt.asUintN(64, rawBits)
    if (bits < QNAN_TAG_BASE) {
        const buf = new ArrayBuffer(8)
        const dv = new DataView(buf)
        dv.setBigUint64(0, bits, true)
        return dv.getFloat64(0, true)
    }
    if (bits === TAG_UNDEFINED) return undefined
    if (bits === TAG_NULL) return null
    if (bits === TAG_FALSE) return false
    if (bits === TAG_TRUE) return true
    if ((bits & TAG_MASK) === TAG_INT32_BASE) {
        return Number(bits & 0xffff_ffffn) | 0
    }
    return undefined
}

export type RustHostHandler = (ctx: {
    hostId: number
    argc: number
    argBits(i: number): bigint
    argNumber(i: number): number
    argString(i: number): string
    /** Text as in the console of a browser. No code of the program runs for it, as a getter or a trap of a proxy. */
    argInspect(i: number): string
    returnUndefined(): void
    returnBoolean(b: boolean): void
    returnNumber(v: number): void
    returnString(s: string): void
    returnBits(bits: bigint): void
    /** Leave the host call unanswered so the VM stays suspended until `resumeHost*` is called. */
    suspend(): void
}) => void

export interface RustVmCompileRequest {
    source: string
    flags: number
}

export class RustVmSession {
    readonly exp: RustVmExports
    readonly handle: number
    private readonly hostHandlers = new Map<number, RustHostHandler>()
    private nextHostId = 100
    private readonly sourceCompiler?: ReturnType<typeof nativeCompilerBindings>
    private hostYieldCheck: (() => boolean) | null = null
    private readonly stops = new SourceStops()
    private readonly snapshotVm?: VmExports
    private waitOffset = 0

    /** A module reuses the initial image. An empty instance creates its own VM.
     * Only the embedding API's booted exports support portable snapshots. */
    constructor(
        vm: WebAssembly.Module | WebAssembly.Instance | VmExports,
        compiler?: WebAssembly.Module,
        restoringImage = false
    ) {
        // Modules and instances can come from another window or realm.
        if ('exports' in vm) {
            this.exp = vm.exports as unknown as RustVmExports
            this.handle = this.exp.vm_new()
        } else {
            if ('vm_new' in vm) this.snapshotVm = vm
            else vm = instantiate(vm)
            this.exp = vm as unknown as RustVmExports
            this.handle = VM
        }
        if (compiler) this.sourceCompiler = nativeCompilerBindings(compiler)
        if (!restoringImage) this.exp.vm_seed_random(this.handle, crypto.getRandomValues(new BigUint64Array(1))[0])
    }

    get compiler() {
        if (!this.sourceCompiler) throw new Error('This VM has no compiler')
        return this.sourceCompiler
    }

    /** Wait deadlines use the worker's monotonic clock. A replacement worker has a new time origin. */
    restoreWaitClock(now: number) {
        this.waitOffset = now - performance.now()
    }

    waitNow(): number {
        return performance.now() + this.waitOffset
    }

    dispose(): void {
        this.exp.vm_free(this.handle)
    }

    /** Give up what runs, and the promise jobs that wait. The globals and everything else stay. */
    stop(): void {
        this.exp.vm_stop(this.handle)
    }

    /** Save the VM, if it was made by `boot`. `isIdle` means that no code is paused. */
    snapshot(module: WebAssembly.Module, isIdle: boolean): Uint8Array {
        if (!this.snapshotVm) throw new Error('This VM has no snapshots')
        return savePortable(module, this.snapshotVm, isIdle, '', () => boot(module))
    }

    /** Continue from a snapshot, in a VM that did nothing yet. Host functions need the same order as in the saved one. */
    restore(image: Uint8Array, hostFunctions: RustHostHandler[]): void {
        if (!this.snapshotVm) throw new Error('This VM has no snapshots')
        loadPortable(this.snapshotVm, image)
        this.bindHostFunctions(hostFunctions)
    }

    /** Fast same-build binary image snapshot of the entire VM state, including a suspended host call. */
    snapshotImage(module: WebAssembly.Module): Uint8Array {
        if (!this.snapshotVm) throw new Error('This VM has no snapshots')
        return saveImage(module, this.snapshotVm, '')
    }

    /** Attach host handlers (in original registration order) to a session restored from `loadImage`. */
    bindHostFunctions(hostFunctions: RustHostHandler[]): void {
        for (const handler of hostFunctions) this.hostHandlers.set(this.nextHostId++, handler)
    }

    /** Answer a previously suspended host call with a string. */
    resumeHostString(s: string): void {
        const len = this.writeIoString(s)
        this.exp.vm_host_return_string(this.handle, len)
    }

    /** Answer a previously suspended host call with a number. */
    resumeHostNumber(v: number): void {
        this.exp.vm_host_return_f64(this.handle, v)
    }

    /** Answer a previously suspended host call with `undefined`. */
    resumeHostUndefined(): void {
        this.exp.vm_host_return_bits(this.handle, TAG_UNDEFINED)
    }

    /** Answer a previously suspended host call by throwing an error in the guest. */
    resumeHostThrow(className: string, message: string): void {
        const clsBytes = enc.encode(className)
        const msgBytes = enc.encode(message)
        const ptr = this.exp.vm_io_buf_alloc(this.handle, clsBytes.length + msgBytes.length)
        const mem = new Uint8Array(this.exp.memory.buffer, ptr, clsBytes.length + msgBytes.length)
        mem.set(clsBytes, 0)
        mem.set(msgBytes, clsBytes.length)
        this.exp.vm_host_throw(this.handle, clsBytes.length, msgBytes.length)
    }

    private readIoString(len: number): string {
        if (len <= 0) return ''
        const ptr = this.exp.vm_io_buf_ptr(this.handle)
        return dec.decode(new Uint8Array(this.exp.memory.buffer, ptr, len))
    }

    private writeIoString(s: string): number {
        const bytes = enc.encode(s)
        const ptr = this.exp.vm_io_buf_alloc(this.handle, bytes.length)
        new Uint8Array(this.exp.memory.buffer, ptr, bytes.length).set(bytes)
        return bytes.length
    }

    registerHostFunction(name: string, handler: RustHostHandler): number {
        const id = this.nextHostId++
        this.hostHandlers.set(id, handler)
        const len = this.writeIoString(name)
        this.exp.vm_define_host_global(this.handle, len, id)
        return id
    }

    loadProgram(words: number[], source?: string, fnSpans?: Int32Array | number[]): number {
        writeWords(this.exp, Program.Main, words, this.handle)
        const st = this.exp.vm_prepare(this.handle, words.length)
        if (st === VM_STATUS.DONE) {
            this.stops.reset()
            this.setProgramSource(0, source, fnSpans)
        }
        return st
    }

    loadExtraProgram(words: number[], source?: string, fnSpans?: Int32Array | number[]): number {
        writeWords(this.exp, Program.Extra, words, this.handle)
        const st = this.exp.vm_prepare_extra(this.handle, words.length)
        if (st === VM_STATUS.DONE) {
            this.stops.forget(this.getCurrentProgId())
            this.setProgramSource(this.getCurrentProgId(), source, fnSpans)
        }
        return st
    }

    moduleAlloc(url: string): number {
        const len = this.writeIoString(url)
        return this.exp.vm_module_alloc(this.handle, len)
    }

    moduleLoadBytecode(
        modId: number,
        words: number[],
        bodyOffset: number,
        source?: string,
        fnSpans?: Int32Array | number[]
    ): { status: number; progId: number } {
        writeWords(this.exp, Program.Extra, words, this.handle)
        const status = this.exp.vm_module_load_bytecode(this.handle, modId, bodyOffset, words.length)
        const progId = this.exp.vm_module_prog_id(this.handle, modId)
        if (status === VM_STATUS.DONE) {
            this.stops.forget(progId)
            this.setProgramSource(progId, source, fnSpans)
        }
        return { status, progId }
    }

    moduleProgId(modId: number): number {
        return this.exp.vm_module_prog_id(this.handle, modId)
    }

    moduleBindImport(modId: number, targetModId: number, localName: string, exportName: string | null): void {
        const lBytes = enc.encode(localName)
        if (exportName === null) {
            const ptr = this.exp.vm_io_buf_alloc(this.handle, lBytes.length)
            new Uint8Array(this.exp.memory.buffer, ptr, lBytes.length).set(lBytes)
            this.exp.vm_module_bind_import(this.handle, modId, targetModId, lBytes.length, 0)
            return
        }
        const eBytes = enc.encode(exportName)
        const ptr = this.exp.vm_io_buf_alloc(this.handle, lBytes.length + eBytes.length)
        const mem = new Uint8Array(this.exp.memory.buffer, ptr, lBytes.length + eBytes.length)
        mem.set(lBytes, 0)
        mem.set(eBytes, lBytes.length)
        this.exp.vm_module_bind_import(this.handle, modId, targetModId, lBytes.length, eBytes.length)
    }

    moduleBindDeferredImport(modId: number, targetModId: number, localName: string): void {
        const lBytes = enc.encode(localName)
        const ptr = this.exp.vm_io_buf_alloc(this.handle, lBytes.length)
        new Uint8Array(this.exp.memory.buffer, ptr, lBytes.length).set(lBytes)
        this.exp.vm_module_bind_deferred_import(this.handle, modId, targetModId, lBytes.length)
    }

    moduleFinishNamespace(
        modId: number,
        entries: Array<{ exportName: string; targetModId: number; targetLocalName: string }>
    ): void {
        const encoded = entries.map(item => ({
            eBytes: enc.encode(item.exportName),
            tModId: item.targetModId,
            tBytes: enc.encode(item.targetLocalName),
        }))
        let totalBytes = 0
        for (const item of encoded) totalBytes += 12 + item.eBytes.length + item.tBytes.length
        const ptr = this.exp.vm_io_buf_alloc(this.handle, totalBytes)
        const mem = new Uint8Array(this.exp.memory.buffer, ptr, totalBytes)
        const dv = new DataView(this.exp.memory.buffer, ptr, totalBytes)
        let off = 0
        for (const item of encoded) {
            dv.setUint32(off, item.eBytes.length, true)
            dv.setUint32(off + 4, item.tModId, true)
            dv.setUint32(off + 8, item.tBytes.length, true)
            off += 12
            mem.set(item.eBytes, off)
            off += item.eBytes.length
            mem.set(item.tBytes, off)
            off += item.tBytes.length
        }
        this.exp.vm_module_finish_namespace(this.handle, modId, encoded.length)
    }

    moduleSetDeps(modId: number, hasTla: boolean, depModIds: number[], asyncModIds: number[]): void {
        const ids = [...depModIds, ...asyncModIds]
        const ptr = this.exp.vm_io_buf_alloc(this.handle, ids.length * 4)
        const dv = new DataView(this.exp.memory.buffer, ptr, ids.length * 4)
        for (let i = 0; i < ids.length; i++) dv.setUint32(i * 4, ids[i], true)
        this.exp.vm_module_set_deps(this.handle, modId, hasTla ? 1 : 0, depModIds.length, asyncModIds.length)
    }

    moduleStartEvaluate(modId: number): number {
        return this.exp.vm_module_start_evaluate(this.handle, modId)
    }

    moduleMarkFinished(modId: number, failed: boolean): void {
        this.exp.vm_module_mark_finished(this.handle, modId, failed ? 1 : 0)
    }

    setProgramSource(progId: number, source?: string, fnSpans?: Int32Array | number[]): void {
        if (!source || !fnSpans || fnSpans.length === 0) return
        const srcBytes = enc.encode(source)
        const spansArr = fnSpans instanceof Int32Array ? fnSpans : new Int32Array(fnSpans)
        const spanBytes = new Uint8Array(spansArr.buffer, spansArr.byteOffset, spansArr.byteLength)
        const total = srcBytes.length + spanBytes.length
        const ptr = this.exp.vm_io_buf_alloc(this.handle, total)
        const mem = new Uint8Array(this.exp.memory.buffer, ptr, total)
        mem.set(srcBytes, 0)
        mem.set(spanBytes, srcBytes.length)
        this.exp.vm_set_program_source(this.handle, progId, srcBytes.length, (spansArr.length / 3) | 0)
    }

    setDebugEnabled(enabled: boolean): void {
        this.exp.vm_set_debug_enabled(this.handle, enabled ? 1 : 0)
    }

    getCurrentProgId(): number {
        return this.exp.vm_current_prog_id(this.handle)
    }

    getCurrentPc(): number {
        return this.exp.vm_current_pc(this.handle)
    }

    getFrameCount(): number {
        return this.exp.vm_frame_count(this.handle)
    }

    getFrames(): RustDebugFrame[] {
        const len = this.exp.vm_debug_frames_json(this.handle)
        if (len <= 0) return []
        try {
            return JSON.parse(this.readIoString(len)) as RustDebugFrame[]
        } catch {
            return []
        }
    }

    getScopes(frameIndex = 0): RustDebugScope[] {
        const len = this.exp.vm_debug_scopes_json(this.handle, frameIndex)
        if (len <= 0) return []
        try {
            return JSON.parse(this.readIoString(len)) as RustDebugScope[]
        } catch {
            return []
        }
    }

    /** The global scope, also while nothing runs */
    getGlobalScopes(): RustDebugScope[] {
        return this.getScopes(GLOBAL_SCOPE_FRAME)
    }

    getObjectProps(refId: number): RustDebugBinding[] {
        const len = this.exp.vm_debug_object_props_json(this.handle, refId)
        if (len <= 0) return []
        try {
            return JSON.parse(this.readIoString(len)) as RustDebugBinding[]
        } catch {
            return []
        }
    }

    formatResult(): string {
        return this.readIoString(this.exp.vm_format_result(this.handle))
    }

    formatError(): string {
        return this.readIoString(this.exp.vm_format_error(this.handle))
    }

    /** Text as in the console of a browser. No code of the program runs for it. */
    inspectResult(): string {
        return this.readIoString(this.exp.vm_inspect_result(this.handle))
    }

    inspectError(): string {
        return this.readIoString(this.exp.vm_inspect_error(this.handle))
    }

    formatVmError(): string {
        return this.readIoString(this.exp.vm_format_vm_error(this.handle))
    }

    private handleHostCall(): boolean {
        const hostId = this.exp.vm_host_call_id(this.handle)
        const handler = this.hostHandlers.get(hostId)
        if (!handler) {
            this.exp.vm_host_return_bits(this.handle, TAG_UNDEFINED)
            return true
        }
        const argc = this.exp.vm_host_call_argc(this.handle)
        let returned = false
        let suspended = false
        handler({
            hostId,
            argc,
            argBits: (i: number) => this.exp.vm_host_call_arg_bits(this.handle, i),
            argNumber: (i: number) => {
                const v = decodeNanBoxPrimitive(this.exp.vm_host_call_arg_bits(this.handle, i))
                return typeof v === 'number' ? v : Number(v)
            },
            argString: (i: number) => {
                const len = this.exp.vm_host_call_arg_string(this.handle, i)
                return this.readIoString(len)
            },
            argInspect: (i: number) => this.readIoString(this.exp.vm_inspect_arg(this.handle, i)),
            returnUndefined: () => {
                if (returned) return
                returned = true
                this.exp.vm_host_return_bits(this.handle, TAG_UNDEFINED)
            },
            returnBoolean: (b: boolean) => {
                if (returned) return
                returned = true
                this.exp.vm_host_return_bits(this.handle, b ? TAG_TRUE : TAG_FALSE)
            },
            returnNumber: (v: number) => {
                if (returned) return
                returned = true
                this.exp.vm_host_return_f64(this.handle, v)
            },
            returnString: (s: string) => {
                if (returned) return
                returned = true
                const len = this.writeIoString(s)
                this.exp.vm_host_return_string(this.handle, len)
            },
            returnBits: (bits: bigint) => {
                if (returned) return
                returned = true
                this.exp.vm_host_return_bits(this.handle, bits)
            },
            suspend: () => {
                if (returned) return
                returned = true
                suspended = true
            },
        })
        if (!returned) {
            this.exp.vm_host_return_bits(this.handle, TAG_UNDEFINED)
        }
        return !suspended
    }

    /** Gives `THROWN` if the code was refused and nothing in the VM catches the error. The VM must not run on then. */
    private handleCompileRequest(): VmStepStatus {
        if (!this.sourceCompiler) {
            const len = this.writeIoString('Dynamic eval compiler not configured')
            return this.exp.vm_compile_fail(this.handle, len) as VmStepStatus
        }
        const srcLen = this.exp.vm_compile_source(this.handle)
        const src = decodeSource(new Uint8Array(this.exp.memory.buffer, this.exp.vm_io_buf_ptr(this.handle), srcLen))
        const flags = this.exp.vm_compile_flags(this.handle)
        try {
            const [words] = this.compiler.compile(src, {
                evalMode: true,
                runtimeEval: (flags & EvalFlag.RuntimeEval) !== 0,
                withStrict: (flags & EvalFlag.Strict) !== 0,
                allowDirectEvalNewTarget: (flags & EvalFlag.NewTarget) !== 0,
                allowDirectEvalSuperProperty: (flags & EvalFlag.SuperProperty) !== 0,
                allowDirectEvalSuperCall: (flags & EvalFlag.SuperCall) !== 0,
                inClassInitializer: (flags & EvalFlag.InClassInitializer) !== 0,
                dynamicBodyStart: this.exp.vm_compile_body_start(this.handle),
                hasPrivateName: name => this.exp.vm_has_private_name(this.handle, this.writeIoString(name)) !== 0,
            })
            writeWords(this.exp, Program.Eval, words, this.handle)
            if (this.exp.vm_compile_finish(this.handle, words.length) === VM_STATUS.DONE) {
                this.setProgramSource(this.getCurrentProgId(), getProgramSource(words), getProgramFunctionSpans(words))
            }
            return VM_STATUS.YIELD_FUEL
        } catch (err) {
            const msg = err instanceof Error ? err.message : String(err)
            const len = this.writeIoString(msg)
            return this.exp.vm_compile_fail(this.handle, len) as VmStepStatus
        }
    }

    /**
     * Step the VM by `fuel` instructions, transparently servicing host calls
     * and dynamic compile requests.
     */
    setHostYieldCheck(fn: (() => boolean) | null): void {
        this.hostYieldCheck = fn
    }

    step(fuel: number): VmStepStatus {
        return this.finishStep(this.exp.vm_step(this.handle, fuel) as VmStepStatus, fuel)
    }

    setDebugStops(files: SourceFile[], programs: LinkedRustProject['progMap']): void {
        this.stops.update(files, programs, (id, words) => {
            const ptr = this.exp.vm_io_buf_alloc(this.handle, words.byteLength)
            new Uint8Array(this.exp.memory.buffer, ptr, words.byteLength).set(new Uint8Array(words.buffer))
            if (this.exp.vm_set_debug_stops(this.handle, id, words.length) !== VM_STATUS.DONE) {
                throw new Error('Failed to set Rust debugger source locations')
            }
        })
    }

    sourceLocation(program: number, range: [number, number, number, number] | undefined): number {
        return this.stops.location(program, range)
    }

    currentLocation(): number {
        return this.exp.vm_debug_stop_word(this.handle) & ~BREAKPOINT
    }

    atBreakpoint(): boolean {
        return (this.exp.vm_debug_stop_word(this.handle) & BREAKPOINT) !== 0
    }

    get stepCount(): number {
        return this.exp.vm_debug_step_count(this.handle)
    }

    /** Check the starting breakpoint in the caller. A host service resumes
     * with one instruction, just as it does in the single-step loop. */
    stepUntilStop(fuel: number, location: number, maxDepth = 0xffffffff, breakpoints = false): VmStepStatus {
        const status = this.exp.vm_step_until_stop(this.handle, fuel, location, maxDepth, +breakpoints)
        return this.finishStep(status as VmStepStatus, 1)
    }

    private finishStep(st: VmStepStatus, fuel: number): VmStepStatus {
        while (true) {
            if (st === VM_STATUS.TIME_REQUEST) {
                this.exp.vm_host_return_f64(this.handle, this.exp.vm_host_call_argc(this.handle) ? this.waitNow() : Date.now())
            } else if (st === VM_STATUS.HOST_CALL) {
                if (!this.handleHostCall()) {
                    return VM_STATUS.HOST_CALL
                }
            } else if (st === VM_STATUS.COMPILE_REQUEST) {
                const status = this.handleCompileRequest()
                if (status !== VM_STATUS.YIELD_FUEL) return status
            } else {
                return st
            }
            if (this.hostYieldCheck?.()) return VM_STATUS.YIELD_FUEL
            st = this.exp.vm_step(this.handle, fuel) as VmStepStatus
        }
    }

    drainMicrotasks(fuel: number): VmStepStatus {
        while (true) {
            const st = this.exp.vm_drain_microtasks(this.handle, fuel) as VmStepStatus
            if (st === VM_STATUS.TIME_REQUEST) {
                this.exp.vm_host_return_f64(this.handle, this.exp.vm_host_call_argc(this.handle) ? this.waitNow() : Date.now())
            } else if (st === VM_STATUS.HOST_CALL) {
                if (!this.handleHostCall()) {
                    return VM_STATUS.HOST_CALL
                }
            } else if (st === VM_STATUS.COMPILE_REQUEST) {
                const status = this.handleCompileRequest()
                if (status !== VM_STATUS.YIELD_FUEL) return status
            } else {
                return st
            }
            if (this.hostYieldCheck?.()) return VM_STATUS.YIELD_FUEL
        }
    }

    /**
     * The options that code for `evalInFrame` has to be compiled with: the names and the syntax that the frame's class or function
     * gives it, such as `#private`, `super.x` and `new.target`
     */
    frameCompileOptions(frameIndex: number): CompileOptions {
        const flags = this.exp.vm_debug_eval_flags(this.handle, frameIndex)
        return {
            evalMode: true,
            allowDirectEvalNewTarget: (flags & EvalFlag.NewTarget) !== 0,
            allowDirectEvalSuperProperty: (flags & EvalFlag.SuperProperty) !== 0,
            allowDirectEvalSuperCall: (flags & EvalFlag.SuperCall) !== 0,
            inClassInitializer: (flags & EvalFlag.InClassInitializer) !== 0,
            hasPrivateName: name => this.exp.vm_debug_has_private_name(this.handle, frameIndex, this.writeIoString(name)) !== 0,
        }
    }

    /**
     * Evaluate a compiled eval program inside a paused frame's lexical scope
     * without disturbing the suspended execution state.
     */
    evalInFrame(frameIndex: number, words: number[]): { ok: true; value: string } | { ok: false; error: string } {
        writeWords(this.exp, Program.Extra, words, this.handle)
        const enterStatus = this.exp.vm_debug_eval_enter(this.handle, frameIndex, words.length)
        if (enterStatus !== VM_STATUS.DONE) {
            return { ok: false, error: 'Failed to prepare REPL eval program' }
        }
        this.setProgramSource(this.getCurrentProgId(), getProgramSource(words), getProgramFunctionSpans(words))
        try {
            while (true) {
                const st = this.step(50000)
                if (st === VM_STATUS.DONE) {
                    return { ok: true, value: this.inspectResult() }
                }
                if (st === VM_STATUS.THROWN) {
                    return { ok: false, error: this.inspectError() }
                }
                if (st === VM_STATUS.ERROR) {
                    return { ok: false, error: this.formatVmError() }
                }
                if (st === VM_STATUS.YIELD_FUEL || st === VM_STATUS.DEBUGGER_PAUSE) {
                    continue
                }
            }
        } finally {
            this.exp.vm_debug_eval_exit(this.handle)
        }
    }
}

export interface LoadedRustModule {
    id: string
    vmModId: number
    progId: number
    compiled: CompiledModule
}

export interface LinkedRustProject {
    order: LoadedRustModule[]
    progMap: Map<number, { name: string; info: DebugInfo }>
}

const AMBIGUOUS_EXPORT = Symbol('ambiguous')

interface GraphNode {
    id: string
    compiled: CompiledModule
    deps: Map<ModuleRequest, GraphNode>
    vmModId: number
    progId: number
}

type ResolvedBinding = { rec: GraphNode; name: string | null } | typeof AMBIGUOUS_EXPORT | null

/**
 * Compile, link, and instantiate an ES module project natively inside a `RustVmSession`
 * using the VM's `vm_module_*` FFI (live module bindings, exotic namespaces, per-module `progId`).
 */
export function linkAndLoadRustModules(
    session: RustVmSession,
    files: SourceFile[],
    entryId: string
): LinkedRustProject {
    const fileMap = new Map<string, SourceFile>()
    for (const f of files) fileMap.set(f.name, f)

    const nodes = new Map<string, GraphNode>()
    const orderNodes: GraphNode[] = []
    const visited = new Set<string>()

    const loadNode = (id: string): GraphNode => {
        const existing = nodes.get(id)
        if (existing) return existing
        const file = fileMap.get(id)
        if (!file) throw new Error('Missing file ' + id)
        let compiled: CompiledModule
        try {
            compiled = session.compiler.compileModule(file.code, { range: true })
        } catch (err) {
            throw new Error(id + ' — ' + String(err))
        }
        if (compiled.hasAwait) {
            throw new Error('Use an async function for await in the step debugger')
        }
        const node: GraphNode = {
            id,
            compiled,
            deps: new Map(),
            vmModId: -1,
            progId: -1,
        }
        nodes.set(id, node)
        for (const req of compiled.requests) {
            const targetId = resolveFile(req.specifier, id)
            if (!fileMap.has(targetId)) {
                throw new Error(id + ' cannot import ' + req.specifier)
            }
            node.deps.set(req, loadNode(targetId))
        }
        return node
    }

    const root = loadNode(entryId)

    const visitPostOrder = (node: GraphNode) => {
        if (visited.has(node.id)) return
        visited.add(node.id)
        for (const req of node.compiled.requests) {
            const dep = node.deps.get(req)
            if (dep) visitPostOrder(dep)
        }
        orderNodes.push(node)
    }
    visitPostOrder(root)

    const resolveExport = (rec: GraphNode, exportName: string, seen = new Set<string>()): ResolvedBinding => {
        const key = rec.id + '\0' + exportName
        if (seen.has(key)) return null
        seen.add(key)
        const direct = rec.compiled.exports.get(exportName)
        if (direct !== undefined) {
            if (typeof direct === 'string') return { rec, name: direct }
            const dep = rec.deps.get(direct.request)
            if (!dep) return null
            if (direct.name === null) return { rec: dep, name: null }
            return resolveExport(dep, direct.name, seen)
        }
        if (exportName === 'default') return null
        let found: { rec: GraphNode; name: string | null } | null = null
        for (const req of rec.compiled.stars) {
            const dep = rec.deps.get(req)
            if (!dep) continue
            const res = resolveExport(dep, exportName, seen)
            if (res === AMBIGUOUS_EXPORT) return AMBIGUOUS_EXPORT
            if (res) {
                if (!found) found = res
                else if (found.rec !== res.rec || found.name !== res.name) return AMBIGUOUS_EXPORT
            }
        }
        return found
    }

    /** The modules with top-level `await` among `rec` and what it needs, which `import defer` can not defer */
    const asyncDependencies = (rec: GraphNode, seen = new Set<GraphNode>()): number[] => {
        if (seen.has(rec)) return []
        seen.add(rec)
        if (rec.compiled.hasAwait) return [rec.vmModId]
        return rec.compiled.requests.flatMap(req => asyncDependencies(rec.deps.get(req)!, seen))
    }

    const collectExportedNames = (rec: GraphNode, seen = new Set<GraphNode>()): Set<string> => {
        if (seen.has(rec)) return new Set()
        seen.add(rec)
        const names = new Set<string>(rec.compiled.exports.keys())
        for (const req of rec.compiled.stars) {
            const dep = rec.deps.get(req)
            if (!dep) continue
            for (const n of collectExportedNames(dep, seen)) {
                if (n !== 'default') names.add(n)
            }
        }
        return names
    }

    // Validate all static imports before touching VM state
    for (const rec of orderNodes) {
        for (const [localName, ref] of rec.compiled.imports.entries()) {
            const dep = rec.deps.get(ref.request)
            if (!dep) throw new Error(`Missing dependency ${ref.request.specifier} in ${rec.id}`)
            if (ref.name !== null) {
                const res = resolveExport(dep, ref.name)
                if (res === AMBIGUOUS_EXPORT) {
                    throw new SyntaxError(`Ambiguous indirect export '${ref.name}' imported as '${localName}' in ${rec.id}`)
                }
                if (!res) {
                    throw new SyntaxError(`The requested module '${ref.request.specifier}' does not provide an export named '${ref.name}'`)
                }
            }
        }
    }

    // 1. Allocate module records in the Rust VM
    for (const rec of orderNodes) {
        rec.vmModId = session.moduleAlloc(rec.id)
    }

    // 2. Load each module's bytecode, attach its source + fn spans to its progId, and hoist declarations
    for (const rec of orderNodes) {
        const { status, progId } = session.moduleLoadBytecode(
            rec.vmModId,
            rec.compiled.program,
            rec.compiled.bodyOffset,
            getProgramSource(rec.compiled.program),
            getProgramFunctionSpans(rec.compiled.program)
        )
        if (status === VM_STATUS.THROWN) {
            throw new Error(`Module instantiation error in ${rec.id}: ${session.formatError()}`)
        }
        if (status !== VM_STATUS.DONE) {
            throw new Error(`Failed to load module bytecode for ${rec.id}`)
        }
        rec.progId = progId
    }

    // 3. Finalize module namespace objects
    for (const rec of orderNodes) {
        const names = [...collectExportedNames(rec)].sort()
        const entries: Array<{ exportName: string; targetModId: number; targetLocalName: string }> = []
        for (const ename of names) {
            const res = resolveExport(rec, ename)
            if (!res || res === AMBIGUOUS_EXPORT) continue
            entries.push({
                exportName: ename,
                targetModId: res.rec.vmModId,
                targetLocalName: res.name === null ? '' : res.name,
            })
        }
        session.moduleFinishNamespace(rec.vmModId, entries)
    }

    // 4. Register dependencies and live import bindings on each module_env
    for (const rec of orderNodes) {
        const eagerDeps = new Set(rec.compiled.requests.flatMap(req => {
            const dep = rec.deps.get(req)!
            return req.phase === 'defer' ? asyncDependencies(dep) : [dep.vmModId]
        }))
        session.moduleSetDeps(rec.vmModId, !!rec.compiled.hasAwait, [...eagerDeps], asyncDependencies(rec))

        for (const [localName, ref] of rec.compiled.imports.entries()) {
            const dep = rec.deps.get(ref.request)!
            if (ref.name === null) {
                if (ref.request.phase === 'defer') {
                    session.moduleBindDeferredImport(rec.vmModId, dep.vmModId, localName)
                } else {
                    session.moduleBindImport(rec.vmModId, dep.vmModId, localName, null)
                }
            } else {
                const res = resolveExport(dep, ref.name)
                if (!res || res === AMBIGUOUS_EXPORT) continue
                session.moduleBindImport(rec.vmModId, res.rec.vmModId, localName, res.name)
            }
        }
    }

    const progMap = new Map<number, { name: string; info: DebugInfo }>()
    const order: LoadedRustModule[] = orderNodes.map(rec => {
        if (rec.compiled.debugInfo) {
            progMap.set(rec.progId, { name: rec.id, info: rec.compiled.debugInfo })
        }
        return {
            id: rec.id,
            vmModId: rec.vmModId,
            progId: rec.progId,
            compiled: rec.compiled,
        }
    })

    return { order, progMap }
}
