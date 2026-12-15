import * as ts from 'typescript'

import { TEXT_DADA_MASK, FunctionTypes, LiteralPoolKind, OpCode, isSmallNumber, literalPoolWordMask } from './shared'
import type { VariableRoot } from './analysis'
import { INLINE_EXECUTED_NOISE_FAMILIES, getOpcodeFamilyMembers, getOpcodeWordArity } from './opcode-families'
import { BLOCK_WORDS, OPCODE_SEED_MASK, blockTransform, blockInverseTransform, getDerivedKey, generateOpcodePermutation, getProgramSeedWord, protectedLiteralCheck, protectedLiteralWordMask, isEncodedProgram } from './protection'
export { OPCODE_SEED_MASK, blockTransform, blockInverseTransform, getDerivedKey, generateOpcodePermutation, opcodeStreamMask } from './protection'
import { headOf, markInternals, op } from './codegen/helpers'
import type { Op, Segment } from './codegen'

/** True for all 2-word inline Literal-family opcodes (base + aliases). MUST SYNC with runtime. */
export function isLiteralFamily(op: number): boolean {
    return op === OpCode.Literal || op === OpCode.LiteralAlias1 || op === OpCode.LiteralAlias2
}

/** True for all 3-word protected pooled-literal opcodes (base + aliases). MUST SYNC with runtime. */
export function isProtectedLiteralFamily(op: number): boolean {
    return op === OpCode.ProtectedLiteral || op === OpCode.ProtectedLiteralAlias1 || op === OpCode.ProtectedLiteralAlias2
}

function maybeAlias(baseOp: OpCode, rng: () => number): OpCode {
    const pool = getOpcodeFamilyMembers(baseOp)
    return pool[Math.floor(rng() * pool.length)]!
}

function generateInvalidOp(rng: () => number): Op {
    const junkValue = OpCode._COUNT + Math.floor(rng() * 100)
    return {
        op: junkValue as OpCode,
        length: 1,
        preData: [],
        data: [],
        internal: true,
        offset: -1
    }
}

function generateInlineNoiseOp(rng: () => number): Op {
    const family = INLINE_EXECUTED_NOISE_FAMILIES[Math.floor(rng() * INLINE_EXECUTED_NOISE_FAMILIES.length)]!
    const length = getOpcodeWordArity(family)
    if (length !== 1) {
        throw new Error(`Inline executed noise must stay 1-word safe, got family ${family}`)
    }

    return {
        op: maybeAlias(family, rng),
        length,
        preData: [],
        data: [],
        internal: true,
        offset: -1
    }
}

function generateJunkOps(count: number, rng: () => number): Op[] {
    const result: Op[] = []
    for (let index = 0; index < count; index++) {
        result.push(generateInvalidOp(rng))
    }
    return result
}

function generateDeadBranch(rng: () => number): Op[] {
    const deadCodeLen = 1 + Math.floor(rng() * 4)
    const deadOps = generateJunkOps(deadCodeLen, rng)
    const after: Op = { op: OpCode.Nop, length: 1, preData: [], data: [], internal: true, offset: -1 }
    const nodeOffset = op(OpCode.NodeOffset, 2, [after])
    nodeOffset.internal = true
    const jump = op(OpCode.Jump)
    jump.internal = true
    return [
        nodeOffset,
        jump,
        ...deadOps,
        after
    ]
}

