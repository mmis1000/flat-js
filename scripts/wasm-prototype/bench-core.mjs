import assert from 'node:assert/strict'
import { readFileSync, writeFileSync } from 'node:fs'
import { gzipSync } from 'node:zlib'
import { WASI } from 'node:wasi'
import { runInNewContext } from 'node:vm'
import { compile } from '../../lib/compiler.js'
import { run as runFlatJs } from '../../lib/runtime.js'

const workloads = [
    {
        name: 'sum128',
        category: 'arithmetic',
        source: Array.from({ length: 128 }, (_, i) => i + 1).join('+'),
    },
    {
        name: 'arith32',
        category: 'float-arith',
        source: Array.from({ length: 32 }, (_, i) => '((' + (i + 1) + '*7-3)/2)').join('+'),
    },
    {
        name: 'fnSumLoop',
        category: 'int-loop',
        source: 'function run(n){let i=0;let s=0;while(i<n){s+=i;i++}return s}run(500)',
    },
    {
        name: 'fnCmpLoop',
        category: 'cmp-branch',
        source: 'function run(n){let i=0;let s=0;while(i<n){if((i&1)===0)s+=i;else s-=i;i++}return s}run(500)',
    },
    {
        name: 'fnArrLoop',
        category: 'array-read',
        source: 'function run(n){let a=[1,2,3,4,5,6,7,8];let i=0;let s=0;while(i<n){s+=a[i&7];i++}return s}run(500)',
    },
    {
        name: 'fnArrMut',
        category: 'array-write',
        source: 'function run(n){let a=[0,1,2,3,4,5,6,7];let i=0;while(i<n){a[i&7]=a[i&7]+(i&3);i++}return a[0]+a[1]+a[2]+a[3]+a[4]+a[5]+a[6]+a[7]}run(500)',
    },
    {
        name: 'floatLoop',
        category: 'float-loop',
        source: 'function run(n){let i=0;let s=0.5;while(i<n){s=s*1.001+0.25;i++}return s}run(200)',
    },
    {
        name: 'mixedEq',
        category: 'mixed-types',
        source: 'function run(n){let a=[1,2,null,4];let i=0;let s=0;while(i<n){let v=a[i&3];if(v!==null)s+=v;i++}return s}run(500)',
    },
    {
        name: 'fnCallLoop',
        category: 'calls',
        source: 'function f(x){return x*3+1}function run(n){let i=0;let s=0;while(i<n){s+=f(i);i++}return s}run(200)',
    },
    {
        name: 'fib15',
        category: 'recursion',
        source: 'function fib(n){return n<2?n:fib(n-1)+fib(n-2)}fib(15)',
    },
]

function loadWasm(file, label) {
    const bytes = readFileSync(new URL('../../lib/wasm-lab/' + file, import.meta.url))
    const wasi = new WASI({ version: 'preview1' })
    const mod = new WebAssembly.Module(bytes)
    const inst = new WebAssembly.Instance(mod, wasi.getImportObject())
    if (inst.exports.memory && typeof inst.exports._initialize === 'function') wasi.initialize(inst)
    const exp = inst.exports
    return {
        name: label,
        bytes: bytes.length,
        gzip: gzipSync(bytes).length,
        load(words) {
            for (let i = 0; i < words.length; i++) exp.put(i, words[i])
            exp.prepare(words.length)
        },
        run(count) {
            return exp.run(count)
        },
    }
}

function makeFlatJsEngine() {
    let currentWords = null
    const env = Object.create(globalThis)
    return {
        name: 'js-flat',
        bytes: 0,
        gzip: 0,
        load(words) {
            currentWords = words
        },
        run(count) {
            let sum = 0
            for (let i = 0; i < count; i++) {
                const v = runFlatJs(currentWords, 0, env)
                sum = i === 0 ? v : sum + v
            }
            return sum
        },
    }
}

const engines = [
    loadWasm('core-wat.wasm', 'wat-gc'),
    loadWasm('core-rust-linear.wasm', 'rust-linear'),
    loadWasm('core-kt-tagged.wasm', 'kt-tagged'),
    loadWasm('core-kt-boxed.wasm', 'kt-boxed'),
    makeFlatJsEngine(),
]

