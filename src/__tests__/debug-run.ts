/**
 * Debug helper: compile + run with per-ptr instruction tracing and cipher-sync checking.
 */
import * as compiler from '../compiler'
import { getExecution, Fields } from '../runtime'
import { InvokeType } from '../compiler'

import * as fs from 'fs'
import * as path from 'path'
import * as ts from 'typescript'

const shared = fs.readFileSync(path.join(__dirname, '../compiler/shared.ts'), 'utf8')
const source = ts.createSourceFile('shared.ts', shared, ts.ScriptTarget.Latest)
const OPCODE_NAMES = source.statements.filter(ts.isEnumDeclaration)
    .find(node => node.name.text === 'OpCode')!.members.map(member => member.name.getText(source))

function opName(code: number): string {
    return OPCODE_NAMES[code] ?? `#${code}`
}

export interface DebugRunOptions {
    shuffleSeed?: number
    maxPerPtr?: number
    trace?: boolean
    evalMode?: boolean
}

export function debugRun(src: string, opts: DebugRunOptions = {}): unknown {
    const { shuffleSeed = 42, maxPerPtr = 5000, trace = false, evalMode = true } = opts

    const [program, info] = compiler.compile(src, { evalMode, shuffleSeed })
    const { activeSeedAtPos } = info

    const ptrCounts = new Map<number, number>()

    const onInstruction = (ptr: number, opcode: number, blockSeed: number): void => {
        const count = (ptrCounts.get(ptr) ?? 0) + 1
        ptrCounts.set(ptr, count)

        const expectedSeed = activeSeedAtPos.get(ptr)
        const seedMismatch = expectedSeed !== undefined && blockSeed !== expectedSeed

        if (seedMismatch) throw new Error(`Unexpected block seed at ${ptr}`)
        if (trace) {
            process.stderr.write(
                `  [${String(ptr).padStart(4)}] ${opName(opcode).padEnd(20)} seed=0x${blockSeed.toString(16).padStart(8,'0')}\n`
            )
        }

        if (count > maxPerPtr) {
            throw new Error(`debug-run: ptr ${ptr} (${opName(opcode)}) executed ${count} times`)
        }
    }

    const execution = getExecution(
        program, 0, globalThis,
        [{}],
        { [Fields.type]: InvokeType.Apply, [Fields.function]: undefined, [Fields.name]: '', [Fields.self]: undefined },
        [],
        () => null,
        compiler.compile,
        new WeakMap(), null, undefined, null,
        onInstruction
    )

    let res
    do {
        res = execution[Fields.step]()
    } while (!res[Fields.done])

    return (res as any)[Fields.evalResult]
}
