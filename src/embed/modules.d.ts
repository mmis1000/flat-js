/** Loads module graphs and links them inside the VM. The VM evaluates them, including top-level `await`. */
import { type Bytecode, type ModuleLink } from './bytecode';
import { type VmExports } from './image';
export interface ModuleRecord {
    key: string;
    link: ModuleLink;
    /** Keys of the requested modules, in the order of `link.requests` */
    deps: string[];
    /** Handle in the VM */
    id: number;
}
/** How the VM reads the data of a `ValueModule`: `MODULE_VALUE_*` in `bytecode.rs` */
declare const VALUE_KINDS: {
    bytes: number;
    text: number;
    json: number;
    host: number;
};
/** A module whose default export is data. The VM makes the value itself, so no source has to be compiled. */
export interface ValueModule {
    url: string;
    type: keyof typeof VALUE_KINDS;
    data: Uint8Array;
    /** For a module that exports the values of others instead */
    link?: ModuleLink;
}
/** A module whose exports are the default exports of `members`, by name. It needs no compiler either. */
export declare function facade(url: string, members: Map<string, string>): ValueModule;
interface LoadedModule extends Omit<ModuleRecord, 'id'> {
    code: Bytecode;
    value?: ValueModule;
}
export type Graph = Map<string, LoadedModule | ModuleRecord>;
export interface ModuleHooks {
    resolve(specifier: string, referrer: string): string;
    load(url: string, type: string): Promise<Bytecode | ValueModule>;
}
export declare class ModuleRegistry {
    #private;
    readonly hooks: ModuleHooks;
    /** Modules that the VM has */
    readonly records: Map<string, ModuleRecord>;
    constructor(hooks: ModuleHooks, records?: ModuleRecord[]);
    /** Load a module and everything it needs. `code` is given for a module that is evaluated directly. */
    load(url: string, type: string, code?: Bytecode): Promise<{
        root: string;
        graph: Graph;
    }>;
    /** Put the modules of a graph into the VM and return the handle of its root. The VM must not be running code. */
    instantiate(vm: VmExports, root: string, graph: Graph): number;
}
export {};
