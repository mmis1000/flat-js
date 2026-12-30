/** One WebAssembly instance per VM, and snapshots of a VM as an image of its memory. */
export interface VmExports {
    memory: WebAssembly.Memory
    vm_new(): number
    vm_put_words(vm: number, target: number, count: number): number
    vm_prepare(vm: number, length: number): number
    vm_prepare_extra(vm: number, length: number): number
    vm_prepare_private(vm: number, length: number): number
    vm_set_program_source(vm: number, program: number, sourceLength: number, spanCount: number): void
    vm_set_program_lines(vm: number, program: number, nameLength: number, count: number): void
    vm_current_prog_id(vm: number): number
    vm_set_time_zone(vm: number, nameLength: number): number
    vm_seed_random(vm: number, seed: bigint): void
    vm_step(vm: number, fuel: number): number
    vm_drain_microtasks(vm: number, fuel: number): number
    vm_result_bits(vm: number): bigint
    vm_result_f64(vm: number): number
    vm_format_result(vm: number): number
    vm_format_error(vm: number): number
    vm_format_vm_error(vm: number): number
    vm_internal_compiler?(vm: number, enabled: number, maxUnits: number): void
    vm_compile_source(vm: number): number
    vm_compile_flags(vm: number): number
    vm_compile_body_start(vm: number): number
    vm_has_private_name(vm: number, length: number): number
    vm_compile_finish(vm: number, length: number): number
    vm_compile_fail(vm: number, messageLength: number): number
    vm_io_buf_ptr(vm: number): number
    vm_io_buf_alloc(vm: number, length: number): number
    vm_define_host_global(vm: number, nameLength: number, hostId: number): void
    vm_define_htmldda_marker(vm: number, nameLength: number): void
    vm_define_unchecked_proxy(vm: number, nameLength: number): void
    vm_define_text_tools(vm: number, nameLength: number): void
    vm_host_call_id(vm: number): number
    vm_host_call_argc(vm: number): number
    vm_host_call_arg_bits(vm: number, index: number): bigint
    vm_host_call_arg_string(vm: number, index: number): number
    vm_host_call_arg_bytes(vm: number, index: number): number
    vm_attach_bytes(vm: number, index: number): void
    vm_host_return_bits(vm: number, bits: bigint): number
    vm_host_return_string(vm: number, length: number): number
    vm_host_return_f64(vm: number, value: number): number
    vm_host_throw(vm: number, classLength: number, messageLength: number): number
    vm_enter_nested(vm: number): number
    vm_leave_nested(vm: number): void
    vm_gc_live_count(vm: number): number
    vm_set_limits(vm: number, callDepth: number, memoryBytes: number, operationUnits: number): void
    vm_memory_used(): number
    vm_compact(vm: number): void
    vm_allocation_failed(): number
    vm_work_exceeded(): number
    vm_track_errors(vm: number, enabled: number): void
    vm_take_rejection(vm: number): number
    vm_install_bridge(vm: number): number
    vm_mark_boot(vm: number): void
    vm_boot_info(vm: number, what: number, length: number): number
    vm_portable_input(vm: number, length: number): void
    vm_portable(vm: number, what: number): number
    vm_call_dispatcher(vm: number, length: number): number
    vm_module_alloc(vm: number, urlLength: number): number
    vm_module_load_bytecode(vm: number, module: number, bodyOffset: number, length: number): number
    vm_module_set_value(vm: number, module: number, kind: number, length: number): number
    vm_module_prog_id(vm: number, module: number): number
    vm_module_bind_import(vm: number, module: number, target: number, localLength: number, exportLength: number): void
    vm_module_bind_deferred_import(vm: number, module: number, target: number, localLength: number): void
    vm_module_finish_namespace(vm: number, module: number, count: number): void
    vm_module_set_deps(vm: number, module: number, hasAwait: number, count: number, asyncCount: number): void
    vm_switch_realm(vm: number, realm: number): number
    vm_wait_deadline(vm: number): number
    vm_expire_waits(vm: number, now: number): number
}

/** The answer of `vm_step` and `vm_drain_microtasks` */
export const VmStatus = {
    Done: 0,
    Yielded: 1,
    HostCall: 2,
    Thrown: 3,
    CompileRequest: 4,
    DebuggerPause: 5,
    TimeRequest: 6,
    Waiting: 7,
    Error: -1,
} as const

