import { compile } from './compiler'
import { ModuleLoader, ModuleRecord, compileModule, type ModuleHost } from './modules'
import { Fields } from './runtime'
import { snapshotModuleExecutions, restoreModuleExecutions, UnsupportedSerializationError } from './runtime/serialization'

function capabilities(loader: ModuleLoader) {
    const values = new Map<string, unknown>([['global', loader.globalThis]])
    for (const record of loader.records.values()) {
        values.set('environment:' + record.id, record.environment)
        values.set('namespace:' + record.id, record.namespace)
        values.set('deferred:' + record.id, record.deferredNamespace)
    }
    const ids = new Map([...values].map(([id, value]) => [value, id]))
    return {
        getId: (value: unknown) => ids.get(value),
        getValue(id: string) {
            if (!values.has(id)) throw new Error('Unknown module capability ' + id)
            return values.get(id)
        },
    }
}

export type ModuleSnapshot = {
    version: 1
    modules: { id: string, source: string, evaluated: boolean, dependencies: string[] }[]
    executions: ReturnType<typeof snapshotModuleExecutions>
}

export function snapshotModules(loader: ModuleLoader): ModuleSnapshot {
    const records = [...loader.records.values()]
    if (!records.length) throw new UnsupportedSerializationError('Empty module graph', '$')
    const modules = records.map(record => {
        if (record.synthetic) throw new UnsupportedSerializationError('Synthetic module requires host state', record.id)
        if (record.status !== 'linked' && record.status !== 'evaluated') {
            throw new UnsupportedSerializationError('Cannot snapshot module while ' + record.status, record.id)
        }
        return {
            id: record.id,
            source: record.compiled.source,
            evaluated: record.status === 'evaluated',
            dependencies: record.compiled.requests.map(request => record.dependencies.get(request)!.id),
        }
    })
    return { version: 1, modules, executions: snapshotModuleExecutions(records, capabilities(loader)) }
}

export function restoreModules(snapshot: ModuleSnapshot, host: ModuleHost): ModuleLoader {
    if (snapshot.version !== 1) throw new Error('Unsupported module snapshot')
    const loader = new ModuleLoader(host)
    const records = snapshot.modules.map(({ id, source }) => {
        const record = new ModuleRecord(id, compileModule(source))
        loader.records.set(id, record)
        return record
    })
    for (const [index, record] of records.entries()) {
        const ids = snapshot.modules[index].dependencies
        record.compiled.requests.forEach((request, i) => {
            const dep = loader.records.get(ids[i])
            if (!dep) throw new Error('Missing dependency in module snapshot')
            record.dependencies.set(request, dep)
        })
    }
    for (const record of records) record.instantiate(loader, true)
    const roots = restoreModuleExecutions(snapshot.executions, {
        hostRegistry: capabilities(loader),
        compileFunction: compile,
    }, loader.globalThis)
    for (const [index, record] of records.entries()) {
        const { execution, meta } = roots[index]
        record.execution = execution
        record.scope = execution[Fields.scopes][1]
        record.compiled.program = execution[Fields.stack][0][Fields.programSection]
        record.meta = meta
        record.status = snapshot.modules[index].evaluated ? 'evaluated' : 'linked'
    }
    return loader
}
