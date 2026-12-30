import type { Bytecode } from './bytecode';
/** What `eval` and `new Function` need from the place they are called from */
export interface EvalContext {
    /** As given by `vm_compile_flags` */
    flags: number;
    /** The private names in the source that the surrounding classes declare, with their `#` */
    privateNames: string[];
    /** As given by `vm_compile_body_start` */
    bodyStart?: number;
}
export interface Compiler {
    script(source: string, name: string): Bytecode | Promise<Bytecode>;
    module(source: string, url: string): Bytecode | Promise<Bytecode>;
    eval(source: string, context: EvalContext): Bytecode | Promise<Bytecode>;
}
/** Load the TypeScript compiler when the session first uses it. */
export declare const compiler: {
    script: (source: string, name: string) => Bytecode;
    eval: (source: string, { flags, privateNames, bodyStart }: EvalContext) => Bytecode;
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
