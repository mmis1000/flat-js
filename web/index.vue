<template>
    <site-header title="JS arena" badge="JS VM" />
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
                <debugger
                    :refreshKey="refreshKey"
                    :stack-container="stackContainer"
                    :debug-info="debugInfo"
                    :selected-frame-index="selectedDebugFrameIndex"
                    :disabled-program-sections="disabledDebugProgramSections"
                    :selectable-program-sections="selectableDebugProgramSections"
                    @select-frame="selectDebugFrame"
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
import FileTabs from './components/file-tabs.vue'
import { Breakpoints } from './breakpoints'
import SiteHeader from './components/site-header.vue'
import { useWorkspace } from './workspace'
import { entryName, sourceFile, arenaExample } from './module-project'
import { linkProject } from './link-project'
import { compile, getExecution, run } from '../src'
import { ComponentPublicInstance, defineComponent, markRaw } from 'vue'
import Monaco from './components/monaco.vue'
import Debugger from './components/debugger.vue'
import GameCanvas from './components/game-canvas.vue'
import { Fields, FrameType, frameCompileOptions, materializeScopeStaticBindings, Result, Stack } from '../src/runtime'
import { DebugInfo } from '../src/compiler'
import { createSimulationSession, Sim, SimulationRunner, StageMode, TICKS_PER_SECOND } from './game/sim'
import { CODE_SNIPPETS, CodeSnippet } from './game/code-snippets'
import { createTickWaiter } from './game/tick-waiter'
import { getLogicalDebugFrames, getSelectedDebugFrameSourcePointers, resolveDebugFrameIndex } from './debug-stack'

function emptyDebugInfo(): DebugInfo {
    return {
        sourceMap: [],
        internals: [],
        scopeDebugMap: new Map(),
        codeLength: 0
    }
}
import { resetVmMathRandom } from './vm-deterministic-math'
import { createVmHostRedirects, ensureHostPolyfillsCompiled, hostPolyfillProgramSet } from './vm-host-redirects'

ensureHostPolyfillsCompiled(compile)

type State = 'play' | 'paused' | 'idle'

function withNonReactive<TData>(data: TData) {
    return <TNonReactive>() => data as TData & TNonReactive;
}

function makeGlobalThis() {
    const names = [
        'Infinity',
        'NaN',
        'undefined',
        'Math',
        
        'isFinite',
        'isNaN',
        'parseFloat',
        'parseInt',
        'decodeURI',
        'decodeURIComponent',
        'encodeURI',
        'encodeURIComponent',
        'Array',
        'ArrayBuffer',
        'Boolean',
        'DataView',
        'Date', 
        'Error',
        'EvalError',
        'Float32Array',
        'Float64Array',
        'Function',


        'Int8Array',
        'Int16Array',
        'Int32Array',

        'Map',
        'Number',
        'Object',
        'Promise',
        'Proxy',
        'RangeError',
        'ReferenceError',
        'RegExp',
        'Set',
        'SharedArrayBuffer',
        'String',
        'Symbol',
        'SyntaxError',
        'TypeError',

        'Uint8Array',
        'Uint8ClampedArray',
        'Uint16Array',
        'Uint32Array',

        'URIError',
        'WeakMap',
        'WeakSet',
    
        'Atomics',
        'JSON',
        'Reflect',
    
        'escape',
        'unescape',
    
        'Intl',

        'eval'
    ]

    const obj: any = {}

    const define = (name: string, value: unknown) => {
        // Not enumerable, like in a real global object
        Reflect.defineProperty(obj, name, { value, writable: true, configurable: true })
    }

    for (const name of names) {
        if (Reflect.has(globalThis, name)) define(name, (globalThis as any)[name])
    }
    define('globalThis', obj)

    return obj
}

/** Global object of the current run. Each run gets a new one, so that globals of the last run are gone. */
let vmGlobalThis = makeGlobalThis()

function sameSourceMapPos(
    a: [number, number, number, number] | undefined,
    b: [number, number, number, number] | undefined
) {
    return a === b || (
        a !== undefined
        && b !== undefined
        && a[0] === b[0]
        && a[1] === b[1]
        && a[2] === b[2]
        && a[3] === b[3]
    )
}

