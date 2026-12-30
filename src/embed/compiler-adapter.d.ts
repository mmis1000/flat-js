import type { compile as Compile } from '../compiler';
import type { compileModule as CompileModule } from '../compiler/module';
import type { Bytecode } from './bytecode';
export declare function adaptCompiler(compile: typeof Compile, compileModuleSource: typeof CompileModule): {
    script: (source: string, name: string) => Bytecode;
    eval: (source: string, { flags, privateNames, bodyStart }: import("./compiler").EvalContext) => Bytecode;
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
