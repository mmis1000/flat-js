import { adaptCompiler } from './compiler-adapter'
import { findPrivateNames } from './image'
import type { CompiledModule, ModuleRequest, ModuleReference } from '../compiler/module'
import type { CompileOptions, DebugInfo } from '../compiler'
import { setProgramSource, setProgramFunctionSpans } from '../compiler/shared'

interface NativeExports {
    memory: WebAssembly.Memory
    compiler_input(length: number): number
    compiler_compile_script(flags: number): number
    compiler_compile_module?(flags: number): number
    compiler_compile_eval?(len: number, flags: number, evalFlags: number, bodyStart: number): number
    compiler_output(): number
    compiler_release_output?(): void
}

/** Decode one result before the next call reuses the compiler's memory. */
export function readCompilation(data: Uint32Array, source: string, module?: (value: CompiledModule) => void): [number[], DebugInfo] {
    let pos = 0
    function read() {
        if (pos >= data.length) throw new Error('Truncated compiler output')
        return data[pos++]
    }
    const string = () => {
        const length = read()
        let value = ''
        for (let i = 0; i < length; i++) value += String.fromCharCode(read())
        return value
    }
    if (read() !== 1) throw new Error('Unknown compiler output version')
    const status = read()
    if (status) {
        const line = read(), column = read(), message = string()
        if (status === 1) throw Object.assign(new SyntaxError(`${message} (${line}:${column - 1})`), { line, column })
        throw new Error(`Unsupported ${message} at byte ${line}`)
    }
    const codeLength = read(), wordCount = read(), zeros = read(), spans = read()
    const words = Array.from({ length: wordCount }, () => read() | 0)
    for (let i = 0; i < zeros; i++) words[read()] = -0
    setProgramSource(words, source)
    if (spans) setProgramFunctionSpans(words, Int32Array.from({ length: spans }, read))
    const length = read()
    const sourceMap: DebugInfo['sourceMap'] = Array.from({ length }, () => [read(), read(), read(), read()])
    const internals = Array.from({ length }, () => Boolean(read()))
    const scopeDebugMap = new Map<number, string[]>()
    for (let count = read(); count > 0; count--) scopeDebugMap.set(read(), Array.from({ length: read() }, string))
    const debugInfo: DebugInfo = { codeLength, sourceMap, internals, scopeDebugMap }
    const functions = string()
    if (functions) debugInfo.functions = functions
    if (read()) {
        const bodyOffset = read(), hasAwait = Boolean(read())
        debugInfo.moduleBodyOffset = bodyOffset
        const requests: ModuleRequest[] = Array.from({ length: read() }, () => {
            const specifier = string(), phase = string() as ModuleRequest['phase']
            const attributes = Object.create(null)
            for (let count = read(); count > 0; count--) attributes[string()] = string()
            return { specifier, phase, attributes }
        })
        const links = () => {
            const entries = new Map<string, ModuleReference | string>()
            for (let count = read(); count > 0; count--) {
                const local = string(), index = read(), name = read() ? string() : null
                entries.set(local, index ? { request: requests[index - 1], name } : name!)
            }
            return entries
        }
        const imports = links() as Map<string, ModuleReference>
        const exports = links()
        const stars = Array.from({ length: read() }, () => requests[read()])
        module?.({ source, program: words, ...(length ? { debugInfo } : {}), bodyOffset, hasAwait, requests, imports, exports, stars })
    }
    if (pos !== data.length) throw new Error('Unexpected compiler output')
    return [words, debugInfo]
}

export function nativeCompile(module: WebAssembly.Module) {
    return bindCompiler(new WebAssembly.Instance(module).exports as unknown as NativeExports)
}

function bindCompiler(wasm: NativeExports) {
    return (source: string, options: CompileOptions = {}, acceptModule?: (value: CompiledModule) => void): [number[], DebugInfo] => {
        const flags = (options.evalMode ? 1 : 0) | (options.withStrict ? 2 : 0)
            | (options.preserveRuntimeBindingNames ? 4 : 0) | (options.range ? 8 : 0) | (options.runtimeEval ? 16 : 0)
            | (options.moduleBody ? 32 : 0) | (options.debug ? 64 : 0)
        const evalFlags = (options.runtimeEval ? 1 : 0) | (options.withStrict ? 2 : 0)
            | (options.allowDirectEvalNewTarget ? 4 : 0) | (options.allowDirectEvalSuperProperty ? 8 : 0)
            | (options.inClassInitializer ? 16 : 0) | (options.allowDirectEvalSuperCall ? 32 : 0)
        let compile = wasm.compiler_compile_script
        if (options.moduleBody) {
            if (!wasm.compiler_compile_module) throw new Error('This compiler build omits module support')
            compile = wasm.compiler_compile_module
        } else if (options.runtimeEval || (evalFlags & ~2) || options.dynamicBodyStart || options.hasPrivateName) {
            const compileEval = wasm.compiler_compile_eval
            if (!compileEval) throw new Error('This compiler build omits eval context support')
            compile = flags => compileEval(source.length, flags, evalFlags, options.dynamicBodyStart || 0)
        }
        const names = options.hasPrivateName ? findPrivateNames(source).filter(options.hasPrivateName) : []
        const text = source + names.join('\0')
        const ptr = wasm.compiler_input(text.length)
        const input = new Uint16Array(wasm.memory.buffer, ptr, text.length)
        for (let i = 0; i < text.length; i++) input[i] = text.charCodeAt(i)
        const length = compile(flags)
        try {
            return readCompilation(new Uint32Array(wasm.memory.buffer, wasm.compiler_output(), length), source, acceptModule)
        } finally {
            wasm.compiler_release_output?.()
        }
    }
}

export function nativeModule(module: WebAssembly.Module) {
    return moduleCompiler(nativeCompile(module))
}

function moduleCompiler(compile: ReturnType<typeof nativeCompile>) {
    return (source: string, options: { range?: boolean } = {}): CompiledModule => {
        let result: CompiledModule | undefined
        compile(source, { range: options.range, moduleBody: true }, value => { result = value })
        if (!result) throw new Error('Compiler did not return module metadata')
        return result
    }
}

/** Script and module compilation with debug metadata, sharing one WASM instance. */
export function nativeCompilerBindings(module: WebAssembly.Module) {
    const compile = nativeCompile(module)
    return { compile, compileModule: moduleCompiler(compile) }
}

/** Use a standalone compiler module in sessions that accept a custom compiler. */
export function createNativeCompiler(module: WebAssembly.Module) {
    const { compile, compileModule } = nativeCompilerBindings(module)
    return adaptCompiler(compile, compileModule)
}

/** Bind a compiler linked into a VM to that instance's memory. */
export function linkedCompiler(vm: import('./image').VmExports) {
    const compile = bindCompiler(vm as unknown as NativeExports)
    return adaptCompiler(compile, moduleCompiler(compile))
}