console.log(`Node ${process.version} (V8 ${process.versions.v8}) on ${process.platform} ${process.arch}`)
console.table(engines.map(e => ({ engine: e.name, wasmBytes: e.bytes || '-', gzipBytes: e.gzip || '-' })))

// 1. Correctness check against Node vm and flat-js
const compiled = []
for (const w of workloads) {
    const expected = runInNewContext(w.source)
    const [words] = compile(w.source, { evalMode: true })
    const flatRes = runFlatJs(words, 0, Object.create(globalThis))
    assert.ok(Math.abs(flatRes - expected) <= 1e-9, `flat-js mismatch on ${w.name}: ${flatRes} vs ${expected}`)
    for (const eng of engines) {
        eng.load(words)
        const r1 = eng.run(1)
        const r3 = eng.run(3)
        assert.ok(Math.abs(r1 - expected) <= 1e-9, `${eng.name} r1 mismatch on ${w.name}: ${r1} vs ${expected}`)
        assert.ok(Math.abs(r3 - expected * 3) <= 1e-7, `${eng.name} r3 mismatch on ${w.name}: ${r3} vs ${expected * 3}`)
    }
    compiled.push({ ...w, words, expected })
}
console.log(`All ${compiled.length} workloads verified across all ${engines.length} engines!`)

if (process.argv.includes('--check')) process.exit(0)

// 2. Adaptive timing: target >= 12 ms per timed batch on the fastest engine (wat-gc)
function stats(arr) {
    const s = [...arr].sort((a, b) => a - b)
    const n = s.length
    const med = n % 2 ? s[(n - 1) / 2] : (s[n / 2 - 1] + s[n / 2]) / 2
    const q1 = s[Math.floor(n * 0.25)]
    const q3 = s[Math.floor(n * 0.75)]
    return { median: med, iqrPct: ((q3 - q1) / med) * 100 }
}

const WARMUP = 5
const SAMPLES = 15
const rows = []

for (const item of compiled) {
    for (const eng of engines) eng.load(item.words)

    // Calibrate batch count per engine so EVERY engine runs >= 10 ms per timed batch
    // (avoids sub-ms jitter on fast engines AND multi-second stalls on slower engines).
    const counts = engines.map(eng => {
        let c = 16
        while (c < 32768) {
            const t0 = performance.now()
            eng.run(c)
            const dt = performance.now() - t0
            if (dt >= 10) break
            c = Math.min(32768, c * 2)
        }
        return c
    })

    const expectedSums = counts.map(c => {
        let s = item.expected
        for (let j = 1; j < c; j++) s += item.expected
        return s
    })

    const samples = engines.map(() => [])
    for (let round = -WARMUP; round < SAMPLES; round++) {
        const offset = ((round % engines.length) + engines.length) % engines.length
        for (let k = 0; k < engines.length; k++) {
            const idx = (k + offset) % engines.length
            const c = counts[idx]
            const t0 = performance.now()
            const val = engines[idx].run(c)
            const elapsedMs = performance.now() - t0
            assert.ok(Math.abs(val - expectedSums[idx]) <= Math.max(1e-5, Math.abs(expectedSums[idx]) * 1e-9),
                `Checksum mismatch on ${engines[idx].name} / ${item.name}`)
            if (round >= 0) {
                samples[idx].push((elapsedMs * 1e3) / c) // microseconds per script
            }
        }
    }

    const st = samples.map(stats)
    console.log(`  done ${item.name}: wat=${st[0].median.toFixed(2)}µs, rust=${st[1].median.toFixed(2)}µs, kt-tag=${st[2].median.toFixed(2)}µs, kt-box=${st[3].median.toFixed(2)}µs, js=${st[4].median.toFixed(2)}µs`)
    rows.push({
        name: item.name,
        category: item.category,
        counts,
        wat: st[0],
        rust: st[1],
        ktTagged: st[2],
        ktBoxed: st[3],
        jsFlat: st[4],
    })
}

const geomean = xs => Math.exp(xs.reduce((a, b) => a + Math.log(b), 0) / xs.length)

