import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { compile } from './compiler'
import { getProgramFunctionSpans, getProgramSource } from './compiler/shared'

export const RUST_VM_STATUS_DONE = 0
export const RUST_VM_STATUS_YIELD_FUEL = 1
export const RUST_VM_STATUS_HOST_CALL = 2
export const RUST_VM_STATUS_THROWN = 3
export const RUST_VM_STATUS_COMPILE_REQUEST = 4
export const RUST_VM_STATUS_TIME_REQUEST = 6
export const RUST_VM_STATUS_ERROR = -1

const QNAN_TAG_BASE = 0xfff8000000000000n
const TAG_INT32 = 0n
const TAG_BOOL = 1n
const TAG_NULL = 2n
const TAG_UNDEFINED = 3n
const TAG_STR = 6n

export interface RustVmWasmExports {
    memory: WebAssembly.Memory
    vm_new(): number
    vm_free(handle: number): void
    vm_put_word(handle: number, idx: number, word: number): void
    vm_prepare(handle: number, end: number): number
    vm_set_program_source?(handle: number, progId: number, srcLen: number, spanCount: number): void
    vm_current_prog_id?(handle: number): number
    vm_seed_random(handle: number, seed: bigint): void
    vm_step(handle: number, fuel: number): number
    vm_result_bits(handle: number): bigint
    vm_result_f64(handle: number): number
    vm_format_result(handle: number): number
    vm_format_error(handle: number): number
    vm_format_vm_error(handle: number): number
    vm_compile_source(handle: number): number
    vm_compile_flags?(handle: number): number
    vm_compile_put_word(handle: number, idx: number, word: number): void
    vm_compile_finish(handle: number, end: number): number
    vm_compile_fail(handle: number, msgLen: number): number
    vm_io_buf_ptr(handle: number): number
    vm_io_buf_alloc(handle: number, len: number): number
    vm_define_host_global(handle: number, nameLen: number, hostId: number): void
    vm_host_call_id(handle: number): number
    vm_host_call_argc(handle: number): number
    vm_host_call_arg_bits(handle: number, idx: number): bigint
    vm_host_return_bits(handle: number, bits: bigint): number
    vm_host_return_f64(handle: number, v: number): number
    vm_snapshot(handle: number): number
    vm_snapshot_ptr(handle: number): number
    vm_restore_from_io_buf(scratchHandle: number, len: number): number
    vm_gc_live_count(handle: number): number
    vm_drain_microtasks(handle: number, fuel: number): number
}

let cachedInstance: RustVmWasmExports | null = null
const textEncoder = new TextEncoder()
const textDecoder = new TextDecoder()
const f64Buf = new ArrayBuffer(8)
const f64View = new Float64Array(f64Buf)
const u64View = new BigUint64Array(f64Buf)

export function loadRustVmWasm(
    wasmPath: string = resolve(__dirname, '../lib/wasm-lab/core-rust-linear.wasm'),
): RustVmWasmExports {
    if (!cachedInstance) {
        const bytes = readFileSync(wasmPath)
        const mod = new WebAssembly.Module(bytes)
        const inst = new WebAssembly.Instance(mod)
        cachedInstance = inst.exports as unknown as RustVmWasmExports
    }
    return cachedInstance
}

export function decodeNanBoxedPrimitive(
    bits: bigint,
    formatString?: () => string,
): unknown {
    const u = BigInt.asUintN(64, bits)
    if (u < QNAN_TAG_BASE) {
        u64View[0] = u
        return f64View[0]
    }
    const tag = (u >> 32n) & 0x7ffffn
    const payload = Number(u & 0xffffffffn)
    if (tag === TAG_INT32) {
        return payload | 0
    }
    if (tag === TAG_BOOL) {
        return payload !== 0
    }
    if (tag === TAG_NULL) {
        return null
    }
    if (tag === TAG_UNDEFINED) {
        return undefined
    }
    if (tag === TAG_STR && formatString) {
        return formatString()
    }
    return formatString ? formatString() : u
}

export function encodeNanBoxedPrimitive(val: unknown): bigint {
    if (val === undefined) return QNAN_TAG_BASE | (TAG_UNDEFINED << 32n)
    if (val === null) return QNAN_TAG_BASE | (TAG_NULL << 32n)
    if (typeof val === 'boolean') return QNAN_TAG_BASE | (TAG_BOOL << 32n) | (val ? 1n : 0n)
    if (typeof val === 'number') {
        if ((val | 0) === val && !Object.is(val, -0)) {
            return QNAN_TAG_BASE | (TAG_INT32 << 32n) | BigInt(val >>> 0)
        }
        if (Number.isNaN(val)) return 0x7ff8000000000000n
        f64View[0] = val
        return u64View[0]
    }
    return QNAN_TAG_BASE | (TAG_UNDEFINED << 32n)
}

export type HostCapabilityFn = (...args: unknown[]) => unknown

