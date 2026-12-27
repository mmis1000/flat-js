/**
 * A small synchronous wrapper around the Rust VM, for tests and tools. It has no limits and passes only primitives.
 * `embed/` has the API for embedding.
 */
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { describeProgram, type Bytecode } from './embed/bytecode'
import { compiler } from './embed/compiler'
import {
    instantiate, loadImage, Program, findPrivateNames, readSource, readText, saveImage, VM, VmStatus, writeIo, writeText, writeWords, type VmExports,
} from './embed/image'

export const RUST_VM_STATUS_DONE = VmStatus.Done
export const RUST_VM_STATUS_YIELD_FUEL = VmStatus.Yielded
export const RUST_VM_STATUS_HOST_CALL = VmStatus.HostCall
export const RUST_VM_STATUS_THROWN = VmStatus.Thrown
export const RUST_VM_STATUS_COMPILE_REQUEST = VmStatus.CompileRequest
export const RUST_VM_STATUS_TIME_REQUEST = VmStatus.TimeRequest
export const RUST_VM_STATUS_ERROR = VmStatus.Error

const QNAN_TAG_BASE = 0xfff8000000000000n
const TAG_INT32 = 0n
const TAG_BOOL = 1n
const TAG_NULL = 2n
const TAG_UNDEFINED = 3n
const TAG_STR = 6n

const f64View = new Float64Array(1)
const u64View = new BigUint64Array(f64View.buffer)

const modules = new Map<string, WebAssembly.Module>()

export function loadRustVmModule(
    wasmPath: string = resolve(__dirname, '../lib/wasm-lab/core-rust-linear.wasm'),
): WebAssembly.Module {
    let known = modules.get(wasmPath)
    if (!known) {
        known = new WebAssembly.Module(readFileSync(wasmPath))
        modules.set(wasmPath, known)
    }
    return known
}

/** `describe` supplies the value for strings and objects. */
export function decodeNanBoxedPrimitive(bits: bigint, describe: (isString: boolean) => unknown = () => undefined): unknown {
    const u = BigInt.asUintN(64, bits)
    if (u < QNAN_TAG_BASE) {
        u64View[0] = u
        return f64View[0]
    }
    const payload = Number(u & 0xffffffffn)
    const tag = (u >> 32n) & 0x7ffffn
    switch (tag) {
        case TAG_INT32: return payload | 0
        case TAG_BOOL: return payload !== 0
        case TAG_NULL: return null
        case TAG_UNDEFINED: return undefined
    }
    return describe(tag === TAG_STR)
}

