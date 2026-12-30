/**
 * Snapshots that do not depend on the build of the VM. They say what a session changed of the objects that every session has,
 * and name those by paths. See `plan/rust-vm-logical-snapshot-plan.md`.
 */
import { type VmExports } from './image';
export declare function isPortable(image: Uint8Array): boolean;
/** Save a session. `boot` makes a new one, `extra` is stored along with it. */
export declare function savePortable(module: WebAssembly.Module, vm: VmExports, isIdle: boolean, extra: string, boot: () => VmExports): Uint8Array;
/** Restore a session in a new one, which is useless if that fails. Returns `extra`. */
export declare function loadPortable(vm: VmExports, image: Uint8Array): string;
/** The functions of a session that the tables of functions describe in a wrong way */
export declare function wrongFunctions(vm: VmExports): string[];
/** The path to each boot object. Names like `start:12` are the same in all sessions of a build, paths also in others. */
export declare function bootPaths(vm: VmExports): Map<string, string>;
/** The name of the boot object at a path */
export declare function nameAt(vm: VmExports, path: string): string | undefined;
/** The start, and the globals that were made since, because the script used them */
export declare function bootGroups(vm: VmExports): string[];
export interface BootChange {
    name: string;
    /** What is different, by the name of the field. `undefined` if one of them has no such field. */
    fields: Map<string, [before: string | undefined, after: string | undefined]>;
}
/** The boot objects that a session changed. `fresh` is a new session with the same groups. */
export declare function bootChanges(fresh: VmExports, session: VmExports): BootChange[];