export interface RustVmHostOptions {
    /** Clock behind `Date` and `Temporal.Now`, in epoch ms, called each time JS asks for the time. Default: `Date.now`. */
    now?: () => number
    /** Seed for `Math.random`. Default: random. A restored session continues its saved sequence unless this is given. */
    randomSeed?: bigint
}

function randomSeed(): bigint {
    const half = () => BigInt(Math.floor(Math.random() * 2 ** 32))
    return (half() << 32n) | half()
}

export class RustVmSession {
    readonly exp: RustVmWasmExports
    handle: number
    private hostFns = new Map<number, HostCapabilityFn>()
    private nextHostId = 1
    private readonly now: () => number

    constructor(wasmPath?: string, existingHandle?: number, options: RustVmHostOptions = {}) {
        this.exp = loadRustVmWasm(wasmPath)
        this.handle = existingHandle ?? this.exp.vm_new()
        this.now = options.now ?? Date.now
        const seed = options.randomSeed ?? (existingHandle === undefined ? randomSeed() : undefined)
        if (seed !== undefined) this.exp.vm_seed_random(this.handle, seed)
    }

    dispose(): void {
        if (this.handle >= 0) {
            this.exp.vm_free(this.handle)
            this.handle = -1
        }
    }

    defineHostCapability(name: string, fn: HostCapabilityFn): number {
        const id = this.nextHostId++
        this.hostFns.set(id, fn)
        const nameBytes = textEncoder.encode(name)
        const ptr = this.exp.vm_io_buf_alloc(this.handle, nameBytes.length)
        new Uint8Array(this.exp.memory.buffer, ptr, nameBytes.length).set(nameBytes)
        this.exp.vm_define_host_global(this.handle, nameBytes.length, id)
        return id
    }

    private attachProgramSource(progId: number, words: number[]): void {
        if (typeof this.exp.vm_set_program_source !== 'function') return
        const src = getProgramSource(words)
        const spans = getProgramFunctionSpans(words)
        if (!src || !spans || spans.length === 0) return
        const srcBytes = textEncoder.encode(src)
        const spanBytes = new Uint8Array(spans.buffer, spans.byteOffset, spans.byteLength)
        const total = srcBytes.length + spanBytes.length
        const ptr = this.exp.vm_io_buf_alloc(this.handle, total)
        const mem = new Uint8Array(this.exp.memory.buffer, ptr, total)
        mem.set(srcBytes, 0)
        mem.set(spanBytes, srcBytes.length)
        this.exp.vm_set_program_source(this.handle, progId, srcBytes.length, (spans.length / 3) | 0)
    }

    loadSource(source: string): void {
        const [words] = compile(source, { evalMode: true })
        for (let i = 0; i < words.length; i++) {
            this.exp.vm_put_word(this.handle, i, words[i])
        }
        const rc = this.exp.vm_prepare(this.handle, words.length)
        if (rc !== 0) {
            throw new Error(`vm_prepare failed with code ${rc}`)
        }
        this.attachProgramSource(0, words)
    }

    step(fuel: number = 0x7fffffff): number {
        while (true) {
            const status = this.exp.vm_step(this.handle, fuel >>> 0)
            if (status !== RUST_VM_STATUS_TIME_REQUEST) return status
            this.exp.vm_host_return_f64(this.handle, this.now())
        }
    }

    runToCompletion(fuelPerSlice: number = 100_000): unknown {
        while (true) {
            const status = this.step(fuelPerSlice)
            if (status === RUST_VM_STATUS_DONE) {
                return this.readResult()
            }
            if (status === RUST_VM_STATUS_YIELD_FUEL) {
                continue
            }
            if (status === RUST_VM_STATUS_HOST_CALL) {
                const hostId = this.exp.vm_host_call_id(this.handle)
                const fn = this.hostFns.get(hostId)
                if (!fn) {
                    throw new Error(`Missing host capability for id ${hostId}`)
                }
                const argc = this.exp.vm_host_call_argc(this.handle)
                const args: unknown[] = []
                for (let i = 0; i < argc; i++) {
                    const bits = this.exp.vm_host_call_arg_bits(this.handle, i)
                    args.push(decodeNanBoxedPrimitive(bits))
                }
                const ret = fn(...args)
                this.exp.vm_host_return_bits(this.handle, encodeNanBoxedPrimitive(ret))
                continue
            }
            if (status === RUST_VM_STATUS_COMPILE_REQUEST) {
                const len = this.exp.vm_compile_source(this.handle)
                const ptr = this.exp.vm_io_buf_ptr(this.handle)
                const src = textDecoder.decode(new Uint8Array(this.exp.memory.buffer, ptr, len))
                const flags = typeof this.exp.vm_compile_flags === 'function' ? this.exp.vm_compile_flags(this.handle) : 0
                try {
                    const [words] = compile(src, {
                        evalMode: true,
                        runtimeEval: (flags & 1) !== 0,
                        withStrict: (flags & 2) !== 0,
                        allowDirectEvalNewTarget: (flags & 4) !== 0,
                        allowDirectEvalSuperProperty: (flags & 8) !== 0,
                    })
                    for (let i = 0; i < words.length; i++) {
                        this.exp.vm_compile_put_word(this.handle, i, words[i])
                    }
                    if (this.exp.vm_compile_finish(this.handle, words.length) !== 0) {
                        throw new Error('vm_compile_finish failed')
                    }
                    const evalProgId = typeof this.exp.vm_current_prog_id === 'function' ? this.exp.vm_current_prog_id(this.handle) : 0
                    this.attachProgramSource(evalProgId, words)
                } catch (err: any) {
                    const msgBytes = textEncoder.encode(String(err?.message || err))
                    const msgPtr = this.exp.vm_io_buf_alloc(this.handle, msgBytes.length)
                    new Uint8Array(this.exp.memory.buffer, msgPtr, msgBytes.length).set(msgBytes)
                    const failStatus = this.exp.vm_compile_fail(this.handle, msgBytes.length)
                    if (failStatus === RUST_VM_STATUS_THROWN) {
                        throw new Error(this.readErrorString())
                    }
                }
                continue
            }
            if (status === RUST_VM_STATUS_THROWN) {
                throw new Error(this.readErrorString())
            }
            const errLen = this.exp.vm_format_vm_error(this.handle)
            const errPtr = this.exp.vm_io_buf_ptr(this.handle)
            const errStr = textDecoder.decode(new Uint8Array(this.exp.memory.buffer, errPtr, errLen))
            throw new Error(`Rust VM execution error (status=${status}: ${errStr})`)
        }
    }

