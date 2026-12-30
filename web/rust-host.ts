import { compile } from '../src'
import { EvalFlag } from '../src/compiler/shared'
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

function newSession(vm: ConstructorParameters<typeof RustVmSession>[0], restoringImage = false): RustVmSession {
    return new RustVmSession(vm, (src, flags, hasPrivateName) => {
        const [words] = compile(src, {
            evalMode: true,
            runtimeEval: (flags & EvalFlag.RuntimeEval) !== 0,
            withStrict: (flags & EvalFlag.Strict) !== 0,
            allowDirectEvalNewTarget: (flags & EvalFlag.NewTarget) !== 0,
            allowDirectEvalSuperProperty: (flags & EvalFlag.SuperProperty) !== 0,
            allowDirectEvalSuperCall: (flags & EvalFlag.SuperCall) !== 0,
            inClassInitializer: (flags & EvalFlag.InClassInitializer) !== 0,
            hasPrivateName,
        })
        return words
    }, restoringImage)
}

/** Continue from a portable snapshot of a session that had the same functions. */
export function restoreRustSession(wasmModule: WebAssembly.Module, { functions }: RustHostApi, image: Uint8Array): RustVmSession {
    const session = newSession(boot(wasmModule))
    session.restore(image, Object.values(functions))
    return session
}

/** Clone a session from a fast same-build `snapshotImage` (works even while suspended at a host call). */
export function cloneRustSession(wasmModule: WebAssembly.Module, { functions }: RustHostApi, image: Uint8Array, restoringImage = false): RustVmSession {
    const { vm } = loadImage(wasmModule, image)
    return bindRustSession(vm, functions, restoringImage)
}

/** The worker already restored its private memory and rebound the shared descriptors. */
export function bindRustSession(vm: VmExports, functions: RustHostApi['functions'], restoringImage = false): RustVmSession {
    const session = newSession(vm, restoringImage)
    session.bindHostFunctions(Object.values(functions))
    return session
}

/** Create a VM whose only additional globals are the ones that `setup` publishes. Only a `saveable` one has snapshots. */
export function createRustSession(wasmModule: WebAssembly.Module, { functions, setup }: RustHostApi, saveable = false, fresh?: VmExports): RustVmSession {
    const session = newSession(saveable ? boot(wasmModule, fresh) : wasmModule)
    try {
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
