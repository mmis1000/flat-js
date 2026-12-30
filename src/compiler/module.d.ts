import { type DebugInfo } from './compile';
export declare function validateScript(source: string): void;
export type ModuleRequest = {
    specifier: string;
    attributes: Readonly<Record<string, string>>;
    phase: 'evaluation' | 'source' | 'defer';
};
export type ModuleReference = {
    request: ModuleRequest;
    /** null denotes the namespace, distinct from an export named '*'. */
    name: string | null;
};
export type CompiledModule = {
    source: string;
    program: number[];
    debugInfo?: DebugInfo;
    bodyOffset: number;
    requests: ModuleRequest[];
    imports: Map<string, ModuleReference>;
    exports: Map<string, string | ModuleReference>;
    stars: ModuleRequest[];
    hasAwait: boolean;
};
export declare function compileModule(source: string, debug?: {
    range?: boolean;
}): CompiledModule;
