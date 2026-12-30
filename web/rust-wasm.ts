import compilerUrl from '../lib/wasm-lab/flat-js-compiler.wasm'
import vmUrl from '../lib/wasm-lab/core-rust-linear.wasm'
import type { RustModules } from './rust-host'

async function load(url: string): Promise<WebAssembly.Module> {
    const response = await fetch(url)
    if (!response.ok) throw new Error(`Failed to fetch WASM (${response.status}): ${url}`)
    return WebAssembly.compile(await response.arrayBuffer())
}

const cache = new Map<string, Promise<WebAssembly.Module>>()

function cached(url: string) {
    let module = cache.get(url)
    if (!module) {
        module = load(url).catch(error => {
            cache.delete(url)
            throw error
        })
        cache.set(url, module)
    }
    return module
}

export const loadLinearVm = () => cached(vmUrl)

/** Share compiled modules across runs. Each session owns its own memory. */
export async function loadRustModules(vm = loadLinearVm()): Promise<RustModules> {
    const [wasm, compiler] = await Promise.all([vm, cached(compilerUrl)])
    return { wasm, compiler }
}
