import * as ts from 'typescript'

import { SpecialVariable, VariableType } from './shared'

export type VariableDeclaration = {
    type: Exclude<VariableType, VariableType.Function>
} | {
    type: VariableType.Function
    node: ts.Node
}

export type VariableRoot = ts.SourceFile |
    ts.PropertyDeclaration |
    ts.ClassStaticBlockDeclaration |
    ts.FunctionDeclaration |
    ts.FunctionExpression |
    ts.MethodDeclaration |
    ts.ConstructorDeclaration |
    ts.AccessorDeclaration |
    ts.ArrowFunction

export type ParentMap = Map<ts.Node, { key: string, node: ts.Node }>
export type Scopes = Map<ts.Node, Map<string, VariableDeclaration>>
export type ScopeChild = Map<ts.Node, Set<ts.Node>>
export type Functions = Set<VariableRoot>

function setScopeVariable(scope: Map<string, VariableDeclaration>, name: string, declaration: VariableDeclaration) {
    const existing = scope.get(name)
    if (
        existing?.type === VariableType.Parameter
        && declaration.type === VariableType.Var
    ) {
        return
    }

    scope.set(name, declaration)
}

function abort(msg: string): never {
    throw new Error(msg)
}

export function findAncient(node: ts.Node, parentMap: ParentMap, predicate: (node: ts.Node) => boolean): ts.Node | undefined
export function findAncient<T extends ts.Node = ts.Node>(node: ts.Node, parentMap: ParentMap, predicate: (node: ts.Node) => node is T): T | undefined
export function findAncient(node: ts.Node, parentMap: ParentMap, predicate: (node: ts.Node) => boolean): ts.Node | undefined {
    let parent: ts.Node | undefined = parentMap.get(node)?.node
    while (parent !== undefined) {
        if (predicate(parent)) {
            return parent
        }

        parent = parentMap.get(parent)?.node
    }
}

export function markParent(node: ts.Node, parentMap: ParentMap) {
    function visit(current: ts.Node) {
        for (const [key, value] of Object.entries(current)) {
            if (key === 'parent') continue

            if (Array.isArray(value)) {
                for (const item of value) {
                    if (item !== null && typeof item === 'object' && typeof item.kind === 'number') {
                        parentMap.set(item, { key, node: current })
                    }
                }
            } else if (value !== null && typeof value === 'object' && typeof value.kind === 'number') {
                parentMap.set(value, { key, node: current })
            }
        }
        current.forEachChild(visit)
    }

    visit(node)
}

export function isScopeRoot(node: ts.Node): node is VariableRoot {
    return ts.isSourceFile(node) || ts.isPropertyDeclaration(node) || ts.isClassStaticBlockDeclaration(node) || (
        ts.isFunctionLike(node)
        && !ts.isCallSignatureDeclaration(node)
        && !ts.isConstructSignatureDeclaration(node)
        && !ts.isMethodSignature(node)
        && !ts.isIndexSignatureDeclaration(node)
        && !ts.isTypeNode(node)
    )
}

export function extractVariable(node: ts.Identifier | ts.ObjectBindingPattern | ts.ArrayBindingPattern | ts.Node): ts.Identifier[] {
    if (ts.isIdentifier(node)) {
        return [node]
    }

    if (ts.isArrayBindingPattern(node)) {
        let list: ts.Identifier[] = []
        for (const element of node.elements) {
            if (ts.isBindingElement(element)) {
                list = [...list, ...extractVariable(element.name)]
            }
        }
        return list
    }

    if (ts.isObjectBindingPattern(node)) {
        let list: ts.Identifier[] = []
        for (const element of node.elements) {
            list = [...list, ...extractVariable(element.name)]
        }
        return list
    }

    return []
}

export function isAsyncFunctionDeclaration(node: ts.FunctionDeclaration): boolean {
    return node.modifiers?.some((modifier) => modifier.kind === ts.SyntaxKind.AsyncKeyword) ?? false
}

export function isNonAnnexBFunctionDeclaration(node: ts.FunctionDeclaration): boolean {
    return node.asteriskToken != null || isAsyncFunctionDeclaration(node)
}

export function isLexicalSwitchFunctionDeclaration(node: ts.FunctionDeclaration, parentMap: ParentMap): boolean {
    if (!isNonAnnexBFunctionDeclaration(node)) {
        return false
    }

    const parent = parentMap.get(node)?.node
    return parent != null && (ts.isCaseClause(parent) || ts.isDefaultClause(parent))
}

