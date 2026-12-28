import type { DebugInfo } from '../src/compiler'
import type { Sim, SimView } from './game/sim'
import { RustVmSession } from './rust-vm-adapter'

export type ReplayOutputEvent =
    | { kind: 'append'; text: string }
    | { kind: 'clear' }

export interface ReplayVmCheckpoint {
    tick: number
    step: number
    memByteLength: number
    prevMemByteLength: number
    /** Interleaved [wordIndex, xorValue, ...] transforming checkpoint i-1 <-> checkpoint i. */
    xorDelta: Uint32Array
}

export interface ReplayTimelineFrame {
    tick: number
    step: number
    vmCheckpointIndex: number
    stepsAfterCheckpoint: number
    simView: SimView
    outputIndex: number
}

export interface RustReplayTrace {
    baseMem: Uint32Array
    checkpoints: ReplayVmCheckpoint[]
    frames: ReplayTimelineFrame[]
    outputEvents: ReplayOutputEvent[]
    totalTicks: number
    totalSteps: number
    totalDeltaBytes: number
    progMap: Map<number, { name: string; info: DebugInfo }>
}

const DEFAULT_TICK_SAMPLE_INTERVAL = 60

function computeSparseXorDelta(prev: Uint32Array, curr: Uint32Array): Uint32Array {
    const prevLen = prev.length
    const currLen = curr.length
    const maxLen = Math.max(prevLen, currLen)

    // Pass 1: count changed u32 words so we allocate the exact typed array once.
    let changed = 0
    for (let i = 0; i < maxLen; i++) {
        const pv = i < prevLen ? prev[i] : 0
        const cv = i < currLen ? curr[i] : 0
        if (pv !== cv) changed++
    }

    const out = new Uint32Array(changed * 2)
    let pos = 0
    for (let i = 0; i < maxLen; i++) {
        const pv = i < prevLen ? prev[i] : 0
        const cv = i < currLen ? curr[i] : 0
        if (pv !== cv) {
            out[pos++] = i
            out[pos++] = (pv ^ cv) >>> 0
        }
    }
    return out
}

function applySparseXorDelta(buf: Uint32Array, delta: Uint32Array): void {
    for (let i = 0; i < delta.length; i += 2) {
        const idx = delta[i]
        buf[idx] = (buf[idx] ^ delta[i + 1]) >>> 0
    }
}

function growUint32(buf: Uint32Array, targetWords: number): Uint32Array {
    if (buf.length >= targetWords) return buf
    const next = new Uint32Array(targetWords)
    next.set(buf)
    return next
}

function growWasmMemory(memory: WebAssembly.Memory, targetBytes: number): void {
    const missing = targetBytes - memory.buffer.byteLength
    if (missing > 0) {
        memory.grow(Math.ceil(missing / 65536))
    }
}

export class RustReplayRecorder {
    private baseMem: Uint32Array | null = null
    private prevMem: Uint32Array | null = null
    private readonly checkpoints: ReplayVmCheckpoint[] = []
    private readonly frames: ReplayTimelineFrame[] = []
    private readonly outputEvents: ReplayOutputEvent[] = []
    private totalDeltaBytes = 0
    private lastSampledTick = -Infinity
    private readonly tickSampleInterval: number

    constructor(tickSampleInterval = DEFAULT_TICK_SAMPLE_INTERVAL) {
        this.tickSampleInterval = tickSampleInterval
    }

    recordInitial(memBuf: ArrayBuffer, simView: SimView): void {
        const curr = new Uint32Array(memBuf).slice()
        this.baseMem = curr
        this.prevMem = curr.slice()
        this.checkpoints.push({
            tick: simView.tick,
            step: 0,
            memByteLength: curr.byteLength,
            prevMemByteLength: curr.byteLength,
            xorDelta: new Uint32Array(0),
        })
        this.frames.push({
            tick: simView.tick,
            step: 0,
            vmCheckpointIndex: 0,
            stepsAfterCheckpoint: 0,
            simView,
            outputIndex: this.outputEvents.length,
        })
        this.lastSampledTick = simView.tick
    }

    recordOutput(event: ReplayOutputEvent): void {
        this.outputEvents.push(event)
    }

    recordCheckpoint(memBuf: ArrayBuffer, tick: number, totalSteps: number, simView: SimView): void {
        if (!this.prevMem) {
            this.recordInitial(memBuf, simView)
            return
        }
        const curr = new Uint32Array(memBuf)
        const prev = this.prevMem
        const xorDelta = computeSparseXorDelta(prev, curr)
        this.totalDeltaBytes += xorDelta.byteLength

        const ckptIndex = this.checkpoints.length
        this.checkpoints.push({
            tick,
            step: totalSteps,
            memByteLength: curr.byteLength,
            prevMemByteLength: prev.byteLength,
            xorDelta,
        })

        if (prev.length === curr.length) {
            prev.set(curr)
        } else {
            this.prevMem = curr.slice()
        }

        // Replace frame if same tick & step, otherwise append so scrubber stays monotonic.
        const last = this.frames[this.frames.length - 1]
        const frame: ReplayTimelineFrame = {
            tick,
            step: totalSteps,
            vmCheckpointIndex: ckptIndex,
            stepsAfterCheckpoint: 0,
            simView,
            outputIndex: this.outputEvents.length,
        }
        if (last && last.tick === tick && last.step === totalSteps) {
            this.frames[this.frames.length - 1] = frame
        } else {
            this.frames.push(frame)
        }
        this.lastSampledTick = tick
    }

