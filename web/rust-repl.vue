<template>
    <div
        class="app"
        :class="{ running: state !== 'idle', 'debug-collapsed': debugPaneCollapsed }"
        :data-mobile-tab="mobileTab"
    >
        <div class="mobile-tab-bar">
            <button
                type="button"
                :class="{ active: mobileTab === 'code' }"
                @click="mobileTab = 'code'"
            >Code</button>
            <button
                type="button"
                :class="{ active: mobileTab === 'output' }"
                @click="mobileTab = 'output'"
            >Output / REPL</button>
            <button
                type="button"
                :class="{ active: mobileTab === 'debug' }"
                :disabled="state === 'idle'"
                @click="mobileTab = 'debug'"
            >Debug</button>
        </div>

        <div v-show="state !== 'idle'" class="area-debug pane">
            <div class="pane-title debug-pane-title">
                <span class="debug-pane-heading">Debug · Rust WASM</span>
                <button
                    type="button"
                    class="debug-rail-button"
                    @click="debugPaneCollapsed = !debugPaneCollapsed"
                >
                    {{ debugPaneCollapsed ? 'Expand' : 'Collapse' }}
                </button>
            </div>
            <div v-show="!debugPaneCollapsed" class="pane-content">
                <rust-debugger
                    :frames="debugFrames"
                    :scopes="debugScopes"
                    :active-frame-index="selectedFrameIndex"
                    :load-object-props="loadObjectProps"
                    :refresh-key="refreshKey"
                    @select-frame="selectFrame"
                />
            </div>
        </div>

        <div class="area-code pane">
            <div class="pane-title code-pane-title">
                <div class="code-title-group">
                    <span>Code</span>
                    <span class="wasm-badge">Rust WASM REPL</span>
                    <nav class="app-links" aria-label="Project links">
                        <a href="./rust.html">Arena</a>
                        <a href="./">JS VM</a>
                        <a href="https://github.com/mmis1000/flat-js" target="_blank" rel="noopener noreferrer">GitHub</a>
                    </nav>
                    <button
                        v-if="state !== 'idle'"
                        type="button"
                        class="debug-rail-toggle"
                        :aria-pressed="!debugPaneCollapsed"
                        @click="debugPaneCollapsed = !debugPaneCollapsed"
                    >
                        {{ debugPaneCollapsed ? 'Show scopes' : 'Hide scopes' }}
                    </button>
                </div>
                <div class="code-toolbar">
                    <label class="snippet-label">
                        Snippet
                        <select
                            v-model="selectedSnippetId"
                            class="snippet-select"
                            :disabled="locked"
                            title="Load a starter program (only while idle)"
                            @change="applySnippet"
                        >
                            <option
                                v-for="s in snippetList"
                                :key="s.id"
                                :value="s.id"
                            >
                                {{ s.label }}
                            </option>
                        </select>
                    </label>
                    <div class="execution-controls">
                        <button v-if="state === 'idle'" class="run-button" :disabled="loading" @click="run">Run</button>
                        <button v-if="state === 'idle'" class="run-button" :disabled="loading" @click="runAndPause">Run and pause</button>
                        <button v-if="state === 'paused'" class="run-button" @click="resume">Resume</button>
                        <button v-if="state === 'paused'" class="run-button" @click="stepExecution(false)">Step</button>
                        <button v-if="state === 'paused'" class="run-button" @click="stepExecution(true)">Step in</button>
                        <button v-if="state === 'paused'" class="run-button" @click="stop">Kill</button>
                        <button v-if="state === 'play' && canPause" class="run-button" @click="pause()">Pause</button>
                        <button v-if="state === 'play'" class="run-button" @click="stop">Kill</button>
                    </div>
                </div>
            </div>
            <file-tabs v-model:files="files" v-model:active="active" :locked="locked" dark />
            <monaco
                :key="revision"
                :file-name="currentFile.name"
                :files="files"
                ref="editor"
                class="pane-content"
                v-model="currentFile.code"
                :readonly="locked"
                :highlights="highlighted === active ? highlights : []"
                :breakpoints="currentFile.breakpoints"
                @toggle-breakpoint="toggleBreakpoint"
            ></monaco>
        </div>

        <div class="area-output pane">
            <div class="pane-title output-pane-title">
                <span>Output · REPL</span>
                <span v-if="saveProblem" class="save-problem" :title="saveProblem">Not saved</span>
                <div class="output-controls">
                    <button type="button" class="small-button" @click="clearOutput">Clear</button>
                    <button
                        type="button"
                        class="small-button"
                        :disabled="state === 'play' || loading"
                        title="Start over with a new VM. Nothing else does that."
                        @click="resetVm"
                    >
                        Reset VM
                    </button>
                </div>
            </div>
            <div ref="result" class="result-pane">
                <pre class="result">{{ result }}</pre>
            </div>
            <div class="repl-bar">
                <span class="repl-prompt">{{ state === 'paused' ? 'frame>' : '>' }}</span>
                <input
                    class="repl"
                    v-model="replText"
                    :disabled="state === 'play' || loading"
                    @keydown.enter.prevent="runRepl"
                    @keydown.up.prevent="historyPrev"
                    @keydown.down.prevent="historyNext"
                    type="text"
                    :placeholder="state === 'paused' ? 'Evaluate in selected frame...' : 'Evaluate JS in Rust VM...'"
                >
            </div>
        </div>
    </div>
