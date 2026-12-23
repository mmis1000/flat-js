<template>
    <div
        class="app"
        :class="{ running: state !== 'idle', 'debug-collapsed': debugPaneCollapsed }"
        :data-mobile-top="mobileTopTab"
        :data-mobile-bottom="mobileBottomTab"
    >
        <div class="mobile-tab-bar mobile-tab-bar-top">
            <div class="mobile-tab-buttons">
                <button
                    type="button"
                    :class="{ active: mobileTopTab === 'code' }"
                    @click="mobileTopTab = 'code'"
                >Code</button>
                <button
                    type="button"
                    :class="{ active: mobileTopTab === 'debug' }"
                    :disabled="state === 'idle'"
                    @click="mobileTopTab = 'debug'"
                >Debug</button>
            </div>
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
                    <span class="wasm-badge">Rust WASM</span>
                    <nav class="app-links" aria-label="Project links">
                        <a href="./">JS VM</a>
                        <a href="https://github.com/mmis1000/flat-js" target="_blank" rel="noopener noreferrer">GitHub</a>
                        <a href="./example/">Examples</a>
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
                            :disabled="state !== 'idle'"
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
                        <button v-if="state === 'idle'" class="run-button" @click="run">Run</button>
                        <button v-if="state === 'idle'" class="run-button" @click="runAndPause">Run and pause</button>
                        <button v-if="state === 'paused'" class="run-button" @click="resume">Resume</button>
                        <button v-if="state === 'paused'" class="run-button" @click="stepExecution(false)">Step</button>
                        <button v-if="state === 'paused'" class="run-button" @click="stepExecution(true)">Step in</button>
                        <button v-if="state === 'paused'" class="run-button" @click="stop">Kill</button>
                        <button v-if="state === 'play'" class="run-button" @click="pause()">Pause</button>
                        <button v-if="state === 'play'" class="run-button" @click="stop">Kill</button>
                    </div>
                </div>
            </div>
            <file-tabs v-model:files="files" v-model:active="active" :locked="state !== 'idle'" dark />
            <monaco
                :key="revision"
                :file-name="currentFile.name"
                :files="files"
                ref="editor"
                class="pane-content"
                v-model="currentFile.code"
                :readonly="state !== 'idle'"
                :highlights="highlighted === active ? highlights : []"
                :breakpoints="currentFile.breakpoints"
                @toggle-breakpoint="toggleBreakpoint"
            ></monaco>
        </div>
        <div class="mobile-tab-bar mobile-tab-bar-bottom">
            <button
                type="button"
                :class="{ active: mobileBottomTab === 'game' }"
                @click="mobileBottomTab = 'game'"
            >Game</button>
            <button
                type="button"
                :class="{ active: mobileBottomTab === 'output' }"
                @click="mobileBottomTab = 'output'"
            >Output</button>
        </div>
        <div class="area-game pane">
            <div class="pane-title game-pane-title">
                <span>Game</span>
                <div
                    class="game-pane-controls"
                    :class="{ 'mobile-options-open': mobileGameOptionsOpen }"
                >
                    <div class="game-view-toggle" role="group" aria-label="Game view">
                        <button
                            type="button"
                            :class="{ active: gameViewMode === 'follow3d' }"
                            @click="gameViewMode = 'follow3d'"
                        >
                            3D
                        </button>
                        <button
                            type="button"
                            :class="{ active: gameViewMode === 'map2d' }"
                            @click="gameViewMode = 'map2d'"
                        >
                            Map
                        </button>
                    </div>
                    <label class="game-speed-label">
                        Speed
                        <select
                            v-model.number="gameSpeedMultiplier"
                            class="game-speed-select"
                            title="Wall-clock advance speed (world + VM pacing)"
                        >
                            <option :value="0.25">0.25×</option>
                            <option :value="0.5">0.5×</option>
                            <option :value="1">1×</option>
                            <option :value="2">2×</option>
                            <option :value="4">4×</option>
                            <option :value="8">8×</option>
                            <option :value="16">16×</option>
                        </select>
                    </label>
                    <button
                        type="button"
                        class="game-options-toggle"
                        :aria-label="mobileGameOptionsOpen ? 'Hide game options' : 'Show game options'"
                        :aria-expanded="mobileGameOptionsOpen ? 'true' : 'false'"
                        @click="mobileGameOptionsOpen = !mobileGameOptionsOpen"
                    >
                        {{ mobileGameOptionsOpen ? 'Hide' : 'Options' }}
                    </button>
                    <label class="game-stage-label game-advanced-control">
                        Stage
                        <select
                            v-model="stageMode"
                            class="game-stage-select"
                            :disabled="state !== 'idle'"
                        >
                            <option value="default">Default</option>
                            <option value="random">Random</option>
                            <option value="hardRandom">Hard random</option>
                        </select>
                    </label>
                    <label class="game-hitbox-label game-advanced-control">
                        <input
                            v-model="showHitboxes"
                            type="checkbox"
                        >
                        Show hitboxes
                    </label>
                    <label class="game-continuous-label game-advanced-control">
                        <input
                            v-model="continuousRun"
                            type="checkbox"
                        >
                        Continuous
                    </label>
                    <span
                        class="game-avg-ticks game-advanced-control"
                        title="Mean world ticks over completed runs (win or program finished). Kill does not count."
                    >
                        Avg {{ avgTicksLabel }}
                        <span class="game-run-count">({{ scoreHistory.length }} runs)</span>
                    </span>
                    <button
                        type="button"
                        class="game-clear-avg game-advanced-control"
                        :disabled="scoreHistory.length === 0"
                        @click="clearRunAverage"
                    >
                        Clear avg
                    </button>
                </div>
            </div>
            <div class="game-pane">
                <game-canvas :sim="sim" :view-mode="gameViewMode" :show-hitboxes="showHitboxes" />
            </div>
        </div>
        <div class="area-output pane">
            <div ref="result" class="result-pane">
                <div class="output-header">Output</div>
                <pre class="result">{{ result }}</pre>
            </div>
            <input
                v-if="state === 'paused'"
                class="pane-footer repl"
                v-model="replText"
                @keydown.enter="runRepl"
                type="text"
                placeholder="Code here..."
            >
        </div>
    </div>
