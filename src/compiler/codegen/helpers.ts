import * as ts from 'typescript'

import { isScopeRoot, type Scopes } from '../analysis'
import { OpCode, SpecialVariable } from '../shared'
import type { Op } from './types'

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

export function getNodeSourceText(node: ts.Node): string {
    try {
        const sf = node.getSourceFile()
        if (!sf) return ''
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
                    // Advance past skipped modifier + trivia/whitespace to the next token
                    const endOfSkipped = lastSkipped.getEnd()
                    const text = sf.text
                    let i = endOfSkipped
                    while (i < node.getEnd()) {
                        const ch = text.charCodeAt(i)
                        if (ch === 32 || ch === 9 || ch === 10 || ch === 13 || ch === 11 || ch === 12 || ch === 0xFEFF) {
                            i++
                        } else if (ch === 47 && text.charCodeAt(i + 1) === 47) {
                            i += 2
                            while (i < node.getEnd() && text.charCodeAt(i) !== 10 && text.charCodeAt(i) !== 13) i++
                        } else if (ch === 47 && text.charCodeAt(i + 1) === 42) {
                            i += 2
                            while (i + 1 < node.getEnd() && !(text.charCodeAt(i) === 42 && text.charCodeAt(i + 1) === 47)) i++
                            i += 2
                        } else {
                            break
                        }
                    }
                    start = i
                }
            }
        }
        return sf.text.slice(start, node.getEnd()).replace(/\r\n?/g, '\n')
    } catch {
        return ''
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
        op(OpCode.Literal, 2, [type.type])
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

export function generateIteratorClose(suppressErrors: boolean): Op<OpCode>[] {
    return [
        op(OpCode.GetRecord),
        op(OpCode.Literal, 2, [SpecialVariable.LoopIterator]),
        op(OpCode.Get),
        op(OpCode.Literal, 2, [suppressErrors]),
        op(OpCode.IteratorClose),
    ]
}
