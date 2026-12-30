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
            <span class="badge">{{ sharedMode ? 'Shared workers' : 'Private copies' }}</span>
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
                        <template v-if="pane.state === 'blocked'">
                            <button type="button" class="danger" @click="killPane(pane)">Kill</button>
                        </template>
                        <template v-if="pane.state === 'running' && !pane.handoff">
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
                            v-if="panes.length > 1"
                            :disabled="pane.handoff"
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
                            @toggle-breakpoint="toggleBreakpoint(pane, $event)"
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
                                :load-object-props="objectReader(pane)"
                                :refresh-key="pane.refreshKey"
                                @select-frame="selectFrame(pane, $event)"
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
                                <button type="submit" class="primary" :disabled="pane.handoff">Submit</button>
                                <button
                                    type="button"
                                    :disabled="pane.handoff"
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
import type { ListedFrame } from './rust-debug-frames'
import { entryName, sourceFile, type SourceFile } from './module-project'
import { loadRustVmModule, type RustDebugBinding, type RustDebugScope } from './rust-vm-adapter'
import { ForkPane, type ForkImage, type PaneCommand, type PaneEvent, type PaneState } from './fork-pane'
import { paneWorker } from './fork-browser'
import { ParallelGroup } from '../src/embed/parallel'
import wasmUrl from '../lib/wasm-lab/core-rust-linear.wasm'
import parallelUrl from '../lib/wasm-lab/core-rust-parallel.wasm'

type Driver = { send(command: PaneCommand): void }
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
    snapshotKb: number | null
    driver: Raw<Driver> | null
    handoff: boolean
    props: Map<number, RustDebugBinding[]>
}

const MAX_PANES = 8
const sharedPreset = {
    id: 'shared-fork',
    label: 'Shared memory + fork()',
    code: `const LENGTH = 0, RECEIPTS = 1, CLAIMED = 2
const buffer = new SharedArrayBuffer(12 + 2 * 1024)
const state = new Int32Array(buffer, 0, 3)
const text = new Uint16Array(buffer, state.byteLength)
Atomics.store(state, LENGTH, -1) // An empty message has length 0.

let role = "Parent"
const receipt = Atomics.waitAsync(state, RECEIPTS, 0)
receipt.value.then(() => console.log(role + " got a delivery receipt."))

if (fork() === 0) {
    role = "Child"
    console.log(role + " is waiting for your message…")
    const wake = Atomics.wait(state, LENGTH, -1)
    const length = Atomics.load(state, LENGTH)
    const message = String.fromCharCode(...text.subarray(0, length))
    console.log(wake === "ok" ? "Your message woke the child." : "Your message was already waiting.")
    console.log(role + " received “" + message + "”")

    Atomics.add(state, RECEIPTS, 1)
    Atomics.notify(state, RECEIPTS)
} else {
    let message = question("Type a message to wake the child worker.")
    while (message.length > text.length) {
        message = question("Message too long. Try up to " + text.length + " UTF-16 code units.")
    }

    // If you use Fork here, only the first sender writes the message.
    if (Atomics.compareExchange(state, CLAIMED, 0, 1) === 0) {
        for (let i = 0; i < message.length; i++) text[i] = message.charCodeAt(i)
        Atomics.store(state, LENGTH, message.length)
        Atomics.notify(state, LENGTH)
        console.log(role + " sent “" + message + "”")
    } else {
        console.log("Another pane already sent the message.")
    }
}`,
}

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