</template>

<script lang="ts">
import { ComponentPublicInstance, defineComponent } from 'vue'
import FileTabs from './components/file-tabs.vue'
import Monaco from './components/monaco.vue'
import RustDebugger from './components/rust-debugger.vue'
import GameCanvas from './components/game-canvas.vue'
import { useWorkspace } from './workspace'
import { arenaExample, entryName, sourceFile } from './module-project'
import { compile } from '../src'
import type { DebugInfo } from '../src/compiler'
import { getProgramFunctionSpans, getProgramSource } from '../src/compiler/shared'
import { createSimulationSession, Sim, SimulationRunner, StageMode, TICKS_PER_SECOND } from './game/sim'
import { CODE_SNIPPETS, CodeSnippet } from './game/code-snippets'
import { createTickWaiter } from './game/tick-waiter'
import { resetVmMathRandom, vmMathRandom } from './vm-deterministic-math'
import {
    linkAndLoadRustModules,
    LoadedRustModule,
    loadRustVmModule,
    RustDebugBinding,
    RustDebugFrame,
    RustDebugScope,
    RustVmSession,
    VM_STATUS,
} from './rust-vm-adapter'
import wasmUrl from '../lib/wasm-lab/core-rust-linear.wasm'

type State = 'play' | 'paused' | 'idle'

function sameSourceLoc(
    progA: number,
    a: [number, number, number, number] | undefined,
    progB: number,
    b: [number, number, number, number] | undefined
): boolean {
    return progA === progB && (a === b || (
        a !== undefined
        && b !== undefined
        && a[0] === b[0]
        && a[1] === b[1]
        && a[2] === b[2]
        && a[3] === b[3]
    ))
}

const HOST_PREAMBLE_SOURCE = `
globalThis.Math.random = __vmMathRandom;
globalThis.print = function print(val) {
    __vmPrintRaw(JSON.stringify(val, undefined, 2));
};
globalThis.scan = function scan(rays) {
    __vmWaitForScan(rays);
    return JSON.parse(__vmGetScanResultJson());
};
globalThis.lastMoveDistance = function lastMoveDistance() {
    __vmWaitForLastMoveDrain();
    return __vmGetLastMoveDistanceResult();
};
`