/** Each instance holds exactly one VM, which gets this handle. */
export const VM = 0

const encoder = new TextEncoder()
const decoder = new TextDecoder('utf-8', { ignoreBOM: true })

/** Only vm_new has run. The memory of a caller's instance is never shared. */
const initial = new WeakMap<WebAssembly.Module, Prepared>()

export function instantiate(module: WebAssembly.Module, remember = true): VmExports {
    const known = initial.get(module)
    if (known) return instantiateFrom(module, known)
    const vm = new WebAssembly.Instance(module).exports as unknown as VmExports
    if (vm.vm_new() !== VM) throw new Error('Unexpected VM handle')
    if (remember) initial.set(module, prepare(module, vm))
    return vm
}

/** Copy byte arrays into the VM's I/O buffer, one after the other. */
export function writeIo(vm: VmExports, ...parts: Uint8Array[]): void {
    let at = vm.vm_io_buf_alloc(VM, parts.reduce((sum, part) => sum + part.length, 0))
    for (const part of parts) {
        new Uint8Array(vm.memory.buffer, at, part.length).set(part)
        at += part.length
    }
}

/** Which program gets the words: `PROGRAM_*` in `bytecode.rs` */
export const Program = { Main: 0, Extra: 1, Eval: 2 } as const

/** Give the VM the words of a program. They stay doubles, because -0 is not 0. */
export function writeWords(
    vm: Pick<VmExports, 'memory' | 'vm_io_buf_alloc' | 'vm_put_words'>, target: number, words: ArrayLike<number>, handle = VM,
): void {
    const bytes = new Uint8Array(Float64Array.from(words).buffer)
    const at = vm.vm_io_buf_alloc(handle, bytes.length)
    new Uint8Array(vm.memory.buffer, at, bytes.length).set(bytes)
    vm.vm_put_words(handle, target, words.length)
}

/** Write a string into the VM's I/O buffer and return its length in bytes. */
export function writeText(vm: VmExports, text: string): number {
    const bytes = encoder.encode(text)
    writeIo(vm, bytes)
    return bytes.length
}

export function readText(vm: VmExports, length: number): string {
    return decoder.decode(new Uint8Array(vm.memory.buffer, vm.vm_io_buf_ptr(VM), length))
}

/** Copy bytes that a call left in the I/O buffer. */
export function readIo(vm: VmExports, length: number): Uint8Array {
    return new Uint8Array(vm.memory.buffer, vm.vm_io_buf_ptr(VM), length).slice()
}

/** Write the text of a message, and the bytes that it refers to. Returns the length of the text in bytes. */
export function writeMessage(vm: VmExports, text: string, bytes: Uint8Array[]): number {
    bytes.forEach((part, i) => {
        writeIo(vm, part)
        vm.vm_attach_bytes(VM, i)
    })
    return writeText(vm, text)
}

