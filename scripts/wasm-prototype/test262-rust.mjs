import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { compile } from '../../lib/compiler.js'

const TEST262_DIR = resolve(process.cwd(), 'node_modules/test262')
const WASM_PATH = resolve(process.cwd(), 'lib/wasm-lab/core-rust-linear.wasm')

const harnessCache = new Map()
function loadHarness(name) {
    if (!harnessCache.has(name)) {
        harnessCache.set(name, readFileSync(join(TEST262_DIR, 'harness', name), 'utf8'))
    }
    return harnessCache.get(name)
}

const basePrelude = `${loadHarness('sta.js')}\n${loadHarness('assert.js')}\nvar $262 = { global: globalThis, evalScript: function(s) { return (0, eval)(s); }, createRealm: function() { return $262; } };\n`

const wasmBytes = readFileSync(WASM_PATH)
const mod = new WebAssembly.Module(wasmBytes)
const exp = new WebAssembly.Instance(mod).exports
const dec = new TextDecoder()
const enc = new TextEncoder()

function parseFrontmatter(src) {
    const m = src.match(/\/\*---([\s\S]*?)---\*\//)
    if (!m) return { flags: [], includes: [], features: [], negative: null }
    const yaml = m[1]
    const list = (key) => {
        const inline = yaml.match(new RegExp(`${key}:\\s*\\[([^\\]]*)\\]`))
        if (inline) return inline[1].split(',').map(s => s.trim()).filter(Boolean)
        const block = yaml.match(new RegExp(`${key}:\\s*\\n((?:\\s+-\\s+.*\\n?)*)`))
        if (block) return block[1].split('\n').map(l => l.replace(/^\s*-\s*/, '').trim()).filter(Boolean)
        return []
    }
    let negative = null
    const negBlock = yaml.match(/negative:\s*\n([\s\S]*?)(?:\n\S|$)/)
    if (negBlock) {
        const phase = negBlock[1].match(/phase:\s*(\S+)/)?.[1]
        const type = negBlock[1].match(/type:\s*(\S+)/)?.[1]
        negative = { phase, type }
    }
    return {
        flags: list('flags'),
        includes: list('includes'),
        features: list('features'),
        negative,
    }
}

function runRustVm(source, fuelLimit = 500_000) {
    let words
    try {
        ;[words] = compile(source, { evalMode: true })
    } catch (e) {
        return { ok: false, phase: 'parse', error: `${e.name || 'SyntaxError'}: ${e.message}` }
    }
    const h = exp.vm_new()
    try {
        for (let i = 0; i < words.length; i++) exp.vm_put_word(h, i, words[i])
        if (exp.vm_prepare(h, words.length) !== 0) {
            return { ok: false, phase: 'runtime', error: 'vm_prepare failed' }
        }
        let compileCount = 0
        while (true) {
            const st = exp.vm_step(h, fuelLimit)
            if (st === 0) return { ok: true }
            if (st === 6) {
                exp.vm_host_return_f64(h, Date.now())
                continue
            }
            if (st === 1) return { ok: false, phase: 'runtime', error: 'FuelExhausted' }
            if (st === 4) {
                if (++compileCount > 40) return { ok: false, phase: 'runtime', error: 'CompileLoopLimit' }
                const len = exp.vm_compile_source(h)
                const ptr = exp.vm_io_buf_ptr(h)
                const evalSrc = dec.decode(new Uint8Array(exp.memory.buffer, ptr, len))
                try {
                    const [evalWords] = compile(evalSrc, { evalMode: true })
                    for (let i = 0; i < evalWords.length; i++) exp.vm_compile_put_word(h, i, evalWords[i])
                    if (exp.vm_compile_finish(h, evalWords.length) !== 0) {
                        return { ok: false, phase: 'runtime', error: 'vm_compile_finish failed' }
                    }
                } catch (e) {
                    const msgBytes = enc.encode(String(e?.message || e))
                    const msgPtr = exp.vm_io_buf_alloc(h, msgBytes.length)
                    new Uint8Array(exp.memory.buffer, msgPtr, msgBytes.length).set(msgBytes)
                    const fst = exp.vm_compile_fail(h, msgBytes.length)
                    if (fst === 3) {
                        const elen = exp.vm_format_error(h)
                        const eptr = exp.vm_io_buf_ptr(h)
                        return { ok: false, phase: 'runtime', error: dec.decode(new Uint8Array(exp.memory.buffer, eptr, elen)) }
                    }
                }
                continue
            }
            if (st === 3) {
                const len = exp.vm_format_error(h)
                const ptr = exp.vm_io_buf_ptr(h)
                return { ok: false, phase: 'runtime', error: dec.decode(new Uint8Array(exp.memory.buffer, ptr, len)) }
            }
            const elen = exp.vm_format_vm_error(h)
            const eptr = exp.vm_io_buf_ptr(h)
            return { ok: false, phase: 'runtime', error: dec.decode(new Uint8Array(exp.memory.buffer, eptr, elen)) }
        }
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

const rawArgs = process.argv.slice(2)
let maxPerDir = 80
const args = []
for (let i = 0; i < rawArgs.length; i++) {
    if (rawArgs[i] === '--max-per-dir') {
        maxPerDir = Number(rawArgs[++i])
    } else if (rawArgs[i] === '--all') {
        maxPerDir = Infinity
    } else {
        args.push(rawArgs[i])
    }
}
const dirs = args.length > 0 ? args : [
    'test/language/literals',
    'test/language/expressions/addition',
    'test/language/expressions/subtraction',
    'test/language/expressions/multiplication',
    'test/language/expressions/division',
    'test/language/expressions/modulus',
    'test/language/expressions/bitwise-and',
    'test/language/expressions/bitwise-or',
    'test/language/expressions/bitwise-xor',
    'test/language/expressions/less-than',
    'test/language/expressions/equals',
    'test/language/expressions/strict-equals',
    'test/language/expressions/typeof',
    'test/language/statements/while',
    'test/language/statements/do-while',
    'test/language/statements/if',
    'test/language/statements/switch',
    'test/language/statements/try',
    'test/language/statements/for',
    'test/language/statements/for-of',
    'test/language/statements/for-in',
    'test/language/statements/let',
    'test/language/statements/const',
    'test/language/statements/class',
    'test/language/statements/function',
]

let passed = 0
let failed = 0
let skipped = 0
const reasons = new Map()

for (const rel of dirs) {
    const fullDir = join(TEST262_DIR, rel)
    const files = collectFiles(fullDir).slice(0, maxPerDir)
    for (const file of files) {
        const src = readFileSync(file, 'utf8')
        const fm = parseFrontmatter(src)
        if (fm.flags.includes('module') || fm.flags.includes('async') || fm.flags.includes('raw')) {
            skipped++
            continue
        }
        let prelude = fm.flags.includes('onlyStrict') ? '"use strict";\n' : ''
        prelude += basePrelude
        for (const inc of fm.includes) {
            try { prelude += loadHarness(inc) + '\n' } catch {}
        }
        const res = runRustVm(prelude + src)
        let ok = false
        if (fm.negative) {
            if (!res.ok) {
                const expectedType = fm.negative.type
                ok = !expectedType || res.error.includes(expectedType)
            }
        } else {
            ok = res.ok
        }
        if (ok) {
            passed++
        } else {
            failed++
            const key = (res.error || 'ExpectedErrorButPassed').split('\n')[0].slice(0, 90)
            reasons.set(key, (reasons.get(key) || 0) + 1)
        }
    }
}

const total = passed + failed
console.log(`test262-rust: ${passed}/${total} passed (${((passed / Math.max(1, total)) * 100).toFixed(1)}%), ${failed} failed, ${skipped} skipped`)
const top = [...reasons.entries()].sort((a, b) => b[1] - a[1]).slice(0, 20)
console.log('Top failure reasons:')
for (const [k, v] of top) {
    console.log(`  ${String(v).padStart(5)}  ${k}`)
}
