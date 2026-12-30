import { compile, SpecialVariable } from './compiler'
import { validateScript, compileModule, type CompiledModule, type ModuleReference, type ModuleRequest } from './compiler/module'
import { Fields, getExecution, run, type ResultAwait } from './runtime'
import { RealmField, getRealmIntrinsics, markVmOwned, SCOPE_STATIC_SLOTS, SCOPE_STATIC_STORE, TDZ_VALUE, type ScopeWithInternals, type Execution } from './runtime/shared'

export { compileModule, type CompiledModule, type ModuleRequest }
export type ModuleNamespace = Readonly<Record<string, any>>
export type ModuleHost = {
    /** Supply both front ends for imports, scripts, and runtime evaluation. */
    compiler?: { compile: typeof compile, compileModule: typeof compileModule }
    globalThis?: object
    resolve?: (specifier: string, referrer: string, request: ModuleRequest) => string
    load: (id: string, request?: ModuleRequest) => string | CompiledModule | { default: unknown }
    /** Supply debugger hooks or a VM scheduler before module instantiation. */
    createExecution?: (record: ModuleRecord) => Execution
    initializeImportMeta?: (meta: Record<string, unknown>, id: string) => void
}

type Binding = { record: ModuleRecord, name: string | null, deferred?: boolean }
const ambiguous = Symbol('ambiguous export')
type Resolution = Binding | typeof ambiguous | undefined

function readLocal(record: ModuleRecord, name: string) {
    if (record.synthetic && name === 'default') return record.synthetic.default
    const scope = record.scope
    const index = scope[SCOPE_STATIC_SLOTS]?.[name]
    if (index === undefined) throw new ReferenceError('Missing module binding ' + name)
    const value = scope[SCOPE_STATIC_STORE]![Fields.values][index]
    if (value === TDZ_VALUE) throw new ReferenceError("Cannot access '" + name + "' before initialization")
    return value
}

function read(binding: Binding): any {
    if (binding.deferred) return binding.record.deferredNamespace
    return binding.name === null ? binding.record.namespace : readLocal(binding.record, binding.name)
}

// A non-extensible target supplies the invariants required by Proxy. Descriptors
// expose live data properties, including TDZ errors, without invoking getters on enumeration.
function createNamespace(bindings: Map<string, Binding>, trigger?: () => void): ModuleNamespace {
    const target = Object.create(null)
    const keys = [...bindings.keys()].sort()
    const access = (key: PropertyKey) => {
        if (typeof key !== 'string' || (trigger && key === 'then')) return
        trigger?.()
        return bindings.get(key)
    }
    for (const name of keys) Object.defineProperty(target, name, { enumerable: true, writable: true })
    Object.defineProperty(target, Symbol.toStringTag, { value: trigger ? 'Deferred Module' : 'Module' })
    Object.preventExtensions(target)
    return new Proxy(target, {
        ownKeys() {
            trigger?.()
            return [...keys, Symbol.toStringTag]
        },
        has(obj, key) {
            access(key)
            return Reflect.has(obj, key)
        },
        deleteProperty(obj, key) {
            access(key)
            return Reflect.deleteProperty(obj, key)
        },
        get(obj, key) {
            const binding = access(key)
            return binding ? read(binding) : Reflect.get(obj, key)
        },
        getOwnPropertyDescriptor(obj, key) {
            const binding = access(key)
            if (!binding) return Reflect.getOwnPropertyDescriptor(obj, key)
            return { value: read(binding), writable: true, enumerable: true, configurable: false }
        },
        defineProperty(obj, key, desc) {
            const binding = access(key)
            if (!binding) return Reflect.defineProperty(obj, key, desc)
            const value = read(binding)
            return !desc.configurable && desc.enumerable !== false && desc.writable !== false
                && !('get' in desc || 'set' in desc) && (!('value' in desc) || Object.is(value, desc.value))
        },
        set: () => false,
    })
}