</template>

<script lang="ts">
import { ComponentPublicInstance, defineComponent, markRaw, toRaw } from 'vue'
import FileTabs from './components/file-tabs.vue'
import Monaco from './components/monaco.vue'
import RustDebugger from './components/rust-debugger.vue'
import { useWorkspace } from './workspace'
import { entryName, sourceFile, SourceFile } from './module-project'
import { compile } from '../src'
import type { DebugInfo } from '../src/compiler'
import { getProgramFunctionSpans, getProgramSource } from '../src/compiler/shared'
import {
    linkAndLoadRustModules,
    loadRustVmModule,
    RustDebugBinding,
    RustDebugFrame,
    RustDebugScope,
    RustVmSession,
    VM_STATUS,
} from './rust-vm-adapter'
import { createRustSession, restoreRustSession, type RustHostApi } from './rust-host'
import { loadRepl, saveRepl, type SavedRepl } from './rust-repl-storage'
import wasmUrl from '../lib/wasm-lab/core-rust-linear.wasm'

type State = 'play' | 'paused' | 'idle'

/** What the debugger needs of the code of a module */
type Section = { name: string, info: Pick<DebugInfo, 'sourceMap' | 'internals'> }

/** Wait this long after a change of a text before saving it */
const SAVE_DELAY_MS = 300

interface ReplSnippet {
    id: string
    label: string
    files: () => SourceFile[]
}

const REPL_SNIPPETS: ReplSnippet[] = [
    {
        id: 'modules',
        label: 'ES Modules',
        files: () => [
            sourceFile(entryName, `import { fib, formatResult } from './math.js'

for (let i = 1; i <= 8; i++) {
    console.log(formatResult(i, fib(i)))
}
`),
            sourceFile('math.js', `export function fib(n) {
    if (n < 2) return n
    return fib(n - 1) + fib(n - 2)
}

export function formatResult(n, value) {
    return \`fib(\${n}) = \${value}\`
}
`),
        ],
    },
    {
        id: 'classes',
        label: 'Classes & toString',
        files: () => [
            sourceFile(entryName, `class Counter {
    #count = 0
    constructor(start = 0) {
        this.#count = start
    }
    inc(step = 1) {
        this.#count += step
        return this.#count
    }
    get value() {
        return this.#count
    }
}

class Empty {}

const c = new Counter(10)
console.log('inc:', c.inc(5), 'value:', c.value)
console.log(Empty.toString())
console.log(Counter.toString())
`),
        ],
    },
    {
        id: 'async',
        label: 'Async / Promises',
        files: () => [
            sourceFile(entryName, `async function compute(x) {
    const doubled = await Promise.resolve(x * 2)
    return doubled + 1
}

compute(20).then(res => {
    console.log('async result:', res)
})
console.log('scheduled')
`),
        ],
    },
    {
        id: 'generators',
        label: 'Generators',
        files: () => [
            sourceFile(entryName, `function* range(start, end) {
    for (let i = start; i < end; i++) {
        yield i
    }
}

console.log([...range(1, 10)])
`),
        ],
    },
]

const HOST_SETUP = `(host, publish) => {
    const { stringify } = JSON
    const toText = String
    const { print, clear } = host
    const format = value => {
        if (typeof value === 'object' && value !== null) {
            try { return stringify(value, null, 2) } catch {}
        }
        return toText(value)
    }
    // Later scripts can replace array methods and iterators, so this uses neither
    const write = args => {
        let text = ''
        for (let i = 0; i < args.length; i++) text += (i > 0 ? ' ' : '') + format(args[i])
        print(text)
    }
    publish('clear', clear)
    publish('print', function print(...args) { write(args) })
    publish('console', {
        log(...args) { write(args) },
        info(...args) { write(args) },
        warn(...args) { write(args) },
        error(...args) { write(args) },
    })
}`

function sameSourceLoc(
    progA: number,
    a: [number, number, number, number] | undefined,
    progB: number,
    b: [number, number, number, number] | undefined
): boolean {
    if (progA !== progB) return false
    if (!a && !b) return true
    if (!a || !b) return false
    return a[0] === b[0] && a[1] === b[1] && a[2] === b[2] && a[3] === b[3]
}

const yieldMacrotask = (): Promise<void> => new Promise(resolve => setTimeout(resolve, 0))