/** Everything in a program that looks like a private name, with its `#` and without escapes */
export function findPrivateNames(source: string): string[] {
    const names = source.match(/#(?:[\p{ID_Continue}$\u200c\u200d]|\\u[\da-f]{4}|\\u\{[\da-f]+\})+/giu) ?? []
    return [...new Set(names.map(name => name.replace(/\\u(?:\{([\da-f]+)\}|([\da-f]{4}))/gi, (escape, long, short) => {
        const code = parseInt(long ?? short, 16)
        return code <= 0x10ffff ? String.fromCodePoint(code) : escape
    })))]
}

/** Like `readText`, for the result of `vm_compile_source` */
export function readSource(vm: VmExports, length: number): string {
    return decodeSource(new Uint8Array(vm.memory.buffer, vm.vm_io_buf_ptr(VM), length))
}

/** UTF-8 in which lone surrogates are encoded as well: `decode_source` in `bridge.rs` */
export function encodeSource(text: string): Uint8Array {
    if (!/\p{Surrogate}/u.test(text)) return encoder.encode(text)
    const parts = text.split(/(\p{Surrogate})/u).map(part => {
        const unit = part.charCodeAt(0)
        return /^\p{Surrogate}$/u.test(part) ? Uint8Array.of(0xed, 0x80 | unit >> 6 & 0x3f, 0x80 | unit & 0x3f) : encoder.encode(part)
    })
    const bytes = new Uint8Array(parts.reduce((length, part) => length + part.length, 0))
    let at = 0
    for (const part of parts) {
        bytes.set(part, at)
        at += part.length
    }
    return bytes
}

/** Decodes UTF-8 in which lone surrogates are encoded as well. */
export function decodeSource(bytes: Uint8Array): string {
    const text = decoder.decode(bytes)
    if (!text.includes('\ufffd')) return text
    let out = ''
    let start = 0
    for (let i = 0; i + 2 < bytes.length; i++) {
        if (bytes[i] !== 0xed || bytes[i + 1] < 0xa0) continue
        out += decoder.decode(bytes.subarray(start, i))
        out += String.fromCharCode(0xd000 | (bytes[i + 1] & 0x3f) << 6 | bytes[i + 2] & 0x3f)
        start = i + 3
        i += 2
    }
    return out + decoder.decode(bytes.subarray(start))
}

/** What an instance wrote into its memory, so that others can start from there instead of doing the same work */
export interface Prepared {
    byteLength: number
    /** Parts that differ from the memory of a new instance, with their offsets */
    parts: { at: number; words: Uint32Array }[]
}

const PAGE = 4096
const WORDS = PAGE / 4
const MAGIC = 0x4d494a46
const VERSION = 2
const HEADER_WORDS = 8

/** Memory right after `vm_new`. It is the same for every instance of a module, so images leave it out. */
const pristine = new WeakMap<WebAssembly.Module, { memory: Uint32Array; hash: [number, number] }>()

function pristineMemory(module: WebAssembly.Module) {
    let known = pristine.get(module)
    if (!known) {
        const vm = instantiate(module)
        const memory = new Uint32Array(vm.memory.buffer.slice(0))
        // Other code can have the same memory at the start, so the build counts as well
        const build = WebAssembly.Module.customSections(module, 'flat-js-build')[0]
        const id = build ? new Uint32Array(build) : []
        known = { memory, hash: checksum(Uint32Array.of(...checksum(memory), ...id)) }
        pristine.set(module, known)
    }
    return known
}

/** Every step is a bijection of the state, so any single changed word changes the result. */
export function checksum(words: Uint32Array): [number, number] {
    let a = 0x9e3779b9
    let b = 0x85ebca6b
    for (let i = 0; i < words.length; i++) {
        a = Math.imul(a ^ words[i], 0x01000193)
        b = Math.imul((b << 13 | b >>> 19) ^ words[i], 0xcc9e2d51)
    }
    return [a >>> 0, b >>> 0]
}

function isSamePage(a: Uint32Array, b: Uint32Array, page: number): boolean {
    const start = page * WORDS
    const inside = start < b.length
    for (let i = start; i < start + WORDS; i++) if (a[i] !== (inside ? b[i] : 0)) return false
    return true
}

/** Keep the memory of an instance that is not running. */
export function prepare(module: WebAssembly.Module, vm: VmExports): Prepared {
    const fresh = new Uint32Array((new WebAssembly.Instance(module).exports as unknown as VmExports).memory.buffer)
    const memory = new Uint32Array(vm.memory.buffer)
    const parts: Prepared['parts'] = []
    for (let page = 0; page * WORDS < memory.length; page++) {
        if (isSamePage(memory, fresh, page)) continue
        const start = page
        while ((page + 1) * WORDS < memory.length && !isSamePage(memory, fresh, page + 1)) page++
        parts.push({ at: start * WORDS, words: memory.slice(start * WORDS, (page + 1) * WORDS) })
    }
    return { byteLength: memory.byteLength, parts }
}

/** A new instance with a prepared memory */
export function instantiateFrom(module: WebAssembly.Module, prepared: Prepared): VmExports {
    const vm = new WebAssembly.Instance(module).exports as unknown as VmExports
    growTo(vm, prepared.byteLength)
    const memory = new Uint32Array(vm.memory.buffer)
    for (const { at, words } of prepared.parts) memory.set(words, at)
    return vm
}

function growTo(vm: VmExports, byteLength: number) {
    const missing = byteLength - vm.memory.buffer.byteLength
    if (missing > 0) vm.memory.grow(missing / 65536)
}

/** Much of the memory is zero, so a page is stored as one bit for each word, and then the words that are not zero. */
const BITMAP = WORDS / 32

function packPages(memory: Uint32Array, pages: number[]): Uint32Array {
    const out = new Uint32Array(pages.length * (BITMAP + WORDS))
    let at = 0
    for (const page of pages) {
        const bits = at
        at += BITMAP
        for (let i = 0; i < WORDS; i++) {
            const word = memory[page * WORDS + i]
            if (word === 0) continue
            out[bits + (i >> 5)] |= 1 << (i & 31)
            out[at++] = word
        }
    }
    return out.subarray(0, at)
}

/** Returns where the next page starts. */
function unpackPage(words: Uint32Array, at: number, memory: Uint32Array, start: number): number {
    const bits = at
    at += BITMAP
    for (let i = 0; i < WORDS; i++) memory[start + i] = words[bits + (i >> 5)] >>> (i & 31) & 1 ? words[at++] : 0
    return at
}

/**
 * Save an instance that is not running. The image has everything: heap, stack, promises, pending calls.
 * `extra` is stored along with it. `host` stands for the version of the code that reads it.
 */
export function saveImage(module: WebAssembly.Module, vm: VmExports, extra: string, host = 0): Uint8Array {
    vm.vm_compact(VM)
    const base = pristineMemory(module)
    const memory = new Uint32Array(vm.memory.buffer)
    const pages: number[] = []
    for (let page = 0; page * WORDS < memory.length; page++) {
        if (!isSamePage(memory, base.memory, page)) pages.push(page)
    }
    const text = encoder.encode(extra)
    const textWords = Math.ceil(text.length / 4)
    const words = packPages(memory, pages)
    const pagesAt = HEADER_WORDS + textWords
    const out = new Uint32Array(pagesAt + pages.length + words.length)
    out.set([MAGIC, VERSION, ...base.hash, memory.length / WORDS, pages.length, text.length, host])
    new Uint8Array(out.buffer, HEADER_WORDS * 4).set(text)
    out.set(pages, pagesAt)
    out.set(words, pagesAt + pages.length)
    const sum = checksum(out)
    const image = new Uint8Array(out.byteLength + 8)
    image.set(new Uint8Array(out.buffer))
    image.set(new Uint8Array(new Uint32Array(sum).buffer), out.byteLength)
    return image
}

export const damaged = () => new Error('The snapshot is damaged')

/** Rebuild an instance from `saveImage`. Images that are damaged or come from another build are refused. */
export function loadImage(module: WebAssembly.Module, image: Uint8Array, host = 0): { vm: VmExports; extra: string } {
    if (image.byteLength < HEADER_WORDS * 4 + 8 || image.byteLength % 4 !== 0) throw damaged()
    // A copy, because the words must be aligned
    const all = new Uint32Array(image.slice().buffer)
    const words = all.subarray(0, all.length - 2)
    const sum = checksum(words)
    if (words[0] !== MAGIC || sum[0] !== all[all.length - 2] || sum[1] !== all[all.length - 1]) throw damaged()
    const base = pristineMemory(module)
    if (words[1] !== VERSION || words[2] !== base.hash[0] || words[3] !== base.hash[1] || words[7] !== host) {
        throw new Error('The snapshot was made by another version of the VM')
    }
    const [memoryPages, pageCount, textLength] = words.subarray(4, 7)
    const pagesAt = HEADER_WORDS + Math.ceil(textLength / 4)
    let at = pagesAt + pageCount
    if (words.length < at) throw damaged()

    const vm = instantiate(module)
    growTo(vm, memoryPages * PAGE)
    const memory = new Uint32Array(vm.memory.buffer)
    for (const page of words.subarray(pagesAt, pagesAt + pageCount)) {
        if (page >= memoryPages) throw damaged()
        at = unpackPage(words, at, memory, page * WORDS)
    }
    if (at !== words.length) throw damaged()
    const extra = decoder.decode(new Uint8Array(words.buffer, HEADER_WORDS * 4, textLength))
    return { vm, extra }
}