export default defineComponent({
    components: {
        Monaco,
        FileTabs,
        RustDebugger,
        GameCanvas,
    },
    setup() {
        return useWorkspace(arenaExample())
    },
    data() {
        return {
            selectedSnippetId: 'modules',
            result: '',
            replText: '',
            state: 'idle' as State,
            refreshKey: Math.random(),
            highlights: [] as [number, number, number, number][],
            debugFrames: [] as RustDebugFrame[],
            debugScopes: [] as RustDebugScope[],
            selectedFrameIndex: 0,
            debugPaneCollapsed: false,
            sim: null as Sim | null,
            simRunner: null as SimulationRunner | null,
            session: null as RustVmSession | null,
            wasmModule: null as WebAssembly.Module | null,
            /** >1 shortens wait between sim/VM steps (wall-clock); scales runExecution waitTick delays. */
            gameSpeedMultiplier: 1,
            /** Stage preset for the current run. */
            stageMode: 'default' as StageMode,
            /** Chain Run → new sim + VM until unchecked or Kill. */
            continuousRun: false,
            /** Ticks at end of each completed run (not counted on Kill). */
            scoreHistory: [] as number[],
            gameViewMode: 'follow3d' as 'follow3d' | 'map2d',
            showHitboxes: false,
            mobileTopTab: 'code' as 'code' | 'debug',
            mobileBottomTab: 'game' as 'game' | 'output',
            mobileGameOptionsOpen: false,
            highlightRafId: 0,
            moduleOrder: [] as LoadedRustModule[],
            moduleIndex: 0,
            progMap: new Map<number, { name: string; info: DebugInfo }>(),
        }
    },
    computed: {
        snippetList(): CodeSnippet[] {
            return [{ id: 'modules', label: 'Modules · Robot pilot', code: '' }, ...CODE_SNIPPETS]
        },
        avgTicksLabel(): string {
            const h = this.scoreHistory
            if (h.length === 0) return '—'
            const sum = h.reduce((a, b) => a + b, 0)
            return (sum / h.length).toFixed(1)
        },
    },
    watch: {
        state(val: State) {
            if (val === 'idle' && this.mobileTopTab === 'debug') {
                this.mobileTopTab = 'code'
            }
            if (val === 'idle') {
                this.debugPaneCollapsed = false
            }
        },
        mobileTopTab(val: 'code' | 'debug') {
            if (val === 'debug') {
                this.debugPaneCollapsed = false
            }
        },
        mobileBottomTab(val: 'game' | 'output') {
            if (val !== 'game') {
                this.mobileGameOptionsOpen = false
            }
        },
        async result() {
            const container = this.$refs.result as HTMLDivElement | undefined
            if (!container) return
            await this.$nextTick()
            if (container.scrollHeight - container.offsetHeight > container.scrollTop) {
                container.scrollTop = container.scrollHeight - container.offsetHeight
            }
        },
    },
    methods: {
        applySnippet() {
            const s = CODE_SNIPPETS.find(x => x.id === this.selectedSnippetId)
            this.replaceFiles(s ? [sourceFile(entryName, s.code)] : arenaExample())
        },
        printError(err: unknown) {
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
        startCurrentModule(session: Pick<RustVmSession, 'moduleStartEvaluate' | 'attachCurrentProgramSource'>): boolean {
            const mod = this.moduleOrder[this.moduleIndex]
            if (!mod) return false
            if (session.moduleStartEvaluate(mod.vmModId) !== 0) return false
            const srcText = getProgramSource(mod.compiled.program)
            const spans = getProgramFunctionSpans(mod.compiled.program)
            session.attachCurrentProgramSource(srcText, spans)
            return true
        },
        advanceModuleOnDone(session: Pick<RustVmSession, 'moduleMarkFinished' | 'moduleStartEvaluate' | 'attachCurrentProgramSource'>): boolean {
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
        releaseVmExecution() {
            this.cancelDebugHighlightRaf()
            if (this.session) {
                this.session.dispose()
                this.session = null
            }
            this.moduleOrder = []
            this.moduleIndex = 0
            this.progMap = new Map()
            this.debugFrames = []
            this.debugScopes = []
            this.highlights = []
            this.highlighted = ''
            this.selectedFrameIndex = 0
        },
        releaseVmResources() {
            this.releaseVmExecution()
            this.sim = null
            this.simRunner = null
        },
        async setupExecution(): Promise<boolean> {
            this.releaseVmExecution()
            resetVmMathRandom()
            this.selectedFrameIndex = 0
            try {
                if (!this.wasmModule) {
                    this.result += 'Loading Rust WASM VM...\n'
                    this.wasmModule = await loadRustVmModule(wasmUrl)
                    this.result = ''
                }
                const instance = new WebAssembly.Instance(this.wasmModule)
                const session = new RustVmSession(instance, (src, flags, hasPrivateName) => {
                    const [evalWords] = compile(src, {
                        evalMode: true,
                        runtimeEval: (flags & 1) !== 0,
                        withStrict: (flags & 2) !== 0,
                        allowDirectEvalNewTarget: (flags & 4) !== 0,
                        allowDirectEvalSuperProperty: (flags & 8) !== 0,
                        inClassInitializer: (flags & 16) !== 0,
                        hasPrivateName,
                    })
                    return evalWords
                })
                session.setDebugEnabled(true)

                const { sim, runner } = createSimulationSession({ stageMode: this.stageMode })
                this.sim = sim
                this.simRunner = runner
                session.setHostYieldCheck(() => sim.vmBarrierBlocksExecution())

                session.registerHostFunction('__vmMathRandom', ctx => {
                    ctx.returnNumber(vmMathRandom())
                })
                session.registerHostFunction('__vmPrintRaw', ctx => {
                    this.result += ctx.argString(0) + '\n'
                    ctx.returnUndefined()
                })
                session.registerHostFunction('clear', ctx => {
                    this.result = ''
                    ctx.returnUndefined()
                })
                session.registerHostFunction('rotate', ctx => {
                    const deg = ctx.argNumber(0) || 0
                    if (deg !== 0) sim.beginRotateRadians((deg * Math.PI) / 180)
                    ctx.returnUndefined()
                })
                session.registerHostFunction('move', ctx => {
                    const dist = ctx.argNumber(0) || 0
                    if (dist !== 0) sim.beginMove(dist)
                    ctx.returnNumber(0)
                })
                session.registerHostFunction('shoot', ctx => {
                    sim.beginShoot()
                    ctx.returnUndefined()
                })
                session.registerHostFunction('won', ctx => {
                    ctx.returnBoolean(sim.view.won)
                })
                session.registerHostFunction('__vmWaitForScan', ctx => {
                    sim.armScanBarrier(ctx.argNumber(0) || 36)
                    ctx.returnUndefined()
                })
                session.registerHostFunction('__vmGetScanResultJson', ctx => {
                    let json = '[]'
                    sim.deliverScanResult(res => {
                        json = JSON.stringify(res)
                    })
                    ctx.returnString(json)
                })
                session.registerHostFunction('__vmWaitForLastMoveDrain', ctx => {
                    sim.armLastMoveDistanceBarrier()
                    ctx.returnUndefined()
                })
                session.registerHostFunction('__vmGetLastMoveDistanceResult', ctx => {
                    let dist = 0
                    sim.deliverLastMoveDistanceResult(d => {
                        dist = d
                    })
                    ctx.returnNumber(dist)
                })

                // Install JS wrappers for `scan` and `lastMoveDistance` on globalThis
                const [preambleProgram] = compile(HOST_PREAMBLE_SOURCE, { evalMode: true })
                const preSt = session.loadProgram(preambleProgram)
                if (preSt !== VM_STATUS.DONE) {
                    session.dispose()
                    this.result += 'Failed to load host preamble into Rust VM\n'
                    return false
                }
                while (true) {
                    const st = session.step(50000)
                    if (st === VM_STATUS.DONE) break
                    if (st === VM_STATUS.THROWN || st === VM_STATUS.ERROR) {
                        session.dispose()
                        this.result += `Failed to initialize host globals: ${st === VM_STATUS.THROWN ? session.formatError() : session.formatVmError()}\n`
                        return false
                    }
                }

                const linked = linkAndLoadRustModules(session, this.files, entryName)
                this.moduleOrder = linked.order
                this.moduleIndex = 0
                this.progMap = linked.progMap
                if (!this.startCurrentModule(session)) {
                    session.dispose()
                    this.result += 'Failed to start entry module in Rust VM\n'
                    return false
                }
                this.session = session
                return true
            } catch (err) {
                this.printError(err)
                this.mobileBottomTab = 'output'
                return false
            }
        },
        advanceToNextVisibleUserCode(): boolean {
            const session = this.session
            const sim = this.sim
            if (!session) return false
            while (true) {
                const progId = session.getCurrentProgId()
                const pc = session.getCurrentPc()
                if (this.getPosAtPc(progId, pc) && !this.isInternalAtPc(progId, pc)) return true
                if (sim?.vmBarrierBlocksExecution()) return true
                const st = session.step(1)
                if (sim?.vmBarrierBlocksExecution()) return true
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
                    return false
                }
                if (st === VM_STATUS.DEBUGGER_PAUSE) {
                    return true
                }
            }
        },
        stepExecution(stepIn = false) {
            const session = this.session
            const sim = this.sim
            const runner = this.simRunner
            if (!session || !sim || !runner) return

            const drainVmBarrier = () => {
                let barrierTicks = 0
                while (sim.vmBarrierBlocksExecution()) {
                    runner.stepOneTick()
                    barrierTicks++
                    if (sim.view.won) {
                        this.state = 'idle'
                        return
                    }
                    if (barrierTicks > 200000) break
                }
            }

            if (sim.vmBarrierBlocksExecution()) {
                drainVmBarrier()
                if (this.state === 'idle') {
                    this.scoreHistory.push(sim.view.tick)
                    this.releaseVmExecution()
                    return
                }
                if (sim.vmBarrierBlocksExecution()) {
                    this.syncDebuggerPanels()
                    return
                }
            }

            const allFrames = session.getFrames()
            const topUserFrame = allFrames.find(f => this.progMap.has(f.progId))
            const startProgId = topUserFrame ? topUserFrame.progId : session.getCurrentProgId()
            const startPc = topUserFrame ? topUserFrame.pc : session.getCurrentPc()
            const startPos = this.resolveVisiblePos(startProgId, startPc)
            const startDepth = topUserFrame ? topUserFrame.stackIndex + 1 : session.getFrameCount()
            let done = false

            while (true) {
                const st = session.step(1)
                if (sim.vmBarrierBlocksExecution()) {
                    drainVmBarrier()
                    if (this.state === 'idle') {
                        done = true
                        break
                    }
                    if (sim.vmBarrierBlocksExecution()) {
                        this.syncDebuggerPanels()
                        return
                    }
                }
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

            if (done || sim.view.won) {
                this.state = 'idle'
                this.scoreHistory.push(sim.view.tick)
                this.releaseVmExecution()
            } else {
                this.selectedFrameIndex = -1
                this.syncDebuggerPanels()
                this.revealDebugHighlight()
            }
        },
        async runExecution() {
            const resumedFromPause = this.state === 'paused'
            this.state = 'play'
            const session = this.session
            const sim = this.sim
            const runner = this.simRunner
            if (!session || !sim || !runner) {
                this.state = 'idle'
                return
            }

            const initialUserFrame = session.getFrames().find(f => this.progMap.has(f.progId))
            let prevProgId = initialUserFrame ? initialUserFrame.progId : session.getCurrentProgId()
            let prevPos = this.resolveVisiblePos(prevProgId, initialUserFrame ? initialUserFrame.pc : session.getCurrentPc())
            const ignoredLines = new Set<string>(
                resumedFromPause ? this.getBreakpointLinesInPos(prevProgId, prevPos) : []
            )

            const TICK_MS = 1000 / TICKS_PER_SECOND
            const MIN_TIMER_MS = 4
            const ticksPerTimer = TICK_MS >= MIN_TIMER_MS
                ? 1
                : Math.max(1, Math.ceil(MIN_TIMER_MS / TICK_MS))
            const waitDurationMs = TICK_MS >= MIN_TIMER_MS
                ? TICK_MS
                : Math.max(MIN_TIMER_MS, ticksPerTimer * TICK_MS)

            const scaledWaitMs = () => {
                const s = Math.max(0.1, Math.min(128, this.gameSpeedMultiplier))
                return waitDurationMs / s
            }
            const waitTick = createTickWaiter({
                scaledWaitMs,
                minRealTimeoutMs: MIN_TIMER_MS,
                forcedTimeoutMs: 0,
            })

            try {
                let finished = false
                while (this.state === 'play') {
                    await waitTick()
                    if (this.state !== 'play') break

                    let wonThisBatch = false
                    let highlightChangedBatch = false
                    for (let t = 0; t < ticksPerTimer; t++) {
                        runner.stepOneTick()
                        if (sim.view.won) {
                            wonThisBatch = true
                            break
                        }

                        let highlightChanged = false
                        let guardSteps = 0
                        while (
                            this.state === 'play'
                            && !finished
                            && !highlightChanged
                            && !sim.vmBarrierBlocksExecution()
                            && guardSteps++ < 200000
                        ) {
                            const st = session.step(1)
                            if (sim.vmBarrierBlocksExecution()) {
                                break
                            }
                            if (st === VM_STATUS.DONE) {
                                if (this.advanceModuleOnDone(session)) {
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
                                                highlightChanged = true
                                                this.pause()
                                                break
                                            }
                                            highlightChanged = true
                                            highlightChangedBatch = true
                                            this.scheduleDebugHighlight()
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
                                finished = true
                                break
                            }
                            if (st === VM_STATUS.DEBUGGER_PAUSE) {
                                highlightChanged = true
                                this.pause()
                                break
                            }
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
                                        highlightChanged = true
                                        this.pause()
                                        break
                                    }
                                    highlightChanged = true
                                    highlightChangedBatch = true
                                    this.scheduleDebugHighlight()
                                }
                            }
                        }
                        if (finished || (<State>this.state) === 'paused') {
                            break
                        }
                    }

                    if (wonThisBatch || finished) {
                        this.state = 'idle'
                        this.scoreHistory.push(sim.view.tick)
                        break
                    }
                    if (highlightChangedBatch) await waitTick()
                }

                if ((<State>this.state) === 'paused') {
                    this.syncDebuggerPanels()
                }
                if (this.state === 'idle') {
                    this.releaseVmExecution()
                }
            } catch (err) {
                this.printError(err)
                this.state = 'idle'
                this.releaseVmExecution()
            }
        },
        async chainContinuousRuns() {
            while (this.continuousRun && this.state === 'idle') {
                if (!(await this.setupExecution())) break
                await this.runExecution()
            }
        },
        async run() {
            if (!(await this.setupExecution())) return
            await this.runExecution()
            await this.chainContinuousRuns()
        },
        clearRunAverage() {
            this.scoreHistory = []
        },
        async runAndPause() {
            if (!(await this.setupExecution())) return
            this.advanceToNextVisibleUserCode()
            this.pause()
        },
        pause() {
            this.state = 'paused'
            if (this.session && !this.sim?.vmBarrierBlocksExecution()) {
                if (!this.advanceToNextVisibleUserCode()) {
                    this.state = 'idle'
                    if (this.sim) this.scoreHistory.push(this.sim.view.tick)
                    this.releaseVmExecution()
                    return
                }
            }
            this.selectedFrameIndex = -1
            this.syncDebuggerPanels()
            this.revealDebugHighlight()
        },
        async resume() {
            await this.runExecution()
            await this.chainContinuousRuns()
        },
        stop() {
            this.continuousRun = false
            this.state = 'idle'
            this.releaseVmExecution()
        },
        runRepl() {
            const text = this.replText
            this.replText = ''
            if (!text.trim()) return

            this.result += '> ' + text + '\n'
            const session = this.session
            if (!session) {
                this.result += '(no VM)\n'
                return
            }

            let evalWords: number[]
            try {
                [evalWords] = compile(text, { evalMode: true })
            } catch (err) {
                this.printError(err)
                return
            }

            try {
                const outcome = session.evalInFrame(this.selectedFrameIndex, evalWords)
                if (outcome.ok) {
                    this.result += outcome.value + '\n'
                } else {
                    this.result += outcome.error + '\n'
                }
            } finally {
                this.syncDebuggerPanels()
            }
        },
    },
    beforeUnmount() {
        this.releaseVmResources()
    },
})
</script>

