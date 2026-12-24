import * as ts from 'typescript'
import { OpCode, ResolveType, SpecialVariable, StatementFlag } from '../shared'
import { headOf, op } from './helpers'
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

// Its pending completion survives awaits.
function finallyRegion(flag: number, generate: (inner: number) => Segment, cleanup: Segment): Segment {
    const exit = op(OpCode.Nop, 0)
    return [
        op(OpCode.NodeOffset, 2, [exit]),
        op(OpCode.Literal, 2, [-1]),
        op(OpCode.NodeOffset, 2, [headOf(cleanup)]),
        op(OpCode.UndefinedLiteral),
        op(OpCode.InitTryCatch),
        ...generate(flag | StatementFlag.Try),
        op(OpCode.ExitTryCatchFinally),
        ...cleanup,
        op(OpCode.ExitTryCatchFinally),
        exit,
    ]
}

export function resourceScope(flag: number, generate: (inner: number) => Segment): Segment {
    return finallyRegion(flag, generate, [op(OpCode.DisposeResources)])
}

/** Closes the iterator of the innermost loop. A throw completion hides errors from closing. */
export function closeIterator(loop: ts.ForOfStatement, throwing = false): Segment {
    const record = [
        op(OpCode.GetRecord),
        op(OpCode.Literal, 2, [SpecialVariable.LoopIterator]),
        op(OpCode.Get),
    ]
    if (loop.awaitModifier == null) {
        return [...record, op(OpCode.Literal, 2, [throwing]), op(OpCode.IteratorClose)]
    }

    const done = op(OpCode.Pop)
    const close = [
        ...record,
        op(OpCode.AsyncIteratorReturn),
        op(OpCode.NodeOffset, 2, [done]),
        op(OpCode.DuplicateSecond),
        op(OpCode.JumpIfNot),
        op(OpCode.Literal, 2, ['value']),
        op(OpCode.Get),
        op(OpCode.Await),
        ...(throwing ? [] : [op(OpCode.RequireIteratorResult)]),
        done,
    ]
    if (!throwing) return close

    const hidden = op(OpCode.ExitTryCatchFinally)
    const exit = op(OpCode.Nop, 0)
    return [
        op(OpCode.NodeOffset, 2, [exit]),
        op(OpCode.NodeOffset, 2, [hidden]),
        op(OpCode.Literal, 2, [-1]),
        op(OpCode.UndefinedLiteral),
        op(OpCode.InitTryCatch),
        ...close,
        op(OpCode.ExitTryCatchFinally),
        hidden,
        exit,
    ]
}

/** One iteration of a `for...of` body. Jumps out of the loop close the iterator themselves. */
export function forOfIteration(loop: ts.ForOfStatement, flag: number, generate: (inner: number) => Segment): Segment {
    const skip = op(OpCode.Nop, 0)
    const onReturn = op(OpCode.Nop, 0)
    return finallyRegion(flag, generate, [
        ...(hasResources(loop) ? [op(OpCode.DisposeResources)] : []),
        op(OpCode.NodeOffset, 2, [skip]),
        op(OpCode.PendingCompletion),
        op(OpCode.JumpIfNot),
        op(OpCode.NodeOffset, 2, [onReturn]),
        op(OpCode.PendingCompletion),
        op(OpCode.Literal, 2, [ResolveType.return]),
        op(OpCode.BEqualsEqualsEquals),
        op(OpCode.JumpIf),
        ...closeIterator(loop, true),
        op(OpCode.NodeOffset, 2, [skip]),
        op(OpCode.Jump),
        onReturn,
        ...closeIterator(loop),
        skip,
    ])
}
