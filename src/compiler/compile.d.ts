import { type ProgramScopeDebugMap } from './shared';
export type CompileOptions = {
    /** prints debug info to stdout */
    debug?: boolean;
    /** Internal entry for the validated Module goal. */
    moduleBody?: boolean;
    anonymousDefault?: string;
    skipRanges?: [number, number][];
    /** Source ranges parsed as if parenthesized. Node positions still refer to the original source. */
    groupRanges?: [number, number][];
    /** generate sourcemap */
    range?: boolean;
    /** Keep the names of variables that are found by position, for snapshots that refer to them */
    preserveRuntimeBindingNames?: boolean;
    /** generate with eval result op inserted */
    evalMode?: boolean;
    /** use EvalDeclarationInstantiation source-file entry semantics; internal runtime eval only */
    runtimeEval?: boolean;
    /** force strict-mode source semantics for direct eval / synthetic entry points */
    withStrict?: boolean;
    /** direct eval inherited a lexical NewTarget binding from its caller */
    allowDirectEvalNewTarget?: boolean;
    /** direct eval inherited a lexical super binding from its caller */
    allowDirectEvalSuperProperty?: boolean;
    /** direct eval runs in a derived constructor, or in an arrow function of one */
    allowDirectEvalSuperCall?: boolean;
    /** Direct eval inherits the private environment and class initialization context. */
    hasPrivateName?: (name: string) => boolean;
    inClassInitializer?: boolean;
    /** The source is a function made by `Function` or a relative, with its body from here on */
    dynamicBodyStart?: number;
};
export type DebugInfo = {
    sourceMap: [number, number, number, number][];
    internals: boolean[];
    scopeDebugMap: ProgramScopeDebugMap;
    /** Byte length of executable code (words before literal pool tail). */
    codeLength: number;
    moduleBodyOffset?: number;
    /** See `describeFunctions`. Only with `preserveRuntimeBindingNames` */
    functions?: string;
};
export declare function compile(src: string, { moduleBody, preserveRuntimeBindingNames, anonymousDefault, skipRanges, groupRanges, debug, range, evalMode, runtimeEval, withStrict, allowDirectEvalNewTarget, allowDirectEvalSuperProperty, allowDirectEvalSuperCall, hasPrivateName, inClassInitializer, dynamicBodyStart, }?: CompileOptions): [number[], DebugInfo];
