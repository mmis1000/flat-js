import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { compile } from '../../lib/compiler.js'

const TEST262_DIR = resolve(process.cwd(), 'node_modules/test262')
const WASM_PATH = resolve(process.cwd(), 'lib/wasm-lab/core-rust-linear.wasm')

const staJs = readFileSync(join(TEST262_DIR, 'harness/sta.js'), 'utf8')
const assertJs = readFileSync(join(TEST262_DIR, 'harness/assert.js'), 'utf8')
const prelude = `${staJs}\n${assertJs}\n`

const wasmBytes = readFileSync(WASM_PATH)
const mod = new WebAssembly.Module(wasmBytes)
const exp = new WebAssembly.Instance(mod).exports
const dec = new TextDecoder()

function runRustVm(source) {
    const [words] = compile(source, { evalMode: true })
    const h = exp.vm_new()
    try {
        for (let i = 0; i < words.length; i++) exp.vm_put_word(h, i, words[i])
        if (exp.vm_prepare(h, words.length) !== 0) throw new Error('vm_prepare failed')
        const st = exp.vm_step(h, 5_000_000)
        if (st === 0) return { ok: true }
        if (st === 3) {
            const len = exp.vm_format_error(h)
            const ptr = exp.vm_io_buf_ptr(h)
            return { ok: false, error: dec.decode(new Uint8Array(exp.memory.buffer, ptr, len)) }
        }
        return { ok: false, error: `VM status ${st}` }
    } finally {
        exp.vm_free(h)
    }
}

function collectFiles(dir, out = []) {
    for (const entry of readdirSync(dir)) {
        const full = join(dir, entry)
        const st = statSync(full)
        if (st.isDirectory()) collectFiles(full, out)
        else if (entry.endsWith('.js') && !entry.includes('_FIXTURE')) out.push(full)
    }
    return out
}

const suites = process.argv.slice(2)
const dirs = suites.length > 0 ? suites : [
    'test/language/literals/boolean',
    'test/language/literals/null',
    'test/language/literals/numeric',
    'test/language/statements/while',
    'test/language/statements/do-while',
    'test/language/statements/if',
    'test/language/statements/switch',
    'test/language/statements/try',
]

let passed = 0
let failed = 0
let skipped = 0
const failures = []

for (const rel of dirs) {
    const files = collectFiles(join(TEST262_DIR, rel))
    for (const file of files) {
        const src = readFileSync(file, 'utf8')
        // Skip negative/module/async/feature-gated tests for this synchronous core check
        if (/negative:|flags:.*(module|async|onlyStrict)|features:|includes:/.test(src)) {
            skipped++
            continue
        }
        try {
            const res = runRustVm(prelude + src)
            if (res.ok) {
                passed++
            } else {
                failed++
                if (failures.length < 15) {
                    failures.push({ file: file.replace(TEST262_DIR + '\\', ''), error: res.error })
                }
            }
        } catch (e) {
            failed++
            if (failures.length < 15) {
                failures.push({ file: file.replace(TEST262_DIR + '\\', ''), error: String(e.message || e) })
            }
        }
    }
}

console.log(`test262-rust: ${passed} passed, ${failed} failed, ${skipped} skipped (across ${dirs.length} dirs)`)
if (failures.length > 0) {
    console.log('Sample failures:')
    for (const f of failures) console.log(`  - ${f.file}: ${f.error}`)
}
