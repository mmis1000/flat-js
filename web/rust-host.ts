import { compile } from '../src'
import { RustVmSession, VM_STATUS, type RustHostHandler } from './rust-vm-adapter'

export interface RustHostApi {
    /** Functions of the host. Only `setup` can reach them. */
    functions: Record<string, RustHostHandler>
    /**
     * Source of a function `(host, publish) => void` that runs in the VM before user code. It gets the functions
     * above as `host`, and calls `publish(name, value)` for each global that user code should have.
     */
    setup: string
    /** Makes `Math.random` repeat the same numbers. Default: a random seed */
    seed?: bigint
}

/** Create a VM whose only additional globals are the ones that `setup` publishes. */
export function createRustSession(wasmModule: WebAssembly.Module, { functions, setup, seed }: RustHostApi): RustVmSession {
    const session = new RustVmSession(new WebAssembly.Instance(wasmModule), (src, flags, hasPrivateName) => {
        const [words] = compile(src, {
            evalMode: true,
            runtimeEval: (flags & 1) !== 0,
            withStrict: (flags & 2) !== 0,
            allowDirectEvalNewTarget: (flags & 4) !== 0,
            allowDirectEvalSuperProperty: (flags & 8) !== 0,
            inClassInitializer: (flags & 16) !== 0,
            hasPrivateName,
        })
        return words
    })
    try {
        if (seed !== undefined) session.seedRandom(seed)
        for (const [name, handler] of Object.entries(functions)) session.registerHostFunction(name, handler)

        // The VM can only define host functions as globals, so take them away before user code runs
        const [program] = compile(`(() => {
            const host = { __proto__: null }
            for (const name of ${JSON.stringify(Object.keys(functions))}) {
                host[name] = globalThis[name]
                delete globalThis[name]
            }
            const publish = (name, value) => {
                Object.defineProperty(globalThis, name, { value, writable: true, configurable: true })
            }
            ;(${setup})(host, publish)
        })()`, { evalMode: true })
        if (session.loadProgram(program) !== VM_STATUS.DONE) throw new Error('Failed to load the host setup')
        for (;;) {
            const status = session.step(50000)
            if (status === VM_STATUS.DONE) return session
            if (status === VM_STATUS.THROWN) throw new Error('Host setup failed: ' + session.formatError())
            if (status === VM_STATUS.ERROR) throw new Error('Host setup failed: ' + session.formatVmError())
        }
    } catch (error) {
        session.dispose()
        throw error
    }
}
