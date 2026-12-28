import { readFileSync } from 'fs'
import { resolve } from 'path'
import { compiler, createSession, loadWasm } from '../embed/node'
import { Program, readSource, readText, writeText, writeWords } from '../embed/image'
import { boot } from '../embed/session'

// What the Rust VM once did differently from ECMA-262, found by a review of the whole specification.
// Each list is about one difference. The expected values come from the algorithms of the specification.

interface Case {
    /**
     * - `body`: a function body, and what it returns
     * - `script`: scripts of one session, and the value of the last one
     * - `module`: a module that sets `globalThis.result`
     * - `realm`: a function body that can call `otherGlobal()`. With `out`, it sets `globalThis.out` in a job.
     */
    kind: 'body' | 'script' | 'module' | 'realm'
    code: string | string[]
    /** Other modules */
    files?: Record<string, string>
    out?: boolean
    /** Frame budget for realm tests of proper tail calls. */
    maxDepth?: number
    timeZone?: string
    /** As `show` writes it, or `throws` and the name of the error */
    expected: string
}

const CASES: Record<string, Case[]> = JSON.parse(readFileSync(resolve(__dirname, 'fixures/rust-spec-cases.json'), 'utf8'))

const guarded = (body: string) => `(() => { try { return (function () { ${body} })() } catch (e) { return "throws " + e.name } })()`

function show(value: unknown): string {
    const text = JSON.stringify(value, (_, v) => {
        if (v === undefined) return '<undefined>'
        if (typeof v === 'function') return '<function>'
        if (typeof v === 'bigint') return `${v}n`
        return typeof v === 'number' && (!Number.isFinite(v) || Object.is(v, -0)) ? (Object.is(v, -0) ? '-0' : String(v)) : v
    })
    return text.startsWith('"throws ') ? JSON.parse(text) : text
}

async function run({ kind, code, files = {}, timeZone }: Case): Promise<string> {
    const session = createSession({ limits: { timeMs: 10_000 }, modules: { load: (url) => files[url] }, timeZone })
    try {
        if (kind === 'body') return show(await session.evaluate(guarded(code as string)))
        if (kind === 'module') {
            await session.evaluateModule(code as string, { url: 'main' })
            return show(session.evaluateSync('globalThis.result'))
        }
        let result: unknown
        for (const script of [code].flat()) result = await session.evaluate(script)
        return show(result)
    } catch (e) {
        return `throws ${(e as Error)?.name ?? e}`
    } finally {
        session.close()
    }
}

/** Sessions have one realm, so this runs the VM itself */
function runInRealms({ code, out, maxDepth }: Case): string {
    const HOST_ID = 2136
    const vm = boot(loadWasm()) as ReturnType<typeof boot> & { vm_host_return_new_realm_global(vm: number): number }
    if (maxDepth !== undefined) vm.vm_set_limits(0, maxDepth, 500_000_000, 400_000_000)
    const start = (source: string) => {
        const { words } = compiler.script(source, 'test')
        writeWords(vm, Program.Extra, words)
        expect(vm.vm_prepare_extra(0, words.length)).toBe(0)
    }
    const finish = (step: () => number) => {
        for (let turns = 0; turns < 1000; turns++) {
            const status = step()
            if (status === 0) return
            if (status === 2 && vm.vm_host_call_id(0) === HOST_ID) {
                vm.vm_host_return_new_realm_global(0)
            } else if (status === 4) {
                const { words } = compiler.eval(readSource(vm, vm.vm_compile_source(0)), { flags: vm.vm_compile_flags(0), privateNames: [] })
                writeWords(vm, Program.Eval, words)
                expect(vm.vm_compile_finish(0, words.length)).toBe(0)
            } else if (status !== 1) {
                throw new Error(status === 3 ? readText(vm, vm.vm_format_error(0)) : `Status ${status}`)
            }
        }
        throw new Error('It does not end')
    }
    vm.vm_define_host_global(0, writeText(vm, 'otherGlobal'), HOST_ID)
    start(`JSON.stringify(${guarded(code as string)})`)
    finish(() => vm.vm_step(0, 100_000))
    if (out) {
        finish(() => vm.vm_drain_microtasks(0, 100_000))
        vm.vm_switch_realm(0, 0)
        start('JSON.stringify(globalThis.out)')
        finish(() => vm.vm_step(0, 100_000))
    }
    const text = readText(vm, vm.vm_format_result(0))
    return text.startsWith('"throws ') ? JSON.parse(text) : text
}

test.each(Object.entries(CASES))('%s', async (_, cases) => {
    const results: Case[] = []
    for (const each of cases) results.push({ ...each, expected: each.kind === 'realm' ? runInRealms(each) : await run(each) })
    expect(results).toEqual(cases)
})
