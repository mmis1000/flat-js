/** Loads module graphs and links them inside the VM. The VM evaluates them, including top-level `await`. */
import { describeProgram, type Bytecode, type ModuleLink } from './bytecode'
import { valueModule } from './prelude'
import { Program, readText, VM, VmStatus, writeIo, writeWords, type VmExports } from './image'

export interface ModuleRecord {
    key: string
    link: ModuleLink
    /** Keys of the requested modules, in the order of `link.requests` */
    deps: string[]
    /** Handle in the VM */
    id: number
}

/** How the VM reads the data of a `ValueModule`: `MODULE_VALUE_*` in `bytecode.rs` */
const VALUE_KINDS = { bytes: 0, text: 1, json: 2, host: 3 }

/** A module whose default export is data. The VM makes the value itself, so no source has to be compiled. */
export interface ValueModule {
    url: string
    type: keyof typeof VALUE_KINDS
    data: Uint8Array
    /** For a module that exports the values of others instead */
    link?: ModuleLink
}

/** A module whose exports are the default exports of `members`, by name. It needs no compiler either. */
export function facade(url: string, members: Map<string, string>): ValueModule {
    const names = [...members.keys()]
    const link: ModuleLink = {
        ...valueModule.module!,
        requests: names.map(name => ({ specifier: members.get(name)!, type: 'host', deferred: false })),
        exports: names.map((name, i) => [name, [i, 'default']]),
    }
    return { url, type: 'text', data: new Uint8Array(0), link }
}

interface LoadedModule extends Omit<ModuleRecord, 'id'> {
    code: Bytecode
    value?: ValueModule
}

export type Graph = Map<string, LoadedModule | ModuleRecord>

export interface ModuleHooks {
    resolve(specifier: string, referrer: string): string
    load(url: string, type: string): Promise<Bytecode | ValueModule>
}

type Target = { key: string; name: string | null; deferred?: boolean }

// The host picks the URLs, and types have no colon, so no two modules share a key
const moduleKey = (url: string, type: string) => `${type}:${url}`

export class ModuleRegistry {
    readonly #loading = new Map<string, Promise<LoadedModule>>()
    /** Modules that the VM has */
    readonly records: Map<string, ModuleRecord>

    constructor(readonly hooks: ModuleHooks, records: ModuleRecord[] = []) {
        this.records = new Map(records.map(record => [record.key, record]))
    }

    /** Load a module and everything it needs. `code` is given for a module that is evaluated directly. */
    async load(url: string, type: string, code?: Bytecode): Promise<{ root: string; graph: Graph }> {
        const graph: Graph = new Map()
        const seen = new Set<string>()
        let hasFailed = false
        const visit = async (url: string, type: string, code?: Bytecode): Promise<void> => {
            const key = moduleKey(url, type)
            if (seen.has(key)) return
            seen.add(key)
            const node = this.records.get(key) ?? await this.#fetch(key, url, type, code)
            // Nothing more is loaded once one module failed
            if (hasFailed) return
            graph.set(key, node)
            await Promise.all(node.link.requests.map((request, i) => {
                // Modules that the VM has came with their dependencies
                if ('id' in node) return visit(this.#urlOf(node.deps[i], request.type), request.type)
                return visit(this.hooks.resolve(request.specifier, url), request.type)
            }))
        }
        try {
            await visit(url, type, code)
        } catch (error) {
            hasFailed = true
            throw error
        }
        return { root: moduleKey(url, type), graph }
    }

    #urlOf(key: string, type: string): string {
        return key.slice(type.length + 1)
    }

    #fetch(key: string, url: string, type: string, given?: Bytecode): Promise<LoadedModule> {
        const known = this.#loading.get(key)
        if (known) return known
        const loaded = (async () => {
            const loaded = given ?? await this.hooks.load(url, type)
            const value = 'data' in loaded ? loaded : undefined
            const code = 'data' in loaded ? { ...valueModule, name: url, module: loaded.link ?? valueModule.module } : loaded
            const link = code.module
            if (!link) throw new TypeError(`${url} is not a module`)
            const deps = link.requests.map(r => moduleKey(this.hooks.resolve(r.specifier, url), r.type))
            return { key, link, deps, code, value }
        })()
        this.#loading.set(key, loaded)
        // The records take over once the module is in the VM. A failed module may be tried again.
        loaded.catch(() => this.#loading.delete(key))
        return loaded
    }

