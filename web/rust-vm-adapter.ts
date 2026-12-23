/**
 * TypeScript host adapter for the `flat-js-vm` Rust linear-memory WebAssembly VM
 * including its debugger introspection & REPL evaluation protocol.
 */

export const VM_STATUS = {
    DONE: 0,
    YIELD_FUEL: 1,
    HOST_CALL: 2,
    THROWN: 3,
    COMPILE_REQUEST: 4,
    DEBUGGER_PAUSE: 5,
    ERROR: -1,
} as const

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
    name: string
}

export interface RustVmExports {
    memory: WebAssembly.Memory
    vm_new(): number
    vm_free(handle: number): void
    vm_put_word(handle: number, idx: number, word: number): void
    vm_prepare(handle: number, end: number): number
    vm_put_extra_word(handle: number, idx: number, word: number): void
    vm_prepare_extra(handle: number, end: number): number
    vm_set_current_program_source(handle: number, srcLen: number, spanCount: number): void
    vm_step(handle: number, fuel: number): number
    vm_drain_microtasks(handle: number, fuel: number): number
    vm_result_bits(handle: number): bigint
    vm_result_f64(handle: number): number
    vm_format_result(handle: number): number
    vm_format_error(handle: number): number
    vm_format_vm_error(handle: number): number
    vm_compile_source(handle: number): number
    vm_compile_flags(handle: number): number
    vm_has_private_name(handle: number, len: number): number
    vm_compile_put_word(handle: number, idx: number, word: number): void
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
    vm_host_return_new_realm_global(handle: number): number
    vm_gc_live_count(handle: number): number
    vm_snapshot(handle: number): number
    vm_snapshot_ptr(handle: number): number
    vm_set_debug_enabled(handle: number, enabled: number): void
    vm_current_prog_id(handle: number): number
    vm_current_pc(handle: number): number
    vm_frame_count(handle: number): number
    vm_debug_frames_json(handle: number): number
    vm_debug_scopes_json(handle: number, frameIndex: number): number
    vm_debug_object_props_json(handle: number, objId: number): number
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

const dec = new TextDecoder()
const enc = new TextEncoder()

let cachedModule: Promise<WebAssembly.Module> | null = null

export async function loadRustVmModule(wasmUrl: string): Promise<WebAssembly.Module> {
    if (!cachedModule) {
        cachedModule = fetch(wasmUrl)
            .then(res => {
                if (!res.ok) throw new Error(`Failed to fetch WASM (${res.status}): ${wasmUrl}`)
                return res.arrayBuffer()
            })
            .then(bytes => WebAssembly.compile(bytes))
    }
    return cachedModule
}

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
    returnUndefined(): void
    returnBoolean(b: boolean): void
    returnNumber(v: number): void
    returnString(s: string): void
    returnBits(bits: bigint): void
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
    private readonly compileFn?: (src: string, flags: number, hasPrivate: (name: string) => boolean) => number[]
    private hostYieldCheck: (() => boolean) | null = null

    constructor(
        instance: WebAssembly.Instance,
        compileFn?: (src: string, flags: number, hasPrivate: (name: string) => boolean) => number[]
    ) {
        this.exp = instance.exports as unknown as RustVmExports
        this.handle = this.exp.vm_new()
        this.compileFn = compileFn
    }

    dispose(): void {
        this.exp.vm_free(this.handle)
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
        for (let i = 0; i < words.length; i++) {
            this.exp.vm_put_word(this.handle, i, words[i])
        }
        const st = this.exp.vm_prepare(this.handle, words.length)
        if (source && fnSpans && fnSpans.length > 0 && typeof this.exp.vm_set_current_program_source === 'function') {
            this.attachSource(source, fnSpans)
        }
        return st
    }

    loadExtraProgram(words: number[], source?: string, fnSpans?: Int32Array | number[]): number {
        for (let i = 0; i < words.length; i++) {
            this.exp.vm_put_extra_word(this.handle, i, words[i])
        }
        const st = this.exp.vm_prepare_extra(this.handle, words.length)
        if (source && fnSpans && fnSpans.length > 0 && typeof this.exp.vm_set_current_program_source === 'function') {
            this.attachSource(source, fnSpans)
        }
        return st
    }

