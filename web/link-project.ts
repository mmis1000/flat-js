import { compileModule, createModuleLoader, type ModuleRecord } from '../src/modules'
import { Fields, type Stack } from '../src/runtime'
import type { Execution } from '../src/runtime/shared'
import { entryName, resolveFile, type ProjectSections, type SourceFile } from './module-project'

// Link all files before running any body. A cursor lets both debuggers step
// through dependency initialization and the entry with the same VM controls.
export function linkProject(files: SourceFile[], globalThis: object, createExecution: (record: ModuleRecord) => Execution) {
    const loader = createModuleLoader({
        globalThis,
        createExecution,
        resolve(specifier, referrer) {
            const id = resolveFile(specifier, referrer)
            if (!files.some(file => file.name === id)) throw new Error(referrer + ' cannot import ' + specifier)
            return id
        },
        load(id) {
            const file = files.find(item => item.name === id)
            if (!file) throw new Error('Missing file ' + id)
            try {
                const compiled = compileModule(file.code, { range: true })
                if (compiled.hasAwait) throw new Error('Use an async function for await in the step debugger')
                if (compiled.requests.some(r => r.phase !== 'evaluation')) throw new Error('Use static evaluation imports in the step debugger')
                return compiled
            } catch (error) {
                throw new Error(id + ' — ' + String(error))
            }
        }
    })
    const entry = loader.link(entryName)
    const order: ModuleRecord[] = []
    const seen = new Set<ModuleRecord>()
    const visit = (record: ModuleRecord) => {
        if (seen.has(record)) return
        seen.add(record)
        for (const dep of record.dependencies.values()) visit(dep)
        order.push(record)
    }
    visit(entry)
    const sections: ProjectSections = new Map()
    const indexPrograms = () => {
        sections.clear()
        for (const record of order) {
            sections.set(record.compiled.program, { name: record.id, info: record.compiled.debugInfo! })
        }
    }
    indexPrograms()
    let index = 0
    const current = () => order[index].execution
    const cursor: Execution = {
        get [Fields.ptr]() { return current()[Fields.ptr] },
        set [Fields.ptr](ptr) { current()[Fields.ptr] = ptr },
        get [Fields.evalResult]() { return current()[Fields.evalResult] },
        set [Fields.evalResult](value) { current()[Fields.evalResult] = value },
        get [Fields.stack](): Stack { return current()[Fields.stack] },
        get [Fields.scopes]() { return current()[Fields.scopes] },
        [Fields.pushValue](value) { current()[Fields.pushValue](value) },
        [Fields.setPendingThrow](error) { current()[Fields.setPendingThrow](error) },
        [Fields.step](debug) {
            const result = current()[Fields.step](debug)
            if (!result[Fields.done]) return result
            order[index].status = 'evaluated'
            if (order[index] === entry) return result
            index++
            return { [Fields.done]: false }
        },
    }
    return {
        loader, entry, order, sections, cursor,
        get atEntry() { return order[index] === entry },
        get index() { return index },
        restoreIndex(next: number) {
            if (!order[next]) throw new Error('Invalid module cursor')
            index = next
            indexPrograms()
        },
    }
}

export type LinkedProject = ReturnType<typeof linkProject>
