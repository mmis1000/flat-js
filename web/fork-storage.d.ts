import type { ParallelSnapshot } from '../src/embed/parallel';
import type { Expansion } from './components/rust-debugger-expansion';
import type { PaneState, PrivateImage } from './fork-pane';
export interface SavedPane {
    pid: number;
    parentPid: number | null;
    agent?: number;
    code: string;
    breakpoints: number[];
    state: PaneState;
    output: string;
    showDebug: boolean;
    debugExpansion: Expansion;
    selectedFrameIndex: number;
    pendingQuestion: {
        prompt: string;
        draft: string;
    } | null;
    snapshotKb: number | null;
}
export interface ForkView {
    preset: string;
    nextPid: number;
    panes: SavedPane[];
}
export type ForkMachines = {
    group: ParallelSnapshot;
} | {
    private: Map<number, PrivateImage>;
};
type Stored = ForkView & {
    version: number;
    time: number;
    checkpoint: number;
};
/** Check that the workers at the barrier still match the prompts and stops on screen. */
export declare function checkPanes(view: ForkView, machines?: ForkMachines): void;
/** One small view record and one potentially large machine image per tab. */
export declare class ForkStorage {
    private readonly db;
    private readonly tab;
    private checkpoint;
    private capturedAt;
    private constructor();
    static open(): Promise<ForkStorage>;
    load(): Promise<{
        saved: Stored;
        machines: ForkMachines | undefined;
        elapsed: any;
        compatible: boolean;
    } | undefined>;
    resumed(elapsed: number): void;
    /** Save just the elapsed time at page exit, excluding time away and the next worker startup. */
    leave(): void;
    /** undefined keeps the last image for text edits. null retires it on reset. */
    save(view: ForkView, machines?: ForkMachines | null, capturedAt?: number): Promise<void>;
}
export {};
