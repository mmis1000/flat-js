<template>
    <site-header title="Rust fork" badge="Rust WASM" />
    <div class="fork-toolbar pane-title">
        <div class="controls">
            <label class="field">
                Snippet
                <select
                    v-model="selectedPresetId"
                    class="snippet-select"
                    @change="applyPreset"
                >
                    <option
                        v-for="preset in presets"
                        :key="preset.id"
                        :value="preset.id"
                    >
                        {{ preset.label }}
                    </option>
                </select>
            </label>
        </div>
        <div class="controls">
            <button type="button" @click="resetAll">Reset</button>
        </div>
    </div>

    <div class="fork-stage">
        <div class="panes-row">
            <section
                v-for="pane in panes"
                :key="pane.pid"
                class="vm-pane pane"
                :class="`state-${pane.state}`"
            >
                <!-- Pane Title & Execution Controls -->
                <div class="pane-title">
                    <div class="controls">
                        <span class="badge">PID #{{ pane.pid }}</span>
                        <span v-if="pane.parentPid !== null" class="lineage">
                            from #{{ pane.parentPid }}
                        </span>
                        <span class="status-text" :class="`status-${pane.state}`">
                            {{ statusLabel(pane.state) }}
                        </span>
                        <span v-if="pane.snapshotKb !== null" class="meta-text">
                            {{ pane.snapshotKb }} KB
                        </span>
                    </div>
                    <div class="controls">
                        <button
                            v-if="pane.state === 'idle' || pane.state === 'done' || pane.state === 'error'"
                            type="button"
                            class="primary"
                            :disabled="loadingWasm"
                            @click="startPane(pane, false)"
                        >
                            Run
                        </button>
                        <button
                            v-if="pane.state === 'idle' || pane.state === 'done' || pane.state === 'error'"
                            type="button"
                            :disabled="loadingWasm"
                            @click="startPane(pane, true)"
                        >
                            Run and pause
                        </button>
                        <template v-if="pane.state === 'paused'">
                            <button type="button" class="primary" @click="resumePane(pane)">Resume</button>
                            <button type="button" @click="stepPane(pane, false)">Step</button>
                            <button type="button" @click="stepPane(pane, true)">Step in</button>
                            <button type="button" class="danger" @click="killPane(pane)">Kill</button>
                        </template>
                        <template v-if="pane.state === 'running'">
                            <button type="button" @click="pausePane(pane)">Pause</button>
                            <button type="button" class="danger" @click="killPane(pane)">Kill</button>
                        </template>
                        <button
                            type="button"
                            :aria-pressed="pane.showDebug"
                            @click="pane.showDebug = !pane.showDebug"
                        >
                            {{ pane.showDebug ? 'Hide debug' : 'Show debug' }}
                        </button>
                        <button
                            v-if="pane.parentPid !== null"
                            type="button"
                            class="danger"
                            @click="closePane(pane.pid)"
                        >
                            Close
                        </button>
                    </div>
                </div>

                <!-- Vertical Stack: Code (top) → Debug (collapsible middle) → Console (bottom) -->
                <div class="pane-stack">
                    <div class="area-code pane">
                        <monaco
                            :ref="el => setEditorRef(pane.pid, el)"
                            class="pane-content"
                            :file-name="pane.file.name"
                            :files="[pane.file]"
                            v-model="pane.file.code"
                            :readonly="pane.state !== 'idle' || pane.parentPid !== null"
                            :highlights="pane.highlights"
                            :breakpoints="pane.file.breakpoints"
                            @toggle-breakpoint="(line: number) => toggleBreakpoint(pane, line)"
                        />
                    </div>

                    <div v-if="pane.showDebug" class="area-debug pane">
                        <div class="pane-title sub-title">
                            <span>Debug</span>
                        </div>
                        <div class="pane-content debug-body">
                            <rust-debugger
                                :idle="pane.state === 'idle' || pane.state === 'done'"
                                :frames="pane.debugFrames"
                                v-model:expansion="pane.debugExpansion"
                                :scopes="pane.debugScopes"
                                :active-frame-index="pane.selectedFrameIndex"
                                :load-object-props="refId => loadObjectProps(pane, refId)"
                                :refresh-key="pane.refreshKey"
                                @select-frame="index => selectFrame(pane, index)"
                            />
                        </div>
                    </div>

                    <div class="area-output pane">
                        <div class="pane-title sub-title">
                            <span>Console</span>
                            <button type="button" @click="pane.output = ''">Clear</button>
                        </div>
                        <div :ref="el => setResultRef(pane.pid, el)" class="result-pane">
                            <pre class="result">{{ pane.output }}</pre>
                        </div>
                    </div>
                </div>

                <!-- Scoped question() overlay -->
                <div v-if="pane.state === 'waiting' && pane.pendingQuestion" class="question-overlay">
                    <div class="question-card pane">
                        <div class="pane-title">
                            <span>PID #{{ pane.pid }} suspended on question()</span>
                        </div>
                        <form class="question-body" @submit.prevent="submitQuestion(pane)">
                            <div class="question-prompt">
                                {{ pane.pendingQuestion.prompt || 'Input:' }}
                            </div>
                            <input
                                :ref="el => setInputRef(pane.pid, el as HTMLInputElement | null)"
                                v-model="pane.pendingQuestion.draft"
                                type="text"
                                class="question-input"
                                placeholder="Type answer..."
                                autocomplete="off"
                            >
                            <div class="controls">
                                <button type="submit" class="primary">Submit</button>
                                <button
                                    type="button"
                                    title="Clone this suspended VM side by side before answering"
                                    @click="forkWhileWaiting(pane)"
                                >
                                    Fork here
                                </button>
                            </div>
                        </form>
                    </div>
                </div>
            </section>
        </div>
    </div>