<style>
html {
    --ui-font-family: "Aptos", "Segoe UI Variable", "Segoe UI", "SF Pro Text", "SF Pro Display", "Helvetica Neue", "Noto Sans", "Liberation Sans", sans-serif;
}

body,
html {
    background: black;
    margin: 0;
    padding: 0;
    overflow-x: hidden;
    max-width: 100%;
}

body {
    color: #eee;
    font-family: var(--ui-font-family);
    text-rendering: optimizeLegibility;
}
pre {
    margin: 0;
}
</style>
<style scoped>
.app {
    --debug-width: 0px;
    height: 100vh;
    height: 100dvh;
    box-sizing: border-box;
    width: 100%;
    max-width: 100%;
    min-width: 0;
    display: grid;
    grid-template-areas:
        "code game"
        "code output";
    grid-template-columns: minmax(0, 1fr) clamp(420px, 32vw, 620px);
    grid-template-rows: minmax(300px, 1.45fr) minmax(160px, 0.72fr);
    background: #000;
}
.app.running {
    --debug-width: 340px;
    grid-template-areas:
        "debug code game"
        "debug code output";
    grid-template-columns: var(--debug-width) minmax(0, 1fr) clamp(420px, 32vw, 620px);
}
.app.running.debug-collapsed {
    --debug-width: 44px;
}
.area-debug {
    grid-area: debug;
    min-width: 0;
    min-height: 0;
    border-right: 1px solid rgba(127, 127, 127, 0.5);
    background: rgba(3, 8, 12, 0.92);
}
.area-debug .pane-content {
    overflow-y: auto;
}
.area-code {
    grid-area: code;
    min-width: 0;
    min-height: 0;
}
.area-game {
    grid-area: game;
    min-width: 0;
    min-height: 0;
    border-bottom: 1px solid rgba(127, 127, 127, 0.5);
    background: #01060a;
}
.area-output {
    grid-area: output;
    min-width: 0;
    min-height: 0;
    background: #030507;
}
.mobile-tab-bar {
    display: none;
}
.mobile-tab-buttons {
    display: contents;
}
.pane {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
}
.pane-title {
    padding: 0.9em 1em;
    flex: 0 0 auto;
    border-bottom: 1px solid rgba(127, 127, 127, 0.5);
}
.pane-content {
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
}
.pane-footer {
    flex: 0 0 auto;
}
.debug-pane-title {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75em;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    font-size: 0.78em;
    color: #d0edf8;
}
.debug-pane-heading {
    font-weight: 600;
}
.debug-rail-button,
.debug-rail-toggle,
.run-button,
.game-clear-avg,
.game-options-toggle,
.game-view-toggle button {
    border: 1px solid rgba(120, 180, 205, 0.28);
    background: linear-gradient(180deg, rgba(31, 46, 58, 0.98), rgba(15, 22, 29, 0.98));
    color: #f7fbff;
    border-radius: 999px;
    font: inherit;
    cursor: pointer;
}
.debug-rail-button,
.debug-rail-toggle,
.game-options-toggle,
.game-clear-avg {
    padding: 0.35em 0.75em;
}
.app.running.debug-collapsed .debug-pane-title {
    align-items: center;
    justify-content: flex-start;
    flex-direction: column;
    height: 100%;
    padding: 0.8em 0.4em;
}
.app.running.debug-collapsed .debug-pane-heading {
    writing-mode: vertical-rl;
    transform: rotate(180deg);
}
.code-pane-title {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 0.75em 1em;
    flex-wrap: wrap;
    min-width: 0;
}
.code-title-group {
    display: flex;
    align-items: center;
    gap: 0.75em;
    min-width: 0;
}
.wasm-badge {
    font-size: 0.72em;
    padding: 0.18em 0.6em;
    border-radius: 999px;
    background: rgba(214, 112, 52, 0.25);
    border: 1px solid rgba(235, 134, 72, 0.65);
    color: #ffd3b3;
    font-weight: 600;
    white-space: nowrap;
}
.app-links {
    display: flex;
    align-items: center;
    gap: 0.65em;
    font-size: 0.82em;
    white-space: nowrap;
}
.app-links a {
    color: #9cf;
    text-decoration: none;
}
.app-links a:hover,
.app-links a:focus-visible {
    color: #d6f2ff;
    text-decoration: underline;
}
.code-toolbar {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 0.75em 1em;
    flex-wrap: wrap;
    flex: 1 1 26em;
    min-width: 0;
}
.snippet-label {
    display: flex;
    align-items: center;
    gap: 0.35em;
    font-size: 0.85em;
    color: #bbb;
}
.snippet-select,
.game-stage-select,
.game-speed-select {
    background: #333;
    color: #eee;
    border: 1px solid #555;
    padding: 0.25em 0.4em;
    border-radius: 999px;
}
.snippet-select,
.game-stage-select {
    min-width: 0;
}
.execution-controls {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 0.45em;
    flex-wrap: wrap;
}
.game-pane-title {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 0.5em 0.75em;
    min-width: 0;
}
.game-pane-controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 0.65em 1em;
    min-width: 0;
}
.game-view-toggle {
    display: inline-flex;
    align-items: center;
    border: 1px solid rgba(120, 180, 205, 0.28);
    border-radius: 999px;
    overflow: hidden;
    background: rgba(9, 16, 23, 0.9);
}
.game-view-toggle button {
    padding: 0.35em 0.8em;
    border: 0;
    border-radius: 0;
    background: transparent;
    color: #9ec7d9;
}
.game-view-toggle button.active {
    background: #67ebff;
    color: #05131b;
}
.game-stage-label,
.game-hitbox-label {
    display: flex;
    align-items: center;
    gap: 0.35em;
    font-size: 0.85em;
    color: #bbb;
}
.game-hitbox-label {
    cursor: pointer;
    user-select: none;
}
.game-hitbox-label input {
    cursor: pointer;
}
.game-speed-label {
    display: flex;
    align-items: center;
    gap: 0.35em;
    font-size: 0.85em;
    color: #bbb;
}
.game-continuous-label {
    display: flex;
    align-items: center;
    gap: 0.35em;
    font-size: 0.85em;
    color: #bbb;
    cursor: pointer;
    user-select: none;
}
.game-continuous-label input {
    cursor: pointer;
}
.game-avg-ticks {
    font-size: 0.85em;
    color: #9cf;
    white-space: nowrap;
}
.game-run-count {
    color: #888;
}
.game-clear-avg {
    font-size: 0.8em;
}
.game-options-toggle {
    display: none;
}
.game-clear-avg:disabled {
    opacity: 0.45;
    cursor: default;
}
.run-button {
    padding: 0.42em 0.82em;
    white-space: nowrap;
}
.output-header {
    flex-shrink: 0;
    padding: 0.4em 1em 0.35em;
    font-size: 0.85em;
    color: #888;
    border-bottom: 1px solid rgba(127, 127, 127, 0.35);
}
.result-pane {
    display: flex;
    flex-direction: column;
    flex: 1 1 0;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
}
.game-pane {
    flex: 1 1 0;
    min-height: 0;
    min-width: 0;
    padding: 10px;
    box-sizing: border-box;
    display: flex;
    justify-content: center;
    align-items: center;
    background: #02090d;
    overflow: hidden;
}
.result {
    flex-grow: 1;
    flex-basis: 0;
    min-width: 0;
    min-height: 0;
    margin: 0;
    padding: 0.75em 1em 1em;
    line-height: 1.5em;
    overflow: auto;
    overflow-x: auto;
}
.repl {
    flex-shrink: 0;
    min-width: 0;
    border: 0;
    padding: 1em;
    outline: 0;
    background: #333;
    color: white;
    box-sizing: border-box;
}
.repl::placeholder {
    color: #777;
}

