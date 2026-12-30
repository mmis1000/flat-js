import type { RustDebugFrame } from './rust-vm-adapter';
export type ListedFrame = RustDebugFrame & {
    /** Its code is not here, so there is only a name to show */
    isBuiltin: boolean;
};
/**
 * The functions of the user, with the name of each built-in between them.
 * A built-in can consist of many functions. Only the one that was called has a name that means something to the user.
 */
export declare function listFrames(frames: readonly RustDebugFrame[], userPrograms: {
    has(progId: number): boolean;
}): ListedFrame[];
