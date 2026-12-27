import * as ts from 'typescript'

import { SpecialVariable, VariableType } from './shared'

export type VariableDeclaration = {
    type: Exclude<VariableType, VariableType.Function>
} | {
    type: VariableType.Function
    node: ts.Node
    /** Declared in a block: visible only there, and a conflict for a `var` of the same name. */
    lexical?: boolean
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

function setScopeVariable(scopes: Scopes, owner: ts.Node, name: string, declaration: VariableDeclaration) {
    const scope = scopes.get(owner)!
    const existing = scope.get(name)
    if (
        // `owner` itself is the name of a function expression, which a variable hides
        (existing?.type === VariableType.Parameter || (existing?.type === VariableType.Function && existing.node !== owner))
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

/** The block or switch body that a function declaration belongs to, if it is not at the top level of a function or script. */
export function getBlockFunctionScope(node: ts.FunctionDeclaration, parentMap: ParentMap): ts.Block | ts.CaseBlock | undefined {
    let pair = parentMap.get(node)
    while (pair && ts.isLabeledStatement(pair.node)) pair = parentMap.get(pair.node)
    const parent = pair?.node
    if (parent == null) {
        return undefined
    }

    if (ts.isBlock(parent)) {
        const owner = parentMap.get(parent)
        const isFunctionBody = owner?.key === 'body' && (ts.isFunctionLike(owner.node) || ts.isClassStaticBlockDeclaration(owner.node))
        return isFunctionBody ? undefined : parent
    }

    if (ts.isCaseClause(parent) || ts.isDefaultClause(parent)) {
        return parent.parent
    }

    return undefined
}

/** The function declarations directly in a block or switch body, without those hidden by a later one of the same name. */
export function getBlockFunctions(node: ts.Block | ts.CaseBlock): ts.FunctionDeclaration[] {
    const found = new Map<string, ts.FunctionDeclaration>()
    const statements = ts.isBlock(node) ? node.statements : node.clauses.flatMap((clause) => [...clause.statements])
    for (let statement of statements) {
        while (ts.isLabeledStatement(statement)) statement = statement.statement
        if (ts.isFunctionDeclaration(statement) && statement.name) {
            found.set(statement.name.text, statement)
        }
    }
    return [...found.values()]
}

/** Sloppy code allows a function declaration as the body of an `if`. It has a block of its own. */
export function wrapIfFunctions(node: ts.Node) {
    const wrap = (owner: ts.IfStatement, key: 'thenStatement' | 'elseStatement') => {
        const statement = owner[key]
        if (!statement || !ts.isFunctionDeclaration(statement)) {
            return
        }
        const block = ts.setTextRange(ts.factory.createBlock([statement]), statement)
        Object.assign(statement, { parent: block })
        Object.assign(block, { parent: owner })
        Object.assign(owner, { [key]: block })
    }

    function visit(current: ts.Node) {
        if (ts.isIfStatement(current)) {
            wrap(current, 'thenStatement')
            wrap(current, 'elseStatement')
        }
        current.forEachChild(visit)
    }

    visit(node)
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

export function resolveScopes(node: ts.Node, parentMap: ParentMap, functions: Functions, scopes: Scopes, withStrict = false, anonymousDefault?: string, bindsOuterName = true) {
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

    const blockFunctions: ts.FunctionDeclaration[] = []

    function visit(current: ts.Node) {
        if (ts.isImportDeclaration(current) || ts.isExportDeclaration(current)) {
            return
        }
        if (ts.isExportAssignment(current) && !current.isExportEquals && anonymousDefault) {
            setScopeVariable(scopes, node, anonymousDefault, {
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
                setScopeVariable(scopes, block, variable.text, {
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
                const block = getBlockFunctionScope(current, parentMap)
                const targetScope = block
                    ?? getOwningFunctionBodyScope(current)
                    ?? findAncient(current, parentMap, (ancestor) => (functions as Set<ts.Node>).has(ancestor))
                if (targetScope === undefined) {
                    throw new Error('unresolvable variable')
                }
                // The last function with a name decides about its place in the order
                scopes.get(targetScope)!.delete(fnName)
                scopes.get(targetScope)!.set(fnName, {
                    type: VariableType.Function,
                    node: current,
                    lexical: block !== undefined
                })
                if (block !== undefined && !isNonAnnexBFunctionDeclaration(current)) {
                    blockFunctions.push(current)
                }
            }
        }

        // The name of the outermost function of `new Function` is not visible in it
        const isOuter = !bindsOuterName && parentMap.get(parentMap.get(current)?.node!)?.node.parent === node
        if (ts.isFunctionExpression(current) && current.name && !isOuter) {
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
                for (const variable of variables) {
                    setScopeVariable(scopes, current, variable.text, {
                        type: VariableType.Parameter
                    })
                }
            }
        }

        current.forEachChild(visit)
    }

    visit(node)

    // Annex B.3.3: in sloppy code, a function in a block also sets a `var` when its declaration
    // is evaluated, unless such a `var` would be an early error or has the name of a parameter.
    const hoisted = new Set<ts.FunctionDeclaration>()
    for (const declaration of blockFunctions) {
        if (isStrictDeclarationContext(declaration, parentMap, withStrict)) {
            continue
        }
        const name = declaration.name!.text
        const target = findHoistTarget(declaration, name)
        if (target === undefined) {
            continue
        }
        hoisted.add(declaration)
        // An arrow function sets the `arguments` of the function around it
        if (name === 'arguments' && ts.isArrowFunction(ts.isBlock(target) ? target.parent : target)) {
            continue
        }
        const scope = scopes.get(target)!
        const existing = scope.get(name)
        if (existing === undefined || (existing.type === VariableType.Function && existing.node === target)) {
            scope.set(name, { type: ts.isSourceFile(target) ? VariableType.BlockFunction : VariableType.Var })
        }
    }
    return hoisted

    function findHoistTarget(declaration: ts.FunctionDeclaration, name: string): ts.Node | undefined {
        const isLexical = (item: VariableDeclaration | undefined) => item !== undefined && (
            item.type === VariableType.Let || item.type === VariableType.Const
            || (item.type === VariableType.Function && !!item.lexical)
        )
        let current = parentMap.get(getBlockFunctionScope(declaration, parentMap)!)?.node
        while (current !== undefined) {
            if (functions.has(current as VariableRoot)) {
                const root = current as VariableRoot
                if (ts.isFunctionLike(root) && root.parameters.some((parameter) =>
                    extractVariable(parameter.name).some((variable) => variable.text === name))) {
                    return undefined
                }
                const target = getFunctionBodyScopeNode(root) ?? root
                const existing = scopes.get(target)!.get(name)
                // The arguments object counts as a parameter.
                if (name === 'arguments' && ts.isFunctionLike(root) && !ts.isArrowFunction(root) && existing?.type !== VariableType.Function) {
                    return undefined
                }
                return isLexical(existing) ? undefined : target
            }
            if (ts.isCatchClause(current)) {
                const binding = current.variableDeclaration?.name
                if (binding && !ts.isIdentifier(binding) && extractVariable(binding).some((variable) => variable.text === name)) {
                    return undefined
                }
            } else if (isLexical(scopes.get(current)?.get(name))) {
                return undefined
            }
            current = parentMap.get(current)?.node
        }
        return undefined
    }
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
