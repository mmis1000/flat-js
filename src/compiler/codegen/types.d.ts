import * as ts from 'typescript';
import { OpCode, VariableType } from '../shared';
export type Op<Code extends OpCode = OpCode> = {
    op: Code;
    /** A length of 0 prevent emit of opcode itself */
    length: number;
    preData: any[];
    data: number[];
    offset: number;
    internal: boolean;
    scopeDebugNames?: string[];
    source?: {
        start: number;
        end: number;
    };
    classNode?: ts.ClassLikeDeclaration;
    classCtor?: ts.ConstructorDeclaration;
};
export type Segment = Op[];
export type SegmentOptions = {
    anonymousDefault?: string;
    withPos?: boolean;
    withEval?: boolean;
    withRuntimeEval?: boolean;
    withStrict?: boolean;
    /** Whether this is an eval, or a function in one */
    insideEval?: boolean;
    preserveRuntimeBindingNames?: boolean;
    /** Functions in blocks that also set a variable of the function or script around them. */
    hoistedBlockFunctions?: Set<ts.FunctionDeclaration>;
};
export type StaticAccess = {
    depth: number;
    index: number;
    type: VariableType;
};
export type CodegenHandler = (node: ts.Node, flag: number, ctx: import('./context').CodegenContext) => Segment | undefined;
