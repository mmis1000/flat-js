import type { DebugInfo } from '../src/compiler';
import type { Sim, SimView } from './game/sim';
import { RustVmSession } from './rust-vm-adapter';
export type ReplayOutputEvent = {
    kind: 'append';
    text: string;
} | {
    kind: 'clear';
};
export interface ReplayVmCheckpoint {
    tick: number;
    step: number;
    memByteLength: number;
    prevMemByteLength: number;
    /** Interleaved [wordIndex, xorValue, ...] transforming checkpoint i-1 <-> checkpoint i. */
    xorDelta: Uint32Array;
}
export interface ReplayTimelineFrame {
    tick: number;
    step: number;
    vmCheckpointIndex: number;
    stepsAfterCheckpoint: number;
    simView: SimView;
    outputIndex: number;
}
export interface RustReplayTrace {
    baseMem: Uint32Array;
    checkpoints: ReplayVmCheckpoint[];
    frames: ReplayTimelineFrame[];
    outputEvents: ReplayOutputEvent[];
    totalTicks: number;
    totalSteps: number;
    totalDeltaBytes: number;
    progMap: Map<number, {
        name: string;
        info: DebugInfo;
    }>;
}
export declare class RustReplayRecorder {
    private baseMem;
    private prevMem;
    private readonly checkpoints;
    private readonly frames;
    private readonly outputEvents;
    private totalDeltaBytes;
    private lastSampledTick;
    private readonly tickSampleInterval;
    constructor(tickSampleInterval?: number);
    recordInitial(memBuf: ArrayBuffer, simView: SimView): void;
    recordOutput(event: ReplayOutputEvent): void;
    recordCheckpoint(memBuf: ArrayBuffer, tick: number, totalSteps: number, simView: SimView): void;
    recordTick(tick: number, totalSteps: number, simView: SimView, force?: boolean): void;
    finish(memBuf: ArrayBuffer, tick: number, totalSteps: number, simView: SimView, progMap: Map<number, {
        name: string;
        info: DebugInfo;
    }>): RustReplayTrace | null;
}
export declare class RustReplayPlayer {
    readonly trace: RustReplayTrace;
    readonly session: RustVmSession;
    private shadowMem;
    private currentCheckpointIndex;
    private currentSimView;
    private readonly simProxy;
    constructor(wasmModule: WebAssembly.Module, trace: RustReplayTrace);
    get frameCount(): number;
    get totalBytes(): number;
    get sim(): Sim;
    getFrame(frameIndex: number): ReplayTimelineFrame;
    seekToFrame(frameIndex: number): ReplayTimelineFrame;
    getOutputAt(frameIndex: number): string;
    dispose(): void;
    private materializeCheckpoint;
}