export default defineComponent({
    name: 'ForkDemo',
    components: {
        SiteHeader,
        Monaco,
        RustDebugger,
    },
    data() {
        const sharedMode =
            globalThis.crossOriginIsolated === true &&
            typeof SharedArrayBuffer !== 'undefined' &&
            typeof Atomics.waitAsync === 'function' &&
            typeof BroadcastChannel !== 'undefined'
        const presets = sharedMode ? [sharedPreset, ...PRESETS] : PRESETS
        return {
            sharedMode,
            group: null as Raw<ParallelGroup> | null,
            presets,
            selectedPresetId: presets[0].id,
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
        this.panes = [this.createPane(1, null, this.presets[0].code)]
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
                snapshotKb: null,
                driver: null,
                handoff: false,
                props: new Map(),
            })
        },
        statusLabel(state: PaneState): string {
            switch (state) {
                case 'idle':
                    return 'Idle'
                case 'running':
                    return 'Running'
                case 'waiting':
                    return 'Waiting'
                case 'blocked':
                    return 'Waiting on Atomics'
                case 'paused':
                    return 'Paused'
                case 'done':
                    return 'Done'
                case 'error':
                    return 'Error'
            }
        },
        applyPreset() {
            const preset = this.presets.find(p => p.id === this.selectedPresetId)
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
            pane.driver?.send({ type: 'close' })
            pane.driver = null
        },
        disposeAllPanes() {
            for (const p of this.panes) this.disposePane(p)
            this.group?.close()
            this.group = null
        },
        closePane(pid: number) {
            const idx = this.panes.findIndex(p => p.pid === pid)
            if (idx === -1 || this.panes[idx].handoff) return
            this.disposePane(this.panes[idx])
            this.panes.splice(idx, 1)
        },
        toggleBreakpoint(pane: VmPane, lineNumber: number) {
            const lines = new Set(pane.file.breakpoints)
            if (lines.has(lineNumber)) lines.delete(lineNumber)
            else lines.add(lineNumber)
            pane.file.breakpoints = [...lines].sort((a, b) => a - b)
            pane.driver?.send({ type: 'breakpoints', lines: [...pane.file.breakpoints] })
        },
        objectReader(pane: VmPane) {
            return (ref: number) => this.loadObjectProps(pane, ref)
        },
        loadObjectProps(pane: VmPane, ref: number): RustDebugBinding[] {
            if (!pane.props.has(ref)) {
                pane.props.set(ref, [])
                pane.driver?.send({ type: 'inspect', ref, revision: pane.refreshKey })
            }
            return pane.props.get(ref) ?? []
        },
        selectFrame(pane: VmPane, index: number) {
            pane.driver?.send({ type: 'frame', index })
        },
        async ensureWasm(): Promise<WebAssembly.Module> {
            if (this.wasmModule) return this.wasmModule
            this.loadingWasm = true
            try {
                if (this.sharedMode) {
                    try {
                        this.wasmModule = markRaw(await WebAssembly.compileStreaming(fetch(parallelUrl)))
                        return this.wasmModule
                    } catch {
                        this.sharedMode = false
                        this.presets = PRESETS
                        if (this.selectedPresetId === sharedPreset.id) {
                            this.selectedPresetId = PRESETS[0].id
                            if (this.panes[0]?.file.code === sharedPreset.code) {
                                this.panes[0].file.code = PRESETS[0].code
                                this.panes[0].file.breakpoints = []
                            }
                        }
                    }
                }
                this.wasmModule = markRaw(await loadRustVmModule(wasmUrl))
                return this.wasmModule
            } finally {
                this.loadingWasm = false
            }
        },
        async startPane(pane: VmPane, paused: boolean) {
            this.killPane(pane)
            pane.output = ''
            pane.snapshotKb = null
            pane.state = 'running'
            try {
                await this.ensureWasm()
                if (this.panes.includes(pane) && pane.state === 'running') this.connect(pane, paused)
            } catch (err) {
                this.paneError(pane, String(err))
            }
        },
        paneError(pane: VmPane, text: string) {
            pane.state = 'error'
            pane.output += text + '\n'
            pane.pendingQuestion = null
            pane.handoff = false
            this.scrollOutput(pane.pid)
        },
        connect(pane: VmPane, paused: boolean, image?: ForkImage, acknowledge?: (pid: number) => void) {
            const wasm = this.wasmModule!
            let driver: Driver
            const receive = (event: PaneEvent) => {
                if (pane.driver !== driver) return
                if (acknowledge && (event.type === 'ready' || event.type === 'error')) {
                    acknowledge(event.type === 'ready' ? pane.pid : -1)
                    acknowledge = undefined
                }
                switch (event.type) {
                    case 'ready':
                        pane.handoff = false
                        return
                    case 'state':
                        pane.state = event.state
                        if (event.state === 'paused') pane.showDebug = true
                        if (event.prompt !== undefined) {
                            pane.pendingQuestion = { prompt: event.prompt, draft: '' }
                            this.focusQuestionInput(pane.pid)
                        }
                        return
                    case 'output':
                        pane.output += event.text
                        this.scrollOutput(pane.pid)
                        return
                    case 'error':
                        return this.paneError(pane, event.text)
                    case 'closed':
                        pane.driver = null
                        return
                    case 'fork':
                        return this.spawnChild(pane, event.image)
                    case 'props':
                        if (pane.refreshKey === event.revision) pane.props.set(event.ref, event.bindings)
                        return
                    case 'debug':
                        pane.debugFrames = event.frames
                        pane.debugScopes = event.scopes
                        pane.selectedFrameIndex = event.selected
                        pane.highlights = event.highlight ? [event.highlight] : []
                        pane.props.clear()
                        pane.refreshKey++
                        if (event.highlight) nextTick(() => this.editorRefs.get(pane.pid)?.revealHighlight?.())
                }
            }
            const file = { name: pane.file.name, code: pane.file.code, breakpoints: [...pane.file.breakpoints] }
            if (this.sharedMode) {
                if (!this.group)
                    this.group = markRaw(
                        new ParallelGroup(wasm, {
                            onFailure: error => {
                                for (const p of this.panes) {
                                    if (p.driver) this.paneError(p, error.message)
                                    p.driver = null
                                }
                                this.group = null
                            },
                        })
                    )
                const worker = paneWorker()
                worker.onmessage = ({ data }) => receive(data)
                driver = markRaw({ send: (command: PaneCommand) => worker.postMessage(command) })
                pane.driver = driver
                const init = this.group.add(worker)
                const command: PaneCommand = { type: 'start', ...init, file, paused, image }
                worker.postMessage(command, image ? [image.bytes.buffer] : [])
            } else {
                const local = new ForkPane(event => queueMicrotask(() => receive(event)))
                driver = markRaw({ send: (command: PaneCommand) => local.dispatch(command) })
                pane.driver = driver
                driver.send({ type: 'start', wasm, file, paused, image })
            }
        },
        spawnChild(parent: VmPane, image: ForkImage) {
            const driver = parent.driver!
            if (this.panes.length >= MAX_PANES) {
                parent.handoff = false
                return driver.send({ type: 'forked', pid: -1 })
            }
            // The parent must retain its pins until vm_post_fork has acquired the child's.
            parent.handoff = true
            const child = this.createPane(this.nextPid++, parent.pid, parent.file.code, parent.file.breakpoints)
            child.output = parent.output
            child.showDebug = parent.showDebug
            child.snapshotKb = Math.ceil(image.bytes.byteLength / 1024)
            child.state = 'running'
            child.handoff = true
            this.panes.splice(this.panes.indexOf(parent) + 1, 0, child)
            const acknowledge = (pid: number) => {
                if (parent.driver !== driver) return
                parent.handoff = false
                driver.send({ type: 'forked', pid })
            }
            try {
                this.connect(child, false, image, acknowledge)
            } catch (error) {
                acknowledge(-1)
                this.paneError(child, String(error))
            }
        },
        forkWhileWaiting(pane: VmPane) {
            if (pane.handoff || !pane.pendingQuestion) return
            pane.handoff = true
            pane.driver?.send({ type: 'clone' })
        },
        submitQuestion(pane: VmPane) {
            if (!pane.pendingQuestion || pane.handoff) return
            const answer = pane.pendingQuestion.draft
            pane.pendingQuestion = null
            pane.driver?.send({ type: 'answer', answer })
        },
        pausePane(pane: VmPane) {
            pane.driver?.send({ type: 'pause' })
        },
        resumePane(pane: VmPane) {
            pane.driver?.send({ type: 'resume' })
        },
        stepPane(pane: VmPane, into: boolean) {
            pane.driver?.send({ type: 'step', into })
        },
        killPane(pane: VmPane) {
            if (pane.handoff) return
            this.disposePane(pane)
            pane.state = 'idle'
            pane.pendingQuestion = null
            pane.highlights = []
            pane.debugFrames = []
            pane.debugScopes = []
            pane.props.clear()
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

.status-waiting, .status-blocked {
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