export default defineComponent({
    components: {
        Monaco,
        FileTabs,
        SiteHeader,
        Debugger,
        GameCanvas,
    },
    setup() {
        return useWorkspace(arenaExample())
    },
    data() {
        return withNonReactive({
            selectedSnippetId: 'modules',
            result: '',
            replText: '',
            stackContainer: {
                stack: [] as Stack
            },
            state: 'idle' as State,
            refreshKey: Math.random(),
            debugInfo: emptyDebugInfo(),
            highlights: <[number, number, number, number][]>[],
            selectedDebugFrameIndex: null as number | null,
            debugPausePtr: null as number | null,
            /** A `debugger` statement that execution stands on when it resumes */
            skipDebuggerPtr: null as number | null,
            sim: null as Sim | null,
            simRunner: null as SimulationRunner | null,
            /** Coalesce Monaco/debug updates to one paint per frame (avoids freezing at high tick rates). */
            highlightRafId: 0,
            /** >1 shortens wait between sim/VM steps (wall-clock); scales runExecution waitTick delays. */
            gameSpeedMultiplier: 1,
            /** Stage preset for the current run. */
            stageMode: 'default' as StageMode,
            /** Chain Run → new sim + VM until unchecked or Kill. */
            continuousRun: false,
            /** Ticks at end of each completed run (not counted on Kill). */
            scoreHistory: [] as number[],
            execution: null as ReturnType<typeof getExecution> | null,
            /** Last `createVmHostRedirects` map (Math.random + forEach); used by REPL `run`. */
            vmHostRedirects: null as WeakMap<Function, Function> | null,
            debugPaneCollapsed: false,
            gameViewMode: 'follow3d' as 'follow3d' | 'map2d',
            showHitboxes: false,
            mobileTopTab: 'code' as 'code' | 'debug',
            mobileBottomTab: 'game' as 'game' | 'output',
            mobileGameOptionsOpen: false,
        })()
    },
    computed: {
        snippetList(): CodeSnippet[] {
            return [{ id: 'modules', label: 'Modules · Robot pilot', code: '' }, ...CODE_SNIPPETS]
        },
        disabledDebugProgramSections(): ReadonlySet<number[]> {
            return hostPolyfillProgramSet
        },
        selectableDebugProgramSections(): ReadonlySet<number[]> {
            return new Set(this.sections.keys())
        },
        avgTicksLabel(): string {
            const h = this.scoreHistory
            if (h.length === 0) return '—'
            const sum = h.reduce((a, b) => a + b, 0)
            return (sum / h.length).toFixed(1)
        },
    },
    watch: {
        state (val: State) {
            if (val === 'idle' && this.mobileTopTab === 'debug') {
                this.mobileTopTab = 'code'
            }
            if (val === 'idle') {
                this.debugPaneCollapsed = false
            }
        },
        mobileTopTab (val: 'code' | 'debug') {
            if (val === 'debug') {
                this.debugPaneCollapsed = false
            }
        },
        mobileBottomTab (val: 'game' | 'output') {
            if (val !== 'game') {
                this.mobileGameOptionsOpen = false
            }
        },
        async result () {
            const container = this.$refs.result as HTMLDivElement
            await this.$nextTick()
            if (container.scrollHeight - container.offsetHeight > container.scrollTop) {
                container.scrollTop = container.scrollHeight - container.offsetHeight
            }
        }
    },
    methods: {
        applySnippet() {
            const s = CODE_SNIPPETS.find(x => x.id === this.selectedSnippetId)
            this.replaceFiles(s ? [sourceFile(entryName, s.code)] : arenaExample())
        },
        printError(err: any) {
            this.result += String(err) + '\n'
            if (err != null && typeof err === 'object') {
                if ('stack' in err) {
                    this.result += err.stack + '\n'
                }
            }
        },
        getSourceMapForProgramPtr(programSection: number[] | undefined, ptr: number) {
            return this.sectionInfo(programSection)?.sourceMap[ptr]
        },
        /** `Fields.ptr` indexes the active frame's `programSection`; user code and host polyfills use different program buffers and source maps. */
        getSourceMapAtPtr(execution: ReturnType<typeof getExecution> | null): [number, number, number, number] | undefined {
            if (!execution) {
                return undefined
            }
            const stack = execution[Fields.stack]
            if (!stack.length) {
                return undefined
            }
            const top = stack[stack.length - 1]
            const prog = top[Fields.programSection]
            const ptr = execution[Fields.ptr]
            return this.getSourceMapForProgramPtr(prog, ptr)
        },
        isSourcePointerInternal(programSection: number[] | undefined, ptr: number): boolean {
            return this.sectionInfo(programSection)?.internals[ptr] ?? true
        },
        findNextVisibleSourcePtr(programSection: number[] | undefined, ptr: number): number | null {
            const info = this.sectionInfo(programSection)
            if (!info) {
                return null
            }
            for (let index = ptr; index < info.sourceMap.length; index++) {
                if (info.sourceMap[index] && !info.internals[index]) {
                    return index
                }
            }
            return null
        },
        findPreviousVisibleSourcePtr(programSection: number[] | undefined, ptr: number): number | null {
            const info = this.sectionInfo(programSection)
            if (!info) {
                return null
            }
            for (let index = Math.min(ptr, info.sourceMap.length - 1); index >= 0; index--) {
                if (info.sourceMap[index] && !info.internals[index]) {
                    return index
                }
            }
            return null
        },
        getNextVisibleSourcePtr(execution: ReturnType<typeof getExecution>): number | null {
            const stack = execution[Fields.stack]
            if (!stack.length) {
                return null
            }
            const top = stack[stack.length - 1]
            const prog = top[Fields.programSection]
            const ptr = execution[Fields.ptr]
            if (this.getSourceMapForProgramPtr(prog, ptr) && !this.isSourcePointerInternal(prog, ptr)) {
                return ptr
            }
            return this.findNextVisibleSourcePtr(prog, ptr)
        },
        isExecutionAtVisibleUserCode(execution: ReturnType<typeof getExecution>): boolean {
            const stack = execution[Fields.stack]
            if (!stack.length) {
                return false
            }
            const top = stack[stack.length - 1]
            const prog = top[Fields.programSection]
            const ptr = execution[Fields.ptr]
            return !!this.getSourceMapForProgramPtr(prog, ptr)
                && !this.isSourcePointerInternal(prog, ptr)
        },
        advanceToNextVisibleUserCode(execution: ReturnType<typeof getExecution>): boolean {
            let guardSteps = 0
            while (!this.isExecutionAtVisibleUserCode(execution)) {
                const result = execution[Fields.step](true)
                if (result[Fields.done]) {
                    return false
                }
                guardSteps++
                if (guardSteps > 200000) {
                    return false
                }
            }
            return true
        },
        getSelectedSourceMapAtPtr(execution: ReturnType<typeof getExecution> | null): [number, number, number, number] | undefined {
            if (!execution) {
                return undefined
            }
            const frames = getLogicalDebugFrames(
                execution[Fields.stack],
                this.disabledDebugProgramSections,
                this.selectableDebugProgramSections
            )
            const selectedFrame = frames[resolveDebugFrameIndex(frames, this.selectedDebugFrameIndex)]
            const allowParkedFallback = !!selectedFrame && !selectedFrame.active
            const pointers = getSelectedDebugFrameSourcePointers(
                execution[Fields.stack],
                this.selectedDebugFrameIndex,
                this.debugPausePtr ?? execution[Fields.ptr],
                this.disabledDebugProgramSections,
                this.selectableDebugProgramSections
            )
            for (const pointer of pointers) {
                const pos = this.getSourceMapForProgramPtr(pointer.programSection, pointer.ptr)
                if (pos && !this.isSourcePointerInternal(pointer.programSection, pointer.ptr)) {
                    this.followSection(pointer.programSection)
                    this.debugInfo = this.sectionInfo(pointer.programSection)!
                    return pos
                }
                if (allowParkedFallback) {
                    const parkedPtr = this.findPreviousVisibleSourcePtr(pointer.programSection, pointer.ptr)
                    const parkedPos = parkedPtr == null
                        ? undefined
                        : this.getSourceMapForProgramPtr(pointer.programSection, parkedPtr)
                    if (parkedPos) {
                        this.followSection(pointer.programSection)
                        this.debugInfo = this.sectionInfo(pointer.programSection)!
                        return parkedPos
                    }
                }
            }
            return undefined
        },
        getInternalsAtPtr(execution: ReturnType<typeof getExecution> | null): boolean {
            if (!execution) {
                return false
            }
            const stack = execution[Fields.stack]
            if (!stack.length) {
                return false
            }
            const top = stack[stack.length - 1]
            const prog = top[Fields.programSection]
            const ptr = execution[Fields.ptr]
            return this.isSourcePointerInternal(prog, ptr)
        },
        toggleBreakpoint(lineNumber: number) {
            const points = new Set(this.currentFile.breakpoints)
            if (points.has(lineNumber)) {
                points.delete(lineNumber)
            } else {
                points.add(lineNumber)
            }
            this.currentFile.breakpoints = [...points].sort((a, b) => a - b)
        },
        cancelDebugHighlightRaf() {
            if (this.highlightRafId) {
                cancelAnimationFrame(this.highlightRafId)
                this.highlightRafId = 0
            }
        },
        releaseVmExecution() {
            this.cancelDebugHighlightRaf()
            this.execution = null
            this.sections = new Map()
            this.debugInfo = emptyDebugInfo()
            this.vmHostRedirects = null
            this.selectedDebugFrameIndex = null
            this.debugPausePtr = null
            this.stackContainer = { stack: [] as Stack }
            this.highlights = []
        },
        releaseVmResources() {
            this.releaseVmExecution()
            this.sim = null
            this.simRunner = null
        },
        syncSelectedDebugFrame(stack: Stack) {
            if (this.selectedDebugFrameIndex == null) {
                return
            }
            const frames = getLogicalDebugFrames(
                stack,
                this.disabledDebugProgramSections,
                this.selectableDebugProgramSections
            )
            if (
                this.selectedDebugFrameIndex <= 0
                || this.selectedDebugFrameIndex >= frames.length
                || !frames[this.selectedDebugFrameIndex].selectable
            ) {
                this.selectedDebugFrameIndex = null
            }
        },
        updateDebugStackContainer(execution: ReturnType<typeof getExecution>) {
            const s = execution[Fields.stack]
            this.syncSelectedDebugFrame(s)
            this.stackContainer = { get stack () { return s } }
        },
        applyDebugHighlight(execution: ReturnType<typeof getExecution>) {
            const pos = this.getSelectedSourceMapAtPtr(execution)
            if (pos) {
                const [r1, c1, r2, c2] = pos
                this.highlights = [[r1 + 1, c1 + 1, r2 + 1, c2 + 1]]
            } else {
                this.highlights = []
            }
        },
        selectDebugFrame(index: number | null) {
            this.selectedDebugFrameIndex = index
            this.flushDebugHighlightSync()
            this.revealDebugHighlight()
        },
        revealDebugHighlight() {
            this.$nextTick(() => {
                const editor = this.$refs.editor as ComponentPublicInstance & { revealHighlight?: () => void }
                editor.revealHighlight?.()
            })
        },
        getDebugPauseCallback() {
            return (ptr?: number) => {
                if (ptr !== undefined && ptr === this.skipDebuggerPtr) return
                this.pause(typeof ptr === 'number' ? ptr : null)
            }
        },
        /** At most one Monaco highlight + debugger refresh per animation frame. */
        scheduleDebugHighlight() {
            if (this.highlightRafId) return
            this.highlightRafId = requestAnimationFrame(() => {
                this.highlightRafId = 0
                const execution = this.execution
                if (!execution || this.state === 'idle') return
                this.updateDebugStackContainer(execution)
                this.applyDebugHighlight(execution)
                this.refreshKey = Math.random()
            })
        },
        flushDebugHighlightSync() {
            this.cancelDebugHighlightRaf()
            const execution = this.execution
            if (!execution) return
            this.updateDebugStackContainer(execution)
            this.applyDebugHighlight(execution)
            this.refreshKey = Math.random()
        },
        stepExecution(stepIn = false) {
            const execution = this.execution
            if (!execution) return

            this.debugPausePtr = null
            this.updateDebugStackContainer(execution)

            let result: Result

            try {
                const sim = this.sim
                const runner = this.simRunner
                if (!sim || !runner) return

                const drainVmBarrier = () => {
                    let barrierTicks = 0
                    while (sim.vmBarrierBlocksExecution()) {
                        runner.stepOneTick()
                        barrierTicks++
                        if (sim.view.won) {
                            this.state = 'idle'
                            return
                        }
                        if (barrierTicks > 200000) {
                            break
                        }
                    }
                }

                if (sim.vmBarrierBlocksExecution()) {
                    drainVmBarrier()
                    if (this.state === 'idle') {
                        this.cancelDebugHighlightRaf()
                        this.highlights = []
                        return
                    }
                    if (sim.vmBarrierBlocksExecution()) {
                        this.flushDebugHighlightSync()
                        return
                    }
                }

                const getPos = () => {
                    return this.getSourceMapAtPtr(execution)
                }

                const originalPos = getPos()
                const originalProgram = execution[Fields.stack].at(-1)?.[Fields.programSection]
                const getCurrentStackLength = () => execution[Fields.stack].filter(it => it[Fields.type] === FrameType.Function).length
                let maxStack = getCurrentStackLength()
                let skipping = false
                let firstIgnored = false

                // A `debugger` statement that it already stands on does not stop it again
                this.skipDebuggerPtr = execution[Fields.ptr]
                do {
                    result = execution[Fields.step](true)
                    this.skipDebuggerPtr = null

                    if (sim.vmBarrierBlocksExecution()) {
                        drainVmBarrier()
                        if (this.state === 'idle') {
                            break
                        }
                        if (sim.vmBarrierBlocksExecution()) {
                            this.flushDebugHighlightSync()
                            return
                        }
                    }

                    if (!skipping) {
                        skipping = stepIn ? false : getCurrentStackLength() > maxStack
                    } else /** if (skipping) */ {
                        if (!firstIgnored && getCurrentStackLength() <= maxStack) {
                            firstIgnored = true
                        } else if (firstIgnored) {
                            firstIgnored = false
                            skipping = false
                        }
                    }

                    maxStack = Math.min(maxStack, getCurrentStackLength())
                } while (
                    // Another one does
                    this.debugPausePtr === null && (
                        (execution[Fields.stack].at(-1)?.[Fields.programSection] === originalProgram && sameSourceMapPos(getPos(), originalPos)) ||
                        this.getInternalsAtPtr(execution) ||
                        skipping
                    )
                    && !result[Fields.done]
                )

                if (!result[Fields.done]) {
                    this.scheduleDebugHighlight()
                }
                if (result[Fields.done] || sim.view.won) {
                    this.state = 'idle'
                }
                if (this.state === 'idle') {
                    this.cancelDebugHighlightRaf()
                    this.highlights = []
                }

            } catch (err) {
                this.printError(err)
                this.state = 'idle'
                this.cancelDebugHighlightRaf()
                this.highlights = []
            }
        },
        async runExecution() {
            const resumedFromPause = this.state === 'paused'
            const pausePtr = this.debugPausePtr
            this.debugPausePtr = null
            this.state = 'play'
            const execution = this.execution
            const sim = this.sim
            const runner = this.simRunner
            if (!sim || !runner || !execution) {
                this.state = 'idle'
                return
            }

            this.updateDebugStackContainer(execution)

            let result: Result = { [Fields.done]: false } as any

            const getPos = () => {
                return this.getSourceMapAtPtr(execution)
            }

            let prevPos = getPos()
            let previousProgram = execution[Fields.stack].at(-1)?.[Fields.programSection]
            // Where it stopped. That place cannot stop it again before it has left.
            let leaving = resumedFromPause ? { program: previousProgram, ptr: execution[Fields.ptr] } : null
            this.skipDebuggerPtr = leaving && (pausePtr ?? leaving.ptr) === leaving.ptr ? leaving.ptr : null
            const breakpoints = new Breakpoints()
            const TICK_MS = 1000 / TICKS_PER_SECOND
            // Browsers clamp setTimeout to ~4ms; below that, batch multiple sim ticks per wake.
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
            // Browsers clamp very short native timers, so sub-threshold waits accumulate first.
            // We only force a real timeout as an escape hatch after too many immediate wakes.
            const waitTick = createTickWaiter({
                scaledWaitMs,
                minRealTimeoutMs: MIN_TIMER_MS,
                forcedTimeoutMs: 0,
            })

            try {
                while (<State>this.state === 'play') {
                    if (result[Fields.done]) break

                    await waitTick()
                    if (result[Fields.done]) break

                    // One timer wake may advance several sim ticks when TICK_MS < MIN_TIMER_MS.
                    // After each world tick, run VM until debug line changes, read barrier, or guard.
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
                            <State>this.state === 'play'
                            && !result[Fields.done]
                            && !highlightChanged
                            && !sim.vmBarrierBlocksExecution()
                        ) {
                            const startProgram = execution[Fields.stack].at(-1)?.[Fields.programSection]
                            const startPtr = execution[Fields.ptr]
                            if (leaving && (leaving.program !== startProgram || leaving.ptr !== startPtr)) leaving = null
                            if (!leaving && breakpoints.has(this.files, startProgram && this.sections.get(startProgram), startPtr)) {
                                highlightChanged = true
                                this.pause()
                                break
                            }
                            result = execution[Fields.step]()
                            this.skipDebuggerPtr = null
                            if (sim.vmBarrierBlocksExecution()) {
                                break
                            }
                            guardSteps++
                            const pos = getPos()
                            const program = execution[Fields.stack].at(-1)?.[Fields.programSection]
                            if ((program !== previousProgram || !sameSourceMapPos(pos, prevPos)) && !this.getInternalsAtPtr(execution)) {
                                previousProgram = program
                                prevPos = pos
                                highlightChanged = true
                                highlightChangedBatch = true
                                this.scheduleDebugHighlight()
                            }
                            if (guardSteps > 200000) break
                        }
                        if (<State>this.state === 'paused') {
                            break
                        }
                    }
                    if (wonThisBatch) {
                        this.state = 'idle'
                        break
                    }

                    if (highlightChangedBatch) await waitTick()
                }

                if (<State>this.state === 'paused') {
                    this.flushDebugHighlightSync()
                }

                if (result[Fields.done] || sim.view.won) {
                    this.state = 'idle'
                    this.scoreHistory.push(sim.view.tick)
                }
                if (<State>this.state === 'idle') {
                    this.releaseVmExecution()
                }

            } catch (err) {
                this.printError(err)
                this.state = 'idle'
                this.releaseVmExecution()
            }
        },
        setupExecution(): boolean {
            resetVmMathRandom()
            vmGlobalThis = makeGlobalThis()
            this.selectedDebugFrameIndex = null
            this.debugPausePtr = null
            const clear = () => { this.result = '' }
            const print = (val: any) => {
                this.result += JSON.stringify(val, undefined, 2) + '\n'
            }

            const { sim, runner } = createSimulationSession({ stageMode: this.stageMode })
            this.sim = sim
            this.simRunner = runner

            const rotate = (deg: number) => {
                const n = Number(deg) || 0
                if (n === 0) {
                    return
                }
                sim.beginRotateRadians((n * Math.PI) / 180)
            }
            const move = (dist: number) => {
                const n = Number(dist) || 0
                if (n === 0) {
                    return 0
                }
                sim.beginMove(n)
                return 0
            }
            const shoot = () => {
                sim.beginShoot()
            }
            const waitForScan = (rays: number) => {
                sim.armScanBarrier(Number(rays) || 36)
            }
            const getScanResult = (cb: (res: { distance: number, type: string }[][]) => void) => {
                sim.deliverScanResult(cb)
            }
            const waitForLastMoveDrain = () => {
                sim.armLastMoveDistanceBarrier()
            }
            const getLastMoveDistanceResult = (cb: (d: number) => void) => {
                sim.deliverLastMoveDistanceResult(cb)
            }
            const won = () => sim.view.won

            const hostRedirects = createVmHostRedirects(compile, () => this.getDebugPauseCallback(), vmGlobalThis)
            this.vmHostRedirects = hostRedirects.redirects

            const [scanPolyProgram] = compile(`function vmScanPoly(rays) {
  waitForScan(rays)
  let result
  getScanResult((res) => { result = res })
  return result
}
vmScanPoly`, { evalMode: true })
            hostPolyfillProgramSet.add(scanPolyProgram)
            const scan = run(
                scanPolyProgram,
                0,
                vmGlobalThis,
                [{ waitForScan, getScanResult, __proto__: null }],
                undefined,
                [],
                compile,
                hostRedirects.redirects,
                () => this.getDebugPauseCallback()
            )

            const [lastMovePolyProgram] = compile(`function vmLastMovePoly() {
  waitForLastMoveDrain()
  let result
  getLastMoveDistanceResult((res) => { result = res })
  return result
}
vmLastMovePoly`, { evalMode: true })
            hostPolyfillProgramSet.add(lastMovePolyProgram)
            const lastMoveDistance = run(
                lastMovePolyProgram,
                0,
                vmGlobalThis,
                [{ waitForLastMoveDrain, getLastMoveDistanceResult, __proto__: null }],
                undefined,
                [],
                compile,
                hostRedirects.redirects,
                () => this.getDebugPauseCallback()
            )

            const bindings = { print, clear, rotate, move, lastMoveDistance, shoot, scan, won, __proto__: null }
            const debug = () => this.getDebugPauseCallback()
            try {
                if (this.selectedSnippetId === 'modules' || this.files.length > 1) {
                    const project = linkProject(this.files, vmGlobalThis, record =>
                        getExecution(record.compiled.program, 0, vmGlobalThis, [bindings, record.environment],
                            undefined, [], debug, compile, hostRedirects.redirects))
                    this.sections = project.sections
                    this.execution = markRaw(project.cursor)
                    this.debugInfo = markRaw(project.entry.compiled.debugInfo!)
                } else {
                    const [program, info] = compile(this.files[0].code, { range: true })
                    this.debugInfo = markRaw(info)
                    this.sections = new Map([[program, { name: entryName, info }]])
                    this.execution = markRaw(getExecution(program, 0, vmGlobalThis, [bindings],
                        undefined, [], debug, compile, hostRedirects.redirects))
                }
            } catch (error) {
                this.printError(error)
                this.mobileBottomTab = 'output'
                return false
            }
            return true
        },
        async chainContinuousRuns() {
            while (this.continuousRun && this.state === 'idle') {
                if (!this.setupExecution()) break
                await this.runExecution()
            }
        },
        async run() {
            if (!this.setupExecution()) return
            await this.runExecution()
            await this.chainContinuousRuns()
        },
        clearRunAverage() {
            this.scoreHistory = []
        },
        runAndPause() {
            if (!this.setupExecution()) return
            if (this.execution) {
                this.advanceToNextVisibleUserCode(this.execution)
            }
            this.pause()
        },
        pause(debugPtr: number | null = null) {
            this.debugPausePtr = debugPtr ?? (this.execution ? this.getNextVisibleSourcePtr(this.execution) : null)
            this.state = 'paused'
            this.flushDebugHighlightSync()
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

            this.result += '> ' + text + '\n'
            const ex = this.execution
            if (!ex) {
                this.result += '(no VM)\n'
                return
            }

            let programData: number[]
            try {
                [programData] = compile(text, frameCompileOptions(ex[Fields.scopes]))
            } catch (err) {
                this.result += String(err) + '\n'
                return
            }

            try {
                const redirects = this.vmHostRedirects ?? new WeakMap<Function, Function>()
                const replScopes = [...ex[Fields.scopes]]
                const frame = ex[Fields.stack][ex[Fields.stack].length - 1]
                const variableEnvironmentScope = frame?.[Fields.variableEnvironment] ?? null
                const materializeReplScopes = () => {
                    for (const scope of replScopes) {
                        materializeScopeStaticBindings(scope)
                    }
                }
                materializeReplScopes()
                let result
                try {
                    result = run(
                        programData,
                        0,
                        vmGlobalThis,
                        replScopes,
                        undefined,
                        [],
                        compile,
                        redirects,
                        () => this.getDebugPauseCallback(),
                        variableEnvironmentScope
                    )
                } finally {
                    materializeReplScopes()
                    this.updateDebugStackContainer(ex)
                    this.refreshKey = Math.random()
                }
                this.result += result + '\n'
            } catch (err) {
                this.printError(err)
            }
        }
    },
    beforeUnmount() {
        this.releaseVmResources()
    },
})
</script>

<style scoped src="./arena.css"></style>
