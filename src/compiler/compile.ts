import { checkDynamicFunction, createScriptTree, parseScript } from './script-grammar'
import * as ts from 'typescript'

import { collectEvalTaintedFunctions, linkScopes, markParent, resolveScopes, searchFunctionAndScope, wrapIfFunctions, type Functions, type ParentMap, type ScopeChild, type Scopes } from './analysis'
import { generateSegment, type Op, type Segment } from './codegen'
import { describeFunctions } from './function-table'
import { finalizeLiteralPool, genOffset, generateData } from './encoding'
import { getNodeSourceSpan } from './codegen/helpers'
import { OpCode, setProgramFunctionSpans, setProgramSource, type ProgramScopeDebugMap } from './shared'

export type CompileOptions = {
    /** prints debug info to stdout */
    debug?: boolean
    /** Internal entry for the validated Module goal. */
    moduleBody?: boolean
    anonymousDefault?: string
    skipRanges?: [number, number][]
    /** Source ranges parsed as if parenthesized. Node positions still refer to the original source. */
    groupRanges?: [number, number][]
    /** generate sourcemap */
    range?: boolean
    /** Keep the names of variables that are found by position, for snapshots that refer to them */
    preserveRuntimeBindingNames?: boolean
    /** generate with eval result op inserted */
    evalMode?: boolean
    /** use EvalDeclarationInstantiation source-file entry semantics; internal runtime eval only */
    runtimeEval?: boolean
    /** force strict-mode source semantics for direct eval / synthetic entry points */
    withStrict?: boolean
    /** direct eval inherited a lexical NewTarget binding from its caller */
    allowDirectEvalNewTarget?: boolean
    /** direct eval inherited a lexical super binding from its caller */
    allowDirectEvalSuperProperty?: boolean
    /** direct eval runs in a derived constructor, or in an arrow function of one */
    allowDirectEvalSuperCall?: boolean
    /** Direct eval inherits the private environment and class initialization context. */
    hasPrivateName?: (name: string) => boolean
    inClassInitializer?: boolean
    /** The source is a function made by `Function` or a relative, with its body from here on */
    dynamicBodyStart?: number
}

export type DebugInfo = {
    sourceMap: [number, number, number, number][]
    internals: boolean[]
    scopeDebugMap: ProgramScopeDebugMap
    /** Byte length of executable code (words before literal pool tail). */
    codeLength: number
    moduleBodyOffset?: number
    /** See `describeFunctions`. Only with `preserveRuntimeBindingNames` */
    functions?: string
}

function createLocationMap(src: string) {
    const locationMap = new Map<number, [number, number]>()
    let row = 0
    let col = 0
    for (let i = 0; i < src.length + 1; i++) {
        locationMap.set(i, [row, col])
        if (src[i] === '\n') {
            row += 1
            col = 0
        } else {
            col++
        }
    }
    return locationMap
}

function toSourceRange(locationMap: Map<number, [number, number]>, start: number, end: number): [number, number, number, number] {
    const startPos = locationMap.get(start)!
    const endPos = locationMap.get(end)!
    return [startPos[0], startPos[1], endPos[0], endPos[1]]
}

function parseWithGroups(src: string, ranges: [number, number][], language: ts.CreateSourceFileOptions): ts.SourceFile {
    const inserts = ranges
        .flatMap(([start, end]) => [{ at: start, text: '(' }, { at: end, text: ')' }])
        .sort((a, b) => a.at - b.at)
    let grouped = ''
    let cursor = 0
    // Offsets of the inserted characters within the grouped text.
    const inserted: number[] = []
    for (const { at, text } of inserts) {
        grouped += src.slice(cursor, at)
        inserted.push(grouped.length)
        grouped += text
        cursor = at
    }
    grouped += src.slice(cursor)

    const sourceNode = ts.createSourceFile('output.ts', grouped, language, true, ts.ScriptKind.TS)
    const toOriginal = (pos: number) => {
        let low = 0
        let high = inserted.length
        while (low < high) {
            const mid = (low + high) >> 1
            if (inserted[mid]! < pos) low = mid + 1
            else high = mid
        }
        return pos - low
    }
    const restore = (range: ts.TextRange) => {
        // Synthesized missing nodes use negative positions.
        if (range.pos >= 0) ts.setTextRange(range, { pos: toOriginal(range.pos), end: toOriginal(range.end) })
    }
    const visit = (node: ts.Node) => {
        restore(node)
        ts.forEachChild(node, visit, (nodes) => {
            restore(nodes)
            nodes.forEach(visit)
        })
    }
    visit(sourceNode)
    sourceNode.text = src
    return sourceNode
}