@media (max-width: 1100px) {
    .app,
    .app.running {
        grid-template-areas:
            "tabtop"
            "top"
            "tabbot"
            "bottom";
        grid-template-columns: minmax(0, 1fr);
        grid-template-rows: auto minmax(0, 1fr) auto minmax(0, 1fr);
    }
    .app.running.debug-collapsed {
        --debug-width: 0px;
    }
    .mobile-tab-bar {
        display: flex;
        background: #1a1a1a;
        border-bottom: 1px solid rgba(127, 127, 127, 0.5);
    }
    .mobile-tab-buttons {
        display: flex;
        flex: 1 1 auto;
        min-width: 0;
    }
    .mobile-tab-bar-top {
        grid-area: tabtop;
        align-items: center;
        gap: 0.5em;
        padding-right: 0.55em;
    }
    .mobile-tab-bar-bottom {
        grid-area: tabbot;
        border-top: 1px solid rgba(127, 127, 127, 0.5);
    }
    .mobile-tab-buttons button,
    .mobile-tab-bar-bottom button {
        flex: 1 1 0;
        border: 0;
        background: transparent;
        color: #bbb;
        padding: 0.75em 1em;
        font: inherit;
        cursor: pointer;
        border-bottom: 2px solid transparent;
    }
    .mobile-tab-buttons button.active,
    .mobile-tab-bar-bottom button.active {
        color: #fff;
        border-bottom-color: #9cf;
    }
    .mobile-tab-buttons button:disabled,
    .mobile-tab-bar-bottom button:disabled {
        opacity: 0.4;
        cursor: default;
    }
    .area-debug,
    .area-code {
        grid-area: top;
        border-right: 0;
    }
    .area-game,
    .area-output {
        grid-area: bottom;
        border-bottom: 0;
    }
    .app[data-mobile-top="code"] .area-debug,
    .app[data-mobile-top="debug"] .area-code {
        display: none;
    }
    .app[data-mobile-bottom="game"] .area-output,
    .app[data-mobile-bottom="output"] .area-game {
        display: none;
    }
    .debug-rail-button,
    .debug-rail-toggle {
        display: none;
    }
    .pane-title {
        padding: 0.85em 0.9em;
    }
    .code-pane-title,
    .game-pane-title {
        flex-direction: column;
        align-items: stretch;
        gap: 0.75em;
    }
    .code-title-group,
    .code-toolbar,
    .game-pane-controls,
    .execution-controls {
        width: 100%;
    }
    .code-title-group {
        justify-content: space-between;
    }
    .code-toolbar,
    .game-pane-controls,
    .execution-controls {
        justify-content: flex-start;
    }
    .code-toolbar {
        flex: 0 0 auto;
        flex-direction: column;
        align-items: stretch;
        gap: 0.65em;
    }
    .snippet-label {
        display: grid;
        grid-template-columns: auto minmax(0, 1fr);
        align-items: center;
        width: 100%;
    }
    .snippet-select {
        width: 100%;
    }
    .execution-controls {
        display: grid;
        grid-template-columns: repeat(auto-fit, minmax(96px, 1fr));
    }
    .run-button {
        width: 100%;
    }
    .game-pane-controls {
        display: grid;
        grid-template-columns: repeat(2, minmax(0, 1fr));
        align-items: center;
    }
    .game-stage-label,
    .game-speed-label {
        display: grid;
        grid-template-columns: auto minmax(0, 1fr);
        align-items: center;
    }
    .game-stage-select,
    .game-speed-select {
        width: 100%;
    }
    .game-avg-ticks {
        white-space: normal;
        line-height: 1.35;
    }
    .game-clear-avg {
        justify-self: start;
    }
    .game-pane {
        padding: 8px;
    }
    .app.running.debug-collapsed .debug-pane-heading {
        writing-mode: initial;
        transform: none;
    }
}