    readResult(): unknown {
        const bits = this.exp.vm_result_bits(this.handle)
        return decodeNanBoxedPrimitive(bits, () => {
            const len = this.exp.vm_format_result(this.handle)
            const ptr = this.exp.vm_io_buf_ptr(this.handle)
            return textDecoder.decode(new Uint8Array(this.exp.memory.buffer, ptr, len))
        })
    }

    readErrorString(): string {
        const len = this.exp.vm_format_error(this.handle)
        const ptr = this.exp.vm_io_buf_ptr(this.handle)
        return textDecoder.decode(new Uint8Array(this.exp.memory.buffer, ptr, len))
    }

    snapshot(): Uint8Array {
        const len = this.exp.vm_snapshot(this.handle)
        const ptr = this.exp.vm_snapshot_ptr(this.handle)
        return new Uint8Array(this.exp.memory.buffer, ptr, len).slice()
    }

    static restore(bytes: Uint8Array, hostFns?: Map<number, HostCapabilityFn>, wasmPath?: string, options?: RustVmHostOptions): RustVmSession {
        const exp = loadRustVmWasm(wasmPath)
        const scratch = exp.vm_new()
        try {
            const ptr = exp.vm_io_buf_alloc(scratch, bytes.length)
            new Uint8Array(exp.memory.buffer, ptr, bytes.length).set(bytes)
            const newHandle = exp.vm_restore_from_io_buf(scratch, bytes.length)
            if (newHandle === 0xffffffff) {
                throw new Error('Failed to restore Rust VM snapshot')
            }
            const sess = new RustVmSession(wasmPath, newHandle, options)
            if (hostFns) {
                for (const [k, v] of hostFns) {
                    sess.hostFns.set(k, v)
                }
            }
            return sess
        } finally {
            exp.vm_free(scratch)
        }
    }

    gcLiveCount(): number {
        return this.exp.vm_gc_live_count(this.handle)
    }

    drainMicrotasks(fuel: number = 1_000_000): number {
        while (true) {
            const status = this.exp.vm_drain_microtasks(this.handle, fuel >>> 0)
            if (status === RUST_VM_STATUS_TIME_REQUEST) {
                this.exp.vm_host_return_f64(this.handle, this.now())
                continue
            }
            if (status === RUST_VM_STATUS_HOST_CALL) {
                const hostId = this.exp.vm_host_call_id(this.handle)
                const fn = this.hostFns.get(hostId)
                if (!fn) throw new Error(`Missing host capability for id ${hostId}`)
                const argc = this.exp.vm_host_call_argc(this.handle)
                const args: unknown[] = []
                for (let i = 0; i < argc; i++) {
                    args.push(decodeNanBoxedPrimitive(this.exp.vm_host_call_arg_bits(this.handle, i)))
                }
                const ret = fn(...args)
                this.exp.vm_host_return_bits(this.handle, encodeNanBoxedPrimitive(ret))
                continue
            }
            return status
        }
    }
}

export function evalRustVm(source: string, hostCapabilities?: Record<string, HostCapabilityFn>, options?: RustVmHostOptions): unknown {
    const sess = new RustVmSession(undefined, undefined, options)
    try {
        if (hostCapabilities) {
            for (const [name, fn] of Object.entries(hostCapabilities)) {
                sess.defineHostCapability(name, fn)
            }
        }
        sess.loadSource(source)
        return sess.runToCompletion()
    } finally {
        sess.dispose()
    }
}
