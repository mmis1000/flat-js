import type { VmExports } from './image'
import { encodeSource, VM, writeIo } from './image'

export interface ModuleLink {
    /** Imported modules: specifier, `type` attribute, and whether it is `import defer` */
    requests: { specifier: string; type: string; deferred: boolean }[]
    /** Local name, index into `requests`, exported name (null for the namespace) */
    imports: [string, number, string | null][]
    /** Exported name, then a local name, or a request index and the name there (null for the namespace) */
    exports: [string, string | [number, string | null]][]
    stars: number[]
    hasAwait: boolean
    bodyOffset: number
}

/** A compiled script or module. It can be kept and run later without the compiler. */
export interface Bytecode {
    /** Name for error stacks. For a module it is the URL. */
    name: string
    words: number[]
    /** Text that `Function.prototype.toString` cuts out of */
    source: string
    /** (offset, start, end) of each function */
    spans: number[]
    /** (offset, line, column) */
    lines: number[]
    module?: ModuleLink
}

/** Bytecode depends on the version of this package. */
const FORMAT = 1

export function serializeBytecode(code: Bytecode): Uint8Array {
    // JSON turns -0 into 0
    const negativeZeros = code.words.flatMap((word, i) => (Object.is(word, -0) ? [i] : []))
    return new TextEncoder().encode(JSON.stringify({ format: FORMAT, ...code, negativeZeros }))
}

export function deserializeBytecode(bytes: Uint8Array): Bytecode {
    const { format, negativeZeros, ...code } = JSON.parse(new TextDecoder().decode(bytes))
    if (format !== FORMAT || !Array.isArray(code.words)) throw new Error('This is not bytecode of this version')
    for (const i of negativeZeros) code.words[i] = -0
    return code
}

/** Attach the source and positions of a program that was just loaded. */
export function describeProgram(vm: VmExports, program: number, code: Omit<Bytecode, 'words'>): void {
    const encoder = new TextEncoder()
    const bytes = (list: number[]) => new Uint8Array(new Uint32Array(list).buffer)
    if (code.spans.length > 0) {
        const source = encodeSource(code.source)
        writeIo(vm, source, bytes(code.spans))
        vm.vm_set_program_source(VM, program, source.length, code.spans.length / 3)
    }
    const name = encoder.encode(code.name)
    writeIo(vm, name, bytes(code.lines))
    vm.vm_set_program_lines(VM, program, name.length, code.lines.length / 3)
}