export class ModuleRecord {
    synthetic?: { default: unknown }
    readonly dependencies = new Map<ModuleRequest, ModuleRecord>()
    environment!: Record<string, unknown>
    meta = markVmOwned(Object.create(null))
    namespace!: ModuleNamespace
    deferredNamespace!: ModuleNamespace
    scope!: ScopeWithInternals
    execution!: Execution
    status: 'new' | 'linked' | 'evaluating' | 'evaluated' | 'failed' = 'new'
    evaluation?: Promise<void>
    error?: unknown
    cycleRoot?: ModuleRecord

    constructor(readonly id: string, readonly compiled: CompiledModule) {}

    exportedNames(seen = new Set<ModuleRecord>()): Set<string> {
        if (seen.has(this)) return new Set()
        seen.add(this)
        const names = new Set(this.compiled.exports.keys())
        for (const request of this.compiled.stars) {
            for (const name of this.dependencies.get(request)!.exportedNames(seen)) {
                if (name !== 'default') names.add(name)
            }
        }
        return names
    }

    resolve(name: string, seen = new Map<ModuleRecord, Set<string>>()): Resolution {
        let names = seen.get(this)
        if (!names) seen.set(this, names = new Set())
        if (names.has(name)) return undefined
        names.add(name)
        const direct = this.compiled.exports.get(name)
        if (direct !== undefined) {
            const ref = typeof direct === 'string' ? this.compiled.imports.get(direct) : direct
            if (!ref) return { record: this, name: direct as string }
            const record = this.dependencies.get(ref.request)!
            return ref.name === null ? { record, name: null, deferred: ref.request.phase === 'defer' } : record.resolve(ref.name, seen)
        }
        if (name === 'default') return undefined
        let found: Binding | undefined
        for (const request of this.compiled.stars) {
            const result = this.dependencies.get(request)!.resolve(name, seen)
            if (result === ambiguous) return ambiguous
            if (!result) continue
            if (found && (result.record !== found.record || result.name !== found.name || result.deferred !== found.deferred)) return ambiguous
            found = result
        }
        return found
    }

    private requireBinding(ref: ModuleReference): Binding {
        const record = this.dependencies.get(ref.request)!
        if (ref.name === null) return { record, name: null, deferred: ref.request.phase === 'defer' }
        const result = record.resolve(ref.name)
        if (!result || result === ambiguous) throw new SyntaxError('Unresolved export ' + ref.name + ' in ' + record.id)
        return result
    }

    instantiate(loader: ModuleLoader, restoring = false) {
        for (const value of this.compiled.exports.values()) {
            if (typeof value !== 'string') this.requireBinding(value)
        }
        const bindings = new Map<string, Binding>()
        for (const name of this.exportedNames()) {
            const resolved = this.resolve(name)
            if (resolved && resolved !== ambiguous) bindings.set(name, resolved)
        }
        this.namespace = createNamespace(bindings)
        this.deferredNamespace = createNamespace(bindings, () => loader.evaluateSync(this))
        const env = this.environment = Object.create(null)
        env[SpecialVariable.This] = undefined
        loader.installImports(env, this.id)
        Object.defineProperty(env, SpecialVariable.ImportMeta, { get: () => this.meta })
        this.meta.url = this.id
        if (!restoring) loader.host.initializeImportMeta?.(this.meta, this.id)
        for (const [local, ref] of this.compiled.imports) {
            const binding = this.requireBinding(ref)
            Object.defineProperty(env, local, { get: () => read(binding) })
        }
        if (restoring) return
        const execution = loader.host.createExecution?.(this) ?? getExecution(this.compiled.program, 0, loader.globalThis, [env], undefined, [], undefined, loader.host.compiler?.compile ?? compile)
        while (execution[Fields.ptr] !== this.compiled.bodyOffset) {
            if (execution[Fields.step]()[Fields.done]) throw new Error('Missing module body boundary')
        }
        this.execution = execution
        this.scope = execution[Fields.scopes].at(-1)!
        this.status = 'linked'
    }

    execute(loader: ModuleLoader): void | Promise<void> {
        const execution = this.execution
        for (;;) {
            const result = execution[Fields.step]()
            if (result[Fields.done]) {
                this.status = 'evaluated'
                return
            }
            if (result[Fields.await]) {
                return loader.resume((result as ResultAwait)[Fields.value], value => {
                    execution[Fields.pushValue](value)
                    return this.execute(loader)
                }, error => {
                    execution[Fields.setPendingThrow](error)
                    return this.execute(loader)
                })
            }
        }
    }
}

