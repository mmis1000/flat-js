<template>
    <div
        class="app"
        :class="{ running: state !== 'idle', 'debug-collapsed': debugPaneCollapsed }"
    >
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
                    <span class="wasm-badge">Rust WASM VM</span>
                    <nav class="app-links" aria-label="Project links">
                        <a href="./">JS VM</a>
                        <a href="https://github.com/mmis1000/flat-js" target="_blank" rel="noopener noreferrer">GitHub</a>
                    </nav>
                    <button
                        v-if="state !== 'idle'"
                        type="button"
                        class="debug-rail-toggle"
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
                :highlights="highlights"
                :breakpoints="currentFile.breakpoints"
                @toggle-breakpoint="toggleBreakpoint"
            />
        </div>
        <div class="area-game pane">
            <div class="pane-title game-pane-title">
                <span>Game</span>
                <div class="game-pane-controls">
                    <div class="game-view-toggle" role="group" aria-label="Game view">
                        <button
                            type="button"
                            :class="{ active: gameViewMode === 'follow3d' }"
                            @click="gameViewMode = 'follow3d'"
                        >3D</button>
                        <button
                            type="button"
                            :class="{ active: gameViewMode === 'map2d' }"
                            @click="gameViewMode = 'map2d'"
                        >Map</button>
                    </div>
                    <label class="game-speed-label">
                        Speed
                        <select v-model.number="gameSpeedMultiplier" class="game-speed-select">
                            <option :value="0.25">0.25×</option>
                            <option :value="0.5">0.5×</option>
                            <option :value="1">1×</option>
                            <option :value="2">2×</option>
                            <option :value="4">4×</option>
                            <option :value="8">8×</option>
                        </select>
                    </label>
                    <label class="game-stage-label">
                        Stage
                        <select v-model="stageMode" class="game-stage-select" :disabled="state !== 'idle'">
                            <option value="default">Default</option>
                            <option value="random">Random</option>
                            <option value="hardRandom">Hard random</option>
                        </select>
                    </label>
                    <label class="game-hitbox-label">
                        <input v-model="showHitboxes" type="checkbox">
                        Hitboxes
                    </label>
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
                placeholder="Eval in paused frame..."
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
import { entryName, sourceFile } from './module-project'
import { compile } from '../src'
import type { DebugInfo } from '../src/compiler'
import { getProgramFunctionSpans, getProgramSource } from '../src/compiler/shared'
import { createSimulationSession, Sim, SimulationRunner, StageMode, TICKS_PER_SECOND } from './game/sim'
import { CODE_SNIPPETS, CodeSnippet } from './game/code-snippets'
import { createTickWaiter } from './game/tick-waiter'
import {
    loadRustVmModule,
    RustDebugBinding,
    RustDebugFrame,
    RustDebugScope,
    RustVmSession,
    VM_STATUS,
} from './rust-vm-adapter'
import wasmUrl from '../lib/wasm-lab/core-rust-linear.wasm'

type State = 'play' | 'paused' | 'idle'

function emptyDebugInfo(): DebugInfo {
    return {
        sourceMap: [],
        internals: [],
        scopeDebugMap: new Map(),
        codeLength: 0,
    }
}

function sameSourceMapPos(
    a: [number, number, number, number] | undefined,
    b: [number, number, number, number] | undefined
): boolean {
    return a === b || (
        a !== undefined
        && b !== undefined
        && a[0] === b[0]
        && a[1] === b[1]
        && a[2] === b[2]
        && a[3] === b[3]
    )
}

const DEFAULT_DEMO_CODE = `// Rust WASM VM Demo — try setting a breakpoint or adding \`debugger;\`
function stepTurn(deg) {
    rotate(deg)
    move(60)
    shoot()
}

let turn = 0
print('Rust WASM VM ready!')
debugger
while (!won() && turn < 60) {
    const angle = (turn % 2 === 0) ? 25 : -15
    stepTurn(angle)
    turn++
}
print('Finished at turn ' + turn)
`

