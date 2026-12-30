import type { DebugInfo } from '../src/compiler';
export type SourceFile = {
    name: string;
    code: string;
    breakpoints: number[];
};
export declare const sourceFile: (name: string, code?: string) => SourceFile;
export declare const entryName = "main.js";
export declare function resolveFile(specifier: string, referrer: string): string;
export type ProjectSection = {
    name: string;
    info: DebugInfo;
};
export type ProjectSections = Map<number[], ProjectSection>;
export declare function arenaExample(): SourceFile[];
export declare function snapshotExample(): SourceFile[];
export declare function timerExample(): SourceFile[];