export default defineComponent({
    name: 'RustReplApp',
    components: {
        FileTabs,
        Monaco,
        RustDebugger,
    },
    setup() {
        return useWorkspace(REPL_SNIPPETS[0].files())
    },
    data() {
        return {
            state: 'idle' as State,
            mobileTab: 'code' as 'code' | 'output' | 'debug',
            debugPaneCollapsed: false,
            result: '',
            replText: '',
            replHistory: [] as string[],
            replHistoryIdx: -1,
            highlights: [] as [number, number, number, number][],
            highlighted: '',
            selectedSnippetId: REPL_SNIPPETS[0].id,
            wasmModule: null as WebAssembly.Module | null,
            /** The VM of the page. Scripts and the REPL share it, and only `resetVm` replaces it. */
            session: null as RustVmSession | null,
            /** Until the saved state is back */
            loading: true,
            /** Whether a program runs that the debugger can stop, and not the REPL or promise jobs */
            canPause: false,
            /** Changes when something starts or is stopped, so that an older loop ends */
            runId: 0,
            moduleOrder: [] as { id: string, vmModId: number }[],
            moduleIndex: 0,
            progMap: new Map<number, Section>(),
            /** The last snapshot. Texts change more often than the VM. */
            image: undefined as Uint8Array | undefined,
            /** WebAssembly trapped. The VM stays, but saving it could replace a good state by a broken one. */
            crashed: false,
            /** Why the last state is not saved */
            saveProblem: '',
            saveTimer: 0,
            saving: Promise.resolve(),
            debugFrames: [] as RustDebugFrame[],
            debugScopes: [] as RustDebugScope[],
            selectedFrameIndex: 0,
            refreshKey: 0,
            highlightRafId: 0,
        }
    },
    computed: {
        snippetList(): ReplSnippet[] {
            return REPL_SNIPPETS
        },
        locked(): boolean {
            return this.state !== 'idle' || this.loading
        },
    },
    watch: {
        result() {
            this.$nextTick(() => {
                const el = this.$refs.result as HTMLElement | undefined
                if (el) el.scrollTop = el.scrollHeight
            })
            this.saveSoon()
        },
        state(next: State) {
            if (next === 'idle' && this.mobileTab === 'debug') {
                this.mobileTab = 'code'
            }
        },
    },
    async mounted() {
        await this.restoreSaved()
        this.loading = false
        for (const text of ['files', 'active', 'selectedSnippetId'] as const) this.$watch(text, this.saveSoon, { deep: true })
        addEventListener('pagehide', this.flushSave)
    },
    beforeUnmount() {
        removeEventListener('pagehide', this.flushSave)
        this.flushSave()
        this.runId++
        this.leaveDebugger()
        this.session?.dispose()
    },
    methods: {
        applySnippet() {
            if (this.state !== 'idle') return
            const s = REPL_SNIPPETS.find(x => x.id === this.selectedSnippetId)
            this.replaceFiles(s ? s.files() : REPL_SNIPPETS[0].files())
        },
        clearOutput() {
            this.result = ''
        },
        printError(err: unknown) {
            if (err instanceof WebAssembly.RuntimeError) {
                this.crashed = true
                this.result += 'The VM crashed, so its state may be broken. It is no longer saved. Reset VM starts a new one.\n'
            }
            this.result += String(err) + '\n'
            if (err != null && typeof err === 'object' && 'stack' in err) {
                this.result += String((err as { stack?: unknown }).stack) + '\n'
            }
        },
        toggleBreakpoint(lineNumber: number) {
            const points = new Set(this.currentFile.breakpoints)
            if (points.has(lineNumber)) points.delete(lineNumber)
            else points.add(lineNumber)
            this.currentFile.breakpoints = [...points].sort((a, b) => a - b)
        },
        hasAnyBreakpoints(): boolean {
            return this.files.some(f => f.breakpoints.length > 0)
        },
        getPosAtPc(progId: number, pc: number): [number, number, number, number] | undefined {
            return this.progMap.get(progId)?.info.sourceMap[pc]
        },
        isInternalAtPc(progId: number, pc: number): boolean {
            const section = this.progMap.get(progId)
            if (!section) return true
            return section.info.internals[pc] ?? true
        },
        resolveVisiblePos(progId: number, pc: number): [number, number, number, number] | undefined {
            const section = this.progMap.get(progId)
            if (!section) return undefined
            const exact = section.info.sourceMap[pc]
            if (exact && !section.info.internals[pc]) return exact
            for (let i = Math.min(pc, section.info.sourceMap.length - 1); i >= 0; i--) {
                if (section.info.sourceMap[i] && !section.info.internals[i]) {
                    return section.info.sourceMap[i]
                }
            }
            for (let i = Math.max(0, pc); i < section.info.sourceMap.length; i++) {
                if (section.info.sourceMap[i] && !section.info.internals[i]) {
                    return section.info.sourceMap[i]
                }
            }
            return undefined
        },
        mapSourcePos(progId: number, pos: [number, number, number, number] | undefined): { file: string; range: [number, number, number, number] } | null {
            if (!pos) return null
            const section = this.progMap.get(progId)
            if (!section) return null
            const [r1, c1, r2, c2] = pos
            return { file: section.name, range: [r1 + 1, c1 + 1, r2 + 1, c2 + 1] }
        },
        getBreakpointLinesInPos(progId: number, pos: [number, number, number, number] | undefined): string[] {
            const mapped = this.mapSourcePos(progId, pos)
            if (!mapped) return []
            const targetFile = this.files.find(f => f.name === mapped.file)
            if (!targetFile) return []
            return targetFile.breakpoints
                .filter(line => line >= mapped.range[0] && line <= mapped.range[2])
                .map(line => mapped.file + ':' + line)
        },
        startCurrentModule(session: Pick<RustVmSession, 'moduleStartEvaluate'>): boolean {
            const mod = this.moduleOrder[this.moduleIndex]
            if (!mod) return false
            return session.moduleStartEvaluate(mod.vmModId) === 0
        },
        advanceModuleOnDone(session: Pick<RustVmSession, 'moduleMarkFinished' | 'moduleStartEvaluate'>): boolean {
            const current = this.moduleOrder[this.moduleIndex]
            if (current) session.moduleMarkFinished(current.vmModId, false)
            if (this.moduleIndex + 1 < this.moduleOrder.length) {
                this.moduleIndex++
                return this.startCurrentModule(session)
            }
            return false
        },
        loadObjectProps(refId: number): RustDebugBinding[] {
            return this.session ? this.session.getObjectProps(refId) : []
        },
        selectFrame(index: number) {
            this.selectedFrameIndex = index
            this.syncDebuggerPanels()
            this.revealDebugHighlight()
        },
        revealDebugHighlight() {
            this.$nextTick(() => {
                const editor = this.$refs.editor as (ComponentPublicInstance & { revealHighlight?: () => void }) | undefined
                editor?.revealHighlight?.()
            })
        },
        syncDebuggerPanels() {
            const session = this.session
            if (!session) {
                this.debugFrames = []
                this.debugScopes = []
                this.highlights = []
                return
            }
            const allFrames = session.getFrames()
            const userFrames = allFrames.filter(f => this.progMap.has(f.progId))
            this.debugFrames = userFrames
            let activeFrame = userFrames.find(f => f.index === this.selectedFrameIndex)
            if (!activeFrame) {
                activeFrame = userFrames[0]
                this.selectedFrameIndex = activeFrame ? activeFrame.index : 0
            }
            this.debugScopes = session.getScopes(this.selectedFrameIndex)
            const progId = activeFrame ? activeFrame.progId : session.getCurrentProgId()
            const pc = activeFrame ? activeFrame.pc : session.getCurrentPc()
            const pos = this.resolveVisiblePos(progId, pc)
            const mapped = this.mapSourcePos(progId, pos)
            if (mapped) {
                if (this.active !== mapped.file) {
                    this.active = mapped.file
                }
                this.highlighted = mapped.file
                this.highlights = [mapped.range]
            } else {
                this.highlights = []
            }
            this.refreshKey = Math.random()
        },
        scheduleDebugHighlight() {
            if (this.highlightRafId) return
            this.highlightRafId = requestAnimationFrame(() => {
                this.highlightRafId = 0
                if (!this.session || this.state === 'idle') return
                this.syncDebuggerPanels()
            })
        },
        cancelDebugHighlightRaf() {
            if (this.highlightRafId) {
                cancelAnimationFrame(this.highlightRafId)
                this.highlightRafId = 0
            }
        },
        /** Forget the program that ran. The VM stays. */
        leaveDebugger() {
            this.cancelDebugHighlightRaf()
            this.session?.setDebugEnabled(false)
            this.canPause = false
            this.moduleOrder = []
            this.moduleIndex = 0
            this.progMap = new Map()
            this.debugFrames = []
            this.debugScopes = []
            this.highlights = []
            this.highlighted = ''
            this.selectedFrameIndex = 0
        },
        resetVm() {
            if (this.state === 'play' || this.loading) return
            this.leaveDebugger()
            this.session?.dispose()
            this.session = null
            this.crashed = false
            this.result += '[VM reset]\n'
            this.state = 'idle'
            this.saveVm()
        },
        /** Save the texts, with the last snapshot of the VM. While something runs, the state before it stays saved. */
        saveSoon() {
            if (this.loading || this.state === 'play') return
            clearTimeout(this.saveTimer)
            this.saveTimer = window.setTimeout(this.save, SAVE_DELAY_MS)
        },
        flushSave() {
            if (this.saveTimer) this.save()
        },
        /** Save the VM and the texts. Called whenever the VM comes to rest. */
        saveVm() {
            const { session, wasmModule } = this
            this.saveProblem = this.crashed ? 'The VM crashed' : ''
            if (this.crashed) return
            try {
                this.image = session && wasmModule ? markRaw(session.snapshot(wasmModule, this.state === 'idle')) : undefined
            } catch (err) {
                this.saveProblem = String(err)
                return
            }
            this.save()
        },
        save() {
            clearTimeout(this.saveTimer)
            this.saveTimer = 0
            // The texts would not fit the last snapshot
            if (this.saveProblem || this.state === 'play') return
            const session = this.session
            const saved: SavedRepl = {
                files: this.files.map(({ name, code, breakpoints }) => ({ name, code, breakpoints: [...breakpoints] })),
                active: this.active,
                snippet: this.selectedSnippetId,
                output: this.result,
                history: [...this.replHistory],
                vm: this.image,
                debug: this.state === 'paused' && session ? {
                    modules: this.moduleOrder.map(({ id, vmModId }) => ({ id, vmModId })),
                    moduleIndex: this.moduleIndex,
                    sections: this.moduleOrder.map(({ vmModId }) => {
                        const { name, info } = this.progMap.get(session.moduleProgId(vmModId))!
                        return [vmModId, { name, sourceMap: toRaw(info.sourceMap), internals: toRaw(info.internals) }]
                    }),
                    selectedFrameIndex: this.selectedFrameIndex,
                } : undefined,
            }
            this.saving = this.saving.then(() => saveRepl(saved)).catch(err => { this.saveProblem = String(err) })
        },
        async restoreSaved() {
            let saved: SavedRepl | undefined
            try {
                saved = await loadRepl()
            } catch (err) {
                this.saveProblem = String(err)
            }
            if (!saved) return
            this.replaceFiles(saved.files)
            if (saved.files.some(file => file.name === saved.active)) this.active = saved.active
            this.selectedSnippetId = saved.snippet
            this.result = saved.output
            this.replHistory = saved.history
            if (!saved.vm) return
            try {
                const session = markRaw(restoreRustSession(await this.loadWasm(), this.hostApi(), saved.vm))
                this.session = session
                this.image = markRaw(saved.vm)
                if (!saved.debug) return
                const { modules, moduleIndex, sections, selectedFrameIndex } = saved.debug
                this.moduleOrder = modules
                this.moduleIndex = moduleIndex
                // Programs can have other numbers now
                this.progMap = new Map(sections.map(([vmModId, { name, sourceMap, internals }]) => [
                    session.moduleProgId(vmModId), { name, info: { sourceMap: sourceMap as DebugInfo['sourceMap'], internals } },
                ]))
                this.state = 'paused'
                this.selectedFrameIndex = selectedFrameIndex
                this.syncDebuggerPanels()
                this.revealDebugHighlight()
            } catch (err) {
                this.result += `[The saved VM can not be restored, so this is a new one: ${err instanceof Error ? err.message : err}]\n`
            }
        },
        async loadWasm(): Promise<WebAssembly.Module> {
            return this.wasmModule ??= markRaw(await loadRustVmModule(wasmUrl))
        },
        hostApi(): RustHostApi {
            return {
                setup: HOST_SETUP,
                functions: {
                    print: ctx => {
                        this.result += ctx.argString(0) + '\n'
                    },
                    clear: () => {
                        this.result = ''
                    },
                },
            }
        },
        async getSession(): Promise<RustVmSession> {
            if (!this.session) this.session = markRaw(createRustSession(await this.loadWasm(), this.hostApi(), true))
            return toRaw(this.session) as RustVmSession
        },
        /** Load the project. Returns whether it can start; Kill can come first. */
        async setupExecution(): Promise<boolean> {
            this.flushSave()
            this.leaveDebugger()
            const run = ++this.runId
            this.state = 'play'
            try {
                const session = await this.getSession()
                if (this.runId !== run) return false
                session.setDebugEnabled(true)

                const linked = linkAndLoadRustModules(session, this.files, entryName)
                this.moduleOrder = linked.order
                this.moduleIndex = 0
                this.progMap = linked.progMap
                if (!this.startCurrentModule(session)) {
                    this.leaveDebugger()
                    this.rest(run)
                    this.result += 'Failed to start entry module in Rust VM\n'
                    return false
                }
                return true
            } catch (err) {
                this.leaveDebugger()
                this.printError(err)
                this.mobileTab = 'output'
                this.rest(run)
                return false
            }
        },
        /** Run the promise jobs. Kill can stop them. */
        async runJobs(session: Pick<RustVmSession, 'drainMicrotasks' | 'formatError' | 'formatVmError' | 'stop'>, run: number) {
            while (this.runId === run) {
                const st = session.drainMicrotasks(50000)
                if (st === VM_STATUS.DONE) return
                if (st === VM_STATUS.THROWN) {
                    this.result += `Uncaught (in promise): ${session.formatError()}\n`
                } else if (st === VM_STATUS.ERROR) {
                    this.result += `VM Error: ${session.formatVmError()}\n`
                    session.stop()
                    return
                }
                await yieldMacrotask()
            }
        },
        /** The program ended. Run what it left to do, then rest. */
        async finishRun() {
            const run = ++this.runId
            const session = this.session!
            this.state = 'play'
            this.leaveDebugger()
            try {
                await this.runJobs(session, run)
            } catch (err) {
                this.printError(err)
            }
            this.rest(run)
        },
        /** The VM has nothing to do */
        rest(run: number) {
            if (this.runId !== run) return
            this.state = 'idle'
            this.saveVm()
        },
        advanceToNextVisibleUserCode(): boolean {
            const session = this.session
            if (!session) return false
            while (true) {
                const progId = session.getCurrentProgId()
                const pc = session.getCurrentPc()
                if (this.getPosAtPc(progId, pc) && !this.isInternalAtPc(progId, pc)) return true
                const st = session.step(1)
                if (st === VM_STATUS.DONE) {
                    if (this.advanceModuleOnDone(session)) continue
                    return false
                }
                if (st === VM_STATUS.THROWN) {
                    const cur = this.moduleOrder[this.moduleIndex]
                    if (cur) session.moduleMarkFinished(cur.vmModId, true)
                    this.result += `Uncaught: ${session.formatError()}\n`
                    return false
                }
                if (st === VM_STATUS.ERROR) {
                    this.result += `VM Error: ${session.formatVmError()}\n`
                    session.stop()
                    return false
                }
                if (st === VM_STATUS.DEBUGGER_PAUSE) {
                    return true
                }
            }
        },
        async stepExecution(stepIn = false) {
            const session = this.session
            if (!session) return

            const allFrames = session.getFrames()
            const topUserFrame = allFrames.find(f => this.progMap.has(f.progId))
            const startProgId = topUserFrame ? topUserFrame.progId : session.getCurrentProgId()
            const startPc = topUserFrame ? topUserFrame.pc : session.getCurrentPc()
            const startPos = this.resolveVisiblePos(startProgId, startPc)
            const startDepth = topUserFrame ? topUserFrame.stackIndex + 1 : session.getFrameCount()
            let done = false

            while (true) {
                const st = session.step(1)
                if (st === VM_STATUS.DONE) {
                    if (this.advanceModuleOnDone(session)) {
                        const nextProgId = session.getCurrentProgId()
                        const nextPc = session.getCurrentPc()
                        const nextPos = this.getPosAtPc(nextProgId, nextPc)
                        if (nextPos && !this.isInternalAtPc(nextProgId, nextPc) && !sameSourceLoc(nextProgId, nextPos, startProgId, startPos)) {
                            break
                        }
                        continue
                    }
                    done = true
                    break
                }
                if (st === VM_STATUS.ERROR) {
                    this.result += `VM Error: ${session.formatVmError()}\n`
                    session.stop()
                    done = true
                    break
                }
                if (st === VM_STATUS.THROWN) {
                    const cur = this.moduleOrder[this.moduleIndex]
                    if (cur) session.moduleMarkFinished(cur.vmModId, true)
                    this.result += `Uncaught: ${session.formatError()}\n`
                    done = true
                    break
                }
                if (st === VM_STATUS.DEBUGGER_PAUSE) {
                    break
                }
                const progId = session.getCurrentProgId()
                const pc = session.getCurrentPc()
                const pos = this.getPosAtPc(progId, pc)
                const depth = session.getFrameCount()
                const deeper = !stepIn && depth > startDepth
                if (!deeper && pos && !this.isInternalAtPc(progId, pc) && !sameSourceLoc(progId, pos, startProgId, startPos)) {
                    break
                }
            }

            if (done) await this.finishRun()
            else this.showPause()
        },
        async runExecution() {
            const session = this.session
            if (!session) return
            const resumedFromPause = this.state === 'paused'
            const run = ++this.runId
            this.state = 'play'
            this.canPause = true

            const initialUserFrame = session.getFrames().find(f => this.progMap.has(f.progId))
            let prevProgId = initialUserFrame ? initialUserFrame.progId : session.getCurrentProgId()
            let prevPos = this.resolveVisiblePos(prevProgId, initialUserFrame ? initialUserFrame.pc : session.getCurrentPc())
            const ignoredLines = new Set<string>(
                resumedFromPause ? this.getBreakpointLinesInPos(prevProgId, prevPos) : []
            )

            try {
                let finished = false
                while (this.runId === run && !finished) {
                    const sliceStart = performance.now()
                    const checkBreakpoints = this.hasAnyBreakpoints()

                    while (this.runId === run && !finished && performance.now() - sliceStart < 12) {
                        const st = session.step(checkBreakpoints ? 1 : 5000)
                        if (st === VM_STATUS.DONE) {
                            if (this.advanceModuleOnDone(session)) {
                                if (checkBreakpoints) {
                                    const nextProgId = session.getCurrentProgId()
                                    const nextPc = session.getCurrentPc()
                                    if (!this.isInternalAtPc(nextProgId, nextPc)) {
                                        const nextPos = this.getPosAtPc(nextProgId, nextPc)
                                        if (nextPos && !sameSourceLoc(nextProgId, nextPos, prevProgId, prevPos)) {
                                            const bpLines = this.getBreakpointLinesInPos(nextProgId, nextPos)
                                            if (ignoredLines.size > 0 && !bpLines.some(l => ignoredLines.has(l))) {
                                                ignoredLines.clear()
                                            }
                                            prevProgId = nextProgId
                                            prevPos = nextPos
                                            if (bpLines.some(l => !ignoredLines.has(l))) {
                                                await this.pause()
                                                return
                                            }
                                        }
                                    }
                                }
                                continue
                            }
                            finished = true
                            break
                        }
                        if (st === VM_STATUS.THROWN) {
                            const cur = this.moduleOrder[this.moduleIndex]
                            if (cur) session.moduleMarkFinished(cur.vmModId, true)
                            this.result += `Uncaught: ${session.formatError()}\n`
                            finished = true
                            break
                        }
                        if (st === VM_STATUS.ERROR) {
                            this.result += `VM Error: ${session.formatVmError()}\n`
                            session.stop()
                            finished = true
                            break
                        }
                        if (st === VM_STATUS.DEBUGGER_PAUSE) {
                            await this.pause()
                            return
                        }
                        if (checkBreakpoints) {
                            const progId = session.getCurrentProgId()
                            const pc = session.getCurrentPc()
                            if (!this.isInternalAtPc(progId, pc)) {
                                const pos = this.getPosAtPc(progId, pc)
                                if (pos && !sameSourceLoc(progId, pos, prevProgId, prevPos)) {
                                    const bpLines = this.getBreakpointLinesInPos(progId, pos)
                                    if (ignoredLines.size > 0 && !bpLines.some(l => ignoredLines.has(l))) {
                                        ignoredLines.clear()
                                    }
                                    prevProgId = progId
                                    prevPos = pos
                                    if (bpLines.some(l => !ignoredLines.has(l))) {
                                        await this.pause()
                                        return
                                    }
                                }
                            }
                        }
                    }

                    if (!finished && this.runId === run) {
                        this.scheduleDebugHighlight()
                        await yieldMacrotask()
                    }
                }

                if (this.runId === run) await this.finishRun()
            } catch (err) {
                this.printError(err)
                if (this.runId === run) await this.finishRun()
            }
        },
        async run() {
            if (this.locked) return
            if (await this.setupExecution()) await this.runExecution()
        },
        async runAndPause() {
            if (this.locked) return
            if (await this.setupExecution()) await this.pause()
        },
        async pause() {
            this.runId++
            this.state = 'paused'
            try {
                if (!this.advanceToNextVisibleUserCode()) {
                    await this.finishRun()
                    return
                }
            } catch (err) {
                this.printError(err)
                await this.finishRun()
                return
            }
            this.showPause()
        },
        showPause() {
            this.selectedFrameIndex = -1
            this.syncDebuggerPanels()
            this.revealDebugHighlight()
            this.saveVm()
        },
        async resume() {
            await this.runExecution()
        },
        /** End the program that runs. Its promise jobs go with it, all else in the VM stays. */
        stop() {
            this.runId++
            this.session?.stop()
            this.leaveDebugger()
            this.state = 'idle'
            this.result += '[Killed]\n'
            this.saveVm()
        },
        historyPrev() {
            if (this.replHistory.length === 0) return
            if (this.replHistoryIdx === -1) {
                this.replHistoryIdx = this.replHistory.length - 1
            } else if (this.replHistoryIdx > 0) {
                this.replHistoryIdx--
            }
            this.replText = this.replHistory[this.replHistoryIdx]
        },
        historyNext() {
            if (this.replHistoryIdx === -1) return
            if (this.replHistoryIdx < this.replHistory.length - 1) {
                this.replHistoryIdx++
                this.replText = this.replHistory[this.replHistoryIdx]
            } else {
                this.replHistoryIdx = -1
                this.replText = ''
            }
        },
        compileReplInput(text: string): number[] {
            const options = this.state === 'paused' && this.session
                ? this.session.frameCompileOptions(this.selectedFrameIndex) : { evalMode: true }
            try {
                const [words] = compile(text, options)
                return words
            } catch (err) {
                const trimmed = text.trim()
                if (trimmed.startsWith('{') && trimmed.endsWith('}')) {
                    try {
                        const [words] = compile(`(${trimmed})`, options)
                        return words
                    } catch {
                        throw err
                    }
                }
                throw err
            }
        },
        async runRepl() {
            const text = this.replText
            this.replText = ''
            if (!text.trim()) return

            this.replHistory.push(text)
            this.replHistoryIdx = -1
            this.result += '> ' + text + '\n'

            let evalWords: number[]
            try {
                evalWords = this.compileReplInput(text)
            } catch (err) {
                this.result += String(err) + '\n'
                return
            }

            // When paused in debugger, evaluate in the selected call frame
            if (this.state === 'paused' && this.session) {
                try {
                    const outcome = this.session.evalInFrame(this.selectedFrameIndex, evalWords)
                    if (outcome.ok) {
                        this.result += outcome.value + '\n'
                    } else {
                        this.result += outcome.error + '\n'
                    }
                } finally {
                    this.syncDebuggerPanels()
                    this.saveVm()
                }
                return
            }

            this.flushSave()
            const run = ++this.runId
            this.state = 'play'
            try {
                const rs = await this.getSession()
                if (this.runId !== run) return
                const loadSt = rs.loadExtraProgram(
                    evalWords,
                    getProgramSource(evalWords),
                    getProgramFunctionSpans(evalWords)
                )
                if (loadSt !== VM_STATUS.DONE) throw new Error('Failed to load REPL expression')
                while (this.runId === run) {
                    const st = rs.step(50000)
                    if (st === VM_STATUS.YIELD_FUEL || st === VM_STATUS.DEBUGGER_PAUSE) {
                        await yieldMacrotask()
                        continue
                    }
                    if (st === VM_STATUS.ERROR) {
                        this.result += `VM Error: ${rs.formatVmError()}\n`
                        rs.stop()
                        break
                    }
                    this.result += st === VM_STATUS.DONE ? rs.formatResult() + '\n' : `Uncaught: ${rs.formatError()}\n`
                    await this.runJobs(rs, run)
                    break
                }
            } catch (err) {
                this.printError(err)
            }
            this.rest(run)
        },
    },
})
</script>

