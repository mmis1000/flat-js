/** The default compiler. It needs TypeScript, so runtimes that only run bytecode leave it out. */
import { compile, type CompileOptions, type DebugInfo } from '../compiler'
import { compileModule as compileModuleSource } from '../compiler/module'
import { EvalFlag, getProgramFunctionSpans, getProgramSource } from '../compiler/shared'
import type { Bytecode } from './bytecode'

/** What `eval` and `new Function` need from the place they are called from */
export interface EvalContext {
    /** As given by `vm_compile_flags` */
    flags: number
    /** The private names in the source that the surrounding classes declare, with their `#` */
    privateNames: string[]
    /** As given by `vm_compile_body_start` */
    bodyStart?: number
}

export interface Compiler {
    script(source: string, name: string): Bytecode | Promise<Bytecode>
    module(source: string, url: string): Bytecode | Promise<Bytecode>
    eval(source: string, context: EvalContext): Bytecode | Promise<Bytecode>
}

function toLines(info: DebugInfo | undefined): number[] {
    const lines: number[] = []
    let last = ''
    info?.sourceMap.forEach((range, offset) => {
        if (!range) return
        const [line, column] = range
        const key = `${line}:${column}`
        if (key === last) return
        last = key
        lines.push(offset, line + 1, column + 1)
    })
    return lines
}

function pack(name: string, words: number[], info?: DebugInfo): Bytecode {
    return {
        name,
        words,
        source: getProgramSource(words) ?? '',
        spans: Array.from(getProgramFunctionSpans(words) ?? []),
        lines: toLines(info),
    }
}

function compileWith(name: string, source: string, options: CompileOptions): Bytecode {
    const [words, info] = compile(source, { evalMode: true, range: true, ...options })
    return pack(name, words, info)
}

export const compiler = {
    script: (source, name) => compileWith(name, source, {}),
    eval: (source, { flags, privateNames, bodyStart }) => compileWith('eval', source, {
        runtimeEval: (flags & EvalFlag.RuntimeEval) !== 0,
        withStrict: (flags & EvalFlag.Strict) !== 0,
        allowDirectEvalNewTarget: (flags & EvalFlag.NewTarget) !== 0,
        allowDirectEvalSuperProperty: (flags & EvalFlag.SuperProperty) !== 0,
        allowDirectEvalSuperCall: (flags & EvalFlag.SuperCall) !== 0,
        inClassInitializer: (flags & EvalFlag.InClassInitializer) !== 0,
        dynamicBodyStart: bodyStart,
        hasPrivateName: name => privateNames.includes(name),
    }),
    module(source, url) {
        const compiled = compileModuleSource(source, { range: true })
        const indexOf = new Map(compiled.requests.map((request, i) => [request, i]))
        const requests = compiled.requests.map(({ specifier, attributes, phase }) => {
            if (phase === 'source') throw new SyntaxError('Source phase imports are not supported')
            const unknown = Object.keys(attributes).find(key => key !== 'type')
            if (unknown !== undefined) throw new SyntaxError(`Import attribute '${unknown}' is not supported`)
            return { specifier, type: attributes.type ?? '', deferred: phase === 'defer' }
        })
        return {
            ...pack(url, compiled.program, compiled.debugInfo),
            module: {
                requests,
                imports: [...compiled.imports].map(([local, ref]) => [local, indexOf.get(ref.request)!, ref.name]),
                exports: [...compiled.exports].map(([name, ref]) =>
                    [name, typeof ref === 'string' ? ref : [indexOf.get(ref.request)!, ref.name]]),
                stars: compiled.stars.map(request => indexOf.get(request)!),
                hasAwait: compiled.hasAwait,
                bodyOffset: compiled.bodyOffset,
            },
        }
    },
} satisfies Compiler
