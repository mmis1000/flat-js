import { compileModule, createModuleLoader, type ModuleRecord } from '../src/modules'
import { type DebugInfo } from '../src/compiler'
import { Fields, type Stack } from '../src/runtime'
import { type Execution } from '../src/runtime/shared'

export type SourceFile = { name: string, code: string, breakpoints: number[] }
export const sourceFile = (name: string, code = ''): SourceFile => ({ name, code, breakpoints: [] })
export const entryName = 'main.js'

export function resolveFile(specifier: string, referrer: string): string {
    const parts = specifier.startsWith('.') ? referrer.split('/').slice(0, -1) : []
    for (const part of specifier.split('/')) {
        if (part === '..') {
            if (!parts.length) throw new Error('Import outside the project in ' + referrer)
            parts.pop()
        } else if (part && part !== '.') parts.push(part)
    }
    return parts.join('/')
}

export type ProjectSection = { name: string, info: DebugInfo }
export type ProjectSections = Map<number[], ProjectSection>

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

export function arenaExample(): SourceFile[] {
    return [
        sourceFile(entryName, `import { takeTurn, turns } from './pilot.js'

// Step into takeTurn() to follow the imports.
clear()
while (!won()) {
    takeTurn()
    print({ turns })
}`),
        sourceFile('pilot.js', `import { targetAngle } from './radar.js'

export let turns = 0

export function takeTurn() {
    turns++
    const angle = targetAngle(scan(9))
    if (angle === null) {
        move(24)
        if (lastMoveDistance() < 23.5) rotate(Math.random() * 180 - 90)
    } else {
        rotate(angle)
        shoot()
        const side = Math.random() < 0.5 ? 90 : -90
        rotate(side)
        move(8)
        rotate(-side)
    }
}`),
        sourceFile('radar.js', `// Return the direction of the nearest visible target.
export function targetAngle(rays) {
    let closest = Infinity
    let angle = null
    for (let i = 0; i < rays.length; i++) {
        const hit = rays[i][0]
        if (hit?.type === 'target' && hit.distance < closest) {
            closest = hit.distance
            angle = 90 * i / (rays.length - 1) - 45
        }
    }
    return angle
}`),
    ]
}

export function snapshotExample(): SourceFile[] {
    return [
        sourceFile(entryName, `import { add, total } from './counter.js'

// Save at the pause, then load and continue.
add(2)
debugger
add(3)
log('Final total: ' + total)`),
        sourceFile('counter.js', `import { report } from './report.js'

export let total = 0

export function add(amount) {
    total += amount
    report(total)
}`),
        sourceFile('report.js', `export function report(value) {
    log('Counter: ' + value)
}`),
    ]
}

export function timerExample(): SourceFile[] {
    return [
        sourceFile(entryName, `import { run } from './timer.js'

run()`),
        sourceFile('timer.js', `import { record } from './events.js'

export async function run() {
    record('start')
    vmSleep(2).then(() => record('later timer'))
    await vmSleep(1)
    debugger
    record('first after restore')
}`),
        sourceFile('events.js', `const events = []

export function record(event) {
    events.push(event)
    log(events.join(' -> '))
}`),
    ]
}
