import { loadImage, type VmExports } from '../src/embed/image'
import { boot } from '../src/embed/session'
import { RustVmSession, VM_STATUS, type RustHostHandler } from './rust-vm-adapter'

export interface RustHostApi {
    /** Functions of the host. Only `setup` can reach them. */
    functions: Record<string, RustHostHandler>
    /**
     * Source of a function `(host, publish) => void` that runs in the VM before user code. It gets the functions
     * above as `host`, and calls `publish(name, value)` for each global that user code should have.
     */
    setup: string
}

export interface RustModules {
    wasm: WebAssembly.Module
    compiler: WebAssembly.Module
}

/** Continue from a portable snapshot of a session that had the same functions. */
export function restoreRustSession({ wasm, compiler }: RustModules, { functions }: RustHostApi, image: Uint8Array): RustVmSession {
    const session = new RustVmSession(boot(wasm), compiler)
    session.restore(image, Object.values(functions))
    return session
}

/** Clone a session from a fast same-build `snapshotImage` (works even while suspended at a host call). */
export function cloneRustSession({ wasm, compiler }: RustModules, { functions }: RustHostApi, image: Uint8Array, restoringImage = false): RustVmSession {
    const { vm } = loadImage(wasm, image)
    return bindRustSession(vm, compiler, functions, restoringImage)
}

/** The worker already restored its private memory and rebound the shared descriptors. */
export function bindRustSession(vm: VmExports, compiler: WebAssembly.Module, functions: RustHostApi['functions'], restoringImage = false): RustVmSession {
    const session = new RustVmSession(vm, compiler, restoringImage)
    session.bindHostFunctions(Object.values(functions))
    return session
}

/** Create a VM whose only additional globals are the ones that `setup` publishes. Only a `saveable` one has snapshots. */
export function createRustSession({ wasm, compiler }: RustModules, { functions, setup }: RustHostApi, saveable = false, fresh?: VmExports): RustVmSession {
    const session = new RustVmSession(saveable ? boot(wasm, fresh) : wasm, compiler)
    try {
        for (const [name, handler] of Object.entries(functions)) session.registerHostFunction(name, handler)

        // The VM can only define host functions as globals, so take them away before user code runs
        const [program] = session.compiler.compile(`(() => {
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
        if (session.loadExtraProgram(program) !== VM_STATUS.DONE) throw new Error('Failed to load the host setup')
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
