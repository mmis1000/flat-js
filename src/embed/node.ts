/** The embedding API for Node.js, which finds the WebAssembly file itself. */
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { createSession as create, restoreSession as restore, type CreateOptions } from './index'
import type { Session } from './runtime'

export * from './runtime'
export { compiler } from './compiler'
export { createWorkerCompiler, type WorkerCompiler, type WorkerCompilerOptions } from './worker-compiler'

export type NodeOptions = Omit<CreateOptions, 'wasm'> & { wasm?: WebAssembly.Module }

let cached: WebAssembly.Module | undefined

/** The VM of this package. It is compiled once. */
export function loadWasm(): WebAssembly.Module {
    // Relative to both src/embed and lib/embed
    cached ??= new WebAssembly.Module(readFileSync(resolve(__dirname, '../../lib/wasm-lab/core-rust-linear.wasm')))
    return cached
}

export function createSession(options: NodeOptions = {}): Session {
    return create({ wasm: loadWasm(), ...options })
}

export function restoreSession(image: Uint8Array, options: NodeOptions = {}): Session {
    return restore(image, { wasm: loadWasm(), ...options })
}
