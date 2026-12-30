import { ModuleLoader, type ModuleHost } from './modules';
import { snapshotModuleExecutions } from './runtime/serialization';
export type ModuleSnapshot = {
    version: 1;
    modules: {
        id: string;
        source: string;
        evaluated: boolean;
        dependencies: string[];
    }[];
    executions: ReturnType<typeof snapshotModuleExecutions>;
};
export declare function snapshotModules(loader: ModuleLoader): ModuleSnapshot;
export declare function restoreModules(snapshot: ModuleSnapshot, host: ModuleHost): ModuleLoader;
