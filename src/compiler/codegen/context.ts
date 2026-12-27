import { hasResources, resourceScope } from './resources'
import * as ts from 'typescript'

import { extractVariable, type Functions, type ParentMap, type Scopes, type VariableRoot } from '../analysis'
import { OpCode, SpecialVariable, STATIC_SLOT_NAMELESS, VariableType } from '../shared'
import { findRuntimeScopes, slotNames } from '../runtime-scopes'
import { getNameOfKind, markInternals, op } from './helpers'
import { dispatchGenerate } from './dispatch'
import type { Op, Segment, SegmentOptions, StaticAccess } from './types'

type IdentifierWriteOptions = {
    mode: 'initialize' | 'assign'
    freezeConst?: boolean
    popResult?: boolean
}

export type CodegenContext = {
    anonymousDefault?: string
    root: VariableRoot
    scopes: Scopes
    parentMap: ParentMap
    functions: Functions
    withPos: boolean
    withEval: boolean
    withStrict: boolean
    functionDeclarations: ts.FunctionDeclaration[]
    hoistedBlockFunctions: Set<ts.FunctionDeclaration>
    nextOps: Map<ts.Node, Op>
    continueOps: Map<ts.Node, Op>
    generate(node: ts.Node, flag: number): Segment
    generateRaw(node: ts.Node, flag: number): Segment
    generateLeft(node: ts.Node, flag: number): Segment
    extractQuote(node: ts.Node): ts.Node
    generateStaticAccessOps(access: StaticAccess): Segment
    generateIdentifierGet(node: ts.Identifier): Segment
    generateIdentifierWrite(node: ts.Identifier, value: Segment, flag: number, options: IdentifierWriteOptions): Segment
    tryResolveStaticAccess(node: ts.Node, name: string): StaticAccess | null
    isStaticAccessUnchecked(access: StaticAccess): boolean
    getVariableRuntimeName(scopeNode: ts.Node, name: string): string
    /** Whether the name `undefined` can only be the global one here */
    isGlobalUndefined(node: ts.Identifier): boolean
    /** Whether a call of a variable may get the object of a `with` statement as `this` */
    mayHaveWithObject(node: ts.Node): boolean
    allocateInternalName(prefix?: string): string
}

/** Whether a module declares `undefined` with an import, which is not in the list of variables */
function importsUndefined(node: ts.SourceFile) {
    return node.statements.some(({ importClause }: ts.Statement & { importClause?: ts.ImportClause }) => {
        const named = importClause?.namedBindings
        const names = [importClause?.name, ...(named && ts.isNamedImports(named) ? named.elements.map(({ name }) => name) : [named?.name])]
        return names.some(name => name?.text === 'undefined')
    })
}

