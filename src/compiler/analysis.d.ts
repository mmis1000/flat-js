import * as ts from 'typescript';
import { VariableType } from './shared';
export type VariableDeclaration = {
    type: Exclude<VariableType, VariableType.Function>;
} | {
    type: VariableType.Function;
    node: ts.Node;
    /** Declared in a block: visible only there, and a conflict for a `var` of the same name. */
    lexical?: boolean;
};
export type VariableRoot = ts.SourceFile | ts.PropertyDeclaration | ts.ClassStaticBlockDeclaration | ts.FunctionDeclaration | ts.FunctionExpression | ts.MethodDeclaration | ts.ConstructorDeclaration | ts.AccessorDeclaration | ts.ArrowFunction;
export type ParentMap = Map<ts.Node, {
    key: string;
    node: ts.Node;
}>;
export type Scopes = Map<ts.Node, Map<string, VariableDeclaration>>;
export type ScopeChild = Map<ts.Node, Set<ts.Node>>;
export type Functions = Set<VariableRoot>;
declare function abort(msg: string): never;
export declare function findAncient(node: ts.Node, parentMap: ParentMap, predicate: (node: ts.Node) => boolean): ts.Node | undefined;
export declare function findAncient<T extends ts.Node = ts.Node>(node: ts.Node, parentMap: ParentMap, predicate: (node: ts.Node) => node is T): T | undefined;
export declare function markParent(node: ts.Node, parentMap: ParentMap): void;
export declare function isScopeRoot(node: ts.Node): node is VariableRoot;
export declare function extractVariable(node: ts.Identifier | ts.ObjectBindingPattern | ts.ArrayBindingPattern | ts.Node): ts.Identifier[];
export declare function isAsyncFunctionDeclaration(node: ts.FunctionDeclaration): boolean;
export declare function isNonAnnexBFunctionDeclaration(node: ts.FunctionDeclaration): boolean;
/** The block or switch body that a function declaration belongs to, if it is not at the top level of a function or script. */
export declare function getBlockFunctionScope(node: ts.FunctionDeclaration, parentMap: ParentMap): ts.Block | ts.CaseBlock | undefined;
/** The function declarations directly in a block or switch body, without those hidden by a later one of the same name. */
export declare function getBlockFunctions(node: ts.Block | ts.CaseBlock): ts.FunctionDeclaration[];
/** Sloppy code allows a function declaration as the body of an `if`. It has a block of its own. */
export declare function wrapIfFunctions(node: ts.Node): void;
export declare function hasParameterExpressions(node: ts.FunctionLikeDeclarationBase | VariableRoot): boolean;
export declare function getFunctionBodyScopeNode(node: ts.FunctionLikeDeclarationBase | VariableRoot): ts.Block | null;
export declare function isPrivateMember(member: ts.ClassElement): member is ts.ClassElement & {
    name: ts.PrivateIdentifier;
};
export declare function searchFunctionAndScope(node: ts.Node, parentMap: ParentMap, functions: Functions, scopes: Scopes): void;
export declare function resolveScopes(node: ts.Node, parentMap: ParentMap, functions: Functions, scopes: Scopes, withStrict?: boolean, anonymousDefault?: string, bindsOuterName?: boolean): Set<ts.FunctionDeclaration>;
export declare function linkScopes(node: ts.Node, parentMap: ParentMap, scopes: Scopes, scopeChild: ScopeChild): void;
export declare function collectEvalTaintedFunctions(node: ts.Node, parentMap: ParentMap, functions: Functions): Set<VariableRoot>;
export { abort };