<style>
html, body {
    margin: 0;
    padding: 0;
    width: 100%;
    height: 100%;
    overflow: hidden;
    background: #14181f;
    color: #e6edf3;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
}

#main {
    width: 100%;
    height: 100%;
}
</style>

<style scoped>
.app {
    display: grid;
    width: 100%;
    height: 100%;
    grid-template-columns: 3fr 2fr;
    grid-template-areas: 'code output';
    background: #14181f;
    color: #e6edf3;
}

.app.running {
    grid-template-columns: minmax(220px, 280px) 3fr 2fr;
    grid-template-areas: 'debug code output';
}

.app.running.debug-collapsed {
    grid-template-columns: 3fr 2fr;
    grid-template-areas: 'code output';
}

.app.running.debug-collapsed .area-debug {
    display: none;
}

.mobile-tab-bar {
    display: none;
}

.pane {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    border-right: 1px solid #2b3240;
}

.pane-title {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 10px;
    background: #1c222d;
    border-bottom: 1px solid #2b3240;
    font-size: 12px;
    font-weight: 600;
    flex-shrink: 0;
    flex-wrap: wrap;
}

.pane-content {
    flex: 1 1 auto;
    min-height: 0;
    min-width: 0;
}

.area-debug {
    grid-area: debug;
    background: #181d26;
}

