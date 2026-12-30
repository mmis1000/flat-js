import * as ts from 'typescript';
import type { Segment } from './types';
export declare function hasResources(node: ts.Node): boolean;
export declare function registerResource(list: ts.VariableDeclarationList): Segment;
export declare function resourceScope(flag: number, generate: (inner: number) => Segment): Segment;
/** Closes the iterator of the innermost loop. A throw completion hides errors from closing. */
export declare function closeIterator(loop: ts.ForOfStatement, throwing?: boolean): Segment;
/** One iteration of a `for...of` body. Jumps out of the loop close the iterator themselves. */
export declare function forOfIteration(loop: ts.ForOfStatement, flag: number, generate: (inner: number) => Segment): Segment;
