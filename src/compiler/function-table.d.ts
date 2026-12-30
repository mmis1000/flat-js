/** Names for the functions of the built-ins, so that snapshots can refer to them in other builds. */
import * as ts from 'typescript';
import type { Functions, ParentMap, Scopes } from './analysis';
export interface FunctionPlace {
    node: ts.Node;
    /** Offsets of the function and of its body */
    entry: number;
    body: number;
}
/**
 * Two lists of lines with fields that are separated by tabs, and an empty line between them. A scope has the line number of
 * the scope around it, or -1, and the names of its variables in the order of
 * their slots, or `?` if it is one that the compiler makes. A function has its offsets, the line number of the
 * function around it, or -1, the one of the scope it is made in, or -1, and its label.
 *
 * A label is unique among the functions within the same one. If the source has no unique name, it contains a hash of
 * the text of the function. Then it only stands for a function that did not change, and so do those within it.
 * So functions around others should have a name.
 */
export declare function describeFunctions(places: FunctionPlace[], scopes: Scopes, parentMap: ParentMap, functions: Functions): string;