function hasUseStrictDirective(statements: readonly ts.Statement[]): boolean {
    for (const statement of statements) {
        if (!ts.isExpressionStatement(statement) || !ts.isStringLiteral(statement.expression)) {
            return false
        }

        const raw = statement.expression.getText()
        if (raw === "'use strict'" || raw === '"use strict"') {
            return true
        }
    }

    return false
}

function isStrictDeclarationContext(node: ts.Node, parentMap: ParentMap, withStrict: boolean) {
    if (withStrict) {
        return true
    }

    let current = parentMap.get(node)?.node
    while (current != null) {
        if (ts.isClassLike(current)) {
            return true
        }

        if (
            ts.isMethodDeclaration(current)
            || ts.isGetAccessorDeclaration(current)
            || ts.isSetAccessorDeclaration(current)
            || ts.isConstructorDeclaration(current)
        ) {
            return true
        }

        if (ts.isBlock(current)) {
            const owner = parentMap.get(current)?.node
            if (owner != null && ts.isFunctionLike(owner) && hasUseStrictDirective(current.statements)) {
                return true
            }
        }

        if (ts.isSourceFile(current)) {
            return ts.isExternalModule(current) || hasUseStrictDirective(current.statements)
        }

        current = parentMap.get(current)?.node
    }

    return false
}

export function getStrictLexicalFunctionDeclarationScope(
    node: ts.FunctionDeclaration,
    parentMap: ParentMap,
    withStrict: boolean
): ts.Block | ts.CaseBlock | undefined {
    if (!isStrictDeclarationContext(node, parentMap, withStrict)) {
        return undefined
    }

    const parent = parentMap.get(node)?.node
    if (parent == null) {
        return undefined
    }

    if (ts.isBlock(parent)) {
        const blockParent = parentMap.get(parent)
        const isFunctionBody = blockParent?.key === 'body' && (ts.isFunctionLike(blockParent.node) || ts.isClassStaticBlockDeclaration(blockParent.node))
        return isFunctionBody ? undefined : parent
    }

    if (ts.isCaseClause(parent) || ts.isDefaultClause(parent)) {
        return findAncient<ts.CaseBlock>(node, parentMap, (ancestor): ancestor is ts.CaseBlock => ts.isCaseBlock(ancestor))
    }

    return undefined
}

function bindingNameHasParameterExpressions(name: ts.BindingName): boolean {
    if (ts.isIdentifier(name)) {
        return false
    }

    if (ts.isArrayBindingPattern(name)) {
        for (const element of name.elements) {
            if (!ts.isBindingElement(element)) {
                continue
            }

            if (element.initializer != null || bindingNameHasParameterExpressions(element.name)) {
                return true
            }
        }
        return false
    }

    for (const element of name.elements) {
        if (
            element.initializer != null
            || (element.propertyName != null && ts.isComputedPropertyName(element.propertyName))
            || bindingNameHasParameterExpressions(element.name)
        ) {
            return true
        }
    }

    return false
}

export function hasParameterExpressions(node: ts.FunctionLikeDeclarationBase | VariableRoot): boolean {
    if (!ts.isFunctionLike(node)) {
        return false
    }

    return node.parameters.some((parameter) =>
        parameter.initializer != null
        || bindingNameHasParameterExpressions(parameter.name)
    )
}

export function getFunctionBodyScopeNode(node: ts.FunctionLikeDeclarationBase | VariableRoot): ts.Block | null {
    if (!ts.isFunctionLike(node) || !('body' in node) || node.body == null || !ts.isBlock(node.body)) {
        return null
    }

    return hasParameterExpressions(node) ? node.body : null
}

export function isPrivateMember(member: ts.ClassElement): member is ts.ClassElement & { name: ts.PrivateIdentifier } {
    return member.name !== undefined && ts.isPrivateIdentifier(member.name)
}

function hasClassHeritage(node: ts.ClassDeclaration | ts.ClassExpression) {
    return node.heritageClauses?.some(
        (clause) => clause.token === ts.SyntaxKind.ExtendsKeyword
    ) ?? false
}

