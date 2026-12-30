import type { Bytecode } from './bytecode'
import { adaptCompiler } from './compiler-adapter'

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

/** Load the TypeScript compiler when the session first uses it. */
export const compiler = adaptCompiler(
    (source, options) => require('../compiler').compile(source, options),
    (source, options) => require('../compiler/module').compileModule(source, options),
)