// Each block begins with a seed literal and Reseed, encoded under the preceding seed.
// Keep instructions intact so any saved word offset identifies its decode block.
export function layoutBlocks(segments: Segment[], rng: () => number): Segment {
    const out: Segment = []
    let pos = 0
    const append = (item: Op) => {
        if (item.length && pos % BLOCK_WORDS + item.length > BLOCK_WORDS) {
            while (pos % BLOCK_WORDS) {
                out.push(generateInlineNoiseOp(rng))
                pos++
            }
        }
        if (item.length && pos % BLOCK_WORDS === 0) {
            out.push(...markInternals([op(OpCode.Literal, 2, [Math.floor(rng() * 0x80000000)]), op(OpCode.Reseed)]))
            pos += 3
        }
        out.push(item)
        pos += item.length
    }
    for (const segment of segments) {
        for (const item of segment) {
            if (!item.internal && item.length) {
                if (rng() < 0.05) append(generateInlineNoiseOp(rng))
                if (rng() < 0.2) generateDeadBranch(rng).forEach(append)
            }
            append(item)
        }
    }
    return out
}

export function widenProtectedLiteralOps(segments: Segment[]): void {
    for (const segment of segments) {
        for (const op of segment) {
            if (op.op === OpCode.Literal && op.length === 2 && !isSmallNumber(op.preData[0])) {
                op.length = 3
            }
        }
    }
}

export type ProtectedLiteralPlaceholder = {
    /** Opcode position for looking up the active block seed at this site. */
    opcodePos: number
    /** Operand word that will later hold the absolute pool-entry address. */
    poolPosOperandPos: number
    /** Operand word that will later hold the site-specific seed delta. */
    seedDeltaOperandPos: number
    /** Temporary literal-pool slot before finalization remaps it to an absolute tail position. */
    slot: number
}

export type LiteralPoolEntryInfo = {
    position: number
    literalSeed: number
}

function hasModifier(node: ts.Node, kind: ts.SyntaxKind): boolean {
    return ts.canHaveModifiers(node)
        && ts.getModifiers(node)?.some((modifier) => modifier.kind === kind) === true
}

function isStaticConstructorMethod(func: VariableRoot): boolean {
    return ts.isConstructorDeclaration(func) && hasModifier(func, ts.SyntaxKind.StaticKeyword)
}

export function genOffset(nodes: Segment) {
    let offset = 0
    for (const seg of nodes) {
        seg.offset = offset
        offset += seg.length
    }
}

function encodeLiteralPoolWords(value: any): number[] {
    if (typeof value === 'boolean') {
        return [LiteralPoolKind.Boolean, 1, value ? 1 : 0]
    }
    if (typeof value === 'number') {
        const buf = new ArrayBuffer(8)
        new Float64Array(buf)[0] = value
        const u = new Uint32Array(buf)
        return [LiteralPoolKind.Number, 2, u[0] | 0, u[1] | 0]
    }
    if (typeof value === 'string') {
        const words: number[] = [LiteralPoolKind.String, value.length]
        for (let i = 0; i < value.length; i++) {
            words.push(value.charCodeAt(i))
        }
        return words
    }
    if (typeof value === 'bigint') {
        const text = String(value)
        const words: number[] = [LiteralPoolKind.BigInt, text.length]
        for (let i = 0; i < text.length; i++) {
            words.push(text.charCodeAt(i))
        }
        return words
    }
    throw new Error('unsupported literal pool value')
}

function encodeProtectedLiteralPoolWords(value: any, literalSeed: number, cursor: number): number[] {
    const decoded = encodeLiteralPoolWords(value)
    const payload = [decoded[0]!, decoded[1]!, protectedLiteralCheck(literalSeed, decoded), ...decoded.slice(2)]
    const encoded: number[] = []
    for (let index = 0; index < payload.length; index++) {
        encoded.push((payload[index]! ^ protectedLiteralWordMask(literalSeed, cursor + index, index)) | 0)
    }
    return encoded
}