const table = rows.map(r => ({
    workload: r.name,
    'wat-gc (µs)': `${r.wat.median.toFixed(2)} (±${r.wat.iqrPct.toFixed(1)}%)`,
    'rust-linear (µs)': `${r.rust.median.toFixed(2)} (±${r.rust.iqrPct.toFixed(1)}%)`,
    'kt-tagged (µs)': `${r.ktTagged.median.toFixed(2)} (±${r.ktTagged.iqrPct.toFixed(1)}%)`,
    'kt-boxed (µs)': `${r.ktBoxed.median.toFixed(2)} (±${r.ktBoxed.iqrPct.toFixed(1)}%)`,
    'js-flat (µs)': `${r.jsFlat.median.toFixed(2)} (±${r.jsFlat.iqrPct.toFixed(1)}%)`,
    'rust/wat': (r.rust.median / r.wat.median).toFixed(2) + 'x',
    'tagged/rust': (r.ktTagged.median / r.rust.median).toFixed(2) + 'x',
    'js/rust': (r.jsFlat.median / r.rust.median).toFixed(2) + 'x',
}))

const gmRustOverWat = geomean(rows.map(r => r.rust.median / r.wat.median))
const gmTaggedOverRust = geomean(rows.map(r => r.ktTagged.median / r.rust.median))
const gmJsOverRust = geomean(rows.map(r => r.jsFlat.median / r.rust.median))
const gmBoxedOverTagged = geomean(rows.map(r => r.ktBoxed.median / r.ktTagged.median))
const gmTaggedOverWat = geomean(rows.map(r => r.ktTagged.median / r.wat.median))
const gmBoxedOverWat = geomean(rows.map(r => r.ktBoxed.median / r.wat.median))
const gmJsOverWat = geomean(rows.map(r => r.jsFlat.median / r.wat.median))
const gmJsOverTagged = geomean(rows.map(r => r.jsFlat.median / r.ktTagged.median))

console.table(table)
console.log('Geometric mean ratios (equal weight per workload):')
console.log(`  rust-linear / wat-gc    : ${gmRustOverWat.toFixed(2)}x (<1 favors rust-linear, >1 favors wat-gc)`)
console.log(`  kt-tagged / rust-linear : ${gmTaggedOverRust.toFixed(2)}x (>1 favors rust-linear)`)
console.log(`  js-flat / rust-linear   : ${gmJsOverRust.toFixed(2)}x (>1 favors rust-linear)`)
console.log(`  kt-boxed / kt-tagged    : ${gmBoxedOverTagged.toFixed(2)}x (>1 favors kt-tagged)`)
console.log(`  kt-tagged / wat-gc      : ${gmTaggedOverWat.toFixed(2)}x (>1 favors wat-gc)`)
console.log(`  kt-boxed / wat-gc       : ${gmBoxedOverWat.toFixed(2)}x (>1 favors wat-gc)`)
console.log(`  js-flat / wat-gc        : ${gmJsOverWat.toFixed(2)}x (>1 favors wat-gc)`)
console.log(`  js-flat / kt-tagged     : ${gmJsOverTagged.toFixed(2)}x (>1 favors kt-tagged)`)