.area-code {
    grid-area: code;
}

.area-output {
    grid-area: output;
    background: #10141b;
    border-right: none;
}

.code-title-group {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
}

.wasm-badge {
    font-size: 11px;
    font-weight: 600;
    padding: 1px 6px;
    border-radius: 3px;
    background: #7c3aed;
    color: #fff;
}

.app-links {
    display: inline-flex;
    gap: 8px;
    font-size: 11px;
    font-weight: 500;
}

.app-links a {
    color: #7cc4fa;
    text-decoration: none;
}

.app-links a:hover {
    text-decoration: underline;
}

.code-toolbar {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
}

.snippet-label {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 11px;
    font-weight: 500;
    color: #c5cedb;
}

.snippet-select {
    background: #232a36;
    color: #e6edf3;
    border: 1px solid #394254;
    border-radius: 3px;
    padding: 2px 6px;
    font-size: 11px;
}

.save-problem {
    color: #f0b72f;
}

.execution-controls,
.output-controls {
    display: inline-flex;
    align-items: center;
    gap: 4px;
}

.run-button,
.small-button,
.debug-rail-button,
.debug-rail-toggle {
    background: #2b3547;
    color: #e6edf3;
    border: 1px solid #3f4b61;
    border-radius: 3px;
    padding: 3px 8px;
    font-size: 11px;
    font-weight: 500;
    cursor: pointer;
}