export class ModuleLoader {
    readonly records = new Map<string, ModuleRecord>()
    readonly globalThis: object

    private readonly intrinsics: ReturnType<typeof getRealmIntrinsics>

    constructor(readonly host: ModuleHost) {
        this.globalThis = host.globalThis ?? globalThis
        this.intrinsics = getRealmIntrinsics(this.globalThis)
    }

    private resolvePromise(value: unknown) {
        return Reflect.apply(this.intrinsics[RealmField.PromiseResolve], this.intrinsics.Promise, [value])
    }

    resume(value: unknown, ok: (value: unknown) => void | Promise<void>, fail: (error: unknown) => void | Promise<void>) {
        return new Promise<void>((resolve, reject) => {
            const settle = (handler: typeof ok) => (item: unknown) => {
                try { resolve(handler(item)) } catch (error) { reject(error) }
            }
            const promise = this.resolvePromise(value)
            Reflect.apply(this.intrinsics[RealmField.PromiseThen], promise, [settle(ok), settle(fail)])
        })
    }

    private resolve(request: ModuleRequest, referrer: string) {
        return this.host.resolve?.(request.specifier, referrer, request) ?? request.specifier
    }

    private load(id: string, request?: ModuleRequest) {
        let record = this.records.get(id)
        if (!record) {
            const input = this.host.load(id, request)
            if (input == null) throw new TypeError('Cannot load module ' + id)
            if (typeof input === 'object' && 'default' in input) {
                const compiled = (this.host.compiler?.compileModule ?? compileModule)('')
                compiled.exports.set('default', 'default')
                record = new ModuleRecord(id, compiled)
                record.synthetic = input
            } else {
                record = new ModuleRecord(id, typeof input === 'string' ? (this.host.compiler?.compileModule ?? compileModule)(input) : input)
            }
            this.records.set(id, record)
        }
        return record
    }

    link(id: string, request?: ModuleRequest) {
        const root = this.load(id, request)
        const pending = new Set<ModuleRecord>()
        const visit = (record: ModuleRecord) => {
            if (record.status !== 'new' || pending.has(record)) return
            pending.add(record)
            for (const req of record.compiled.requests) {
                const dep = this.load(this.resolve(req, record.id), req)
                if (req.phase === 'source') throw new SyntaxError('JavaScript modules have no source phase representation')
                record.dependencies.set(req, dep)
                visit(dep)
            }
        }
        visit(root)
        try {
            for (const record of pending) record.instantiate(this)
        } catch (error) {
            for (const record of pending) record.status = 'new'
            throw error
        }
        return root
    }

    private *asyncDependencies(record: ModuleRecord, seen = new Set<ModuleRecord>()): Generator<ModuleRecord> {
        if (seen.has(record)) return
        seen.add(record)
        if (record.compiled.hasAwait) yield record
        else for (const dep of record.dependencies.values()) yield* this.asyncDependencies(dep, seen)
    }

    private *eagerDependencies(record: ModuleRecord): Generator<ModuleRecord> {
        for (const [request, dep] of record.dependencies) {
            if (request.phase === 'defer') yield* this.asyncDependencies(dep)
            else yield dep
        }
    }

    evaluateSync(record: ModuleRecord) {
        const seen = new Set<ModuleRecord>()
        const check = (dep: ModuleRecord) => {
            if (seen.has(dep) || dep.status === 'evaluated' || dep.status === 'failed') return
            seen.add(dep)
            if (dep.compiled.hasAwait || dep.status === 'evaluating') {
                const ErrorCtor = this.intrinsics[RealmField.ErrorConstructors].get(TypeError) ?? TypeError
                throw new ErrorCtor('Module cannot be evaluated synchronously')
            }
            for (const child of this.eagerDependencies(dep)) check(child)
        }
        check(record)
        this.evaluate(record)
    }

