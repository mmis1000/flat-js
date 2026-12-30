import * as acorn from 'acorn';
import * as ts from 'typescript';
import { type GrammarOptions } from './grammar';
/** Validates a script and turns its HTML-like comments (Annex B.1.1) into line comments without moving any code. */
export declare function parseScript(source: string, goal: GrammarOptions): {
    source: string;
    tree: acorn.Program;
};
/**
 * CreateDynamicFunction: the parameters and the body of `(function anonymous(…\n) {\n…\n})` both have to be valid
 * without the other.
 */
export declare function checkDynamicFunction(source: string, bodyStart: number): void;
/**
 * Creates the TypeScript tree of a valid script. TypeScript misreads some names in sloppy code, such as `let` at the
 * end of a line, and an `in` in the head of a loop. It gets other names and parentheses there, which this then undoes.
 */
export declare function createScriptTree(source: string, tree: acorn.Program): ts.SourceFile;
