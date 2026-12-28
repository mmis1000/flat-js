'use strict'

// After npm run build, supply tests/bench-v8/combined.js from the QuickJS extras archive.
// Optional second argument is a native QuickJS executable. Only run trusted benchmark files.
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const fs = require('node:fs')
const path = require('node:path')
const { parse: parseScript } = require('acorn')

const [file, quickjs] = process.argv.slice(2)
if (!file) {
    console.error('Usage: node scripts/bench-rust-v8.cjs path/to/combined.js [path/to/qjs]')
    process.exit(1)
}
const rounds = Number(process.env.ROUNDS || 1)
assert(Number.isSafeInteger(rounds) && rounds > 0, 'ROUNDS must be a positive integer')
const { compile } = require('../lib/compiler')
const source = fs.readFileSync(file, 'utf8')
const manifest = path.resolve(__dirname, '../crates/flat-js-vm/Cargo.toml')

// Adding the console shim moves the suite's original directives out of the prologue.
const strict = parseScript(source, { ecmaVersion: 'latest' }).body.some(s => s.directive === 'use strict')
const [words] = compile([
    strict ? '"use strict";' : '',
    'var benchmarkOutput = [];',
    'var console = { log: function (...args) { benchmarkOutput.push(args.join(" ")) } };',
    source,
    'if (BenchmarkSuite.version !== "7") throw Error("Expected V8 Benchmark Suite v7");',
    'benchmarkOutput.join("\\n")',
].join('\n'), { evalMode: true })
const input = Buffer.alloc(words.length * 8)
words.forEach((word, i) => input.writeDoubleLE(word, i * 8))

const names = ['Richards', 'DeltaBlue', 'Crypto', 'RayTrace', 'EarleyBoyer', 'RegExp', 'Splay', 'NavierStokes', 'Score']

// Use the suite's own timers and score. Process startup and compilation are outside the timed loops.
function parse(output) {
    const scores = new Map()
    for (const line of output.trim().split(/\r?\n/)) {
        const [kind, name, value] = line.trim().split(/\s+/)
        if (kind === 'RESULT') scores.set(name, Number(value))
        else if (kind === 'SCORE') scores.set('Score', Number(name))
        else if (kind !== 'PROGRESS') throw Error(line)
    }
    for (const name of names) {
        const score = scores.get(name)
        assert(Number.isFinite(score) && score > 0, 'Missing or invalid score for ' + name)
    }
    return scores
}

const engines = {
    'Flat JS': () => execFileSync('cargo', [
        'run', '--quiet', '--release', '--locked', '--manifest-path', manifest, '--example', 'bench_v8',
    ], { input, encoding: 'utf8', stdio: ['pipe', 'pipe', 'inherit'] }),
}
if (quickjs) {
    engines.QuickJS = () => execFileSync(quickjs, ['--script', path.resolve(file)], { encoding: 'utf8' })
}
const samples = Object.fromEntries(Object.keys(engines).map(key => [key, []]))
for (let i = 0; i < rounds; ++i) {
    const order = Object.keys(engines)
    if (i % 2) order.reverse()
    for (const key of order) {
        console.log('Round', i + 1, 'of', rounds, key)
        const scores = parse(engines[key]())
        samples[key].push(scores)
        console.log(JSON.stringify(Object.fromEntries(scores)))
    }
}

function median(values) {
    values.sort((a, b) => a - b)
    const mid = values.length >> 1
    return (values[mid] + values[values.length - 1 - mid]) / 2
}

console.log('Native V8 Benchmark Suite v7, median scores, higher is faster')
console.table(names.map(name => {
    const row = { Benchmark: name }
    for (const key of Object.keys(engines)) row[key] = median(samples[key].map(scores => scores.get(name)))
    if (quickjs) row['QuickJS / Flat JS'] = (row.QuickJS / row['Flat JS']).toFixed(2) + '×'
    return row
}))
