import * as ts from 'typescript';
import type { CodegenContext } from '../context';
import type { Segment } from '../types';
/** `args` ends with the number of arguments. */
export declare function generateCall(callee: ts.Expression, args: Segment, flag: number, ctx: CodegenContext): Segment;
export declare function generateCallsAndAccess(node: ts.Node, flag: number, ctx: CodegenContext): Segment | undefined;
