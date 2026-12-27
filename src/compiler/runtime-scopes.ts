/** Which scopes exist when the code runs. */
import * as ts from 'typescript'

import { extractVariable, getFunctionBodyScopeNode, hasParameterExpressions, type Functions, type ParentMap, type Scopes, type VariableRoot } from './analysis'

export interface RuntimeScopes {
    /** Whether code in the node runs in a scope of its own, which has the variables that `Scopes` lists */
    isScope(node: ts.Node): boolean
    /** How many scopes without listed variables there are around that one, or instead of it */
    countHidden(node: ts.Node): number
    /** Where the code of a node runs, if not in the node around it */
    evaluatedIn(node: ts.Node): ts.Node | undefined
}

export function findRuntimeScopes(scopes: Scopes, parentMap: ParentMap, functions: Functions): RuntimeScopes {
    const isFunctionBodyScope = (node: ts.Node) => {
        if (!ts.isBlock(node)) return false
        const pair = parentMap.get(node)
        return pair != null && pair.key === 'body' && ts.isFunctionLike(pair.node) && 'body' in pair.node
            && getFunctionBodyScopeNode(pair.node as ts.FunctionLikeDeclarationBase) === node
    }
    return {
        isScope: node => functions.has(node as VariableRoot) || isFunctionBodyScope(node) || (scopes.get(node)?.size ?? 0) > 0,

        countHidden(node) {
            let count = 0
            if (!ts.isSourceFile(node) && functions.has(node as VariableRoot) && hasParameterExpressions(node as VariableRoot)) count++
            if (ts.isSwitchStatement(node)) count++
            if (ts.isCatchClause(node) && node.variableDeclaration != null) {
                count++
                // A pattern has a scope for its variables within the one for the thrown value
                const { name } = node.variableDeclaration
                if (!ts.isIdentifier(name) && extractVariable(name).length > 0) count++
            }
            // The body of such an arrow function runs in a scope of its own
            const parent = parentMap.get(node)?.node
            if (parent != null && ts.isArrowFunction(parent) && parent.body === node && !ts.isBlock(node) && hasParameterExpressions(parent)) count++
            return count
        },

        evaluatedIn(node) {
            const parent = parentMap.get(node)?.node
            const isOutside = (ts.isComputedPropertyName(node) || ts.isDecorator(node)) && parent
                && (ts.isPropertyDeclaration(parent) || ts.isFunctionLike(parent))
            return isOutside ? parentMap.get(parent)?.node : undefined
        },
    }
}

/** The names of the variables of a scope, in the order of their slots */
export const slotNames = (scopes: Scopes, node: ts.Node): string[] => [...(scopes.get(node)?.keys() ?? [])].reverse()
