import { hasResources, resourceScope } from './resources'
import * as ts from 'typescript'

import { extractVariable, getFunctionBodyScopeNode, hasParameterExpressions, type Functions, type ParentMap, type Scopes, type VariableRoot } from '../analysis'
import { FunctionTypes, OpCode, SpecialVariable, StatementFlag, VariableType } from '../shared'
import { generateBindingInitialization } from './binding-patterns'
import { createCodegenContext } from './context'
import { slotNames } from '../runtime-scopes'
import { generateClassValue } from './handlers/classes'
import { generateFunctionDefinitionWithStackName, getExpectedArgumentCount } from './handlers/functions'
import { generateVariableList, getScopeDebugNames, markInternal, markInternals, op } from './helpers'
import type { Op, Segment, SegmentOptions } from './types'

export type { Op, Segment, SegmentOptions, StaticAccess } from './types'
export type { CodegenContext } from './context'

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

function isStrictRoot(node: VariableRoot, parentMap: ParentMap, withStrict: boolean): boolean {
    if (withStrict) {
        return true
    }

    let current: ts.Node | undefined = node

    while (current != null) {
        if (ts.isClassLike(current)) {
            return true
        }

        if (ts.isFunctionLike(current) && 'body' in current && current.body != null && ts.isBlock(current.body)) {
            const functionParent = parentMap.get(current)?.node
            if (
                functionParent != null
                && ts.isClassLike(functionParent)
                && (
                    ts.isMethodDeclaration(current)
                    || ts.isGetAccessorDeclaration(current)
                    || ts.isSetAccessorDeclaration(current)
                    || ts.isConstructorDeclaration(current)
                )
            ) {
                return true
            }

            if (hasUseStrictDirective(current.body.statements)) {
                return true
            }
        }

        if (ts.isSourceFile(current)) {
            return ts.isExternalModule(current) || hasUseStrictDirective(current.statements)
        }

        if (ts.isBlock(current)) {
            const owner = parentMap.get(current)?.node
            if (owner != null && ts.isFunctionLike(owner)) {
                if (hasUseStrictDirective(current.statements)) {
                    return true
                }
            }
        }

        current = parentMap.get(current)?.node
    }

    return false
}

