<template>
    <site-header title="Rust arena" badge="Rust WASM" />
    <div
        class="app"
        :class="{ running: state !== 'idle', 'debug-collapsed': debugPaneCollapsed }"
        :data-mobile-top="mobileTopTab"
        :data-mobile-bottom="mobileBottomTab"
    >
        <div class="tab-bar tab-bar-top">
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
        <div v-show="state !== 'idle'" class="area-debug pane">
            <div class="pane-title debug-pane-title">
                <span class="debug-pane-heading">Debug</span>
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
                <div class="controls">
                    <span class="pane-name">Code</span>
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
                <div class="code-toolbar controls">
                    <label class="field">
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
                    <div class="execution-controls controls">
                        <button v-if="state === 'idle'" class="primary" @click="run">Run</button>
                        <button v-if="state === 'idle'" @click="runAndPause">Run and pause</button>
                        <button v-if="state === 'paused'" class="primary" @click="resume">Resume</button>
                        <button v-if="state === 'paused'" @click="stepExecution(false)">Step</button>
                        <button v-if="state === 'paused'" @click="stepExecution(true)">Step in</button>
                        <button v-if="state === 'paused'" class="danger" @click="stop">Kill</button>
                        <button v-if="state === 'play'" @click="pause()">Pause</button>
                        <button v-if="state === 'play'" class="danger" @click="stop">Kill</button>
                    </div>
                </div>
            </div>
            <file-tabs v-model:files="files" v-model:active="active" :locked="state !== 'idle'" />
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
        <div class="tab-bar tab-bar-bottom">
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
                <span class="pane-name">Game</span>
                <div
                    class="game-pane-controls controls"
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
                    <label class="field">
                        Speed
                        <select
                            v-model.number="gameSpeedMultiplier"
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
                    <label class="field game-advanced-control">
                        Stage
                        <select
                            v-model="stageMode"
                            :disabled="state !== 'idle'"
                        >
                            <option value="default">Default</option>
                            <option value="random">Random</option>
                            <option value="hardRandom">Hard random</option>
                        </select>
                    </label>
                    <label class="field game-advanced-control">
                        <input
                            v-model="showHitboxes"
                            type="checkbox"
                        >
                        Show hitboxes
                    </label>
                    <label class="field game-advanced-control">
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
                        class="game-advanced-control"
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
            <div class="pane-title pane-name">Output</div>
            <pre ref="result" class="result">{{ result }}</pre>
            <input
                v-if="state === 'paused'"
                class="repl"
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
import SiteHeader from './components/site-header.vue'
import Monaco from './components/monaco.vue'
import RustDebugger from './components/rust-debugger.vue'
import GameCanvas from './components/game-canvas.vue'
import { useWorkspace } from './workspace'
import { arenaExample, entryName, sourceFile } from './module-project'
import { compile } from '../src'
import type { DebugInfo } from '../src/compiler'
import { createSimulationSession, Sim, SimulationRunner, StageMode, TICKS_PER_SECOND } from './game/sim'
import { CODE_SNIPPETS, CodeSnippet } from './game/code-snippets'
import { createTickWaiter } from './game/tick-waiter'
import { resetVmMathRandom, vmMathRandom } from './vm-deterministic-math'
import { createRustSession } from './rust-host'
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

const HOST_SETUP = `(host, publish) => {
    const { stringify, parse } = JSON
    // The same numbers in every run, and on the page of the JS VM
    Math.random = host.random
    for (const name of ['clear', 'rotate', 'move', 'shoot', 'won']) publish(name, host[name])
    publish('print', function print(val) {
        host.print(stringify(val, undefined, 2))
    })
    publish('scan', function scan(rays) {
        host.waitForScan(rays)
        return parse(host.getScanResult())
    })
    publish('lastMoveDistance', function lastMoveDistance() {
        host.waitForLastMove()
        return host.getLastMoveDistance()
    })
}`

export default defineComponent({
    components: {
        Monaco,
        FileTabs,
        SiteHeader,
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
                const { sim, runner } = createSimulationSession({ stageMode: this.stageMode })
                this.sim = sim
                this.simRunner = runner

                const session = createRustSession(this.wasmModule, {
                    setup: HOST_SETUP,
                    functions: {
                        random: ctx => {
                            ctx.returnNumber(vmMathRandom())
                        },
                        print: ctx => {
                            this.result += ctx.argString(0) + '\n'
                        },
                        clear: () => {
                            this.result = ''
                        },
                        rotate: ctx => {
                            const deg = ctx.argNumber(0) || 0
                            if (deg !== 0) sim.beginRotateRadians((deg * Math.PI) / 180)
                        },
                        move: ctx => {
                            const dist = ctx.argNumber(0) || 0
                            if (dist !== 0) sim.beginMove(dist)
                            ctx.returnNumber(0)
                        },
                        shoot: () => {
                            sim.beginShoot()
                        },
                        won: ctx => {
                            ctx.returnBoolean(sim.view.won)
                        },
                        waitForScan: ctx => {
                            sim.armScanBarrier(ctx.argNumber(0) || 36)
                        },
                        getScanResult: ctx => {
                            let json = '[]'
                            sim.deliverScanResult(res => {
                                json = JSON.stringify(res)
                            })
                            ctx.returnString(json)
                        },
                        waitForLastMove: () => {
                            sim.armLastMoveDistanceBarrier()
                        },
                        getLastMoveDistance: ctx => {
                            let dist = 0
                            sim.deliverLastMoveDistanceResult(d => {
                                dist = d
                            })
                            ctx.returnNumber(dist)
                        },
                    },
                })
                session.setDebugEnabled(true)
                session.setHostYieldCheck(() => sim.vmBarrierBlocksExecution())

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
                [evalWords] = compile(text, session.frameCompileOptions(this.selectedFrameIndex))
            } catch (err) {
                this.result += String(err) + '\n'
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

<style scoped src="./arena.css"></style>
