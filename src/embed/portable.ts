/**
 * Snapshots that do not depend on the build of the VM. They say what a session changed of the objects that every session has,
 * and name those by paths. See `plan/rust-vm-logical-snapshot-plan.md`.
 */
import { checksum, damaged, readIo, readText, VM, writeIo, writeText, type VmExports } from './image'
import { prelude } from './prelude'

/** The `what` of `vm_portable` */
const Step = { Describe: 0, SavePaused: 1, SaveIdle: 2, Restore: 3, Groups: 4, CheckTables: 5 } as const

const encoder = new TextEncoder()
const decoder = new TextDecoder('utf-8', { ignoreBOM: true })

function run(vm: VmExports, step: number, ...inputs: (Uint8Array | string)[]): Uint8Array {
    for (const input of inputs) {
        const bytes = typeof input === 'string' ? encoder.encode(input) : input
        writeIo(vm, bytes)
        vm.vm_portable_input(VM, bytes.length)
    }
    const length = vm.vm_portable(VM, step)
    if (length < 0) throw new Error(readText(vm, -1 - length))
    return readIo(vm, length)
}

/** Descriptions of new sessions, by the globals that they made since the start */
const described = new WeakMap<WebAssembly.Module, Map<string, Uint8Array>>()

function describe(module: WebAssembly.Module, groups: string, boot: () => VmExports): Uint8Array {
    let known = described.get(module)
    if (!known) described.set(module, known = new Map())
    let description = known.get(groups)
    if (!description) known.set(groups, description = run(boot(), Step.Describe, groups))
    return description
}

const MAGIC = 0x504a5346
const HEADER_WORDS = 2
const SUM_WORDS = 2

export function isPortable(image: Uint8Array): boolean {
    return image.byteLength >= 4 && new DataView(image.buffer, image.byteOffset).getUint32(0, true) === MAGIC
}

/** Save a session. `boot` makes a new one, `extra` is stored along with it. */
export function savePortable(module: WebAssembly.Module, vm: VmExports, isIdle: boolean, extra: string, boot: () => VmExports): Uint8Array {
    const description = describe(module, decoder.decode(run(vm, Step.Groups)), boot)
    const content = run(vm, isIdle ? Step.SaveIdle : Step.SavePaused, description, prelude.functions, extra)
    const words = new Uint32Array(HEADER_WORDS + Math.ceil(content.length / 4) + SUM_WORDS)
    words.set([MAGIC, content.length])
    new Uint8Array(words.buffer, HEADER_WORDS * 4).set(content)
    words.set(checksum(words.subarray(0, -SUM_WORDS)), words.length - SUM_WORDS)
    return new Uint8Array(words.buffer)
}

/** Restore a session in a new one, which is useless if that fails. Returns `extra`. */
export function loadPortable(vm: VmExports, image: Uint8Array): string {
    if (image.byteLength < (HEADER_WORDS + SUM_WORDS) * 4 || image.byteLength % 4 !== 0) throw damaged()
    const words = new Uint32Array(image.slice().buffer)
    const sum = checksum(words.subarray(0, -SUM_WORDS))
    const end = words.length - SUM_WORDS
    if (words[end] !== sum[0] || words[end + 1] !== sum[1] || words[1] > (end - HEADER_WORDS) * 4) throw damaged()
    try {
        return decoder.decode(run(vm, Step.Restore, new Uint8Array(words.buffer, HEADER_WORDS * 4, words[1]), prelude.functions))
    } catch (error) {
        // The checksum only finds accidents
        throw error instanceof WebAssembly.RuntimeError ? damaged() : error
    }
}

// --- To look into sessions, for tests ---

/** The functions of a session that the tables of functions describe in a wrong way */
export function wrongFunctions(vm: VmExports): string[] {
    return decoder.decode(run(vm, Step.CheckTables, prelude.functions)).split('\n').slice(0, -1)
}

/** The `what` of `vm_boot_info` */
const Info = { Hashes: 0, Paths: 1, Fields: 2, NameAt: 3 } as const

const ask = (vm: VmExports, what: number, input = '') => readText(vm, vm.vm_boot_info(VM, what, writeText(vm, input)))
const askLines = (vm: VmExports, what: number, input = '') => ask(vm, what, input).split('\n').slice(0, -1)

const splitAt = (line: string, mark: string): [string, string] => {
    const at = line.indexOf(mark)
    return [line.slice(0, at), line.slice(at + 1)]
}

/** The path to each boot object. Names like `start:12` are the same in all sessions of a build, paths also in others. */
export function bootPaths(vm: VmExports): Map<string, string> {
    return new Map(askLines(vm, Info.Paths).map(line => splitAt(line, ' ')))
}

/** The name of the boot object at a path */
export function nameAt(vm: VmExports, path: string): string | undefined {
    return ask(vm, Info.NameAt, path) || undefined
}

/** The start, and the globals that were made since, because the script used them */
export function bootGroups(vm: VmExports): string[] {
    return askLines(vm, Info.Hashes)[0].split(' ')
}

export interface BootChange {
    name: string
    /** What is different, by the name of the field. `undefined` if one of them has no such field. */
    fields: Map<string, [before: string | undefined, after: string | undefined]>
}

/** The boot objects that a session changed. `fresh` is a new session with the same groups. */
export function bootChanges(fresh: VmExports, session: VmExports): BootChange[] {
    const before = new Map(askLines(fresh, Info.Hashes).slice(1).map(line => splitAt(line, ' ')))
    const changes: BootChange[] = []
    for (const line of askLines(session, Info.Hashes).slice(1)) {
        const [name, hash] = splitAt(line, ' ')
        if (before.get(name) === hash) continue
        const [old, now] = [fresh, session].map(vm => new Map(askLines(vm, Info.Fields, name).map(field => splitAt(field, '\t'))))
        const steps = new Set([...old.keys(), ...now.keys()].filter(step => old.get(step) !== now.get(step)))
        changes.push({ name, fields: new Map([...steps].map(step => [step, [old.get(step), now.get(step)]])) })
    }
    return changes
}