export function createCodegenContext(
    root: VariableRoot,
    scopes: Scopes,
    parentMap: ParentMap,
    functions: Functions,
    evalTaintedFunctions: Set<VariableRoot>,
    { anonymousDefault, withPos = false, withEval = false, withStrict = false, insideEval = false, preserveRuntimeBindingNames = false, hoistedBlockFunctions = new Set() }: SegmentOptions = {}
): CodegenContext {
    const functionDeclarations: ts.FunctionDeclaration[] = []
    const nextOps = new Map<ts.Node, Op>()
    const continueOps = new Map<ts.Node, Op>()
    let nextInternalNameId = 0
    const staticScopeSlotIndices = new Map<ts.Node, Map<string, number>>()
    const runtimeScopes = findRuntimeScopes(scopes, parentMap, functions)
    const staticResolutionEnabled = !withEval && !evalTaintedFunctions.has(root)
    const preserveAllRuntimeBindingNames = preserveRuntimeBindingNames
        || withEval
        || evalTaintedFunctions.has(root)
        || containsWithStatement(root)
    let preservedRuntimeBindingNames: Map<ts.Node, Set<string>> | null = null

    function stampSource(ops: Segment, node: ts.Node): Segment {
        if (!withPos) {
            return ops
        }

        let start = root.pos
        let end = root.end

        if (node.pos >= 0 && node.end >= 0) {
            try {
                start = node.getStart()
                end = node.end
            } catch {
                // Synthetic lowered nodes may have text ranges but no backing source file.
            }
        }

        for (const op of ops) {
            if (
                op.source == null
                || op.source.end - op.source.start > end - start
            ) {
                op.source = {
                    start,
                    end
                }
            }
        }

        return ops
    }

    function extractQuote(node: ts.Node): ts.Node {
        while (ts.isParenthesizedExpression(node)) {
            node = node.expression
        }
        return node
    }

    function containsWithStatement(node: ts.Node) {
        let hasWith = false

        const visit = (current: ts.Node) => {
            if (hasWith) {
                return
            }
            if (ts.isWithStatement(current)) {
                hasWith = true
                return
            }
            current.forEachChild(visit)
        }

        visit(node)
        return hasWith
    }

    function addRuntimeNamePreserve(map: Map<ts.Node, Set<string>>, scopeNode: ts.Node, name: string) {
        let names = map.get(scopeNode)
        if (!names) {
            names = new Set()
            map.set(scopeNode, names)
        }
        names.add(name)
    }

    function preserveRuntimeNameEverywhere(map: Map<ts.Node, Set<string>>, name: string) {
        for (const [scopeNode, variables] of scopes) {
            if (variables.has(name)) {
                addRuntimeNamePreserve(map, scopeNode, name)
            }
        }
    }

    function preserveVariableNames(map: Map<ts.Node, Set<string>>, name: ts.BindingName) {
        for (const variable of extractVariable(name)) {
            preserveRuntimeNameEverywhere(map, variable.text)
        }
    }

    function preserveAssignmentTargetNames(map: Map<ts.Node, Set<string>>, node: ts.Node) {
        const rawNode = extractQuote(node)

        if (ts.isIdentifier(rawNode)) {
            preserveRuntimeNameEverywhere(map, rawNode.text)
            return
        }

        if (ts.isArrayLiteralExpression(rawNode)) {
            for (const element of rawNode.elements) {
                if (ts.isSpreadElement(element)) {
                    preserveAssignmentTargetNames(map, element.expression)
                } else {
                    preserveAssignmentTargetNames(map, element)
                }
            }
            return
        }

        if (ts.isObjectLiteralExpression(rawNode)) {
            for (const property of rawNode.properties) {
                if (ts.isShorthandPropertyAssignment(property)) {
                    preserveRuntimeNameEverywhere(map, property.name.text)
                } else if (ts.isPropertyAssignment(property)) {
                    preserveAssignmentTargetNames(map, property.initializer)
                } else if (ts.isSpreadAssignment(property)) {
                    preserveAssignmentTargetNames(map, property.expression)
                }
            }
        }
    }

    function collectPreservedRuntimeBindingNames() {
        const map = new Map<ts.Node, Set<string>>()

        const visit = (current: ts.Node, inNestedFunction: boolean) => {
            if (current !== root && functions.has(current as VariableRoot)) {
                if (!inNestedFunction && ts.isFunctionDeclaration(current) && current.name) {
                    preserveRuntimeNameEverywhere(map, current.name.text)
                }
                current.forEachChild((child) => visit(child, true))
                return
            }

            if (!inNestedFunction) {
                if (ts.isVariableDeclaration(current) && !ts.isIdentifier(current.name)) {
                    preserveVariableNames(map, current.name)
                }

                if (ts.isFunctionDeclaration(current) && current.name) {
                    preserveRuntimeNameEverywhere(map, current.name.text)
                }

                if (ts.isClassDeclaration(current) && current.name) {
                    preserveRuntimeNameEverywhere(map, current.name.text)
                }

                if (ts.isCatchClause(current) && current.variableDeclaration != null) {
                    preserveVariableNames(map, current.variableDeclaration.name)
                }
            }

            if (ts.isBinaryExpression(current)) {
                // Only targets that codegen always resolves by name at runtime belong here.
                // Arithmetic compound assignments use static slots whenever one is available.
                switch (current.operatorToken.kind) {
                    case ts.SyntaxKind.AmpersandAmpersandEqualsToken:
                    case ts.SyntaxKind.BarBarEqualsToken:
                    case ts.SyntaxKind.QuestionQuestionEqualsToken:
                        preserveAssignmentTargetNames(map, current.left)
                        break
                    case ts.SyntaxKind.EqualsToken:
                        if (ts.isArrayLiteralExpression(extractQuote(current.left)) || ts.isObjectLiteralExpression(extractQuote(current.left))) {
                            preserveAssignmentTargetNames(map, current.left)
                        }
                        break
                }
            }

            if (ts.isDeleteExpression(current)) {
                preserveAssignmentTargetNames(map, current.expression)
            }

            current.forEachChild((child) => visit(child, inNestedFunction))
        }

        visit(root, false)
        return map
    }

    function getPreservedRuntimeBindingNames() {
        preservedRuntimeBindingNames ??= collectPreservedRuntimeBindingNames()
        return preservedRuntimeBindingNames
    }

    function canStaticResolveScope(scopeNode: ts.Node) {
        return !(ts.isSourceFile(scopeNode) && !withStrict)
    }

    function isStaticAccessUnchecked(access: StaticAccess) {
        return access.type === VariableType.Var
    }

    function bindingNameAlwaysNeeded(name: string, type: VariableType) {
        return name.startsWith('[')
            || name === 'arguments'
            || type === VariableType.Function
            || type === VariableType.Parameter
    }

    function getVariableRuntimeName(scopeNode: ts.Node, name: string) {
        if (preserveAllRuntimeBindingNames || !canStaticResolveScope(scopeNode)) {
            return name
        }

        const declaration = scopes.get(scopeNode)?.get(name)
        if (declaration == null || bindingNameAlwaysNeeded(name, declaration.type)) {
            return name
        }

        if (getPreservedRuntimeBindingNames().get(scopeNode)?.has(name)) {
            return name
        }

        return STATIC_SLOT_NAMELESS
    }

    function getStaticScopeSlotIndex(scopeNode: ts.Node, name: string): number | null {
        let indexMap = staticScopeSlotIndices.get(scopeNode)
        if (!indexMap) {
            indexMap = new Map<string, number>()
            for (const [i, item] of slotNames(scopes, scopeNode).entries()) indexMap.set(item, i)
            staticScopeSlotIndices.set(scopeNode, indexMap)
        }
        return indexMap.get(name) ?? null
    }

    function hasOwnImplicitArgumentsBinding(scopeNode: ts.Node, name: string) {
        return name === 'arguments'
            && ts.isFunctionLike(scopeNode)
            && !ts.isArrowFunction(scopeNode)
    }

    function tryResolveStaticAccess(node: ts.Node, name: string): StaticAccess | null {
        if (!staticResolutionEnabled) {
            return null
        }

        let current: ts.Node | undefined = node
        let depth = 0
        while (current) {
            const parent: ts.Node | undefined = parentMap.get(current)?.node
            if (parent != null && ts.isWithStatement(parent) && parent.statement === current) {
                return null
            }

            if (
                ts.isCatchClause(current)
                && current.variableDeclaration != null
                && ts.isIdentifier(current.variableDeclaration.name)
                && current.variableDeclaration.name.text === name
            ) {
                return { depth, index: 0, type: VariableType.Var }
            }
            // The variables of a pattern are found by name
            if (
                ts.isCatchClause(current)
                && current.variableDeclaration != null
                && extractVariable(current.variableDeclaration.name).some((variable) => variable.text === name)
            ) {
                return null
            }

            const evaluatedIn = runtimeScopes.evaluatedIn(current)
            if (evaluatedIn) {
                current = evaluatedIn
                continue
            }
            if (runtimeScopes.isScope(current)) {
                const scope = scopes.get(current)
                if (scope?.has(name)) {
                    if (!canStaticResolveScope(current)) {
                        return null
                    }
                    const declaration = scope.get(name)!
                    const index = getStaticScopeSlotIndex(current, name)
                    if (index == null) {
                        throw new Error('missing static slot for ' + name)
                    }
                    return { depth, index, type: declaration.type }
                }
                if (hasOwnImplicitArgumentsBinding(current, name)) {
                    return null
                }
                if (functions.has(current as VariableRoot) && evalTaintedFunctions.has(current as VariableRoot)) {
                    return null
                }
                depth++
            }
            depth += runtimeScopes.countHidden(current)
            current = parent
        }

        return null
    }

    function generateStaticAccessOps({ depth, index }: StaticAccess): Segment {
        return [
            op(OpCode.Literal, 2, [depth]),
            op(OpCode.Literal, 2, [index]),
        ]
    }

    function mayHaveWithObject(node: ts.Node) {
        for (let current: ts.Node | undefined = node; current; current = parentMap.get(current)?.node) {
            const parent: ts.Node | undefined = parentMap.get(current)?.node
            if (parent && ts.isWithStatement(parent) && parent.statement === current) return true
        }
        // The eval itself may be in one
        return insideEval
    }

    let bindsUndefined: boolean | undefined
    function isGlobalUndefined(node: ts.Identifier) {
        bindsUndefined ??= [...scopes].some(([scopeNode, names]) => names.has('undefined') || (ts.isSourceFile(scopeNode) && importsUndefined(scopeNode)))
        return !bindsUndefined && !evalTaintedFunctions.has(root) && !mayHaveWithObject(node)
    }

    function generateIdentifierGet(node: ts.Identifier): Segment {
        const access = tryResolveStaticAccess(node, node.text)
        if (access) {
            return [
                ...generateStaticAccessOps(access),
                op(isStaticAccessUnchecked(access) ? OpCode.GetStaticUnchecked : OpCode.GetStatic),
            ]
        }
        return [
            op(OpCode.GetRecord),
            op(OpCode.Literal, 2, [node.text]),
            op(OpCode.Get),
        ]
    }

    function generateIdentifierWrite(
        node: ts.Identifier,
        value: Segment,
        flag: number,
        { mode, freezeConst = false, popResult = true }: IdentifierWriteOptions
    ): Segment {
        const access = tryResolveStaticAccess(node, node.text)
        if (access) {
            return [
                ...value,
                ...generateStaticAccessOps(access),
                op(mode === 'initialize'
                    ? OpCode.SetInitializedStatic
                    : isStaticAccessUnchecked(access)
                        ? OpCode.SetStaticUnchecked
                        : OpCode.SetStatic),
                ...(popResult ? [op(OpCode.Pop)] : []),
                ...(freezeConst
                    ? markInternals([
                        ...generateStaticAccessOps(access),
                        op(OpCode.FreezeVariableStatic),
                    ])
                    : []),
            ]
        }

        return [
            ...generateLeft(node, flag),
            ...(mode === 'assign' ? [op(OpCode.ResolveScope)] : []),
            ...value,
            op(mode === 'initialize' ? OpCode.SetInitialized : OpCode.Set),
            ...(popResult ? [op(OpCode.Pop)] : []),
            ...(freezeConst
                ? markInternals([
                    ...generateLeft(node, flag),
                    op(OpCode.FreezeVariable),
                    op(OpCode.Pop),
                    op(OpCode.Pop),
                ])
                : []),
        ]
    }

    function allocateInternalName(prefix: string = 'tmp') {
        return `[${prefix}:${nextInternalNameId++}]`
    }

    function generateLeft_(node: ts.Node, flag: number): Segment {
        const rawNode = extractQuote(node)

        if (rawNode.kind === ts.SyntaxKind.ThisKeyword) {
            return [
                op(OpCode.GetRecord),
                op(OpCode.Literal, 2, [SpecialVariable.This])
            ]
        }

        if (ts.isIdentifier(rawNode)) {
            return [
                op(OpCode.GetRecord),
                op(OpCode.Literal, 2, [rawNode.text])
            ]
        }

        if (ts.isPropertyAccessExpression(rawNode) && rawNode.expression.kind === ts.SyntaxKind.SuperKeyword) {
            return [
                op(OpCode.GetRecord),
                op(OpCode.Literal, 2, [SpecialVariable.This]),
                op(OpCode.Get),
                op(OpCode.Literal, 2, [rawNode.name.text]),
                op(OpCode.MakeSuperReference),
            ]
        }

        if (ts.isElementAccessExpression(rawNode) && rawNode.expression.kind === ts.SyntaxKind.SuperKeyword) {
            return [
                op(OpCode.GetRecord),
                op(OpCode.Literal, 2, [SpecialVariable.This]),
                op(OpCode.Get),
                ...generate(rawNode.argumentExpression, flag),
                op(OpCode.MakeSuperReference),
            ]
        }

        if (ts.isPropertyAccessExpression(rawNode) && ts.isPrivateIdentifier(rawNode.name)) {
            return [...generate(rawNode.expression, flag), ...generate(rawNode.name, flag)]
        }

        if (ts.isPropertyAccessExpression(rawNode) && ts.isIdentifier(rawNode.name)) {
            return [
                ...generate(rawNode.expression, flag),
                op(OpCode.Literal, 2, [rawNode.name.text])
            ]
        }

        if (ts.isElementAccessExpression(rawNode)) {
            return [
                ...generate(rawNode.expression, flag),
                ...generate(rawNode.argumentExpression, flag)
            ]
        }

        if (ts.isCallExpression(rawNode)) {
            // Sloppy code may assign to a call. That fails once the call has returned.
            return [
                ...generate(rawNode, flag),
                op(OpCode.Literal, 2, ['Invalid left-hand side in assignment']),
                op(OpCode.ThrowReferenceError),
            ]
        }

        throw new Error('not supported left node: ' + getNameOfKind(rawNode.kind))
    }

    function generateLeft(node: ts.Node, flag: number): Segment {
        return stampSource(generateLeft_(node, flag), node)
    }

    function generateRaw(node: ts.Node, flag: number): Segment {
        if (!ts.isForOfStatement(node) && hasResources(node)) {
            return resourceScope(flag, inner => dispatchGenerate(node, inner, ctx))
        }
        return dispatchGenerate(node, flag, ctx)
    }

    function generate(node: ts.Node, flag: number): Segment {
        return stampSource(generateRaw(node, flag), node)
    }

    const ctx: CodegenContext = {
        anonymousDefault,
        root,
        scopes,
        parentMap,
        functions,
        withPos,
        withEval,
        withStrict,
        functionDeclarations,
        hoistedBlockFunctions,
        nextOps,
        continueOps,
        generate,
        generateRaw,
        generateLeft,
        extractQuote,
        generateStaticAccessOps,
        generateIdentifierGet,
        generateIdentifierWrite,
        isGlobalUndefined,
        mayHaveWithObject,
        tryResolveStaticAccess,
        isStaticAccessUnchecked,
        getVariableRuntimeName,
        allocateInternalName,
    }

    return ctx
}