/** Anything but a number, boolean or null becomes `undefined`. */
export function encodeNanBoxedPrimitive(val: unknown): bigint {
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

export class RustVmSession {
    readonly exp: VmExports
    private readonly hostFns = new Map<string, HostCapabilityFn>()
    /** Names of the host functions, by id */
    private hostNames: string[] = []

    constructor(
        private readonly wasmPath?: string,
        private readonly options: RustVmHostOptions = {},
        image?: Uint8Array,
    ) {
        const module = loadRustVmModule(wasmPath)
        if (image) {
            const { vm, extra } = loadImage(module, image)
            this.exp = vm
            this.hostNames = JSON.parse(extra)
        } else {
            this.exp = instantiate(module)
        }
        const seed = options.randomSeed ?? (image ? undefined : crypto.getRandomValues(new BigUint64Array(1))[0])
        if (seed !== undefined) this.exp.vm_seed_random(VM, seed)
    }

    /** Each session has a WebAssembly instance of its own, which is freed with the session. */
    dispose(): void {}

    /**
     * Define a global function that calls `fn`. Its strings, numbers, booleans and null arrive as they are, anything
     * else as `undefined`. If `fn` throws, so does the call.
     */
    defineHostCapability(name: string, fn: HostCapabilityFn): void {
        this.hostFns.set(name, fn)
        if (this.hostNames.includes(name)) return
        this.exp.vm_define_host_global(VM, writeText(this.exp, name), this.hostNames.push(name) - 1)
    }

    /** Load a script. Earlier scripts must have finished; what they defined stays. */
    loadSource(source: string): void {
        const code = compiler.script(source, 'script')
        writeWords(this.exp, Program.Extra, code.words)
        const rc = this.exp.vm_prepare_extra(VM, code.words.length)
        if (rc !== 0) throw new Error(`Loading the script failed with code ${rc}`)
        this.describe(code)
    }

    private describe(code: Bytecode) {
        describeProgram(this.exp, this.exp.vm_current_prog_id(VM), code)
    }

    /** Run for a while and return a status. The caller handles host calls and compile requests. */
    step(fuel: number = 0x7fffffff): number {
        while (true) {
            const status = this.exp.vm_step(VM, fuel >>> 0)
            if (status !== VmStatus.TimeRequest) return status
            this.answer(status)
        }
    }

    runToCompletion(fuelPerSlice: number = 100_000): unknown {
        this.finish(this.run(() => this.step(fuelPerSlice)))
        return this.readResult()
    }

    /** Run all promise callbacks. */
    drainMicrotasks(fuelPerSlice: number = 1_000_000): number {
        return this.run(() => this.exp.vm_drain_microtasks(VM, fuelPerSlice >>> 0))
    }

    private run(slice: () => number): number {
        while (true) {
            const status = slice()
            if (!this.answer(status)) return status
        }
    }

    private finish(status: number) {
        if (status === VmStatus.Done) return
        if (status === VmStatus.Thrown) throw new Error(this.readErrorString())
        const reason = readText(this.exp, this.exp.vm_format_vm_error(VM))
        throw new Error(`Rust VM execution error (status=${status}: ${reason})`)
    }

    /** Do what the VM paused for. Returns false if it did not pause. */
    private answer(status: number): boolean {
        switch (status) {
            case VmStatus.Yielded:
                return true
            case VmStatus.TimeRequest:
                this.exp.vm_host_return_f64(VM, (this.options.now ?? Date.now)())
                return true
            case VmStatus.HostCall:
                this.callHost()
                return true
            case VmStatus.CompileRequest:
                this.compileEval()
                return true
        }
        return false
    }

    private callHost() {
        const vm = this.exp
        const name = this.hostNames[vm.vm_host_call_id(VM)]
        const fn = this.hostFns.get(name)
        if (!fn) throw new Error(`Missing host capability ${name}`)
        const args = Array.from({ length: vm.vm_host_call_argc(VM) }, (_, i) =>
            decodeNanBoxedPrimitive(vm.vm_host_call_arg_bits(VM, i), isString =>
                (isString ? readText(vm, vm.vm_host_call_arg_string(VM, i)) : undefined)))
        let result: unknown
        try {
            result = fn(...args)
        } catch (error) {
            const { name, message } = error instanceof Error ? error : new Error(String(error))
            const [nameBytes, messageBytes] = [name, message].map(text => new TextEncoder().encode(text))
            writeIo(vm, nameBytes, messageBytes)
            if (vm.vm_host_throw(VM, nameBytes.length, messageBytes.length) === VmStatus.Thrown) {
                this.finish(VmStatus.Thrown)
            }
            return
        }
        if (typeof result === 'string') vm.vm_host_return_string(VM, writeText(vm, result))
        else vm.vm_host_return_bits(VM, encodeNanBoxedPrimitive(result))
    }

    private compileEval() {
        const vm = this.exp
        const source = readSource(vm, vm.vm_compile_source(VM))
        const flags = vm.vm_compile_flags(VM)
        const privateNames = findPrivateNames(source)
            .filter(name => vm.vm_has_private_name(VM, writeText(vm, name)) !== 0)
        try {
            const code = compiler.eval(source, { flags, privateNames, bodyStart: vm.vm_compile_body_start(VM) })
            writeWords(vm, Program.Eval, code.words)
            if (vm.vm_compile_finish(VM, code.words.length) !== 0) throw new Error('vm_compile_finish failed')
            this.describe(code)
        } catch (error) {
            const message = error instanceof Error ? error.message : String(error)
            if (vm.vm_compile_fail(VM, writeText(vm, message)) === VmStatus.Thrown) this.finish(VmStatus.Thrown)
        }
    }

    readResult(): unknown {
        return decodeNanBoxedPrimitive(this.exp.vm_result_bits(VM), () => readText(this.exp, this.exp.vm_format_result(VM)))
    }

    readErrorString(): string {
        return readText(this.exp, this.exp.vm_format_error(VM))
    }

    /** Save the VM between two steps. The image only works with the same build of the VM. */
    snapshot(): Uint8Array {
        return saveImage(loadRustVmModule(this.wasmPath), this.exp, JSON.stringify(this.hostNames))
    }

    /** Host functions are found by name. */
    static restore(
        image: Uint8Array,
        hostFns: Record<string, HostCapabilityFn> = {},
        options?: RustVmHostOptions,
        wasmPath?: string,
    ): RustVmSession {
        const session = new RustVmSession(wasmPath, options, image)
        for (const [name, fn] of Object.entries(hostFns)) session.defineHostCapability(name, fn)
        return session
    }

    gcLiveCount(): number {
        return this.exp.vm_gc_live_count(VM)
    }
}

/** Run a script and its promise callbacks, and return its completion value as a primitive or as text. */
export function evalRustVm(source: string, hostCapabilities: Record<string, HostCapabilityFn> = {}, options?: RustVmHostOptions): unknown {
    const session = new RustVmSession(undefined, options)
    for (const [name, fn] of Object.entries(hostCapabilities)) session.defineHostCapability(name, fn)
    session.loadSource(source)
    const result = session.runToCompletion()
    session.drainMicrotasks()
    return result
}