/** Append encoded literals to the tail of `programData` and map temp slot indices to absolute positions. Only scans the code prefix `codeLen`. */
export function finalizeLiteralPool(
    programData: number[],
    literalValues: any[],
    protectedMode = false,
    rng: (() => number) | undefined = undefined,
    protectedLiteralPlaceholders: ProtectedLiteralPlaceholder[] = [],
) {
    const codeLen = programData.length
    let cursor = codeLen
    const entryInfo: LiteralPoolEntryInfo[] = []
    const poolWords: number[] = []
    for (let slot = 0; slot < literalValues.length; slot++) {
        const literalSeed = protectedMode
            ? ((rng?.() ?? 0) * 0x100000000) >>> 0
            : 0
        entryInfo[slot] = { position: cursor, literalSeed }
        const encoded = protectedMode
            ? encodeProtectedLiteralPoolWords(literalValues[slot], literalSeed, cursor)
            : encodeLiteralPoolWords(literalValues[slot])
        for (let index = 0; index < encoded.length; index++) {
            poolWords.push(protectedMode ? encoded[index]! : ((encoded[index]! ^ literalPoolWordMask(cursor + index)) | 0))
        }
        cursor += encoded.length
    }
    if (protectedMode) {
        for (const placeholder of protectedLiteralPlaceholders) {
            const info = entryInfo[placeholder.slot]!
            programData[placeholder.poolPosOperandPos] = TEXT_DADA_MASK | info.position
        }
    } else {
        let index = 0
        while (index < codeLen) {
            if (!isLiteralFamily(programData[index])) {
                index += 1
                continue
            }

            if (index + 1 >= codeLen) {
                throw new Error('malformed literal opcode without operand')
            }

            const op = programData[index + 1]
            if (!isSmallNumber(op) && (op & TEXT_DADA_MASK) !== 0) {
                const slot = op ^ TEXT_DADA_MASK
                const position = entryInfo[slot]?.position
                if (!Number.isInteger(slot) || slot < 0 || slot >= literalValues.length || position === undefined) {
                    throw new Error(`malformed literal pool slot ${slot}`)
                }
                programData[index + 1] = TEXT_DADA_MASK | position
            }
            index += 2
        }
    }
    for (const word of poolWords) {
        programData.push(word)
    }
    return entryInfo
}

