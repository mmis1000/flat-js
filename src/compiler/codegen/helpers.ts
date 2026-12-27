import * as ts from 'typescript'

import { isScopeRoot, type ParentMap, type Scopes } from '../analysis'
import { OpCode, SpecialVariable, VariableType } from '../shared'
import type { Op, Segment } from './types'

export type VariableRuntimeNameResolver = (scopeNode: ts.Node, name: string) => string

export function abort(msg: string): never {
    throw new Error(msg)
}

export function headOf<T>(arr: T[]): T {
    if (arr.length === 0) {
        throw new Error('empty array')
    }
    return arr[0]!
}

export function getNameOfKind(kind: ts.SyntaxKind): string {
    let name = ts.SyntaxKind[kind]

    if (name.match(/^First|^Last/)) {
        for (const [key, value] of Object.entries(ts.SyntaxKind)) {
            if (value === kind && key !== name) {
                return key
            }
        }
    }

    return name
}

export function op(op: OpCode.Nop, length: 0, preData?: never[]): Op<OpCode>
export function op(op: OpCode.NodeOffset, length?: number, preData?: (Op | ts.Node | string)[]): Op<OpCode>
export function op(op: Exclude<OpCode, OpCode.NodeOffset | OpCode.Nop>, length?: number, preData?: any[]): Op<OpCode>
export function op(op: OpCode, length: number = 1, preData: any[] = []): Op<OpCode> {
    return {
        op,
        length,
        preData,
        data: [],
        internal: false,
        offset: -1
    }
}

export function markInternals(ops: Op<OpCode>[]): Op<OpCode>[] {
    for (const op of ops) {
        op.internal = true
    }

    return ops
}

export function markInternal(op: Op<OpCode>): Op<OpCode> {
    op.internal = true
    return op
}

export function getNodeSourceSpan(node: ts.Node, sf: ts.SourceFile): [number, number] {
    try {
        let start = node.getStart(sf)
        if (ts.canHaveModifiers(node)) {
            const mods = ts.getModifiers(node)
            if (mods && mods.length > 0) {
                let firstKept: ts.Modifier | undefined
                let lastSkipped: ts.Modifier | undefined
                for (const m of mods) {
                    if (
                        m.kind === ts.SyntaxKind.StaticKeyword
                        || m.kind === ts.SyntaxKind.ExportKeyword
                        || m.kind === ts.SyntaxKind.DefaultKeyword
                        || m.kind === ts.SyntaxKind.DeclareKeyword
                    ) {
                        lastSkipped = m
                    } else if (!firstKept) {
                        firstKept = m
                    }
                }
                if (firstKept) {
                    start = firstKept.getStart(sf)
                } else if (lastSkipped) {
                    const text = sf.text
                    let i = lastSkipped.getEnd()
                    const space = /(?:\s|\/\/.*|\/\*[^]*?\*\/)*/y
                    space.lastIndex = i
                    i += space.exec(text)![0].length
                    start = i
                }
            }
        }
        return [start, node.getEnd()]
    } catch {
        return [0, 0]
    }
}

function pushUniqueName(list: string[], name: string) {
    if (name !== '' && !list.includes(name)) {
        list.push(name)
    }
}

export function getScopeDebugNames(node: ts.Node, scopes: Scopes): string[] {
    const names: string[] = [...(scopes.get(node)?.keys() ?? [])]

    if (isScopeRoot(node) && !ts.isSourceFile(node) && !ts.isArrowFunction(node)) {
        pushUniqueName(names, SpecialVariable.This)
        pushUniqueName(names, SpecialVariable.NewTarget)
        pushUniqueName(names, 'arguments')
    }

    if (ts.isFunctionExpression(node) && node.name) {
        pushUniqueName(names, node.name.text)
    }

    return names
}

export function generateVariableList(node: ts.Node, scopes: Scopes, getRuntimeName: VariableRuntimeNameResolver = (_node, name) => name): Op[] {
    const variables = scopes.get(node)!

    return markInternals([...variables].map(([name, type]) => [
        op(OpCode.Literal, 2, [getRuntimeName(node, name)]),
        op(OpCode.Literal, 2, [type.type === VariableType.Function && type.lexical ? VariableType.Let : type.type])
    ]).flat().concat([
        op(OpCode.Literal, 2, [variables.size])
    ]))
}

export function generateEnterScope(node: ts.Node, scopes: Scopes, getRuntimeName?: VariableRuntimeNameResolver): Op<OpCode>[] {
    const enter = op(OpCode.EnterScope)
    enter.scopeDebugNames = getScopeDebugNames(node, scopes)
    const result = [
        ...generateVariableList(node, scopes, getRuntimeName),
        enter
    ]

    if (result.length <= 2) {
        throw new Error('tries to generate empty block')
    }

    return markInternals(result)
}

export function generateLeaveScope(): Op<OpCode>[] {
    return markInternals([
        op(OpCode.LeaveScope)
    ])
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

export function generateSetStrict(isStrict: boolean): Segment {
    return [op(OpCode.Literal, 2, [isStrict ? 1 : 0]), op(OpCode.SetStrict)]
}

/** Whether `node`, or the code that contains it, is strict */
export function isStrictRoot(node: ts.Node, parentMap: ParentMap, withStrict: boolean): boolean {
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
