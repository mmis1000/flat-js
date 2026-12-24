import * as ts from 'typescript'

import { getBlockFunctions, getBlockFunctionScope } from '../../analysis'
import { OpCode } from '../../shared'
import { markInternals, op } from '../helpers'
import type { CodegenContext } from '../context'
import type { Segment } from '../types'

export function getExpectedArgumentCount(node: ts.SignatureDeclarationBase): number {
    let count = 0

    for (const parameter of node.parameters) {
        if (parameter.dotDotDotToken != null || parameter.initializer != null) {
            break
        }
        count += 1
    }

    return count
}

export function generateFunctionDefinitionWithStackName(node: ts.FunctionLikeDeclarationBase): Segment {
    return [
        op(OpCode.Literal, 2, [getExpectedArgumentCount(node)]),
        op(OpCode.NodeOffset, 2, [node]),
        op(OpCode.NodeOffset, 2, [node, 'bodyStart']),
        op(OpCode.NodeFunctionType, 2, [node]),
        op(OpCode.DefineFunction)
    ]
}

export function generateFunctionDefinition(node: ts.ArrowFunction | ts.FunctionExpression, name: string): Segment {
    return [
        op(OpCode.Literal, 2, [name]),
        ...generateFunctionDefinitionWithStackName(node)
    ]
}

/** Creates the functions declared directly in a block when the block is entered. */
export function generateBlockFunctions(node: ts.Block | ts.CaseBlock): Segment {
    return getBlockFunctions(node).flatMap((declaration) => [
        op(OpCode.GetRecord),
        op(OpCode.Literal, 2, [declaration.name!.text]),
        op(OpCode.Literal, 2, [declaration.name!.text]),
        ...generateFunctionDefinitionWithStackName(declaration),
        op(OpCode.SetInitialized),
        op(OpCode.Pop),
    ])
}

/** Annex B.3.3: evaluating the declaration copies the block's binding to the function's or script's variable. */
function generateFunctionVarUpdate(node: ts.FunctionDeclaration): Segment {
    const name = node.name!
    const exit = op(OpCode.Nop, 0)
    const resolve = () => [op(OpCode.Literal, 2, [name.text]), op(OpCode.ResolveFunctionVar)]
    return markInternals([
        op(OpCode.NodeOffset, 2, [exit]),
        ...resolve(),
        op(OpCode.JumpIfNot),
        ...resolve(),
        op(OpCode.Literal, 2, [name.text]),
        op(OpCode.GetRecord),
        op(OpCode.Literal, 2, [name.text]),
        op(OpCode.Get),
        op(OpCode.Set),
        op(OpCode.Pop),
        exit,
    ])
}

export function generateFunctions(node: ts.Node, _flag: number, ctx: CodegenContext): Segment | undefined {
    if (ts.isArrowFunction(node)) {
        return generateFunctionDefinition(node, '')
    }

    if (ts.isFunctionExpression(node)) {
        return generateFunctionDefinition(node, node.name?.text ?? '')
    }

    if (ts.isFunctionDeclaration(node)) {
        if (getBlockFunctionScope(node, ctx.parentMap)) {
            return ctx.hoistedBlockFunctions.has(node) ? generateFunctionVarUpdate(node) : []
        }

        ctx.functionDeclarations.push(node)
        return []
    }
}
