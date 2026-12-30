import { compile, SpecialVariable } from '../src/compiler'
import { Fields, getExecution, type Stack } from '../src/runtime'
import { markVmOwned, type Execution, type ScopeWithInternals } from '../src/runtime/shared'
import { createVmAsyncSession, type VmAsyncSession, type HostCapabilityRegistry } from '../src/serialization'
import { entryName, type SourceFile } from './module-project'
import { linkProject } from './link-project'

type SavedModule = {
    scope: ScopeWithInternals
    meta: Record<string, unknown>
    stack: Stack
    ptr: number
    evalResult: unknown
}
type Roots = { index: number, modules: SavedModule[] }
type Options = {
    globalThis: object
    bindings: Record<string, unknown>
    registry: HostCapabilityRegistry
    redirects: WeakMap<Function, Function>
    pause: (ptr?: number) => void
    async: boolean
}

// Put all module stacks in one VM-owned lexical environment. The regular
// snapshot writer then preserves shared objects, closures and async jobs in
// one graph, including while a dependency is still being initialized.
export function createSnapshotProject(files: SourceFile[], options: Options) {
    let session: VmAsyncSession | undefined
    const global = options.async ? Object.create(options.globalThis) : options.globalThis
    const bindings = markVmOwned(Object.assign(Object.create(null), options.bindings))
    let roots: Roots = markVmOwned({ index: 0, modules: markVmOwned([] as SavedModule[]) })
    Object.defineProperty(bindings, SpecialVariable.ModuleRoots, { value: roots })
    const project = linkProject(files, global, record => {
        const program = record.compiled.program
        const scopes = [bindings, record.environment]
        if (record.id === entryName && options.async) {
            session = createVmAsyncSession(program, {
                globalThis: global, scopes, compileFunction: compile, functionRedirects: options.redirects,
                onPause: ({ ptr }) => options.pause(ptr),
            })
            return session.mainExecution
        }
        return getExecution(program, 0, global, scopes, undefined, [], () => options.pause,
            compile, options.redirects, null, undefined, session)
    })

    // Getter-backed import environments and namespace proxies are rebuilt by
    // linking the saved sources, without executing user statements on load.
    const values = new Map<string, unknown>()
    for (const record of project.order) {
        values.set('environment:' + record.id, record.environment)
        values.set('namespace:' + record.id, record.namespace)
        values.set('deferred:' + record.id, record.deferredNamespace)
    }
    const ids = new Map([...values].map(([name, value]) => [value, name]))
    const registry: HostCapabilityRegistry = {
        ...options.registry,
        getId: value => ids.get(value) ?? options.registry.getId(value),
        getValue: id => values.has(id) ? values.get(id) : options.registry.getValue(id),
    }
    function prepareSnapshot() {
        roots.index = project.index
        roots.modules = markVmOwned(project.order.map(record => markVmOwned({
            scope: record.scope,
            meta: record.meta,
            stack: record.execution[Fields.stack],
            ptr: record.execution[Fields.ptr],
            evalResult: record.execution[Fields.evalResult],
        })))
        return project.entry.execution
    }
    function restore(entry: Execution, scheduler?: VmAsyncSession) {
        const state = entry[Fields.stack][0]?.[Fields.scopes][0]?.[SpecialVariable.ModuleRoots] as Roots
        if (state?.modules?.length !== project.order.length) throw new Error('Snapshot module graph does not match the project')
        roots = state
        session = scheduler
        for (const [index, record] of project.order.entries()) {
            const saved = state.modules[index]
            const outer = saved.stack[0]
            if (!outer) throw new Error('Missing module frame for ' + record.id)
            record.scope = saved.scope
            record.meta = saved.meta
            record.compiled.program = outer[Fields.programSection]
            if (record === project.entry) record.execution = entry
            else {
                const execution = getExecution(record.compiled.program, saved.ptr, outer[Fields.globalThis],
                    [], undefined, [], () => options.pause, compile, options.redirects, null, undefined, scheduler)
                execution[Fields.stack].splice(0, 1, ...saved.stack)
                execution[Fields.evalResult] = saved.evalResult
                record.execution = execution
            }
            record.status = index < state.index ? 'evaluated' : 'linked'
        }
        project.restoreIndex(state.index)
    }
    return { project, registry, prepareSnapshot, restore, get session() { return session } }
}

export type SnapshotProject = ReturnType<typeof createSnapshotProject>

export function packProject(text: string, files: SourceFile[]) {
    return JSON.stringify({ format: 'flat-js-project', files: files.map(({ name, code }) => ({ name, code })), document: JSON.parse(text) })
}

export function unpackProject(text: string): { files?: SourceFile[], text: string } {
    const parsed = JSON.parse(text)
    if (parsed?.format !== 'flat-js-project') return { text }
    const files: SourceFile[] = []
    for (const file of parsed.files) {
        if (typeof file?.name !== 'string' || typeof file.code !== 'string' || files.some(item => item.name === file.name)) {
            throw new Error('Invalid project file')
        }
        files.push({ name: file.name, code: file.code, breakpoints: [] })
    }
    if (files[0]?.name !== entryName) throw new Error('Missing entry module')
    return { files, text: JSON.stringify(parsed.document) }
}