if (process.argv.includes('--report')) {
    const md = [
        '# Core VM Architecture Benchmark',
        '',
        `Node ${process.version} with V8 ${process.versions.v8} on ${process.platform} ${process.arch}.`,
        '',
        'All five engines execute the exact same `flat-js` bytecode (`compile(src, { evalMode: true })`) and are verified against both Node `vm.runInNewContext` and `lib/runtime.js`.',
        '',
        '## Methodology',
        '- **Adaptive batching**: Each (workload, engine) pair is calibrated so every timed batch runs ≥ 10 ms, avoiding both sub-millisecond timer jitter and multi-second stalls.',
        '- **Warm-up & sampling**: 5 warm-up rounds followed by 15 timed rounds, rotating engine order each round.',
        '- **Reporting**: Medians (µs per script) with interquartile spread (`IQR / median %`). Aggregate comparisons use the **geometric mean of per-workload ratios** (true equal weight per workload).',
        '- **Fairness**:',
        '  - `wat-gc` (`core.wat`): Handwritten WasmGC using `i31ref` for unboxed 31-bit ints, `br_table` dispatch, and direct WasmGC structs/arrays.',
        '  - `rust-linear` (`crates/flat-js-vm`): Rust compiled to linear-memory `wasm32-unknown-unknown` with NaN-boxed `u64` values, explicit non-reentrant call frames, fuel-metered flat `match` dispatch, dense `Vec<JsValue>` arrays, inline small `Env` slots, and custom arena mark-and-sweep GC.',
        '  - `kt-tagged` (`Core.kt`, `BOXED = false`): Kotlin/WasmGC with tagged operand stack, tagged `Env` slots, tagged dense JS arrays, and unboxed fast paths (with runtime tag checks) for arithmetic, comparisons, branches, compound assignments, and stack ops.',
        '  - `kt-boxed` (`Core.kt`, `BOXED = true`): Same Kotlin/WasmGC VM with boxed `Any?` stack, `Env` slots, and dense JS arrays.',
        '  - `js-flat` (`lib/runtime.js`): The existing JavaScript `flat-js` runtime.',
        '',
        '## Binary Sizes',
        '',
        '| Engine | Wasm bytes | Gzip bytes |',
        '| --- | ---: | ---: |',
        ...engines.filter(e => e.bytes > 0).map(e => `| ${e.name} | ${e.bytes} | ${e.gzip} |`),
        '',
        '## Per-Workload Measurements (µs per script, median ± IQR%)',
        '',
        '| Workload | wat-gc | rust-linear | kt-tagged | kt-boxed | js-flat | rust / wat | tagged / rust | js / rust |',
        '| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |',
        ...rows.map(r => `| ${r.name} | ${r.wat.median.toFixed(2)} (±${r.wat.iqrPct.toFixed(1)}%) | ${r.rust.median.toFixed(2)} (±${r.rust.iqrPct.toFixed(1)}%) | ${r.ktTagged.median.toFixed(2)} (±${r.ktTagged.iqrPct.toFixed(1)}%) | ${r.ktBoxed.median.toFixed(2)} (±${r.ktBoxed.iqrPct.toFixed(1)}%) | ${r.jsFlat.median.toFixed(2)} (±${r.jsFlat.iqrPct.toFixed(1)}%) | ${(r.rust.median / r.wat.median).toFixed(2)}× | ${(r.ktTagged.median / r.rust.median).toFixed(2)}× | ${(r.jsFlat.median / r.rust.median).toFixed(2)}× |`),
        '',
        '## Geometric Mean Summary (Equal Weight per Workload)',
        '',
        '| Comparison | Geomean ratio | Interpretation |',
        '| --- | ---: | --- |',
        `| \`rust-linear / wat-gc\` | **${gmRustOverWat.toFixed(2)}×** | Rust linear-memory Wasm relative to handwritten WAT (\`<1\` favors Rust) |`,
        `| \`kt-tagged / rust-linear\` | **${gmTaggedOverRust.toFixed(2)}×** | Rust linear-memory speedup over tagged Kotlin/WasmGC |`,
        `| \`js-flat / rust-linear\` | **${gmJsOverRust.toFixed(2)}×** | Rust linear-memory speedup over JS \`flat-js\` |`,
        `| \`kt-boxed / kt-tagged\` | **${gmBoxedOverTagged.toFixed(2)}×** | Proper tagging speedup over boxed Kotlin |`,
        `| \`kt-tagged / wat-gc\` | **${gmTaggedOverWat.toFixed(2)}×** | Handwritten WAT (\`i31ref\` + \`br_table\`) speedup over tagged Kotlin |`,
        `| \`kt-boxed / wat-gc\` | **${gmBoxedOverWat.toFixed(2)}×** | Handwritten WAT speedup over boxed Kotlin |`,
        `| \`js-flat / wat-gc\` | **${gmJsOverWat.toFixed(2)}×** | Handwritten WAT speedup over JS \`flat-js\` |`,
        `| \`js-flat / kt-tagged\` | **${gmJsOverTagged.toFixed(2)}×** | Tagged Kotlin speedup over JS \`flat-js\` |`,
        '',
        '## Workload Sources',
        '',
        '```js',
        ...workloads.map(w => `// ${w.name} (${w.category})\n${w.source}`),
        '```',
        '',
    ]
    writeFileSync(new URL('./CORE_RESULTS.md', import.meta.url), md.join('\n'))
    console.log('Wrote scripts/wasm-prototype/CORE_RESULTS.md')
}
