import { type Execution } from '../src/runtime/shared';
import { type VmAsyncSession, type HostCapabilityRegistry } from '../src/serialization';
import { type SourceFile } from './module-project';
type Options = {
    globalThis: object;
    bindings: Record<string, unknown>;
    registry: HostCapabilityRegistry;
    redirects: WeakMap<Function, Function>;
    pause: (ptr?: number) => void;
    async: boolean;
};
export declare function createSnapshotProject(files: SourceFile[], options: Options): {
    project: {
        loader: import("../src").ModuleLoader;
        entry: import("../src/modules").ModuleRecord;
        order: import("../src/modules").ModuleRecord[];
        sections: import("./module-project").ProjectSections;
        cursor: Execution;
        readonly atEntry: boolean;
        readonly index: number;
        restoreIndex(next: number): void;
    };
    registry: HostCapabilityRegistry;
    prepareSnapshot: () => Execution;
    restore: (entry: Execution, scheduler?: VmAsyncSession) => void;
    readonly session: VmAsyncSession | undefined;
};
export type SnapshotProject = ReturnType<typeof createSnapshotProject>;
export declare function packProject(text: string, files: SourceFile[]): string;
export declare function unpackProject(text: string): {
    files?: SourceFile[];
    text: string;
};
export {};