    private evaluate(root: ModuleRecord) {
        // A dependency within the active component waits only for the visited
        // member. Later importers wait for evaluation of the entire cycle.
        const stack: ModuleRecord[] = []
        let nextIndex = 0
        const low = new Map<ModuleRecord, number>()
        const visit = (record: ModuleRecord): Promise<void> | undefined => {
            if (record.cycleRoot) record = record.cycleRoot
            if (record.status === 'failed') throw record.error
            if (record.status === 'evaluated') return
            if (record.status === 'evaluating') return record.evaluation
            record.status = 'evaluating'
            const start = nextIndex++
            low.set(record, start)
            stack.push(record)
            const waiting = new Set<Promise<void>>()
            for (const dep of this.eagerDependencies(record)) {
                const job = visit(dep)
                if (low.has(dep)) low.set(record, Math.min(low.get(record)!, low.get(dep)!))
                if (job) waiting.add(job)
            }
            const job = waiting.size ? Promise.all(waiting).then(() => record.execute(this)) : record.execute(this)
            if (job) {
                record.evaluation = job.then(() => { record.status = 'evaluated' }, error => {
                    record.status = 'failed'
                    record.error = error
                    throw error
                })
            } else {
                record.status = 'evaluated'
            }
            if (low.get(record) === start) {
                let member: ModuleRecord
                do {
                    member = stack.pop()!
                    low.delete(member)
                    member.cycleRoot = record
                } while (member !== record)
            }
            return record.evaluation
        }
        try {
            return visit(root)
        } catch (error) {
            for (const record of stack) {
                record.error = error
                record.status = 'failed'
            }
            throw error
        }
    }

    async import(id: string, request?: ModuleRequest): Promise<ModuleNamespace> {
        const record = this.link(id, request)
        if (request?.phase === 'source') throw new SyntaxError('JavaScript modules have no source phase representation')
        if (request?.phase === 'defer') {
            await Promise.all([...this.asyncDependencies(record)].map(dep => this.evaluate(dep)))
            return record.deferredNamespace
        }
        await this.evaluate(record)
        return record.namespace
    }

    installImports(env: Record<string, unknown>, referrer: string) {
        env[SpecialVariable.DynamicImport] = this.dynamicImport(referrer, 'evaluation')
        env[SpecialVariable.ImportSource] = this.dynamicImport(referrer, 'source')
        env[SpecialVariable.ImportDefer] = this.dynamicImport(referrer, 'defer')
    }

    private dynamicImport(referrer: string, phase: ModuleRequest['phase']) {
        const load = async (value: unknown, options?: { with?: Record<string, string> }) => {
            const specifier = `${value}`
            const attributes = Object.create(null)
            if (options !== undefined) {
                if (Object(options) !== options) throw new TypeError('Invalid import options')
                const values = options.with
                if (values !== undefined) {
                    if (Object(values) !== values) throw new TypeError('Invalid import attributes')
                    for (const [key, attribute] of Object.entries(values)) {
                        if (typeof attribute !== 'string') throw new TypeError('Invalid import attribute')
                        attributes[key] = attribute
                    }
                }
            }
            const request: ModuleRequest = { specifier, attributes, phase }
            await Promise.resolve()
            return this.import(this.resolve(request, referrer), request)
        }
        const rethrow = (error: any): never => {
            const ctor = error?.constructor
            if (ctor === TypeError || ctor === SyntaxError || ctor === ReferenceError) {
                const local = this.intrinsics[RealmField.ErrorConstructors].get(ctor)
                if (typeof local === 'function' && local !== ctor) throw new local(error.message)
            }
            throw error
        }
        return (value: unknown, options?: { with?: Record<string, string> }) =>
            this.resolvePromise(load(value, options).catch(rethrow))
    }

    compileScript(source: string) {
        if (this.host.compiler) return this.host.compiler.compile(source, { evalMode: true })[0]
        validateScript(source)
        return compile(source, { evalMode: true })[0]
    }

    runScript(source: string | number[], id: string) {
        const program = typeof source === 'string' ? this.compileScript(source) : source
        const env = Object.create(null)
        this.installImports(env, id)
        return run(program, 0, this.globalThis, [env], undefined, [], this.host.compiler?.compile ?? compile, undefined, undefined, this.globalThis)
    }
}

export const createModuleLoader = (host: ModuleHost) => new ModuleLoader(host)
