import { type CreateOptions } from './index';
import type { Session } from './runtime';
export * from './runtime';
export { createNativeCompiler } from './native-compiler';
export { compiler } from './compiler';
export { createWorkerCompiler, type WorkerCompiler, type WorkerCompilerOptions } from './worker-compiler';
export type NodeOptions = Omit<CreateOptions, 'wasm'> & {
    wasm?: WebAssembly.Module;
};
/** Compiled worker VM with an imported shared arena. */
export declare function loadParallelWasm(): WebAssembly.Module;
/** The VM of this package. It is compiled once. */
export declare function loadWasm(): WebAssembly.Module;
export declare function createSession(options?: NodeOptions): Session;
export declare function restoreSession(image: Uint8Array, options?: NodeOptions): Session;