export default defineComponent({
    components: {
        Monaco,
        FileTabs,
        RustDebugger,
        GameCanvas,
    },
    setup() {
        return useWorkspace([sourceFile(entryName, DEFAULT_DEMO_CODE)])
    },
    data() {
        return {
            selectedSnippetId: 'rust-demo',
            result: '',
            replText: '',
            state: 'idle' as State,
            refreshKey: 0,
            debugInfo: emptyDebugInfo(),
            highlights: [] as [number, number, number, number][],
            debugFrames: [] as RustDebugFrame[],
            debugScopes: [] as RustDebugScope[],
            selectedFrameIndex: 0,
            debugPaneCollapsed: false,
            sim: null as Sim | null,
            simRunner: null as SimulationRunner | null,
            session: null as RustVmSession | null,
            wasmModule: null as WebAssembly.Module | null,
            gameSpeedMultiplier: 1,
            stageMode: 'default' as StageMode,
            gameViewMode: 'follow3d' as 'follow3d' | 'map2d',
            showHitboxes: false,
            highlightRafId: 0,
        }
    },
    computed: {
        snippetList(): CodeSnippet[] {
            return [
                { id: 'rust-demo', label: 'Rust WASM · Debugger starter', code: DEFAULT_DEMO_CODE },
                ...CODE_SNIPPETS,
            ]
        },
    },
    watch: {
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
            const s = this.snippetList.find(x => x.id === this.selectedSnippetId)
            this.replaceFiles([sourceFile(entryName, s ? s.code : DEFAULT_DEMO_CODE)])
        },
        toggleBreakpoint(lineNumber: number) {
            const points = new Set(this.currentFile.breakpoints)
            if (points.has(lineNumber)) points.delete(lineNumber)
            else points.add(lineNumber)
            this.currentFile.breakpoints = [...points].sort((a, b) => a - b)
        },
        getPosAtPc(pc: number): [number, number, number, number] | undefined {
            return this.debugInfo.sourceMap[pc]
        },
        isInternalAtPc(pc: number): boolean {
            return this.debugInfo.internals[pc] ?? true
        },
        getBreakpointLinesInPos(pos: [number, number, number, number] | undefined): number[] {
            if (!pos) return []
            return this.currentFile.breakpoints.filter(line => line > pos[0] && line <= pos[2] + 1)
        },
        loadObjectProps(refId: number): RustDebugBinding[] {
            return this.session ? this.session.getObjectProps(refId) : []
        },
        selectFrame(index: number) {
            this.selectedFrameIndex = index
            this.syncDebuggerPanels()
            this.revealHighlight()
        },
        revealHighlight() {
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
            const frames = session.getFrames()
            this.debugFrames = frames
            if (this.selectedFrameIndex >= frames.length) {
                this.selectedFrameIndex = 0
            }
            this.debugScopes = session.getScopes(this.selectedFrameIndex)
            const activeFrame = frames[this.selectedFrameIndex]
            const pc = activeFrame ? activeFrame.pc : session.getCurrentPc()
            let pos = this.getPosAtPc(pc)
            if ((!pos || this.isInternalAtPc(pc)) && activeFrame && !activeFrame.active) {
                for (let i = Math.min(pc, this.debugInfo.sourceMap.length - 1); i >= 0; i--) {
                    if (this.debugInfo.sourceMap[i] && !this.debugInfo.internals[i]) {
                        pos = this.debugInfo.sourceMap[i]
                        break
                    }
                }
            }
            if (pos) {
                const [r1, c1, r2, c2] = pos
                this.highlights = [[r1 + 1, c1 + 1, r2 + 1, c2 + 1]]
            } else {
                this.highlights = []
            }
            this.refreshKey = Math.random()
        },
        scheduleSync() {
            if (this.highlightRafId) return
            this.highlightRafId = requestAnimationFrame(() => {
                this.highlightRafId = 0
                if (!this.session || this.state === 'idle') return
                this.syncDebuggerPanels()
            })
        },
        cancelRaf() {
            if (this.highlightRafId) {
                cancelAnimationFrame(this.highlightRafId)
                this.highlightRafId = 0
            }
        },
        releaseVm() {
            this.cancelRaf()
            if (this.session) {
                this.session.dispose()
                this.session = null
            }
            this.debugFrames = []
            this.debugScopes = []
            this.highlights = []
            this.selectedFrameIndex = 0
        },
        async setupExecution(): Promise<boolean> {
            this.releaseVm()
            this.result = ''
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

                session.registerHostFunction('print', ctx => {
                    const parts: string[] = []
                    for (let i = 0; i < ctx.argc; i++) {
                        parts.push(ctx.argString(i))
                    }
                    this.result += parts.join(' ') + '\n'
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

                const [program, info] = compile(this.currentFile.code, { range: true })
                this.debugInfo = info
                const srcText = getProgramSource(program)
                const spans = getProgramFunctionSpans(program)
                const st = session.loadProgram(program, srcText, spans)
                if (st !== VM_STATUS.DONE) {
                    session.dispose()
                    this.result += 'Failed to load bytecode into Rust VM\n'
                    return false
                }
                this.session = session
                return true
            } catch (err) {
                this.result += `Error: ${err instanceof Error ? err.message : String(err)}\n`
                return false
            }
        },
        advanceToVisibleUserCode(): boolean {
            const session = this.session
            if (!session) return false
            let guard = 0
            while (guard++ < 200000) {
                const pc = session.getCurrentPc()
                if (this.getPosAtPc(pc) && !this.isInternalAtPc(pc)) return true
                const st = session.step(1)
                if (st === VM_STATUS.DONE || st === VM_STATUS.THROWN || st === VM_STATUS.ERROR) {
                    return false
                }
                if (st === VM_STATUS.DEBUGGER_PAUSE) {
                    return true
                }
            }
            return false
        },
        async run() {
            if (!(await this.setupExecution())) return
            await this.runLoop()
        },
        async runAndPause() {
            if (!(await this.setupExecution())) return
            this.advanceToVisibleUserCode()
            this.pause()
        },
        pause() {
            this.state = 'paused'
            this.selectedFrameIndex = 0
            this.syncDebuggerPanels()
            this.revealHighlight()
        },
        async resume() {
            await this.runLoop()
        },
        stop() {
            this.state = 'idle'
            this.releaseVm()
        },
        stepExecution(stepIn = false) {
            const session = this.session
            const sim = this.sim
            const runner = this.simRunner
            if (!session || !sim || !runner) return

            const startPc = session.getCurrentPc()
            const startPos = this.getPosAtPc(startPc)
            const startDepth = session.getFrameCount()
            let guard = 0
            let done = false

            while (guard++ < 200000) {
                if (sim.vmBarrierBlocksExecution()) {
                    runner.stepOneTick()
                    if (sim.view.won) {
                        done = true
                        break
                    }
                    continue
                }
                const st = session.step(1)
                if (st === VM_STATUS.DONE || st === VM_STATUS.ERROR) {
                    if (st === VM_STATUS.ERROR) {
                        this.result += `VM Error: ${session.formatVmError()}\n`
                    }
                    done = true
                    break
                }
                if (st === VM_STATUS.THROWN) {
                    this.result += `Uncaught: ${session.formatError()}\n`
                    done = true
                    break
                }
                if (st === VM_STATUS.DEBUGGER_PAUSE) {
                    break
                }
                const pc = session.getCurrentPc()
                const pos = this.getPosAtPc(pc)
                const depth = session.getFrameCount()
                const deeper = !stepIn && depth > startDepth
                if (!deeper && !this.isInternalAtPc(pc) && !sameSourceMapPos(pos, startPos)) {
                    break
                }
            }

            if (done) {
                this.state = 'idle'
                this.releaseVm()
            } else {
                this.selectedFrameIndex = 0
                this.syncDebuggerPanels()
                this.revealHighlight()
            }
        },
        async runLoop() {
            const session = this.session
            const sim = this.sim
            const runner = this.simRunner
            if (!session || !sim || !runner) {
                this.state = 'idle'
                return
            }

            const resumedFromPause = this.state === 'paused'
            this.state = 'play'
            let prevPos = this.getPosAtPc(session.getCurrentPc())
            const ignoredLines = new Set<number>(
                resumedFromPause ? this.getBreakpointLinesInPos(prevPos) : []
            )

            const TICK_MS = 1000 / TICKS_PER_SECOND
            const waitTick = createTickWaiter({
                scaledWaitMs: () => Math.max(4, TICK_MS / Math.max(0.1, Math.min(128, this.gameSpeedMultiplier))),
                minRealTimeoutMs: 4,
                forcedTimeoutMs: 0,
            })

            while (this.state === 'play') {
                await waitTick()
                if (this.state !== 'play') break
                runner.stepOneTick()
                if (sim.view.won) {
                    this.result += 'Victory!\n'
                    this.state = 'idle'
                    break
                }

                let guard = 0
                let hitBreakpoint = false
                let finished = false
                while (this.state === 'play' && !sim.vmBarrierBlocksExecution() && guard++ < 50000) {
                    const st = session.step(1)
                    if (st === VM_STATUS.DONE) {
                        finished = true
                        break
                    }
                    if (st === VM_STATUS.THROWN) {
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
                        hitBreakpoint = true
                        break
                    }
                    const pc = session.getCurrentPc()
                    if (!this.isInternalAtPc(pc)) {
                        const pos = this.getPosAtPc(pc)
                        if (!sameSourceMapPos(pos, prevPos)) {
                            const bpLines = this.getBreakpointLinesInPos(pos)
                            if (ignoredLines.size > 0 && !bpLines.some(l => ignoredLines.has(l))) {
                                ignoredLines.clear()
                            }
                            prevPos = pos
                            if (bpLines.some(l => !ignoredLines.has(l))) {
                                hitBreakpoint = true
                                break
                            }
                            this.scheduleSync()
                            break
                        }
                    }
                }
                if (finished) {
                    this.state = 'idle'
                    break
                }
                if (hitBreakpoint) {
                    this.pause()
                    break
                }
            }

            if (this.state === 'idle') {
                this.releaseVm()
            }
        },
        runRepl() {
            const text = this.replText.trim()
            if (!text) return
            this.replText = ''
            this.result += `> ${text}\n`
            const session = this.session
            if (!session) {
                this.result += '(no Rust VM)\n'
                return
            }
            let evalWords: number[]
            try {
                [evalWords] = compile(text, { evalMode: true })
            } catch (err) {
                this.result += `SyntaxError: ${err instanceof Error ? err.message : String(err)}\n`
                return
            }
            const res = session.evalInFrame(this.selectedFrameIndex, evalWords)
            if (res.ok) {
                this.result += `${res.value}\n`
            } else {
                this.result += `${res.error}\n`
            }
            this.syncDebuggerPanels()
        },
    },
    beforeUnmount() {
        this.releaseVm()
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
.area-debug { grid-area: debug; }
.area-code { grid-area: code; }
.area-game { grid-area: game; }
.area-output { grid-area: output; }
.pane {
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
    overflow: hidden;
    border: 1px solid #222;
}
.pane-content {
    flex: 1 1 auto;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
}
.area-debug .pane-content {
    overflow-y: auto;
}
.pane-title {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0.45em 0.8em;
    background: #111;
    border-bottom: 1px solid #222;
    font-size: 13px;
    gap: 0.5em;
    flex-wrap: wrap;
}
.code-title-group,
.code-toolbar,
.execution-controls,
.game-pane-controls {
    display: flex;
    align-items: center;
    gap: 0.5em;
    flex-wrap: wrap;
}
.wasm-badge {
    font-size: 11px;
    padding: 2px 7px;
    border-radius: 999px;
    background: rgba(214, 112, 52, 0.25);
    border: 1px solid rgba(235, 134, 72, 0.65);
    color: #ffd3b3;
    font-weight: 600;
}
.app-links a {
    color: #7cc4fa;
    text-decoration: none;
    margin-right: 0.5em;
}
.app-links a:hover { text-decoration: underline; }
.run-button,
.debug-rail-button,
.debug-rail-toggle,
.game-view-toggle button {
    background: #1e2a34;
    color: #e6f2fa;
    border: 1px solid #355166;
    border-radius: 4px;
    padding: 3px 9px;
    cursor: pointer;
    font: inherit;
}
.run-button:hover,
.game-view-toggle button.active {
    background: #2b475e;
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
    position: relative;
}
.result-pane {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 0.5em 0.8em;
    background: #0a0c10;
}
.output-header {
    font-size: 12px;
    opacity: 0.7;
    margin-bottom: 0.35em;
}
.result {
    font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
    font-size: 12px;
    white-space: pre-wrap;
    color: #d8edf8;
}
.repl {
    width: 100%;
    box-sizing: border-box;
    padding: 0.5em 0.8em;
    background: #11161c;
    color: #fff;
    border: 0;
    border-top: 1px solid #2c3e50;
    font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
    font-size: 12px;
}
.snippet-select,
.game-speed-select,
.game-stage-select {
    background: #1a1f26;
    color: #eee;
    border: 1px solid #333;
    border-radius: 4px;
    padding: 2px 6px;
}
</style>
