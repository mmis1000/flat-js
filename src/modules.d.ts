import { compile } from './compiler';
import { compileModule, type CompiledModule, type ModuleRequest } from './compiler/module';
import { type ScopeWithInternals, type Execution } from './runtime/shared';
export { compileModule, type CompiledModule, type ModuleRequest };
export type ModuleNamespace = Readonly<Record<string, any>>;
export type ModuleHost = {
    /** Supply both front ends for imports, scripts, and runtime evaluation. */
    compiler?: {
        compile: typeof compile;
        compileModule: typeof compileModule;
    };
    globalThis?: object;
    resolve?: (specifier: string, referrer: string, request: ModuleRequest) => string;
    load: (id: string, request?: ModuleRequest) => string | CompiledModule | {
        default: unknown;
    };
    /** Supply debugger hooks or a VM scheduler before module instantiation. */
    createExecution?: (record: ModuleRecord) => Execution;
    initializeImportMeta?: (meta: Record<string, unknown>, id: string) => void;
};
type Binding = {
    record: ModuleRecord;
    name: string | null;
    deferred?: boolean;
};
declare const ambiguous: unique symbol;
type Resolution = Binding | typeof ambiguous | undefined;
export declare class ModuleRecord {
    readonly id: string;
    readonly compiled: CompiledModule;
    synthetic?: {
        default: unknown;
    };
    readonly dependencies: Map<ModuleRequest, ModuleRecord>;
    environment: Record<string, unknown>;
    meta: any;
    namespace: ModuleNamespace;
    deferredNamespace: ModuleNamespace;
    scope: ScopeWithInternals;
    execution: Execution;
    status: 'new' | 'linked' | 'evaluating' | 'evaluated' | 'failed';
    evaluation?: Promise<void>;
    error?: unknown;
    cycleRoot?: ModuleRecord;
    constructor(id: string, compiled: CompiledModule);
    exportedNames(seen?: Set<ModuleRecord>): Set<string>;
    resolve(name: string, seen?: Map<ModuleRecord, Set<string>>): Resolution;
    private requireBinding;
    instantiate(loader: ModuleLoader, restoring?: boolean): void;
    execute(loader: ModuleLoader): void | Promise<void>;
}
export declare class ModuleLoader {
    readonly host: ModuleHost;
    readonly records: Map<string, ModuleRecord>;
    readonly globalThis: object;
    private readonly intrinsics;
    constructor(host: ModuleHost);
    private resolvePromise;
    resume(value: unknown, ok: (value: unknown) => void | Promise<void>, fail: (error: unknown) => void | Promise<void>): Promise<void>;
    private resolve;
    private load;
    link(id: string, request?: ModuleRequest): ModuleRecord;
    private asyncDependencies;
    private eagerDependencies;
    evaluateSync(record: ModuleRecord): void;
    private evaluate;
    import(id: string, request?: ModuleRequest): Promise<ModuleNamespace>;
    installImports(env: Record<string, unknown>, referrer: string): void;
    private dynamicImport;
    compileScript(source: string): number[];
    runScript(source: string | number[], id: string): any;
}
export declare const createModuleLoader: (host: ModuleHost) => ModuleLoader;
