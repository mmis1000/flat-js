import { compile } from '../compiler'
import { Fields, getExecution, getScopeDebugEntries } from '../runtime'
import { createHostRegistry, restoreExecution, snapshotExecution, snapshotVmAsyncSession, restoreVmAsyncSession } from '../serialization'
import { sourceFile, snapshotExample, timerExample } from '../../web/module-project'
import { linkProject } from '../../web/link-project'
import { createSnapshotProject, packProject, unpackProject } from '../../web/snapshot-project'

function setup() {
    const output: unknown[] = []
    const log = (value: unknown) => output.push(value)
    let paused = false
    const options = {
        globalThis, bindings: { log }, registry: createHostRegistry([['global', globalThis], ['log', log]]),
        redirects: new WeakMap<Function, Function>(), async: false,
        pause() { paused = true },
    }
    function drive(vm: ReturnType<typeof createSnapshotProject>) {
        paused = false
        for (let i = 0; i < 5000; i++) {
            if (vm.project.atEntry && vm.session) {
                const status = vm.session.paused ? vm.session.resume() : vm.session.runUntilIdleOrPause()
                if (status.paused) return
                if (status.pendingTimers) vm.session.advanceTime(1)
                else if (!status.queuedJobs && status.mainDone) return
            } else if (vm.project.cursor[Fields.step](true)[Fields.done] || paused) return
        }
        throw Error('playground step guard')
    }
    return { options, drive, output }
}

test('the module demo saves and resumes live imports and all project files', () => {
    const { options, drive, output } = setup()
    const files = [...snapshotExample(), sourceFile('extra.js', '// not imported')]
    const vm = createSnapshotProject(files, options)
    drive(vm)
    expect(output).toEqual(['Counter: 2'])
    const saved = snapshotExecution(vm.prepareSnapshot(), { hostRegistry: vm.registry })
    const doc = unpackProject(packProject(JSON.stringify(saved), files))
    expect(doc.files).toEqual(files)
    const next = createSnapshotProject(doc.files!, options)
    next.restore(restoreExecution(JSON.parse(doc.text), { hostRegistry: next.registry, compileFunction: compile }))
    drive(next)
    expect(output).toEqual(['Counter: 2', 'Counter: 5', 'Final total: 5'])
})

test('a paused imported file resumes before its importer and preserves the original source location', () => {
    const { options, drive, output } = setup()
    const files = [
        sourceFile('main.js', 'import { n } from "./lib/index.js"; log(n)'),
        sourceFile('lib/index.js', 'export { n } from "../values.js"'),
        sourceFile('values.js', 'export let n = 1; debugger; n++'),
    ]
    const vm = createSnapshotProject(files, options)
    drive(vm)
    const ex = vm.project.cursor
    const section = vm.project.sections.get(ex[Fields.stack][0][Fields.programSection])!
    expect(section.name).toBe('values.js')
    expect(section.info.sourceMap.some(pos => pos[1] === 18)).toBe(true)
    const snapshot = snapshotExecution(vm.prepareSnapshot(), { hostRegistry: vm.registry })
    const next = createSnapshotProject(files, options)
    next.restore(restoreExecution(snapshot, { hostRegistry: next.registry, compileFunction: compile }))
    drive(next)
    expect(output).toEqual([2])
})

test('async projects resume with imported closures and pending VM jobs', () => {
    const { options, drive, output } = setup()
    const files = timerExample()
    options.async = true
    const vm = createSnapshotProject(files, options)
    drive(vm)
    expect(vm.session!.paused).toBe(true)
    vm.prepareSnapshot()
    const snapshot = snapshotVmAsyncSession(vm.session!, { hostRegistry: vm.registry })
    const next = createSnapshotProject(files, options)
    const session = restoreVmAsyncSession(snapshot, { hostRegistry: next.registry, compileFunction: compile })
    next.restore(session.mainExecution, session)
    drive(next)
    expect(output).toEqual(['start', 'start -> first after restore', 'start -> first after restore -> later timer'])
})

test('missing imports identify the importer and unresolved path', () => {
    expect(() => linkProject([sourceFile('main.js', "import './missing.js'")], globalThis,
        record => getExecution(record.compiled.program, 0, globalThis, [record.environment]))).toThrow(/main.js.*missing.js/)
})

test('module scopes show live imports and host bindings without exposing snapshot internals', () => {
    const { options, drive } = setup()
    const vm = createSnapshotProject(snapshotExample(), options)
    drive(vm)
    const saved = snapshotExecution(vm.prepareSnapshot(), { hostRegistry: vm.registry })
    const restored = createSnapshotProject(snapshotExample(), options)
    restored.restore(restoreExecution(saved, { hostRegistry: restored.registry, compileFunction: compile }))
    for (const project of [vm, restored]) {
        const [bindings, imports] = project.project.cursor[Fields.scopes]
        expect(getScopeDebugEntries(bindings)).toEqual([['log', options.bindings.log, false]])
        expect(getScopeDebugEntries(imports)).toEqual([
            ['add', expect.any(Function), false],
            ['total', 2, false],
        ])
    }
})
