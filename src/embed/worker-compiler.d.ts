import type { Bytecode } from './bytecode';
import type { Compiler } from './compiler';
export interface WorkerCompilerOptions {
    /** Time for one source text. Default: 5,000 */
    timeoutMs?: number;
    /** Heap of the worker in megabytes. Default: 256 */
    memoryMb?: number;
    /** Compiled `worker-entry.js`. Only needed if the package is bundled. */
    entry?: string;
}
export interface WorkerCompiler extends Compiler {
    script(source: string, name: string): Promise<Bytecode>;
    module(source: string, url: string): Promise<Bytecode>;
    eval(...args: Parameters<Compiler['eval']>): Promise<Bytecode>;
    close(): void;
}
export interface CompileReply {
    code?: Bytecode;
    error?: {
        name: string;
        message: string;
    };
}
export declare function createWorkerCompiler(options?: WorkerCompilerOptions): WorkerCompiler;