    recordTick(tick: number, totalSteps: number, simView: SimView, force = false): void {
        if (this.checkpoints.length === 0) return
        if (!force && !simView.won && tick - this.lastSampledTick < this.tickSampleInterval) {
            return
        }
        const ckptIndex = this.checkpoints.length - 1
        const ckpt = this.checkpoints[ckptIndex]
        const stepsAfter = Math.max(0, totalSteps - ckpt.step)
        const last = this.frames[this.frames.length - 1]
        if (last && last.tick === tick && last.step === totalSteps && last.vmCheckpointIndex === ckptIndex) {
            last.simView = simView
            last.outputIndex = this.outputEvents.length
            return
        }
        this.frames.push({
            tick,
            step: totalSteps,
            vmCheckpointIndex: ckptIndex,
            stepsAfterCheckpoint: stepsAfter,
            simView,
            outputIndex: this.outputEvents.length,
        })
        this.lastSampledTick = tick
    }

    finish(
        memBuf: ArrayBuffer,
        tick: number,
        totalSteps: number,
        simView: SimView,
        progMap: Map<number, { name: string; info: DebugInfo }>,
    ): RustReplayTrace | null {
        if (!this.baseMem) return null
        this.recordCheckpoint(memBuf, tick, totalSteps, simView)
        // Release the recording shadow buffer now that the trace is complete.
        this.prevMem = null
        return {
            baseMem: this.baseMem,
            checkpoints: this.checkpoints,
            frames: this.frames,
            outputEvents: this.outputEvents,
            totalTicks: tick,
            totalSteps,
            totalDeltaBytes: this.totalDeltaBytes,
            progMap: new Map(progMap),
        }
    }
}

export class RustReplayPlayer {
    readonly trace: RustReplayTrace
    readonly session: RustVmSession
    private shadowMem: Uint32Array
    private currentCheckpointIndex = 0
    private currentSimView: SimView
    private readonly simProxy: Sim

    constructor(wasmModule: WebAssembly.Module, trace: RustReplayTrace) {
        this.trace = trace
        this.session = new RustVmSession(wasmModule)
        this.shadowMem = trace.baseMem.slice()
        this.currentCheckpointIndex = 0
        this.currentSimView = trace.frames[0].simView

        const self = this
        this.simProxy = {
            get view() {
                return self.currentSimView
            },
            beginMove() {},
            beginRotateRadians() {},
            beginShoot() {},
            armScanBarrier() {},
            deliverScanResult() {},
            armLastMoveDistanceBarrier() {},
            deliverLastMoveDistanceResult() {},
            vmBarrierBlocksExecution: () => false,
        }
    }

    get frameCount(): number {
        return this.trace.frames.length
    }

    get totalBytes(): number {
        return this.trace.baseMem.byteLength + this.trace.totalDeltaBytes
    }

    get sim(): Sim {
        return this.simProxy
    }

    getFrame(frameIndex: number): ReplayTimelineFrame {
        const clamped = Math.max(0, Math.min(this.trace.frames.length - 1, frameIndex))
        return this.trace.frames[clamped]
    }

    seekToFrame(frameIndex: number): ReplayTimelineFrame {
        const frame = this.getFrame(frameIndex)
        this.currentSimView = frame.simView
        this.materializeCheckpoint(frame.vmCheckpointIndex)

        const targetMemBytes = this.trace.checkpoints[frame.vmCheckpointIndex].memByteLength
        const wasmMem = this.session.exp.memory
        growWasmMemory(wasmMem, targetMemBytes)
        const targetWords = targetMemBytes >>> 2
        const liveU32 = new Uint32Array(wasmMem.buffer)
        liveU32.set(this.shadowMem.subarray(0, targetWords), 0)
        if (liveU32.length > targetWords) {
            liveU32.fill(0, targetWords)
        }

        if (frame.stepsAfterCheckpoint > 0) {
            this.session.exp.vm_step(this.session.handle, frame.stepsAfterCheckpoint)
        }
        return frame
    }

    getOutputAt(frameIndex: number): string {
        const frame = this.getFrame(frameIndex)
        const end = Math.min(frame.outputIndex, this.trace.outputEvents.length)
        let start = 0
        for (let i = end - 1; i >= 0; i--) {
            if (this.trace.outputEvents[i].kind === 'clear') {
                start = i + 1
                break
            }
        }
        let out = ''
        for (let i = start; i < end; i++) {
            const ev = this.trace.outputEvents[i]
            if (ev.kind === 'append') out += ev.text
        }
        return out
    }

    dispose(): void {
        this.session.dispose()
    }

    private materializeCheckpoint(targetIndex: number): void {
        const checkpoints = this.trace.checkpoints
        while (this.currentCheckpointIndex < targetIndex) {
            const next = checkpoints[this.currentCheckpointIndex + 1]
            const neededWords = Math.max(next.memByteLength, next.prevMemByteLength) >>> 2
            this.shadowMem = growUint32(this.shadowMem, neededWords)
            applySparseXorDelta(this.shadowMem, next.xorDelta)
            this.currentCheckpointIndex++
        }
        while (this.currentCheckpointIndex > targetIndex) {
            const curr = checkpoints[this.currentCheckpointIndex]
            const neededWords = Math.max(curr.memByteLength, curr.prevMemByteLength) >>> 2
            this.shadowMem = growUint32(this.shadowMem, neededWords)
            applySparseXorDelta(this.shadowMem, curr.xorDelta)
            this.currentCheckpointIndex--
        }
    }
}