export function searchFunctionAndScope(node: ts.Node, parentMap: ParentMap, functions: Functions, scopes: Scopes) {
    function visit(current: ts.Node) {
        if (ts.isImportDeclaration(current) || ts.isExportDeclaration(current)) {
            return
        }
        if (isScopeRoot(current)) {
            functions.add(current)
            scopes.set(current, new Map())
        }

        switch (current.kind) {
            case ts.SyntaxKind.Block: {
                const pair = parentMap.get(current)
                if (
                    pair
                    && pair.key === 'body'
                    && (
                        ts.isClassStaticBlockDeclaration(pair.node) ||
                        ts.isConstructorDeclaration(pair.node) ||
                        ts.isFunctionDeclaration(pair.node) ||
                        ts.isFunctionExpression(pair.node) ||
                        ts.isArrowFunction(pair.node) ||
                        ts.isMethodDeclaration(pair.node) ||
                        ts.isAccessor(pair.node)
                    )
                ) {
                    if (getFunctionBodyScopeNode(pair.node)) {
                        scopes.set(current, new Map())
                    }
                    break
                }
            }
            case ts.SyntaxKind.ForStatement:
            case ts.SyntaxKind.ForInStatement:
            case ts.SyntaxKind.ForOfStatement:
            case ts.SyntaxKind.SwitchStatement:
            case ts.SyntaxKind.CaseBlock:
                scopes.set(current, new Map())
        }

        if (
            (ts.isClassDeclaration(current) || ts.isClassExpression(current))
            && (current.name != null || hasClassHeritage(current) || current.members.some(isPrivateMember))
        ) {
            scopes.set(current, new Map())
        }

        current.forEachChild(visit)
    }

    visit(node)
}

export function resolveScopes(node: ts.Node, parentMap: ParentMap, functions: Functions, scopes: Scopes, withStrict = false, anonymousDefault?: string) {
    const getOwningFunctionBodyScope = (current: ts.Node) => {
        const fn = findAncient(current, parentMap, (ancestor): ancestor is VariableRoot => functions.has(ancestor as VariableRoot)) as VariableRoot | undefined
        if (fn == null) {
            return null
        }

        const bodyScope = getFunctionBodyScopeNode(fn)
        if (bodyScope == null) {
            return null
        }

        let cursor: ts.Node | undefined = current
        while (cursor != null) {
            if (cursor === bodyScope) {
                return bodyScope
            }
            if (cursor === fn) {
                break
            }
            cursor = parentMap.get(cursor)?.node
        }

        return null
    }

    function visit(current: ts.Node) {
        if (ts.isImportDeclaration(current) || ts.isExportDeclaration(current)) {
            return
        }
        if (ts.isExportAssignment(current) && !current.isExportEquals && anonymousDefault) {
            setScopeVariable(scopes.get(node)!, anonymousDefault, {
                type: VariableType.Const
            })
        }
        if (ts.isVariableDeclarationList(current)) {
            const variables = current.declarations.map((declaration) => extractVariable(declaration.name)).flat()
            const blockScoped = current.flags & ts.NodeFlags.BlockScoped

            const bodyScope = !blockScoped ? getOwningFunctionBodyScope(current) : null
            const block = bodyScope
                ?? (blockScoped
                ? findAncient(current, parentMap, (ancestor) => scopes.has(ancestor))
                : findAncient(current, parentMap, (ancestor) => functions.has(ancestor as VariableRoot)))

            if (block === undefined) {
                throw new Error('unresolvable variable')
            }

            for (const variable of variables) {
                setScopeVariable(scopes.get(block)!, variable.text, {
                    type: current.flags & (ts.NodeFlags.Const | ts.NodeFlags.Using) ? VariableType.Const :
                        current.flags & ts.NodeFlags.Let ? VariableType.Let :
                            VariableType.Var
                })
            }
        }

        if (ts.isForInStatement(current) || ts.isForOfStatement(current)) {
            scopes.get(current)!.set(SpecialVariable.LoopIterator, {
                type: VariableType.Var
            })
            scopes.get(current)!.set(SpecialVariable.IteratorEntry, {
                type: VariableType.Var
            })
        }

        if (ts.isClassLike(current)) {
            for (const member of current.members) {
                if (isPrivateMember(member)) scopes.get(current)!.set('[' + member.name.text + ']', { type: VariableType.Const })
            }
        }

        if (ts.isClassDeclaration(current) && (current.name || anonymousDefault)) {
            const block = findAncient(current, parentMap, (ancestor) => scopes.has(ancestor))
            if (block === undefined) {
                throw new Error('unresolvable variable')
            }
            scopes.get(block)!.set(current.name?.text ?? anonymousDefault!, {
                type: VariableType.Let
            })
        }

        if ((ts.isClassDeclaration(current) || ts.isClassExpression(current)) && current.name) {
            const scope = scopes.get(current)
            if (scope === undefined) {
                throw new Error('unresolvable class name binding')
            }
            scope.set(current.name.text, {
                type: VariableType.Const
            })
        }

        if ((ts.isClassDeclaration(current) || ts.isClassExpression(current)) && hasClassHeritage(current)) {
            const scope = scopes.get(current)
            if (scope === undefined) {
                throw new Error('unresolvable class super binding')
            }
            scope.set(SpecialVariable.Super, {
                type: VariableType.Var
            })
        }

        if (ts.isFunctionDeclaration(current)) {
            const fnName = current.name?.text ?? anonymousDefault
            if (fnName) {
                const strictLexicalScope = getStrictLexicalFunctionDeclarationScope(current, parentMap, withStrict)
                const lexicalSwitchCaseBlock = strictLexicalScope == null && isLexicalSwitchFunctionDeclaration(current, parentMap)
                    ? findAncient(current, parentMap, (ancestor): ancestor is ts.CaseBlock => ts.isCaseBlock(ancestor))
                    : undefined
                const targetScope = strictLexicalScope
                    ?? lexicalSwitchCaseBlock
                    ?? getOwningFunctionBodyScope(current)
                    ?? findAncient(current, parentMap, (ancestor) => (functions as Set<ts.Node>).has(ancestor))
                if (targetScope === undefined) {
                    throw new Error('unresolvable variable')
                }
                scopes.get(targetScope)!.set(fnName, {
                    type: VariableType.Function,
                    node: current
                })
            }
        }

        if (ts.isFunctionExpression(current) && current.name) {
            const scope = scopes.get(current)
            if (scope === undefined) {
                throw new Error('unresolvable variable')
            }
            if (!scope.has(current.name.text)) {
                scope.set(current.name.text, {
                    type: VariableType.Function,
                    node: current
                })
            }
        }

        if (ts.isFunctionLike(current)) {
            for (const parameter of current.parameters) {
                const variables = extractVariable(parameter.name)
                const scope = scopes.get(current)
                if (scope === undefined) {
                    throw new Error('unresolvable variable')
                }
                for (const variable of variables) {
                    setScopeVariable(scope, variable.text, {
                        type: VariableType.Parameter
                    })
                }
            }
        }

        current.forEachChild(visit)
    }

    visit(node)
}

