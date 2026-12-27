'use strict'

// Run after npm run build and npm run build:rust-vm. Optionally pass a second .wasm to compare with the current build.
// Each timed run executes the same compiled words. Keep compilation, loading and checking the result out of the timing.
const assert = require('node:assert/strict')
const path = require('node:path')
const { compile } = require('../lib/compiler')
const { RustVmSession } = require('../lib/rust-vm')
const { Program, writeWords } = require('../lib/embed/image')

const cases = {
    'numeric loop': 'let s = 0; for (let i = 0; i < 200000; ++i) s += i; return s',
    'global methods': 'let s = 0; for (let i = 0; i < 80000; ++i) s += Math.sqrt(i); return s',
    'recursive calls': 'function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2) } return fib(24)',
    'small calls': 'function add(a, b) { return a + b } let s = 0; for (let i = 0; i < 100000; i++) s = add(s, i); return s',
    'closure': 'let s = 0; function add(i) { s += i } for (let i = 0; i < 100000; i++) add(i); return s',
    'properties': 'const p = {a:0,b:1,c:2,d:3,x:4,y:5}; let s = 0; for (let i = 0; i < 100000; i++) { p.x = i; s += p.x + p.y } return s',
    'mixed layouts': 'const ps = [{x:1,y:4}, {y:2,x:3}, {a:4,x:5,y:8}]; let s = 0; for (let i = 0; i < 100000; i++) { const p = ps[i % 3]; s += p.x + p.y } return s',
    'methods': 'class P { f(a) { return a + this.x } } const p = new P(); p.x = 3; let s = 0; for (let i = 0; i < 50000; i++) s += p.f(i); return s',
    'allocations': 'let s = 0; for (let i = 0; i < 50000; i++) { const p = {a:i,b:[i, i+1],c:i}; s += p.b[1] } return s',
    'for of': 'const a = Array.from({length:1000}, (_, i) => i); let s = 0; for (let j = 0; j < 100; j++) for (const x of a) s += x; return s',
    'callbacks': 'let a = Array.from({length:1000}, (_, i) => i); for (let j = 0; j < 40; ++j) a = a.map(x => x + 1); return a[42]',
    'sort': 'const a = Array.from({length:1000}, (_, i) => i); let s = 0; for (let i = 0; i < 8; ++i) s += a.toSorted((a, b) => b-a)[0]; return s',
    'typed arrays': 'const a = new Uint32Array(1000); let s = 0; for (let i = 0; i < 100000; ++i) { a[i%1000] = i; s += a[i%1000] } return s',
    'strings': 'const t = "abcdefghijklmnop"; let s = 0; for (let i = 0; i < 50000; ++i) s += t.charCodeAt(i & 15); return s',
    'JSON round trip': 'let a = Array.from({length:100}, (_, id) => ({id, name:"n" + id, xs:[id,true]})); for (let i = 0; i < 150; ++i) a = JSON.parse(JSON.stringify(a)); return a[99].id',
    'retained objects': 'const keep = []; for (let i = 0; i < 15000; i++) keep.push({ i, p: [i, i+1] }); for (let i = 0; i < 60000; i++) keep[i % 37].p = [i, i+1]; return keep[0].p[1] + keep[14999].p[1]',
    'typed bulk': 'const a = new Uint32Array(64000), b = new Uint32Array(a.length); let s = 0; for (let i = 0; i < 120; i++) { a.fill(i); a[0] = 200; b.set(a); b.reverse(); s += b.indexOf(200) } return s',
    'array copies': 'const a = Array.from({length:8000}, (_, i) => i); let s = 0; for (let i = 0; i < 220; i++) { a.copyWithin(1, 0, 6000); s += a.toReversed().toSpliced(12, 6400, i)[900] } return s',
    'joins': 'const a = Array.from({length:1000}, (_, i) => i-500), b = new Int32Array(a); let s = 0; for (let i = 0; i < 250; i++) s += a.join(",").length + b.join(",").length; return s',
    'map and set': 'const a = Array.from({length:1000}, (_, i) => [i,i%750]), keys = a.map(p => p[0]), b = new Set(a.map(p => p[1])); let s = 0; for (let i = 0; i < 100; i++) { const m = new Map(a); const c = new Set(keys); s += m.get(i) + b.intersection(c).size + c.symmetricDifference(b).size } return s',
    'string building': 'let s = ""; for (let i = 0; i < 35000; i++) s += "item" + i + "/"; return s.length + s.charCodeAt(404)',
    'numeric casts': 'let s = 1.5; for (let i = 0; i < 120000; ++i) s = ((s * 1.75 + i) ^ (i << 5)) >>> 0; return s',
    'map lookups': 'const m = new Map(), seen = new Set(); let s = 0; for (let i = 0; i < 50000; i++) { const k = i % 1024; if (seen.has(k)) s += m.get(k); else seen.add(k); m.set(k,i) } return s + m.size',
    'string indexing': 'const text = "aé漢bcd😀"; let s = 0; for (let i = 0; i < 80000; i++) { const pos = i % text.length; s += text[pos] === text.slice(pos, pos+1) } return s',
    'function values': 'const inc = function next(n) { return n + 1 }; let s = 0; for (let i = 0; i < 75000; i++) s = inc(s); return s',
    'collection churn': 'const keep = []; for (let i = 0; i < 30000; i++) keep.push({ i, a:1, b:2, c:3, d:4, e:5, f:6, g:7, h:8, j:9 }); let p; for (let i = 0; i < 300000; i++) p = {}; return keep[12345].i + Object.keys(p).length',
}