export function generateData(
    seg: Segment,
    fnRootToSegment: Map<ts.Node, Segment>,
    fnRootToBodyStart: Map<ts.Node, Op>,
    programData: number[],
    literalValues: any[],
    rng: () => number = () => 0,
    protectedLiteralPlaceholders: ProtectedLiteralPlaceholder[] = [],
    protectedMode = false
) {
    for (const op of seg) {
        if (op.length === 0) {
            continue
        }

        if (op.length === 1) {
            programData.push(maybeAlias(op.op, rng))
            continue
        }

        if (op.op === OpCode.NodeOffset) {
            const ptr: any = op.preData[0]
            const mode = op.preData[1]
            programData.push(maybeAlias(OpCode.Literal, rng))
            let offset: number
            if (ptr.kind !== undefined) {
                const nodePtr: ts.Node = ptr
                offset = mode === 'bodyStart'
                    ? fnRootToBodyStart.get(nodePtr)!.offset
                    : headOf(fnRootToSegment.get(nodePtr)!).offset
            } else {
                const opPtr: Op = ptr
                offset = opPtr.offset
            }
            if (!Number.isInteger(offset) || offset < 0) {
                throw new Error(`unresolved node offset ${offset}`)
            }
            programData.push(offset)
            continue
        }

        if (op.op === OpCode.NodeFunctionType) {
            const func: VariableRoot = op.preData[0]
            programData.push(maybeAlias(OpCode.Literal, rng))

            const hasAsterisk = (ts.isFunctionDeclaration(func) || ts.isFunctionExpression(func) || ts.isMethodDeclaration(func))
                && (func as any).asteriskToken != null
            const hasAsync = ((func as ts.FunctionDeclaration | ts.FunctionExpression | ts.MethodDeclaration | ts.ArrowFunction).modifiers?.some(
                (modifier: ts.Modifier | ts.ModifierLike) => modifier.kind === ts.SyntaxKind.AsyncKeyword
            ) ?? false)

            let resolvedType: FunctionTypes
            if (hasAsterisk && hasAsync) {
                switch (func.kind) {
                    case ts.SyntaxKind.FunctionDeclaration: resolvedType = FunctionTypes.AsyncGeneratorDeclaration; break
                    case ts.SyntaxKind.FunctionExpression: resolvedType = FunctionTypes.AsyncGeneratorExpression; break
                    case ts.SyntaxKind.MethodDeclaration: resolvedType = FunctionTypes.AsyncGeneratorMethod; break
                    default: throw new Error('unexpected async generator kind')
                }
            } else if (hasAsterisk) {
                switch (func.kind) {
                    case ts.SyntaxKind.FunctionDeclaration: resolvedType = FunctionTypes.GeneratorDeclaration; break
                    case ts.SyntaxKind.FunctionExpression: resolvedType = FunctionTypes.GeneratorExpression; break
                    case ts.SyntaxKind.MethodDeclaration: resolvedType = FunctionTypes.GeneratorMethod; break
                    default: throw new Error('unexpected generator kind')
                }
            } else if (hasAsync) {
                switch (func.kind) {
                    case ts.SyntaxKind.FunctionDeclaration: resolvedType = FunctionTypes.AsyncFunctionDeclaration; break
                    case ts.SyntaxKind.FunctionExpression: resolvedType = FunctionTypes.AsyncFunctionExpression; break
                    case ts.SyntaxKind.ArrowFunction: resolvedType = FunctionTypes.AsyncArrowFunction; break
                    case ts.SyntaxKind.MethodDeclaration: resolvedType = FunctionTypes.AsyncMethod; break
                    case ts.SyntaxKind.Constructor:
                        if (isStaticConstructorMethod(func)) {
                            resolvedType = FunctionTypes.AsyncMethod
                            break
                        }
                        throw new Error('unexpected async constructor kind')
                    default: throw new Error('unexpected async kind')
                }
            } else {
                if (ts.isConstructorDeclaration(func)) {
                    resolvedType = FunctionTypes.MethodDeclaration
                    if (!isStaticConstructorMethod(func)) {
                        const classNode = func.parent as ts.ClassLikeDeclaration
                        resolvedType = FunctionTypes.Constructor
                        if (classNode.heritageClauses?.some((clause) => clause.token === ts.SyntaxKind.ExtendsKeyword)) {
                            resolvedType = FunctionTypes.DerivedConstructor
                        }
                    }
                } else {
                    const typeMap: Record<number, FunctionTypes> = {
                        [ts.SyntaxKind.SourceFile]: FunctionTypes.SourceFile,
                        [ts.SyntaxKind.FunctionDeclaration]: FunctionTypes.FunctionDeclaration,
                        [ts.SyntaxKind.FunctionExpression]: FunctionTypes.FunctionExpression,
                        [ts.SyntaxKind.ArrowFunction]: FunctionTypes.ArrowFunction,
                        [ts.SyntaxKind.GetAccessor]: FunctionTypes.GetAccessor,
                        [ts.SyntaxKind.SetAccessor]: FunctionTypes.SetAccessor,
                        [ts.SyntaxKind.MethodDeclaration]: FunctionTypes.MethodDeclaration,
                    }
                    resolvedType = typeMap[func.kind]
                    if (resolvedType == null) {
                        throw new Error('unexpected function kind')
                    }
                }
            }

            programData.push(resolvedType)
            continue
        }

        if (op.op === OpCode.Literal && protectedMode && !isSmallNumber(op.preData[0])) {
            programData.push(maybeAlias(OpCode.ProtectedLiteral, rng))
        } else {
            programData.push(maybeAlias(op.op, rng))
        }
        switch (op.op) {
            case OpCode.Literal:
                if (isSmallNumber(op.preData[0])) {
                    programData.push(op.preData[0])
                } else {
                    let slot = literalValues.indexOf(op.preData[0])
                    if (slot < 0) {
                        slot = literalValues.length
                        literalValues.push(op.preData[0])
                    }
                    if (protectedMode) {
                        protectedLiteralPlaceholders.push({
                            opcodePos: programData.length - 1,
                            poolPosOperandPos: programData.length,
                            seedDeltaOperandPos: programData.length + 1,
                            slot,
                        })
                        programData.push(TEXT_DADA_MASK | slot)
                        programData.push(0)
                    } else {
                        programData.push(TEXT_DADA_MASK | slot)
                    }
                }
                break
            default:
                throw new Error(`Unhandled multi-word op ${op.op}`)
        }
    }
}

