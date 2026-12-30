import type { CompiledModule } from '../compiler/module';
import type { CompileOptions, DebugInfo } from '../compiler';
/** Decode one result before the next call reuses the compiler's memory. */
export declare function readCompilation(data: Uint32Array, source: string, module?: (value: CompiledModule) => void): [number[], DebugInfo];
export declare function nativeCompile(module: WebAssembly.Module): (source: string, options?: CompileOptions, acceptModule?: (value: CompiledModule) => void) => [number[], DebugInfo];
export declare function nativeModule(module: WebAssembly.Module): (source: string, options?: {
    range?: boolean;
}) => CompiledModule;
/** Script and module compilation with debug metadata, sharing one WASM instance. */
export declare function nativeCompilerBindings(module: WebAssembly.Module): {
    compile: (source: string, options?: CompileOptions, acceptModule?: (value: CompiledModule) => void) => [number[], DebugInfo];
    compileModule: (source: string, options?: {
        range?: boolean;
    }) => CompiledModule;
};
/** Use a standalone compiler module in sessions that accept a custom compiler. */
export declare function createNativeCompiler(module: WebAssembly.Module): {
    script: (source: string, name: string) => import("./bytecode").Bytecode;
    eval: (source: string, { flags, privateNames, bodyStart }: import("./compiler").EvalContext) => import("./bytecode").Bytecode;
    module(source: string, url: string): {
        module: {
            requests: {
                specifier: string;
                type: string;
                deferred: boolean;
            }[];
            imports: [string, number, string | null][];
            exports: [string, string | [number, string | null]][];
            stars: number[];
            hasAwait: boolean;
            bodyOffset: number;
        };
        name: string;
        words: number[];
        source: string;
        spans: number[];
        lines: number[];
    };
};
/** Bind a compiler linked into a VM to that instance's memory. */
export declare function linkedCompiler(vm: import('./image').VmExports): {
    script: (source: string, name: string) => import("./bytecode").Bytecode;
    eval: (source: string, { flags, privateNames, bodyStart }: import("./compiler").EvalContext) => import("./bytecode").Bytecode;
    module(source: string, url: string): {
        module: {
            requests: {
                specifier: string;
                type: string;
                deferred: boolean;
            }[];
            imports: [string, number, string | null][];
            exports: [string, string | [number, string | null]][];
            stars: number[];
            hasAwait: boolean;
            bodyOffset: number;
        };
        name: string;
        words: number[];
        source: string;
        spans: number[];
        lines: number[];
    };
};