</template>

<script lang="ts">
import { type ComponentPublicInstance, defineComponent, markRaw, nextTick, reactive, type Raw } from 'vue'
import SiteHeader from './components/site-header.vue'
import Monaco from './components/monaco.vue'
import RustDebugger from './components/rust-debugger.vue'
import type { Expansion } from './components/rust-debugger-expansion'
import { Breakpoints } from './breakpoints'
import { listFrames, type ListedFrame } from './rust-debug-frames'
import { entryName, sourceFile, type SourceFile } from './module-project'
import { compile } from '../src'
import type { DebugInfo } from '../src/compiler'
import { getProgramFunctionSpans, getProgramSource } from '../src/compiler/shared'
import { cloneRustSession, createRustSession, type RustHostApi } from './rust-host'
import {
    loadRustVmModule,
    type RustDebugBinding,
    type RustDebugScope,
    type RustHostHandler,
    RustVmSession,
    VM_STATUS,
} from './rust-vm-adapter'
import wasmUrl from '../lib/wasm-lab/core-rust-linear.wasm'

type PaneState = 'idle' | 'running' | 'waiting' | 'paused' | 'done' | 'error'
type Section = { name: string; info: DebugInfo }
type EditorInstance = ComponentPublicInstance & { revealHighlight?: () => void }

interface PendingQuestion {
    prompt: string
    draft: string
}

interface VmPane {
    pid: number
    parentPid: number | null
    file: SourceFile
    state: PaneState
    output: string
    highlights: [number, number, number, number][]
    showDebug: boolean
    debugFrames: ListedFrame[]
    debugScopes: RustDebugScope[]
    debugExpansion: Expansion
    selectedFrameIndex: number
    refreshKey: number
    pendingQuestion: PendingQuestion | null
    pendingHostAction: 'question' | 'fork' | null
    snapshotKb: number | null
    progId: number
    progMap: Raw<Map<number, Section>>
    breakpoints: Raw<Breakpoints>
    session: Raw<RustVmSession> | null
    rafId: number
}

const MAX_PANES = 8
const FUEL_PER_SLICE = 5000