export function compile(src: string, {
    moduleBody = false,
    preserveRuntimeBindingNames = false,
    anonymousDefault,
    skipRanges,
    groupRanges,
    debug = false,
    range = false,
    evalMode = false,
    runtimeEval = false,
    withStrict = moduleBody,
    allowDirectEvalNewTarget = false,
    allowDirectEvalSuperProperty = false,
    allowDirectEvalSuperCall = false,
    hasPrivateName,
    inClassInitializer = false,
    dynamicBodyStart,
}: CompileOptions = {}): [number[], DebugInfo] {
    const parentMap: ParentMap = new Map()
    const scopes: Scopes = new Map()
    const functions: Functions = new Set()
    const scopeChild: ScopeChild = new Map()

    if (dynamicBodyStart) checkDynamicFunction(src, dynamicBodyStart)
    const script = moduleBody ? undefined : parseScript(src, {
        strict: withStrict,
        newTarget: allowDirectEvalNewTarget,
        superProperty: allowDirectEvalSuperProperty,
        superCall: allowDirectEvalSuperCall,
        hasPrivateName,
        inClassInitializer,
    })
    const normalizedSrc = script?.source ?? src
    // The module parser separates imports/exports before code generation. Keep
    // the Module parse goal even when no syntax marker remains (e.g. await []).
    const language: ts.CreateSourceFileOptions = { languageVersion: ts.ScriptTarget.ESNext }
    if (moduleBody) {
        language.setExternalModuleIndicator = file => { Object.assign(file, { externalModuleIndicator: true }) }
    }
    const sourceNode = script ? createScriptTree(script.source, script.tree)
        : groupRanges && groupRanges.length > 0
        ? parseWithGroups(normalizedSrc, groupRanges, language)
        : ts.createSourceFile('output.ts', normalizedSrc, language, true, ts.ScriptKind.TS)
    if (skipRanges && skipRanges.length > 0) {
        const kept = sourceNode.statements.filter(stmt => {
            const start = stmt.getStart(sourceNode)
            return !skipRanges.some(([s, e]) => start >= s && start < e)
        })
        if (kept.length !== sourceNode.statements.length) {
            const arr = ts.factory.createNodeArray(kept)
            ;(sourceNode as { statements: ts.NodeArray<ts.Statement> }).statements = arr
        }
    }
    const locationMap = createLocationMap(normalizedSrc)

    wrapIfFunctions(sourceNode)
    markParent(sourceNode, parentMap)
    searchFunctionAndScope(sourceNode, parentMap, functions, scopes)
    const hoistedBlockFunctions = resolveScopes(sourceNode, parentMap, functions, scopes, withStrict, anonymousDefault, !dynamicBodyStart)
    linkScopes(sourceNode, parentMap, scopes, scopeChild)
    const evalTaintedFunctions = collectEvalTaintedFunctions(sourceNode, parentMap, functions)

    const program: Segment[] = []
    const functionToSegment = new Map<ts.Node, Segment>()
    const functionToBodyStart = new Map<ts.Node, Op>()

    for (const item of functions) {
        const generated = generateSegment(item, scopes, parentMap, functions, evalTaintedFunctions, {
            anonymousDefault: item === sourceNode ? anonymousDefault : undefined,
            withPos: range,
            insideEval: runtimeEval,
            withEval: (item.kind === ts.SyntaxKind.SourceFile) && evalMode,
            withRuntimeEval: (item.kind === ts.SyntaxKind.SourceFile) && runtimeEval,
            withStrict,
            preserveRuntimeBindingNames: preserveRuntimeBindingNames || moduleBody || debug || range,
            hoistedBlockFunctions
        })
        program.push(generated)
        functionToSegment.set(item, generated)
        const bodyStart = generated.find((op: any) => op.bodyStartMarker) as Op | undefined
        if (!bodyStart) {
            throw new Error('missing function body start marker')
        }
        functionToBodyStart.set(item, bodyStart)
    }

    const flattened = program.flat()

    genOffset(flattened)

    if (debug) {
        /*
        console.error(flattened.map(it => {
            let res = `${it.offset < 10 ? '00' + it.offset : it.offset < 100 ? '0' + it.offset : it.offset} ${OpCode[it.op]} `
            return res
        }).join('\r\n'))
        */
    }

    const literalValues: any[] = []
    const programData: number[] = []
    const scopeDebugMap: ProgramScopeDebugMap = new Map()
    const sourceMap: [number, number, number, number][] = []
    const internals: boolean[] = []

    if (range || debug) {
        for (const item of flattened) {
            if (item.scopeDebugNames && item.scopeDebugNames.length > 0) {
                scopeDebugMap.set(item.offset, [...item.scopeDebugNames])
            }
        }
    }

    if (range) {
        for (const item of flattened) {
            const start = item.offset
            const end = item.offset + item.length
            for (let index = start; index < end; index++) {
                sourceMap[index] = toSourceRange(locationMap, item.source!.start, item.source!.end)
                internals[index] = item.internal
                    || item.op === OpCode.DeTDZ
                    || item.op === OpCode.FreezeVariable
                    || item.op === OpCode.NodeFunctionType
                    || item.op === OpCode.NextEntry
                    || item.op === OpCode.Pop
                    || item.op === OpCode.DuplicateSecond
                    || item.op === OpCode.Swap
                    || item.op === OpCode.Jump
                    || item.op === OpCode.JumpIf
                    || item.op === OpCode.JumpIfAndKeep
                    || item.op === OpCode.JumpIfNot
                    || item.op === OpCode.JumpIfNotAndKeep
                    || item.op === OpCode.NodeOffset
            }
        }
    }

    generateData(flattened, functionToSegment, functionToBodyStart, programData, literalValues)

    const codeLength = programData.length

    finalizeLiteralPool(programData, literalValues)
    setProgramSource(programData, src)

    const spanEntries: number[] = []
    const classCtorMap = new Map<ts.Node, ts.ClassLikeDeclaration>()
    for (const item of flattened) {
        if (item.op === OpCode.CreateClass && item.classNode) {
            const [s, e] = getNodeSourceSpan(item.classNode, sourceNode)
            if (e > s) {
                spanEntries.push(item.offset, s, e)
            }
            if (item.classCtor) {
                classCtorMap.set(item.classCtor, item.classNode)
            }
        }
    }
    for (const [fnNode, seg] of functionToSegment) {
        if (fnNode === sourceNode || seg.length === 0) continue
        const targetNode = classCtorMap.get(fnNode) ?? fnNode
        const [s, e] = getNodeSourceSpan(targetNode, sourceNode)
        if (e > s) {
            spanEntries.push(seg[0]!.offset, s, e)
        }
    }
    if (spanEntries.length > 0) {
        setProgramFunctionSpans(programData, new Int32Array(spanEntries))
    }

    const info: DebugInfo = { sourceMap, internals, scopeDebugMap, codeLength }
    if (preserveRuntimeBindingNames) {
        const places = [...functionToSegment].map(([node, segment]) => ({ node, entry: segment[0]!.offset, body: functionToBodyStart.get(node)!.offset }))
        info.functions = describeFunctions(places, scopes, parentMap, functions)
    }
    if (moduleBody) info.moduleBodyOffset = functionToBodyStart.get(sourceNode)!.offset
    return [programData, info]
}
