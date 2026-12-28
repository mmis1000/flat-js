import type { DebugInfo } from '../src/compiler'
import type { SourceFile } from './module-project'

type Positions = Pick<DebugInfo, 'sourceMap' | 'internals'>

interface Section {
    name: string
    info: Positions
}

/** The first instruction of each line that has one, by the place in the program, in the order of the lines */
function lineStarts({ sourceMap, internals }: Positions, code: string): [line: number, pc: number][] {
    const offsets = [0]
    for (let at = code.indexOf('\n'); at >= 0; at = code.indexOf('\n', at + 1)) offsets.push(at + 1)
    const lineOf = (offset: number) => offsets.findLastIndex(start => start <= offset) + 1

    // The range of a function begins with the space and the comments before it
    const trivia = /(?:\s|\/\/.*|\/\*[^]*?\*\/)*/y
    const lines = new Map<string, number>()
    const starts = new Map<number, number>()
    // An outer function comes before the functions in it, so a line belongs to the outermost code that it has
    for (let pc = 0; pc < sourceMap.length; pc++) {
        const range = sourceMap[pc]
        if (!range || internals[pc]) continue
        const key = range[0] + ':' + range[1]
        let line = lines.get(key)
        if (line === undefined) {
            trivia.lastIndex = offsets[range[0]] + range[1]
            trivia.test(code)
            line = lineOf(trivia.lastIndex)
            lines.set(key, line)
        }
        if (!starts.has(line)) starts.set(line, pc)
    }
    return [...starts].sort(([a], [b]) => a - b)
}

/**
 * Tells whether an instruction has a breakpoint. The breakpoint of a line is its first instruction, or the one of the next line that
 * has any. So it stops when execution arrives at the line, and not when a call that the line made returns into the middle of it.
 */
export class Breakpoints {
    private readonly starts = new WeakMap<Positions, ReturnType<typeof lineStarts>>()
    private readonly active = new WeakMap<Positions, { lines: number[], pcs: Set<number> }>()

    has(files: SourceFile[], section: Section | undefined, pc: number): boolean {
        return this.positions(files, section)?.has(pc) ?? false
    }

    positions(files: SourceFile[], section: Section | undefined): ReadonlySet<number> | undefined {
        const file = section && files.find(({ name }) => name === section.name)
        if (!file || file.breakpoints.length === 0) return
        const { info } = section
        let active = this.active.get(info)
        // A change of the breakpoints makes a new list
        if (active?.lines !== file.breakpoints) {
            let starts = this.starts.get(info)
            if (!starts) this.starts.set(info, starts = lineStarts(info, file.code))
            const pcs = file.breakpoints.map(line => starts.find(([start]) => start >= line)?.[1])
            this.active.set(info, active = { lines: file.breakpoints, pcs: new Set(pcs.filter(found => found !== undefined)) })
        }
        return active.pcs
    }
}

export const BREAKPOINT = 0x80000000

type Range = [number, number, number, number]
type ProgramStops = {
    info: Positions
    ids: Map<string, number>
    words: Uint32Array
    points?: ReadonlySet<number>
}

/** Equal ranges in the same program share an ID, even at nonadjacent PCs.
 * Zero hides an instruction. The breakpoint bit is independent of the range. */
export class SourceStops {
    private readonly programs = new Map<number, ProgramStops>()
    private readonly breakpoints = new Breakpoints()
    private nextId = 1

    reset() {
        this.programs.clear()
        this.nextId = 1
    }

    forget(program: number) {
        this.programs.delete(program)
    }

    location(program: number, range: Range | undefined): number {
        return range ? this.programs.get(program)?.ids.get(range.join(',')) ?? 0 : 0
    }

    update(files: SourceFile[], programs: ReadonlyMap<number, Section>, upload: (id: number, words: Uint32Array) => void) {
        for (const id of this.programs.keys()) {
            if (!programs.has(id)) {
                upload(id, new Uint32Array())
                this.programs.delete(id)
            }
        }
        for (const [id, section] of programs) {
            const { info } = section
            const points = this.breakpoints.positions(files, section)
            let data = this.programs.get(id)
            let nextId = this.nextId
            if (!data || data.info !== info) {
                const words = new Uint32Array(info.sourceMap.length)
                const ids = new Map<string, number>()
                for (let pc = 0; pc < words.length; pc++) {
                    const range = info.sourceMap[pc]
                    if (!range || (info.internals[pc] ?? true)) continue
                    const key = range.join(',')
                    let token = ids.get(key)
                    if (token === undefined) ids.set(key, token = nextId++)
                    words[pc] = token
                }
                data = { info, ids, words }
            } else {
                if (data.points === points) continue
                // A failed upload must leave the last accepted table intact.
                data = { ...data, words: data.words.slice() }
                if (data.points) for (const pc of data.points) data.words[pc] &= ~BREAKPOINT
            }
            if (points) for (const pc of points) data.words[pc] |= BREAKPOINT
            upload(id, data.words)
            this.nextId = nextId
            data.points = points
            this.programs.set(id, data)
        }
    }
}
