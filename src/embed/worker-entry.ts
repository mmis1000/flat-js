import { parentPort } from 'node:worker_threads'
import type { Bytecode } from './bytecode'
import { compiler } from './compiler'
import type { CompileReply } from './worker-compiler'

parentPort!.on('message', ([kind, ...args]: [keyof typeof compiler, string, never]) => {
    let reply: CompileReply
    try {
        reply = { code: (compiler[kind] as (...args: unknown[]) => Bytecode)(...args) }
    } catch (error) {
        const { name, message } = error instanceof Error ? error : new Error(String(error))
        reply = { error: { name, message } }
    }
    parentPort!.postMessage(reply)
})
parentPort!.postMessage('ready')
