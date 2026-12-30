import type { DebugInfo } from '../src/compiler';
import type { SourceFile } from './module-project';
type Positions = Pick<DebugInfo, 'sourceMap' | 'internals'>;
interface Section {
    name: string;
    info: Positions;
}
/**
 * Tells whether an instruction has a breakpoint. The breakpoint of a line is its first instruction, or the one of the next line that
 * has any. So it stops when execution arrives at the line, and not when a call that the line made returns into the middle of it.
 */
export declare class Breakpoints {
    private readonly starts;
    private readonly active;
    has(files: SourceFile[], section: Section | undefined, pc: number): boolean;
    positions(files: SourceFile[], section: Section | undefined): ReadonlySet<number> | undefined;
}
export declare const BREAKPOINT = 2147483648;
type Range = [number, number, number, number];
/** Equal ranges in the same program share an ID, even at nonadjacent PCs.
 * Zero hides an instruction. The breakpoint bit is independent of the range. */
export declare class SourceStops {
    private readonly programs;
    private readonly breakpoints;
    private nextId;
    reset(): void;
    forget(program: number): void;
    location(program: number, range: Range | undefined): number;
    update(files: SourceFile[], programs: ReadonlyMap<number, Section>, upload: (id: number, words: Uint32Array) => void): void;
}
export {};