function run(vm, words, expected) {
    writeWords(vm.exp, Program.Extra, words)
    assert.equal(vm.exp.vm_prepare_extra(0, words.length), 0)
    const start = performance.now()
    const result = vm.runToCompletion(fuel)
    const ms = performance.now() - start
    assert.equal(result, expected)
    return ms
}

function median(times) {
    times.sort((a, b) => a - b)
    const mid = times.length >> 1
    return times.length % 2 ? times[mid] : (times[mid - 1] + times[mid]) / 2
}

const rounds = Number(process.env.ROUNDS || 7)
assert(Number.isSafeInteger(rounds) && rounds > 0, 'ROUNDS must be a positive integer')
const fuel = Number(process.env.FUEL || 1_000_000)
assert(Number.isInteger(fuel) && fuel > 0 && fuel <= 0xffff_ffff, 'FUEL must be a positive 32-bit unsigned integer')
const filter = new RegExp(process.env.FILTER || '')
const paths = process.argv.slice(2).map(file => path.resolve(file))
paths.push(path.resolve(__dirname, '../lib/wasm-lab/core-rust-linear.wasm'))
const vms = paths.map(file => new RustVmSession(file, { randomSeed: 1n }))
console.log('Builds in order', paths)
console.log('Instructions per slice', fuel)
console.log('VM bytes at startup', vms.map(vm => vm.exp.vm_memory_used()))
for (const [name, body] of Object.entries(cases)) {
    if (!filter.test(name)) continue
    const expected = Function(body)()
    const [words] = compile(`(function(){ ${body} })()`, { evalMode: true })
    const times = vms.map(() => [])
    for (let i = -2; i < rounds; i++) {
        for (let j = 0; j < vms.length; j++) {
            const k = i % 2 === 0 ? j : vms.length - j - 1
            const ms = run(vms[k], words, expected)
            if (i >= 0) times[k].push(ms)
        }
    }
    const medians = times.map(median)
    const ratio = vms.length === 2 ? (medians[0] / medians[1]).toFixed(2) + 'x' : ''
    console.log(name.padEnd(18), ...medians.map(t => t.toFixed(2).padStart(8) + ' ms'), ratio)
}
vms.forEach(vm => vm.dispose())
