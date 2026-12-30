/** Which scopes exist when the code runs. */
import * as ts from 'typescript';
import { type Functions, type ParentMap, type Scopes } from './analysis';
export interface RuntimeScopes {
    /** Whether code in the node runs in a scope of its own, which has the variables that `Scopes` lists */
    isScope(node: ts.Node): boolean;
    /** How many scopes without listed variables there are around that one, or instead of it */
    countHidden(node: ts.Node): number;
    /** Where the code of a node runs, if not in the node around it */
    evaluatedIn(node: ts.Node): ts.Node | undefined;
}
export declare function findRuntimeScopes(scopes: Scopes, parentMap: ParentMap, functions: Functions): RuntimeScopes;
/** The names of the variables of a scope, in the order of their slots */
export declare const slotNames: (scopes: Scopes, node: ts.Node) => string[];