export function applyEncodingLayers(
    programData: number[],
    codeLength: number,
    perm: number[],
    globalSeed: number,
): Map<number, number> {
    const activeSeedAtPos = new Map<number, number>()
    let activeSeed = 0
    let pendingSeed: number | null = null

    let index = 0
    while (index < codeLength) {
        activeSeedAtPos.set(index, activeSeed)
        const rawOp = programData[index]!
        const key = getDerivedKey(activeSeed, index, globalSeed)
        const permuted = rawOp >= 0 && rawOp < perm.length ? perm[rawOp]! : rawOp
        programData[index] = blockTransform(permuted >>> 0, key)

        if (rawOp === OpCode.Reseed) {
            activeSeed = (pendingSeed ?? 0) >>> 0
            pendingSeed = null
            index += 1
        } else if (isLiteralFamily(rawOp)) {
            const rawOperand = programData[index + 1]!
            programData[index + 1] = blockTransform(rawOperand >>> 0, getDerivedKey(activeSeed, index + 1, globalSeed))
            pendingSeed = rawOperand
            index += 2
        } else if (isProtectedLiteralFamily(rawOp)) {
            programData[index + 1] = blockTransform(programData[index + 1]! >>> 0, getDerivedKey(activeSeed, index + 1, globalSeed))
            programData[index + 2] = blockTransform(programData[index + 2]! >>> 0, getDerivedKey(activeSeed, index + 2, globalSeed))
            pendingSeed = null
            index += 3
        } else {
            pendingSeed = null
            index += 1
        }
    }

    return activeSeedAtPos
}

export function collectUsedOpcodes(programData: number[], codeLength: number): number[] {
    const used = new Set<number>()

    if (!isEncodedProgram(programData)) {
        let index = 0
        while (index < codeLength) {
            const word = programData[index]!
            used.add(word)
            index += getOpcodeWordArity(word)
        }
        return Array.from(used)
    }

    const permSeed = getProgramSeedWord(programData)
    const globalSeed = (permSeed ^ OPCODE_SEED_MASK) >>> 0
    const perm = generateOpcodePermutation(permSeed)
    const inversePerm = new Array(perm.length)
    for (let index = 0; index < perm.length; index++) {
        inversePerm[perm[index]!] = index
    }

    let activeSeed = 0
    let pendingSeed: number | null = null
    let index = 0
    while (index < codeLength) {
        const decoded = blockInverseTransform(
            programData[index]! >>> 0,
            getDerivedKey(activeSeed, index, globalSeed)
        ) >>> 0
        const word = inversePerm[decoded] ?? decoded
        used.add(word)

        if (word === OpCode.Reseed) {
            activeSeed = (pendingSeed ?? 0) >>> 0
            pendingSeed = null
            index += 1
            continue
        }

        if (isLiteralFamily(word)) {
            pendingSeed = blockInverseTransform(
                programData[index + 1]! >>> 0,
                getDerivedKey(activeSeed, index + 1, globalSeed)
            ) >>> 0
            index += 2
            continue
        }

        if (isProtectedLiteralFamily(word)) {
            pendingSeed = null
            index += 3
            continue
        }

        pendingSeed = null
        index += 1
    }

    return Array.from(used)
}
