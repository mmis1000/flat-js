import * as ts from 'typescript'
import { OpCode, StatementFlag } from '../shared'
import { op } from './helpers'
import type { Segment } from './types'

export function hasResources(node: ts.Node): boolean {
    if (ts.isBlock(node) || ts.isSourceFile(node)) {
        return node.statements.some(statement => ts.isVariableStatement(statement)
            && !!(statement.declarationList.flags & ts.NodeFlags.Using))
    }
    return (ts.isForStatement(node) || ts.isForOfStatement(node)) && !!node.initializer
        && ts.isVariableDeclarationList(node.initializer) && !!(node.initializer.flags & ts.NodeFlags.Using)
}

export function registerResource(list: ts.VariableDeclarationList): Segment {
    if (!(list.flags & ts.NodeFlags.Using)) return []
    const async = (list.flags & ts.NodeFlags.AwaitUsing) === ts.NodeFlags.AwaitUsing
    return [op(OpCode.Literal, 2, [async ? 1 : 0]), op(OpCode.AddDisposableResource)]
}

export function resourceIteration(node: ts.Node): boolean {
    return ts.isForOfStatement(node) && (hasResources(node) || hasResources(node.statement))
}

export function closeResourceIterator(abruptOnly: boolean): Segment {
    return [op(OpCode.Literal, 2, [abruptOnly ? 1 : 0]), op(OpCode.CloseResourceIterator), op(OpCode.Pop)]
}

// A resource scope is a finally region. Its pending completion survives awaits.
export function resourceScope(flag: number, generate: (inner: number) => Segment, iteration = false): Segment {
    const exit = op(OpCode.Nop, 0)
    const dispose = op(OpCode.DisposeResources)
    return [
        op(OpCode.NodeOffset, 2, [exit]),
        op(OpCode.Literal, 2, [-1]),
        op(OpCode.NodeOffset, 2, [dispose]),
        op(OpCode.UndefinedLiteral),
        op(OpCode.InitTryCatch),
        ...generate(flag | StatementFlag.Try),
        op(OpCode.ExitTryCatchFinally),
        dispose,
        ...(iteration ? closeResourceIterator(true) : []),
        op(OpCode.ExitTryCatchFinally),
        exit,
    ]
}
