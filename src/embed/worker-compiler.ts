/** Compiles untrusted source in a worker thread, where it can be stopped. */
import { resolve } from 'node:path'
import { Worker } from 'node:worker_threads'
import type { Bytecode } from './bytecode'
import type { Compiler } from './compiler'

export interface WorkerCompilerOptions {
    /** Time for one source text. Default: 5,000 */
    timeoutMs?: number
    /** Heap of the worker in megabytes. Default: 256 */
    memoryMb?: number
    /** Compiled `worker-entry.js`. Only needed if the package is bundled. */
    entry?: string
}

export interface WorkerCompiler extends Compiler {
    script(source: string, name: string): Promise<Bytecode>
    module(source: string, url: string): Promise<Bytecode>
    eval(...args: Parameters<Compiler['eval']>): Promise<Bytecode>
    close(): void
}

export interface CompileReply {
    code?: Bytecode
    error?: { name: string; message: string }
}

type Task = { request: [keyof Compiler, ...unknown[]]; resolve(code: Bytecode): void; reject(error: Error): void }

export function createWorkerCompiler(options: WorkerCompilerOptions = {}): WorkerCompiler {
    const { timeoutMs = 5000, memoryMb = 256, entry = resolve(__dirname, '../../lib/embed/worker-entry.js') } = options
    const tasks: Task[] = []
    let worker: Worker | undefined
    let ready = false
    let current: Task | undefined
    let timer: ReturnType<typeof setTimeout> | undefined
    let closed = false

    /** End the current task. A failed worker is replaced by the next task. */
    const finish = (error?: Error, code?: Bytecode) => {
        const task = current
        current = undefined
        clearTimeout(timer)
        if (code) task?.resolve(code)
        else task?.reject(error!)
        next()
    }
    const drop = (error: Error) => {
        const old = worker
        worker = undefined
        ready = false
        old?.removeAllListeners()
        // Terminating emits no useful errors
        old?.on('error', () => {})
        void old?.terminate()
        if (current) finish(error)
    }
    const next = () => {
        if (current || closed) return
        const task = tasks.shift()
        if (!task) return worker?.unref()
        current = task
        if (!worker) {
            worker = new Worker(entry, { resourceLimits: { maxOldGenerationSizeMb: memoryMb } })
            worker.on('message', (reply: CompileReply | 'ready') => {
                if (reply === 'ready') {
                    ready = true
                    return start()
                }
                if (reply.code) return finish(undefined, reply.code)
                const { name, message } = reply.error!
                finish(Object.assign(name === 'SyntaxError' ? new SyntaxError(message) : new Error(message), { name }))
            })
            worker.on('error', (error: Error & { code?: string }) => {
                drop(error.code === 'ERR_WORKER_OUT_OF_MEMORY' ? new RangeError('The source needs too much memory to compile') : error)
            })
            worker.on('exit', () => drop(new Error('The compiler stopped')))
        }
        worker.ref()
        if (ready) start()
    }
    const start = () => {
        timer = setTimeout(() => drop(new RangeError('The source takes too long to compile')), timeoutMs)
        worker!.postMessage(current!.request)
    }
    const run = (...request: Task['request']) => new Promise<Bytecode>((resolve, reject) => {
        if (closed) throw new Error('The compiler is closed')
        tasks.push({ request, resolve, reject })
        next()
    })
    return {
        script: (source, name) => run('script', source, name),
        module: (source, url) => run('module', source, url),
        eval: (source, context) => run('eval', source, context),
        close() {
            closed = true
            const error = new Error('The compiler is closed')
            for (const task of tasks.splice(0)) task.reject(error)
            drop(error)
        },
    }
}