const PRESETS = [
    {
        id: 'basic-fork',
        label: 'question() + fork()',
        code: `const name = question('your name?')
const pid = fork()

if (pid === 0) {
  console.log(\`[child]  hi \${name}, I'm the clone\`)
} else {
  console.log(\`[parent] hi \${name}, spawned child #\${pid}\`)
}

debugger`,
    },
    {
        id: 'branching-story',
        label: 'Two Different Futures',
        code: `const name = question('your name?')
const pid = fork()

const choice = question(
  pid === 0
    ? \`[child] \${name}, pick a superpower:\`
    : \`[parent] \${name}, pick a superpower:\`
)

console.log(\`\${name} (pid=\${pid}) chose: \${choice}\`)
debugger`,
    },
    {
        id: 'fork-loop',
        label: '4-Way Fork',
        code: `let path = 'root'
for (let i = 1; i <= 2; i++) {
  const pid = fork()
  path += pid === 0 ? \` -> L\${i}\` : \` -> R\${i}\`
}
console.log('timeline:', path)
debugger`,
    },
]

const HOST_SETUP = `(host, publish) => {
    publish('question', (prompt = '') => host.__question(String(prompt)))
    publish('fork', () => host.__fork())
    publish('console', {
        log: (...args) => host.__log(...args),
        warn: (...args) => host.__warn(...args),
        error: (...args) => host.__error(...args),
    })
}`

function sameSourceLoc(
    progA: number,
    posA: [number, number, number, number] | undefined,
    progB: number,
    posB: [number, number, number, number] | undefined
): boolean {
    if (progA !== progB) return false
    if (!posA || !posB) return posA === posB
    return posA[0] === posB[0] && posA[1] === posB[1] && posA[2] === posB[2] && posA[3] === posB[3]
}

function unquoteInspect(raw: string): string {
    if (raw.length >= 2 && ((raw[0] === '"' && raw[raw.length - 1] === '"') || (raw[0] === "'" && raw[raw.length - 1] === "'"))) {
        try {
            return JSON.parse(raw)
        } catch {
            return raw.slice(1, -1)
        }
    }
    return raw
}