    /** Put the modules of a graph into the VM and return the handle of its root. The VM must not be running code. */
    instantiate(vm: VmExports, root: string, graph: Graph): number {
        const node = (key: string) => this.records.get(key) ?? graph.get(key)!
        const fresh = [...graph.values()].filter((m): m is LoadedModule => !this.records.has(m.key))

        const resolveExport = (key: string, name: string, seen = new Set<string>()): Target | 'ambiguous' | undefined => {
            const step = JSON.stringify([key, name])
            if (seen.has(step)) return undefined
            seen.add(step)
            const { link, deps } = node(key)
            const own = link.exports.find(([exported]) => exported === name)?.[1]
            if (typeof own === 'string') return { key, name: own }
            if (own) return own[1] === null ? { key: deps[own[0]], name: null, deferred: link.requests[own[0]].deferred } : resolveExport(deps[own[0]], own[1], seen)
            if (name === 'default') return undefined
            let found: Target | undefined
            for (const star of link.stars) {
                const next = resolveExport(deps[star], name, seen)
                if (next === 'ambiguous') return next
                if (!next) continue
                if (found && (found.key !== next.key || found.name !== next.name)) return 'ambiguous'
                found = next
            }
            return found
        }
        const exportedNames = (key: string, seen = new Set<string>()): Set<string> => {
            const names = new Set<string>()
            if (seen.has(key)) return names
            seen.add(key)
            const { link, deps } = node(key)
            for (const [name] of link.exports) names.add(name)
            for (const star of link.stars) for (const name of exportedNames(deps[star], seen)) if (name !== 'default') names.add(name)
            return names
        }
        /** The modules with top-level `await` among a module and what it needs, which `import defer` can not defer */
        const asyncDependencies = (key: string, seen = new Set<string>()): string[] => {
            if (seen.has(key)) return []
            seen.add(key)
            const { link, deps } = node(key)
            return link.hasAwait ? [key] : deps.flatMap(dep => asyncDependencies(dep, seen))
        }
        const checkedExport = (module: LoadedModule, request: number, name: string): Target => {
            const target = resolveExport(module.deps[request], name)
            const { specifier } = module.link.requests[request]
            if (target === 'ambiguous') throw new SyntaxError(`The module '${specifier}' exports '${name}' more than once`)
            if (!target) throw new SyntaxError(`The module '${specifier}' does not export '${name}'`)
            return target
        }

        // Find every link error before touching the VM
        for (const module of fresh) {
            for (const [, request, name] of module.link.imports) if (name !== null) checkedExport(module, request, name)
            for (const [name, ref] of module.link.exports) {
                if (typeof ref === 'string' || ref[1] === null) continue
                const target = resolveExport(module.key, name)
                if (!target || target === 'ambiguous') checkedExport(module, ref[0], ref[1])
            }
        }

        const encoder = new TextEncoder()
        for (const { key, link, deps, code, value } of fresh) {
            const url = encoder.encode(code.name)
            writeIo(vm, url)
            const id = vm.vm_module_alloc(VM, url.length)
            if (value) {
                writeIo(vm, value.data)
                if (vm.vm_module_set_value(VM, id, VALUE_KINDS[value.type], value.data.length) !== 0) {
                    throw new SyntaxError(`Cannot read the data of ${code.name}`)
                }
            }
            writeWords(vm, Program.Extra, code.words)
            const status = vm.vm_module_load_bytecode(VM, id, link.bodyOffset, code.words.length)
            if (status === VmStatus.Thrown) throw new Error(readText(vm, vm.vm_format_error(VM)))
            if (status !== VmStatus.Done) throw new Error(`Cannot load the module ${code.name}`)
            describeProgram(vm, vm.vm_module_prog_id(VM, id), code)
            this.records.set(key, { key, link, deps, id })
            this.#loading.delete(key)
        }

        const handle = (key: string) => this.records.get(key)!.id
        const finishNamespace = (module: LoadedModule, withDeferred: boolean) => {
            const id = handle(module.key)
            const parts: Uint8Array[] = []
            let count = 0
            let hasDeferred = false
            for (const name of [...exportedNames(module.key)].sort()) {
                const target = resolveExport(module.key, name)
                if (!target || target === 'ambiguous') continue
                hasDeferred ||= !!target.deferred
                const [exported, local] = [encoder.encode(name), encoder.encode(target.name ?? '')]
                const word = (n: number) => new Uint8Array(new Uint32Array([n]).buffer)
                parts.push(word(exported.length), word(handle(target.key) | (target.deferred && withDeferred ? 1 << 31 : 0)), word(local.length), exported, local)
                count++
            }
            writeIo(vm, ...parts)
            vm.vm_module_finish_namespace(VM, id, count)
            return hasDeferred
        }
        // Deferred namespaces need the names that their module exports
        for (const module of fresh.filter(module => finishNamespace(module, false))) finishNamespace(module, true)
        for (const module of fresh) {
            const id = handle(module.key)
            const eager = new Set(module.link.requests.flatMap((r, i) => (r.deferred ? asyncDependencies(module.deps[i]) : [module.deps[i]])))
            const asyncDeps = asyncDependencies(module.key)
            writeIo(vm, new Uint8Array(new Uint32Array([...eager, ...asyncDeps].map(handle)).buffer))
            vm.vm_module_set_deps(VM, id, module.link.hasAwait ? 1 : 0, eager.size, asyncDeps.length)
            for (const [local, request, name] of module.link.imports) {
                const localName = encoder.encode(local)
                const target: Target = name === null
                    ? { key: module.deps[request], name: null, deferred: module.link.requests[request].deferred }
                    : checkedExport(module, request, name)
                const targetName = encoder.encode(target.name ?? '')
                writeIo(vm, localName, targetName)
                if (target.deferred) {
                    vm.vm_module_bind_deferred_import(VM, id, handle(target.key), localName.length)
                } else {
                    vm.vm_module_bind_import(VM, id, handle(target.key), localName.length, targetName.length)
                }
            }
        }
        return handle(root)
    }
}