@media (max-width: 640px) {
    .app,
    .app.running {
        height: 100dvh;
        max-height: 100dvh;
        min-height: 0;
        grid-template-rows: auto minmax(0, 0.85fr) auto minmax(0, 1.15fr);
        overflow: hidden;
    }
    .pane-title {
        padding: 0.6em 0.7em;
    }
    .code-pane-title,
    .game-pane-title {
        gap: 0.5em;
    }
    .game-pane-title > span {
        display: none;
    }
    .code-toolbar {
        gap: 0.45em;
    }
    .execution-controls {
        grid-template-columns: repeat(auto-fit, minmax(76px, 1fr));
        gap: 0.35em;
    }
    .run-button {
        padding-left: 0.55em;
        padding-right: 0.55em;
    }
    .game-pane-controls {
        grid-template-columns: auto minmax(0, 1fr) auto;
        gap: 0.45em 0.6em;
    }
    .game-options-toggle {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        min-height: 2.2em;
    }
    .game-advanced-control {
        display: none;
    }
    .game-pane-controls.mobile-options-open {
        grid-template-columns: repeat(2, minmax(0, 1fr));
    }
    .game-pane-controls.mobile-options-open .game-view-toggle,
    .game-pane-controls.mobile-options-open .game-options-toggle {
        justify-self: start;
    }
    .game-pane-controls.mobile-options-open .game-stage-label,
    .game-pane-controls.mobile-options-open .game-hitbox-label,
    .game-pane-controls.mobile-options-open .game-continuous-label,
    .game-pane-controls.mobile-options-open .game-clear-avg {
        display: flex;
    }
    .game-pane-controls.mobile-options-open .game-stage-label {
        display: grid;
    }
    .game-pane-controls.mobile-options-open .game-avg-ticks {
        display: block;
    }
    .mobile-tab-buttons button,
    .mobile-tab-bar-bottom button {
        padding: 0.6em 0.75em;
    }
    .mobile-tab-bar-top {
        flex-wrap: nowrap;
        padding-right: 0.35em;
    }
}
</style>
