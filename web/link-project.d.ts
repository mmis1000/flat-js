import { type ModuleRecord } from '../src/modules';
import type { Execution } from '../src/runtime/shared';
import { type ProjectSections, type SourceFile } from './module-project';
export declare function linkProject(files: SourceFile[], globalThis: object, createExecution: (record: ModuleRecord) => Execution): {
    loader: import("../src").ModuleLoader;
    entry: ModuleRecord;
    order: ModuleRecord[];
    sections: ProjectSections;
    cursor: Execution;
    readonly atEntry: boolean;
    readonly index: number;
    restoreIndex(next: number): void;
};
export type LinkedProject = ReturnType<typeof linkProject>;