    private attachSource(source: string, fnSpans: Int32Array | number[]): void {
        const srcBytes = enc.encode(source)
        const spansArr = fnSpans instanceof Int32Array ? fnSpans : new Int32Array(fnSpans)
        const spanBytes = new Uint8Array(spansArr.buffer, spansArr.byteOffset, spansArr.byteLength)
        const total = srcBytes.length + spanBytes.length
        const ptr = this.exp.vm_io_buf_alloc(this.handle, total)
        const mem = new Uint8Array(this.exp.memory.buffer, ptr, total)
        mem.set(srcBytes, 0)
        mem.set(spanBytes, srcBytes.length)
        this.exp.vm_set_current_program_source(this.handle, srcBytes.length, (spansArr.length / 3) | 0)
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

    formatVmError(): string {
        return this.readIoString(this.exp.vm_format_vm_error(this.handle))
    }

    private handleHostCall(): void {
        const hostId = this.exp.vm_host_call_id(this.handle)
        const handler = this.hostHandlers.get(hostId)
        if (!handler) {
            this.exp.vm_host_return_bits(this.handle, TAG_UNDEFINED)
            return
        }
        const argc = this.exp.vm_host_call_argc(this.handle)
        let returned = false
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
        })
        if (!returned) {
            this.exp.vm_host_return_bits(this.handle, TAG_UNDEFINED)
        }
    }

    private handleCompileRequest(): void {
        if (!this.compileFn) {
            const len = this.writeIoString('Dynamic eval compiler not configured')
            this.exp.vm_compile_fail(this.handle, len)
            return
        }
        const srcLen = this.exp.vm_compile_source(this.handle)
        const src = this.readIoString(srcLen)
        const flags = this.exp.vm_compile_flags(this.handle)
        try {
            const words = this.compileFn(src, flags, (name: string) => {
                const len = this.writeIoString(name)
                return this.exp.vm_has_private_name(this.handle, len) !== 0
            })
            for (let i = 0; i < words.length; i++) {
                this.exp.vm_compile_put_word(this.handle, i, words[i])
            }
            this.exp.vm_compile_finish(this.handle, words.length)
        } catch (err) {
            const msg = err instanceof Error ? err.message : String(err)
            const len = this.writeIoString(msg)
            this.exp.vm_compile_fail(this.handle, len)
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
        let guard = 0
        while (guard++ < 1000) {
            const st = this.exp.vm_step(this.handle, fuel) as VmStepStatus
            if (st === VM_STATUS.HOST_CALL) {
                this.handleHostCall()
                if (this.hostYieldCheck?.()) {
                    return VM_STATUS.YIELD_FUEL
                }
                continue
            }
            if (st === VM_STATUS.COMPILE_REQUEST) {
                this.handleCompileRequest()
                continue
            }
            return st
        }
        return VM_STATUS.YIELD_FUEL
    }

    /**
     * Evaluate a compiled eval program inside a paused frame's lexical scope
     * without disturbing the suspended execution state.
     */
    evalInFrame(frameIndex: number, words: number[]): { ok: true; value: string } | { ok: false; error: string } {
        for (let i = 0; i < words.length; i++) {
            this.exp.vm_put_extra_word(this.handle, i, words[i])
        }
        const enterStatus = this.exp.vm_debug_eval_enter(this.handle, frameIndex, words.length)
        if (enterStatus !== VM_STATUS.DONE) {
            return { ok: false, error: 'Failed to prepare REPL eval program' }
        }
        try {
            let guard = 0
            while (guard++ < 2000) {
                const st = this.step(50000)
                if (st === VM_STATUS.DONE) {
                    return { ok: true, value: this.formatResult() }
                }
                if (st === VM_STATUS.THROWN) {
                    return { ok: false, error: this.formatError() }
                }
                if (st === VM_STATUS.ERROR) {
                    return { ok: false, error: this.formatVmError() }
                }
                if (st === VM_STATUS.YIELD_FUEL || st === VM_STATUS.DEBUGGER_PAUSE) {
                    continue
                }
            }
            return { ok: false, error: 'REPL evaluation exceeded fuel limit' }
        } finally {
            this.exp.vm_debug_eval_exit(this.handle)
        }
    }
}
