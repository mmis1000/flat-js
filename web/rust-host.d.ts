import { type VmExports } from '../src/embed/image';
import { RustVmSession, type RustHostHandler } from './rust-vm-adapter';
export interface RustHostApi {
    /** Functions of the host. Only `setup` can reach them. */
    functions: Record<string, RustHostHandler>;
    /**
     * Source of a function `(host, publish) => void` that runs in the VM before user code. It gets the functions
     * above as `host`, and calls `publish(name, value)` for each global that user code should have.
     */
    setup: string;
}
export interface RustModules {
    wasm: WebAssembly.Module;
    compiler: WebAssembly.Module;
}
/** Continue from a portable snapshot of a session that had the same functions. */
export declare function restoreRustSession({ wasm, compiler }: RustModules, { functions }: RustHostApi, image: Uint8Array): RustVmSession;
/** Clone a session from a fast same-build `snapshotImage` (works even while suspended at a host call). */
export declare function cloneRustSession({ wasm, compiler }: RustModules, { functions }: RustHostApi, image: Uint8Array, restoringImage?: boolean): RustVmSession;
/** The worker already restored its private memory and rebound the shared descriptors. */
export declare function bindRustSession(vm: VmExports, compiler: WebAssembly.Module, functions: RustHostApi['functions'], restoringImage?: boolean): RustVmSession;
/** Create a VM whose only additional globals are the ones that `setup` publishes. Only a `saveable` one has snapshots. */
export declare function createRustSession({ wasm, compiler }: RustModules, { functions, setup }: RustHostApi, saveable?: boolean, fresh?: VmExports): RustVmSession;
