import type { RustModules } from './rust-host';
export declare const loadLinearVm: () => Promise<WebAssembly.Module>;
/** Share compiled modules across runs. Each session owns its own memory. */
export declare function loadRustModules(vm?: Promise<WebAssembly.Module>): Promise<RustModules>;
