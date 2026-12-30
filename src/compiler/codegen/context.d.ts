import * as ts from 'typescript';
import { type Functions, type ParentMap, type Scopes, type VariableRoot } from '../analysis';
import type { Op, Segment, SegmentOptions, StaticAccess } from './types';
type IdentifierWriteOptions = {
    mode: 'initialize' | 'assign';
    freezeConst?: boolean;
    popResult?: boolean;
};
export type CodegenContext = {
    anonymousDefault?: string;
    root: VariableRoot;
    scopes: Scopes;
    parentMap: ParentMap;
    functions: Functions;
    withPos: boolean;
    withEval: boolean;
    withStrict: boolean;
    functionDeclarations: ts.FunctionDeclaration[];
    hoistedBlockFunctions: Set<ts.FunctionDeclaration>;
    nextOps: Map<ts.Node, Op>;
    continueOps: Map<ts.Node, Op>;
    generate(node: ts.Node, flag: number): Segment;
    generateRaw(node: ts.Node, flag: number): Segment;
    generateLeft(node: ts.Node, flag: number): Segment;
    extractQuote(node: ts.Node): ts.Node;
    generateStaticAccessOps(access: StaticAccess): Segment;
    generateIdentifierGet(node: ts.Identifier): Segment;
    generateIdentifierWrite(node: ts.Identifier, value: Segment, flag: number, options: IdentifierWriteOptions): Segment;
    tryResolveStaticAccess(node: ts.Node, name: string): StaticAccess | null;
    isStaticAccessUnchecked(access: StaticAccess): boolean;
    getVariableRuntimeName(scopeNode: ts.Node, name: string): string;
    /** Whether the name `undefined` can only be the global one here */
    isGlobalUndefined(node: ts.Identifier): boolean;
    /** Whether a call of a variable may get the object of a `with` statement as `this` */
    mayHaveWithObject(node: ts.Node): boolean;
    allocateInternalName(prefix?: string): string;
};
export declare function createCodegenContext(root: VariableRoot, scopes: Scopes, parentMap: ParentMap, functions: Functions, evalTaintedFunctions: Set<VariableRoot>, { anonymousDefault, withPos, withEval, withStrict, insideEval, preserveRuntimeBindingNames, hoistedBlockFunctions }?: SegmentOptions): CodegenContext;
export {};
