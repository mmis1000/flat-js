import type { RustDebugFrame } from './rust-vm-adapter'

export type ListedFrame = RustDebugFrame & {
    /** Its code is not here, so there is only a name to show */
    isBuiltin: boolean
}

/**
 * The functions of the user, with the name of each built-in between them.
 * A built-in can consist of many functions. Only the one that was called has a name that means something to the user.
 */
export function listFrames(frames: readonly RustDebugFrame[], userPrograms: { has(progId: number): boolean }): ListedFrame[] {
    const listed: ListedFrame[] = []
    let builtin: RustDebugFrame | null = null
    const endBuiltin = () => {
        if (builtin) listed.push({ ...builtin, isBuiltin: true })
        builtin = null
    }
    for (const frame of frames) {
        if (!frame.isNative && userPrograms.has(frame.progId)) {
            endBuiltin()
            listed.push({ ...frame, isBuiltin: false })
        } else if (!frame.isTopLevel && frame.name !== 'anonymous') {
            builtin = frame
        }
    }
    endBuiltin()
    return listed
}