.run-button:hover,
.small-button:hover,
.debug-rail-button:hover,
.debug-rail-toggle:hover {
    background: #37435a;
}

.run-button:disabled,
.small-button:disabled {
    opacity: 0.45;
    cursor: not-allowed;
}

.result-pane {
    flex: 1 1 auto;
    overflow: auto;
    padding: 8px 10px;
    min-height: 0;
}

.result {
    margin: 0;
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    font-size: 12px;
    line-height: 1.5;
    white-space: pre-wrap;
    word-break: break-word;
    color: #d8dee9;
}

.repl-bar {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 10px;
    background: #171c25;
    border-top: 1px solid #2b3240;
    flex-shrink: 0;
}

.repl-prompt {
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    font-size: 12px;
    font-weight: 600;
    color: #7cc4fa;
    user-select: none;
}

.repl {
    flex: 1 1 auto;
    min-width: 0;
    background: transparent;
    color: #e6edf3;
    border: none;
    outline: none;
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    font-size: 12px;
}

.repl:disabled {
    opacity: 0.5;
}

@media (max-width: 900px) {
    .app,
    .app.running,
    .app.running.debug-collapsed {
        grid-template-columns: 1fr;
        grid-template-rows: auto 1fr;
        grid-template-areas:
            'tabs'
            'main';
    }

    .mobile-tab-bar {
        display: flex;
        grid-area: tabs;
        gap: 4px;
        padding: 6px 8px;
        background: #1c222d;
        border-bottom: 1px solid #2b3240;
    }

    .mobile-tab-bar button {
        flex: 1;
        background: #232a36;
        color: #c5cedb;
        border: 1px solid #394254;
        border-radius: 3px;
        padding: 4px 8px;
        font-size: 12px;
    }

    .mobile-tab-bar button.active {
        background: #37435a;
        color: #fff;
    }

    .area-code,
    .area-output,
    .area-debug {
        grid-area: main;
        display: none;
    }

    .app[data-mobile-tab='code'] .area-code,
    .app[data-mobile-tab='output'] .area-output,
    .app[data-mobile-tab='debug'] .area-debug {
        display: flex;
    }
}
</style>
