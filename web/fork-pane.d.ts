import type { DebugInfo } from '../src/compiler';
import { type ParallelAgent } from '../src/embed/parallel';
import { type RustModules } from './rust-host';
import { type RustDebugBinding, type RustDebugScope } from './rust-vm-adapter';
import { type ListedFrame } from './rust-debug-frames';
import type { SourceFile } from './module-project';
export type PaneState = 'idle' | 'running' | 'waiting' | 'blocked' | 'paused' | 'done' | 'error';
type Range = [number, number, number, number];
type Step = {
    location: number;
    depth: number;
};
type PaneProgram = {
    prog: number;
    info: DebugInfo;
    prompt?: string;
    stepping?: Step;
    draining: boolean;
};
export type ForkImage = PaneProgram & {
    bytes: Uint8Array;
};
export type PaneCheckpoint = PaneProgram & {
    state: 'waiting' | 'blocked' | 'paused' | 'done';
    sourceStop: boolean;
    skipStop: boolean;
    waitClock: number;
};
export type PrivateImage = {
    bytes: Uint8Array;
    host: PaneCheckpoint;
};
type Start = RustModules & {
    type: 'start';
    parallel?: ParallelAgent;
    file: SourceFile;
    paused: boolean;
    image?: ForkImage;
    restore?: {
        local?: PrivateImage;
        frame: number;
        elapsed: number;
    };
};
export type PaneCommand = Start | {
    type: 'forked';
    pid: number;
} | {
    type: 'answer';
    answer: string;
} | {
    type: 'step';
    into: boolean;
} | {
    type: 'breakpoints';
    lines: number[];
} | {
    type: 'frame';
    index: number;
} | {
    type: 'inspect';
    ref: number;
    revision: number;
} | {
    type: 'pause' | 'resume' | 'clone' | 'close';
};
export type PaneEvent = {
    type: 'ready' | 'closed';
} | {
    type: 'output' | 'error';
    text: string;
} | {
    type: 'fork';
    image: ForkImage;
} | {
    type: 'state';
    state: PaneState;
    prompt?: string;
} | {
    type: 'props';
    ref: number;
    revision: number;
    bindings: RustDebugBinding[];
} | {
    type: 'debug';
    frames: ListedFrame[];
    scopes: RustDebugScope[];
    selected: number;
    highlight?: Range;
};
/** One driver for dedicated workers and the ordinary in-page fallback. */
export declare class ForkPane {
    private readonly send;
    private session;
    private runtime?;
    private module;
    private file;
    private prog;
    private info;
    private state;
    private prompt?;
    private stepping?;
    private draining;
    private watching;
    private skipStop;
    private sourceStop;
    private forking;
    private closed;
    private scheduled?;
    private output;
    private lastDebug;
    private sliceEnd;
    constructor(send: (event: PaneEvent) => void);
    dispatch(command: PaneCommand): void;
    private start;
    private installStops;
    private position;
    private debug;
    private update;
    private run;
    private schedule;
    private tick;
    private program;
    private checkpoint;
    snapshotPrivate(): PrivateImage;
    private fork;
    private park;
    private drainWaits;
    private fail;
    private close;
}
export {};