export default defineComponent({
    name: 'ForkDemo',
    components: {
        SiteHeader,
        Monaco,
        RustDebugger,
    },
    data() {
        return {
            presets: PRESETS,
            selectedPresetId: PRESETS[0].id,
            wasmModule: null as WebAssembly.Module | null,
            loadingWasm: false,
            nextPid: 2,
            nextModelId: 1,
            panes: [] as VmPane[],
            editorRefs: new Map<number, EditorInstance>(),
            resultRefs: new Map<number, HTMLElement>(),
            inputRefs: new Map<number, HTMLInputElement>(),
        }
    },
    created() {
        this.panes = [this.createPane(1, null, PRESETS[0].code)]
    },
    beforeUnmount() {
        this.disposeAllPanes()
    },
    methods: {
        setEditorRef(pid: number, el: unknown) {
            if (el) this.editorRefs.set(pid, el as EditorInstance)
            else this.editorRefs.delete(pid)
        },
        setResultRef(pid: number, el: unknown) {
            if (el) this.resultRefs.set(pid, el as HTMLElement)
            else this.resultRefs.delete(pid)
        },
        setInputRef(pid: number, el: HTMLInputElement | null) {
            if (el) this.inputRefs.set(pid, el)
            else this.inputRefs.delete(pid)
        },
        focusQuestionInput(pid: number) {
            nextTick(() => {
                const input = this.inputRefs.get(pid)
                if (input) {
                    input.focus()
                    input.select()
                }
            })
        },
        scrollOutput(pid: number) {
            nextTick(() => {
                const el = this.resultRefs.get(pid)
                if (el) el.scrollTop = el.scrollHeight
            })
        },
        createPane(pid: number, parentPid: number | null, code: string, breakpoints: number[] = []): VmPane {
            const file = sourceFile(`vm-${this.nextModelId++}/${entryName}`, code)
            file.breakpoints = [...breakpoints]
            return reactive<VmPane>({
                pid,
                parentPid,
                file,
                state: 'idle',
                output: '',
                highlights: [],
                showDebug: false,
                debugFrames: [],
                debugScopes: [],
                debugExpansion: {},
                selectedFrameIndex: 0,
                refreshKey: 0,
                pendingQuestion: null,
                pendingHostAction: null,
                snapshotKb: null,
                progId: 0,
                progMap: markRaw(new Map<number, Section>()),
                breakpoints: markRaw(new Breakpoints()),
                session: null,
                rafId: 0,
            })
        },
        statusLabel(state: PaneState): string {
            switch (state) {
                case 'idle': return 'Idle'
                case 'running': return 'Running'
                case 'waiting': return 'Waiting'
                case 'paused': return 'Paused'
                case 'done': return 'Done'
                case 'error': return 'Error'
            }
        },
        applyPreset() {
            const preset = PRESETS.find(p => p.id === this.selectedPresetId)
            if (!preset) return
            this.disposeAllPanes()
            this.nextPid = 2
            this.panes = [this.createPane(1, null, preset.code)]
        },
        resetAll() {
            const code = this.panes[0]?.file.code ?? PRESETS[0].code
            const bp = this.panes[0]?.file.breakpoints ?? []
            this.disposeAllPanes()
            this.nextPid = 2
            this.panes = [this.createPane(1, null, code, bp)]
        },
        disposePane(pane: VmPane) {
            if (pane.rafId) {
                cancelAnimationFrame(pane.rafId)
                pane.rafId = 0
            }
            if (pane.session) {
                try {
                    pane.session.dispose()
                } catch {
                    // ignore
                }
                pane.session = null
            }
        },
        disposeAllPanes() {
            for (const p of this.panes) this.disposePane(p)
        },
        closePane(pid: number) {
            const idx = this.panes.findIndex(p => p.pid === pid)
            if (idx === -1) return
            this.disposePane(this.panes[idx])
            this.panes.splice(idx, 1)
        },
        toggleBreakpoint(pane: VmPane, lineNumber: number) {
            const points = new Set(pane.file.breakpoints)
            if (points.has(lineNumber)) points.delete(lineNumber)
            else points.add(lineNumber)
            pane.file.breakpoints = [...points].sort((a, b) => a - b)
            if (pane.session && pane.progMap.size > 0) {
                pane.session.setDebugStops([pane.file], pane.progMap)
            }
        },
        getPosAtPc(pane: VmPane, progId: number, pc: number): [number, number, number, number] | undefined {
            return pane.progMap.get(progId)?.info.sourceMap[pc]
        },
        isInternalAtPc(pane: VmPane, progId: number, pc: number): boolean {
            const section = pane.progMap.get(progId)
            if (!section) return true
            return section.info.internals[pc] ?? true
        },
        resolveVisiblePos(pane: VmPane, progId: number, pc: number): [number, number, number, number] | undefined {
            const section = pane.progMap.get(progId)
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
        syncDebuggerPanels(pane: VmPane) {
            const session = pane.session
            if (!session) {
                pane.debugFrames = []
                pane.debugScopes = []
                pane.highlights = []
                return
            }
            if (pane.state === 'idle' || pane.state === 'done') {
                pane.debugFrames = []
                pane.debugScopes = session.getGlobalScopes()
                pane.highlights = []
                pane.refreshKey = Math.random()
                return
            }
            pane.debugFrames = listFrames(session.getFrames(), pane.progMap)
            const userFrames = pane.debugFrames.filter(f => !f.isBuiltin)
            let activeFrame = userFrames.find(f => f.index === pane.selectedFrameIndex)
            if (!activeFrame) {
                activeFrame = userFrames[0]
                pane.selectedFrameIndex = activeFrame ? activeFrame.index : 0
            }
            pane.debugScopes = session.getScopes(pane.selectedFrameIndex)
            const progId = activeFrame ? activeFrame.progId : session.getCurrentProgId()
            const pc = activeFrame ? activeFrame.pc : session.getCurrentPc()
            const pos = this.resolveVisiblePos(pane, progId, pc)
            if (pos) {
                const [r1, c1, r2, c2] = pos
                pane.highlights = [[r1 + 1, c1 + 1, r2 + 1, c2 + 1]]
                nextTick(() => this.editorRefs.get(pane.pid)?.revealHighlight?.())
            } else {
                pane.highlights = []
            }
            pane.refreshKey = Math.random()
        },
        loadObjectProps(pane: VmPane, refId: number): RustDebugBinding[] {
            return pane.session ? pane.session.getObjectProps(refId) : []
        },
        selectFrame(pane: VmPane, index: number) {
            pane.selectedFrameIndex = index
            this.syncDebuggerPanels(pane)
        },
        async ensureWasm(): Promise<WebAssembly.Module> {
            if (this.wasmModule) return this.wasmModule
            this.loadingWasm = true
            try {
                this.wasmModule = await loadRustVmModule(wasmUrl)
                return this.wasmModule
            } finally {
                this.loadingWasm = false
            }
        },
        makeHostApi(pane: VmPane): RustHostApi {
            const emitLog = (prefix: string): RustHostHandler => ctx => {
                const parts = Array.from({ length: ctx.argc }, (_, i) => unquoteInspect(ctx.argInspect(i)))
                pane.output += prefix + parts.join(' ') + '\n'
                this.scrollOutput(pane.pid)
            }
            return {
                functions: {
                    __log: emitLog(''),
                    __warn: emitLog('[warn] '),
                    __error: emitLog('[error] '),
                    __question: ctx => {
                        const prompt = ctx.argc > 0 ? ctx.argString(0) : ''
                        pane.pendingQuestion = { prompt, draft: '' }
                        pane.pendingHostAction = 'question'
                        ctx.suspend()
                    },
                    __fork: ctx => {
                        pane.pendingHostAction = 'fork'
                        ctx.suspend()
                    },
                },
                setup: HOST_SETUP,
            }
        },
        async startPane(pane: VmPane, startPaused: boolean) {
            this.disposePane(pane)
            pane.output = ''
            pane.highlights = []
            pane.debugFrames = []
            pane.debugScopes = []
            pane.selectedFrameIndex = 0
            pane.pendingQuestion = null
            pane.pendingHostAction = null
            pane.snapshotKb = null
            pane.progMap = markRaw(new Map<number, Section>())
            pane.breakpoints = markRaw(new Breakpoints())
            pane.state = 'running'

            try {
                const wasm = await this.ensureWasm()
                const [words, debugInfo] = compile(pane.file.code, {
                    evalMode: true,
                    range: true,
                    preserveRuntimeBindingNames: true,
                })
                const session = createRustSession(wasm, this.makeHostApi(pane), true)
                session.setDebugEnabled(true)
                const st = session.loadExtraProgram(words, getProgramSource(words), getProgramFunctionSpans(words))
                if (st !== VM_STATUS.DONE) {
                    throw new Error('Failed to load bytecode into Rust VM')
                }
                pane.progId = session.getCurrentProgId()
                pane.progMap.set(pane.progId, {
                    name: pane.file.name,
                    info: debugInfo,
                })
                session.setDebugStops([pane.file], pane.progMap)
                pane.session = markRaw(session)

                if (startPaused) {
                    if (this.advanceToNextVisibleUserCode(pane)) {
                        pane.state = 'paused'
                        pane.showDebug = true
                        this.syncDebuggerPanels(pane)
                    }
                    return
                }
                this.scheduleStep(pane)
            } catch (err) {
                pane.state = 'error'
                pane.output += (err instanceof Error ? err.message : String(err)) + '\n'
                this.scrollOutput(pane.pid)
            }
        },
        advanceToNextVisibleUserCode(pane: VmPane): boolean {
            const session = pane.session
            if (!session) return false
            while (true) {
                const progId = session.getCurrentProgId()
                const pc = session.getCurrentPc()
                if (this.getPosAtPc(pane, progId, pc) && !this.isInternalAtPc(pane, progId, pc)) return true
                const st = session.step(1)
                if (st !== VM_STATUS.YIELD_FUEL) {
                    this.handleStepStatus(pane, st)
                    return false
                }
            }
        },
        scheduleStep(pane: VmPane, leaving?: [number, number]) {
            if (pane.rafId) cancelAnimationFrame(pane.rafId)
            pane.rafId = requestAnimationFrame(() => {
                pane.rafId = 0
                this.tickPane(pane, leaving)
            })
        },
        tickPane(pane: VmPane, leaving?: [number, number]) {
            const session = pane.session
            if (!session || pane.state !== 'running') return

            if (pane.file.breakpoints.length > 0) {
                session.setDebugStops([pane.file], pane.progMap)
                let st: number = VM_STATUS.YIELD_FUEL
                for (let i = 0; i < FUEL_PER_SLICE; i++) {
                    const progId = session.getCurrentProgId()
                    const pc = session.getCurrentPc()
                    if (leaving && (progId !== leaving[0] || pc !== leaving[1])) leaving = undefined
                    if (!leaving && pane.breakpoints.has([pane.file], pane.progMap.get(progId), pc)) {
                        pane.state = 'paused'
                        pane.showDebug = true
                        this.syncDebuggerPanels(pane)
                        return
                    }
                    st = session.step(1)
                    if (st !== VM_STATUS.YIELD_FUEL) {
                        this.handleStepStatus(pane, st)
                        return
                    }
                }
                this.syncDebuggerPanels(pane)
                this.scheduleStep(pane, leaving)
                return
            }

            const st = session.step(FUEL_PER_SLICE)
            this.handleStepStatus(pane, st)
        },
        handleStepStatus(pane: VmPane, st: number) {
            const session = pane.session
            if (!session) return

            if (st === VM_STATUS.YIELD_FUEL) {
                this.syncDebuggerPanels(pane)
                this.scheduleStep(pane)
                return
            }

            if (st === VM_STATUS.HOST_CALL) {
                const action = pane.pendingHostAction
                pane.pendingHostAction = null
                this.syncDebuggerPanels(pane)

                if (action === 'question') {
                    pane.state = 'waiting'
                    this.focusQuestionInput(pane.pid)
                    return
                }

                if (action === 'fork') {
                    this.performFork(pane)
                    return
                }

                session.resumeHostUndefined()
                this.scheduleStep(pane)
                return
            }

            if (st === VM_STATUS.DEBUGGER_PAUSE) {
                pane.state = 'paused'
                pane.showDebug = true
                this.syncDebuggerPanels(pane)
                return
            }

            if (st === VM_STATUS.DONE) {
                const drain = session.drainMicrotasks(FUEL_PER_SLICE)
                if (drain === VM_STATUS.YIELD_FUEL) {
                    this.scheduleStep(pane)
                    return
                }
                if (drain === VM_STATUS.HOST_CALL || drain === VM_STATUS.DEBUGGER_PAUSE) {
                    this.handleStepStatus(pane, drain)
                    return
                }
                pane.state = 'done'
                this.syncDebuggerPanels(pane)
                return
            }

            if (st === VM_STATUS.THROWN) {
                pane.state = 'error'
                pane.output += `Uncaught: ${session.inspectError()}\n`
                this.scrollOutput(pane.pid)
                this.syncDebuggerPanels(pane)
                return
            }

            pane.state = 'error'
            pane.output += `VM Error: ${session.formatVmError()}\n`
            this.scrollOutput(pane.pid)
            this.syncDebuggerPanels(pane)
        },
        clonePane(parent: VmPane, image: Uint8Array, nextState: PaneState): VmPane {
            const wasm = this.wasmModule!
            const kb = Math.max(1, Math.round(image.byteLength / 1024))
            const childPid = this.nextPid++

            const child = this.createPane(childPid, parent.pid, parent.file.code, parent.file.breakpoints)
            child.output = parent.output
            child.progId = parent.progId
            const childProgMap = new Map<number, Section>()
            for (const [id, sec] of parent.progMap) {
                childProgMap.set(id, { name: child.file.name, info: sec.info })
            }
            child.progMap = markRaw(childProgMap)
            child.snapshotKb = kb
            child.showDebug = parent.showDebug
            child.state = nextState

            const childSession = cloneRustSession(wasm, this.makeHostApi(child), image)
            childSession.setDebugEnabled(true)
            childSession.setDebugStops([child.file], child.progMap)
            child.session = markRaw(childSession)
            return child
        },
        performFork(
            parent: VmPane,
            startPaused = false,
            stepContext?: {
                startProgId: number
                startPos: [number, number, number, number] | undefined
                startDepth: number
                stepIn: boolean
            }
        ) {
            const session = parent.session
            const wasm = this.wasmModule
            if (!session || !wasm) return

            if (this.panes.length >= MAX_PANES) {
                session.resumeHostThrow('Error', `Fork limit reached (max ${MAX_PANES} VMs)`)
                if (!startPaused) this.scheduleStep(parent)
                return
            }

            const image = session.snapshotImage(wasm)
            const child = this.clonePane(parent, image, startPaused ? 'paused' : 'running')

            const parentIdx = this.panes.findIndex(p => p.pid === parent.pid)
            this.panes.splice(parentIdx + 1, 0, child)

            session.resumeHostNumber(child.pid)
            child.session!.resumeHostNumber(0)

            if (startPaused) {
                child.showDebug = true
                if (stepContext) {
                    this.finishStepFrom(child, stepContext.startProgId, stepContext.startPos, stepContext.startDepth, stepContext.stepIn)
                } else {
                    this.syncDebuggerPanels(child)
                }
                return
            }

            this.scheduleStep(parent)
            this.scheduleStep(child)
        },
        forkWhileWaiting(parent: VmPane) {
            const session = parent.session
            const wasm = this.wasmModule
            if (!session || !wasm || !parent.pendingQuestion) return
            if (this.panes.length >= MAX_PANES) return

            const image = session.snapshotImage(wasm)
            const child = this.clonePane(parent, image, 'waiting')
            child.pendingQuestion = {
                prompt: parent.pendingQuestion.prompt,
                draft: '',
            }
            this.syncDebuggerPanels(child)

            const parentIdx = this.panes.findIndex(p => p.pid === parent.pid)
            this.panes.splice(parentIdx + 1, 0, child)
            this.focusQuestionInput(child.pid)
        },
        submitQuestion(pane: VmPane) {
            const session = pane.session
            const pending = pane.pendingQuestion
            if (!session || !pending) return

            const answer = pending.draft
            pane.pendingQuestion = null
            pane.state = 'running'
            session.resumeHostString(answer)
            this.scheduleStep(pane)
        },
        pausePane(pane: VmPane) {
            if (pane.rafId) {
                cancelAnimationFrame(pane.rafId)
                pane.rafId = 0
            }
            pane.state = 'paused'
            pane.showDebug = true
            this.syncDebuggerPanels(pane)
        },
        resumePane(pane: VmPane) {
            const session = pane.session
            if (!session || pane.state !== 'paused') return
            const leaving: [number, number] = [session.getCurrentProgId(), session.getCurrentPc()]
            pane.state = 'running'
            this.scheduleStep(pane, leaving)
        },
        killPane(pane: VmPane) {
            this.disposePane(pane)
            pane.state = 'idle'
            pane.pendingQuestion = null
            pane.pendingHostAction = null
            pane.highlights = []
            pane.debugFrames = []
            pane.debugScopes = []
        },
        stepPane(pane: VmPane, stepIn: boolean) {
            const session = pane.session
            if (!session || pane.state !== 'paused') return

            const allFrames = session.getFrames()
            const topUserFrame = allFrames.find(f => !f.isNative && pane.progMap.has(f.progId))
            const startProgId = topUserFrame ? topUserFrame.progId : session.getCurrentProgId()
            const startPc = topUserFrame ? topUserFrame.pc : session.getCurrentPc()
            const startPos = this.resolveVisiblePos(pane, startProgId, startPc)
            const startDepth = topUserFrame ? topUserFrame.stackIndex + 1 : session.getFrameCount()
            this.finishStepFrom(pane, startProgId, startPos, startDepth, stepIn)
        },
        finishStepFrom(
            pane: VmPane,
            startProgId: number,
            startPos: [number, number, number, number] | undefined,
            startDepth: number,
            stepIn: boolean
        ) {
            const session = pane.session
            if (!session) return

            for (let isFirst = true; ; isFirst = false) {
                const st = session.step(1)
                if (st === VM_STATUS.DEBUGGER_PAUSE && !isFirst) {
                    break
                }
                if (st === VM_STATUS.HOST_CALL && pane.pendingHostAction === 'fork') {
                    pane.pendingHostAction = null
                    this.performFork(pane, true, { startProgId, startPos, startDepth, stepIn })
                    continue
                }
                if (st !== VM_STATUS.YIELD_FUEL && st !== VM_STATUS.DEBUGGER_PAUSE) {
                    this.handleStepStatus(pane, st)
                    return
                }
                const progId = session.getCurrentProgId()
                const pc = session.getCurrentPc()
                const pos = this.getPosAtPc(pane, progId, pc)
                const depth = session.getFrameCount()
                const deeper = !stepIn && depth > startDepth
                if (!deeper && pos && !this.isInternalAtPc(pane, progId, pc) && !sameSourceLoc(progId, pos, startProgId, startPos)) {
                    break
                }
            }

            pane.state = 'paused'
            this.syncDebuggerPanels(pane)
        },
    },
})
</script>

<style scoped>
.fork-toolbar {
    border-bottom: 1px solid var(--line);
}

.fork-stage {
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
    overflow-x: auto;
    overflow-y: hidden;
    display: flex;
    background: var(--line);
}

.panes-row {
    display: flex;
    flex: 1 1 auto;
    gap: 1px;
    min-width: 100%;
    min-height: 0;
}

.vm-pane {
    position: relative;
    flex: 1 1 0;
    min-width: 320px;
}

.lineage,
.meta-text {
    color: var(--text-muted);
    font-family: var(--mono);
    font-size: var(--size-small);
    font-weight: 500;
}

.status-text {
    font-size: var(--size-small);
    font-weight: 600;
}

.status-idle,
.status-done {
    color: var(--text-muted);
}

.status-running {
    color: var(--ok);
}

.status-waiting {
    color: var(--warn);
}

.status-paused {
    color: var(--accent);
}

.status-error {
    color: var(--error);
}

.pane-stack {
    display: flex;
    flex-direction: column;
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
    gap: 1px;
    background: var(--line);
}

.area-code {
    flex: 3 1 0;
    min-height: 160px;
}

.area-debug {
    flex: 2 1 0;
    min-height: 130px;
}

.debug-body {
    overflow: auto;
}

.area-output {
    flex: 1.4 1 0;
    min-height: 110px;
}

.sub-title {
    min-height: var(--control-height);
    padding: 2px var(--space-3);
}

.result-pane {
    flex: 1 1 auto;
    min-height: 0;
    overflow: auto;
    padding: var(--space-2) var(--space-3);
    background: var(--bg-sunken);
}

.result {
    font-family: var(--mono);
    font-size: var(--size-small);
    line-height: 1.5;
    white-space: pre-wrap;
    word-break: break-word;
}

.question-overlay {
    position: absolute;
    inset: 0;
    z-index: 10;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: var(--space-4);
    background: color-mix(in srgb, var(--bg-sunken) 82%, transparent);
    backdrop-filter: blur(4px);
}

.question-card {
    width: 100%;
    max-width: 340px;
    border: 1px solid var(--warn);
    border-radius: var(--radius);
    background: var(--bg-raised);
}

.question-body {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-3);
}

.question-prompt {
    color: var(--text);
    font-weight: 600;
}

.question-input {
    width: 100%;
}
</style>
