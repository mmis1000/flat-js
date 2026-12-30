import * as ts from 'typescript';
import type { CodegenContext } from '../context';
import type { Segment } from '../types';
export declare function getExpectedArgumentCount(node: ts.SignatureDeclarationBase): number;
export declare function generateFunctionDefinitionWithStackName(node: ts.FunctionLikeDeclarationBase): Segment;
export declare function generateFunctionDefinition(node: ts.ArrowFunction | ts.FunctionExpression, name: string): Segment;
/** Creates the functions declared directly in a block when the block is entered. */
export declare function generateBlockFunctions(node: ts.Block | ts.CaseBlock): Segment;
export declare function generateFunctions(node: ts.Node, _flag: number, ctx: CodegenContext): Segment | undefined;