export function linkScopes(node: ts.Node, parentMap: ParentMap, scopes: Scopes, scopeChild: ScopeChild) {
    function visit(current: ts.Node) {
        const scope = scopes.get(current)

        if (scope && scope.size > 0) {
            const parent = findAncient(current, parentMap, (ancestor) => (scopes.get(ancestor)?.size ?? 0) > 0)
            if (parent) {
                scopeChild.set(parent, new Set([current, ...(scopeChild.get(parent) ?? new Set())]))
            }
        }

        current.forEachChild(visit)
    }

    visit(node)
}

function unwrapParenthesized(node: ts.Node): ts.Node {
    while (ts.isParenthesizedExpression(node)) {
        node = node.expression
    }
    return node
}

export function collectEvalTaintedFunctions(node: ts.Node, parentMap: ParentMap, functions: Functions) {
    const tainted = new Set<VariableRoot>()

    function visit(current: ts.Node) {
        if (ts.isCallExpression(current)) {
            const callee = unwrapParenthesized(current.expression)
            if (ts.isIdentifier(callee) && callee.text === 'eval') {
                let cursor: ts.Node | undefined = current
                while (cursor) {
                    if (functions.has(cursor as VariableRoot)) {
                        tainted.add(cursor as VariableRoot)
                    }
                    cursor = parentMap.get(cursor)?.node
                }
            }
        }

        current.forEachChild(visit)
    }

    visit(node)

    return tainted
}

/* istanbul ignore next */
function mapVariables(scopes: Scopes, scopeChild: ScopeChild) {
    const hasParent: Set<ts.Node> = new Set()
    for (const value of scopeChild.values()) {
        for (const child of value) {
            hasParent.add(child)
        }
    }

    const roots: Set<ts.Node> = new Set()
    for (const node of scopeChild.keys()) {
        if (!hasParent.has(node)) {
            roots.add(node)
        }
    }

    interface Res {
        names: string[]
        children: Res[]
    }

    function map(node: ts.Node): Res {
        const scope = scopes.get(node)
        if (scope == null) {
            return {
                names: [],
                children: []
            }
        }

        const names = [...scope.entries()].map(([key, value]) => `${key}:${value.type}`)
        const children: Res[] = []

        if (scopeChild.has(node)) {
            for (const child of scopeChild.get(node)!) {
                children.push(map(child))
            }
        }

        return { names, children }
    }

    return [...roots].map(map)
}

export { abort }