export function generateSegment(
    node: VariableRoot,
    scopes: Scopes,
    parentMap: ParentMap,
    functions: Functions,
    evalTaintedFunctions: Set<VariableRoot>,
    { anonymousDefault, withPos = false, withEval = false, withRuntimeEval = false, withStrict = false, insideEval = false, preserveRuntimeBindingNames = false, hoistedBlockFunctions }: SegmentOptions = {}
): Segment {
    const ctx = createCodegenContext(node, scopes, parentMap, functions, evalTaintedFunctions, {
        anonymousDefault,
        withPos,
        withEval,
        withStrict,
        insideEval,
        preserveRuntimeBindingNames,
        hoistedBlockFunctions
    })

    let bodyNodes: Op<OpCode>[]

    const functionNode = ts.isSourceFile(node) || ts.isPropertyDeclaration(node) || ts.isClassStaticBlockDeclaration(node) ? null : node
    const hasParameterExpr = functionNode != null && hasParameterExpressions(functionNode)
    const bodyScopeNode = functionNode == null ? null : getFunctionBodyScopeNode(functionNode)
    const restParameterIndex = functionNode?.parameters.findIndex((parameter) => parameter.dotDotDotToken != null) ?? -1
    const simpleParameterList = functionNode == null
        ? true
        : functionNode.parameters.every((parameter) =>
            ts.isIdentifier(parameter.name)
            && parameter.initializer == null
            && parameter.dotDotDotToken == null
        )
    const strictRoot = isStrictRoot(node, parentMap, withStrict)

    if (functionNode && restParameterIndex >= 0) {
        const restParameter = functionNode.parameters[restParameterIndex]!
        if (restParameterIndex !== functionNode.parameters.length - 1) {
            throw new Error('not support yet')
        }
    }

    const parameterRuntimeNames = functionNode == null
        ? []
        : functionNode.parameters.map((parameter) =>
            simpleParameterList && ts.isIdentifier(parameter.name)
                ? parameter.name.text
                : ctx.allocateInternalName('param')
        )

    const parameterPrologue = functionNode == null
        ? []
        : functionNode.parameters.flatMap((parameter, index) => {
            if (
                simpleParameterList
                && ts.isIdentifier(parameter.name)
                && parameter.initializer == null
            ) {
                return []
            }

            return generateBindingInitialization(
                parameter.name,
                [
                    op(OpCode.GetRecord),
                    op(OpCode.Literal, 2, [parameterRuntimeNames[index]]),
                    op(OpCode.Get),
                ],
                0,
                ctx,
                {
                    initializer: parameter.initializer,
                }
            )
        })

    if (ts.isSourceFile(node)) {
        const statements = node.statements
        const emit = (inner: number) => statements.flatMap(statement => ctx.generate(statement, inner))
        const flag = withEval ? StatementFlag.Eval : 0
        bodyNodes = (hasResources(node) ? resourceScope(flag, emit) : emit(flag))
            .concat(markInternals([op(OpCode.UndefinedLiteral), op(OpCode.Return)]))
    } else if (ts.isPropertyDeclaration(node)) {
        const value = node.initializer && ctx.extractQuote(node.initializer)
        const key = () => [op(OpCode.GetRecord), op(OpCode.Literal, 2, [SpecialVariable.FieldName]), op(OpCode.Get)]
        if (value && (ts.isArrowFunction(value) || (ts.isFunctionExpression(value) && !value.name))) {
            bodyNodes = [...key(), ...generateFunctionDefinitionWithStackName(value)]
        } else if (value && ts.isClassExpression(value) && !value.name) {
            bodyNodes = [...key(), ...generateClassValue(value, 0, ctx, undefined, true), op(OpCode.Swap), op(OpCode.Pop)]
        } else {
            bodyNodes = node.initializer ? ctx.generate(node.initializer, 0) : [op(OpCode.UndefinedLiteral)]
        }
        bodyNodes.push(markInternal(op(OpCode.Return)))
    } else if (node.body != undefined && ts.isBlock(node.body)) {
        const statements = node.body.statements
        const emit = (inner: number) => statements.flatMap(statement => ctx.generate(statement, inner))
        const flag = 0
        bodyNodes = (hasResources(node.body) ? resourceScope(flag, emit) : emit(flag))
            .concat(markInternals([op(OpCode.UndefinedLiteral), op(OpCode.Return)]))
    } else {
        bodyNodes = [
            ...ctx.generate(node.body!, 0),
            markInternal(op(OpCode.Return))
        ]
    }

    const bodyStart = markInternal(op(OpCode.Nop, 0)) as Op<OpCode> & { bodyStartMarker?: boolean }
    bodyStart.bodyStartMarker = true

    const bodyScopeEnter = hasParameterExpr
        ? markInternal(op(OpCode.EnterBodyScope))
        : null
    if (bodyScopeEnter != null && bodyScopeNode != null) {
        bodyScopeEnter.scopeDebugNames = getScopeDebugNames(bodyScopeNode, scopes)
    }

    // A `var` in the body starts with the value of the parameter of the same name, or with the arguments object
    const outerNames = new Set(functionNode?.parameters.flatMap((parameter) => extractVariable(parameter.name).map((variable) => variable.text)))
    if (functionNode != null && !ts.isArrowFunction(functionNode)) outerNames.add('arguments')
    const copiedNames = bodyScopeNode == null
        ? []
        : [...scopes.get(bodyScopeNode)!].filter(([name, { type }]) => type === VariableType.Var && outerNames.has(name)).map(([name]) => name)

    const bodyActivationNodes = bodyScopeEnter == null
        ? []
        : markInternals([
            ...copiedNames.flatMap((name) => [op(OpCode.GetRecord), op(OpCode.Literal, 2, [name]), op(OpCode.Get)]),
            ...(bodyScopeNode != null ? generateVariableList(bodyScopeNode, scopes, ctx.getVariableRuntimeName) : [op(OpCode.Literal, 2, [0])]),
            bodyScopeEnter,
            ...copiedNames.reverse().flatMap((name) => [
                op(OpCode.Literal, 2, [0]),
                op(OpCode.Literal, 2, [slotNames(scopes, bodyScopeNode!).indexOf(name)]),
                op(OpCode.SetInitializedStatic),
                op(OpCode.Pop),
            ]),
        ])

    const functionDeclarationNodes = markInternals(ctx.functionDeclarations.map((declaration) => {
        const bindingName = declaration.name?.text ?? anonymousDefault
        const runtimeName = (!declaration.name && anonymousDefault) || (anonymousDefault && declaration.name?.text === anonymousDefault)
            ? 'default'
            : declaration.name?.text
        return [
            // An eval may be inside of a scope that has the name too
            ...(ts.isSourceFile(node) && withRuntimeEval && !strictRoot
                ? [op(OpCode.Literal, 2, [bindingName]), op(OpCode.ResolveFunctionVar)]
                : [op(OpCode.GetRecord)]),
            op(OpCode.Literal, 2, [bindingName]),
            op(OpCode.Literal, 2, [runtimeName]),
            op(OpCode.Literal, 2, [getExpectedArgumentCount(declaration)]),
            op(OpCode.NodeOffset, 2, [declaration]),
            op(OpCode.NodeOffset, 2, [declaration, 'bodyStart']),
            op(OpCode.NodeFunctionType, 2, [declaration]),
            op(OpCode.DefineFunction),
            op(OpCode.Set),
            op(OpCode.Pop)
        ]
    }).flat())

    const entry: Op[] = []

    if (ts.isSourceFile(node) || ts.isPropertyDeclaration(node) || ts.isClassStaticBlockDeclaration(node)) {
        if (!ts.isSourceFile(node)) entry.push(op(OpCode.Literal, 2, [SpecialVariable.FieldName]))
        entry.push(op(OpCode.Literal, 2, [ts.isSourceFile(node) ? 0 : 1]))
        entry.push(op(OpCode.Literal, 2, [1]))
        entry.push(op(OpCode.Literal, 2, [0]))
        entry.push(op(OpCode.Literal, 2, [-1]))
    } else {
        for (let index = node.parameters.length - 1; index >= 0; index--) {
            entry.push(op(OpCode.Literal, 2, [parameterRuntimeNames[index]]))
        }
        entry.push(op(OpCode.Literal, 2, [node.parameters.length]))
        entry.push(op(OpCode.Literal, 2, [simpleParameterList ? 1 : 0]))
        entry.push(op(OpCode.Literal, 2, [hasParameterExpr ? 1 : 0]))
        entry.push(op(OpCode.Literal, 2, [restParameterIndex]))
    }

    entry.push(...generateVariableList(node, scopes, ctx.getVariableRuntimeName))
    if (ts.isSourceFile(node) && !withStrict && !(withRuntimeEval && strictRoot)) {
        entry.push(op(OpCode.Literal, 2, [withRuntimeEval ? FunctionTypes.EvalSourceFileInPlace : FunctionTypes.SourceFileInPlace]))
    } else {
        // A name from a property or variable is not visible in the body, and a parameter or
        // declaration of the same name hides the function's own name
        const ownName = ts.isFunctionExpression(node) && node.name ? scopes.get(node)?.get(node.name.text) : undefined
        const bindsOwnName = ownName?.type === VariableType.Function && ownName.node === node
        entry.push(op(OpCode.NodeFunctionType, 2, bindsOwnName ? [node] : [node, 'noSelfName']))
    }
    entry.push(op(OpCode.Literal, 2, [strictRoot ? 1 : 0]))
    const enterFunction = op(OpCode.EnterFunction)
    enterFunction.scopeDebugNames = getScopeDebugNames(node, scopes)
    entry.push(enterFunction)

    markInternals(entry)

    const results = [
        ...entry,
        ...parameterPrologue,
        ...bodyActivationNodes,
        ...functionDeclarationNodes,
        bodyStart,
        ...bodyNodes
    ]

    if (withPos) {
        for (const op of results) {
            if (
                op.source == null
                || op.source.end - op.source.start > node.end - node.pos
            ) {
                op.source = {
                    start: node.pos,
                    end: node.end
                }
            }
        }
    }

    return results
}
