// Compares built-ins of the Rust VM with Node, to find the slow ones. Slowest first; needs `npm run build`.
//   node scripts/bench-rust-vm.cjs [only names that contain this]
const vm = require('node:vm')
const { createSession } = require('../lib/embed/node.js')

const setup = `
const A = Array.from({ length: 1000 }, (_, i) => i), PAIRS = A.map(x => [x, x])
const F = new Float64Array(1000).fill(1), B = new Uint8Array(10000).fill(65)
const O = Object.fromEntries(A.slice(0, 100).map(i => ['k' + i, i]))
const L = Array.from({ length: 50 }, (_, i) => ({ id: i, name: 'item ' + i, tags: ['a', 'b'], ok: true })), J = JSON.stringify(L)
const T = 'ab cd '.repeat(1000), E = btoa(T)
const S1 = new Set(A), S2 = new Set(A.map(x => x * 2)), M = new Map(PAIRS)
`
const cases = {
    'JSON.stringify, 50 objects': 'JSON.stringify(L)',
    'JSON.parse, 50 objects': 'JSON.parse(J)',
    'structuredClone, 50 objects': 'structuredClone(L)',
    'for, 1000 times': 'for (let i = 0; i < 1000; i++);',
    'for-of array, 1000': 'for (const x of A);',
    'for-of Set, 1000': 'for (const x of S1);',
    'array forEach, 1000': 'A.forEach(x => {})',
    'array map, 1000': 'A.map(x => x)',
    'array sort, 1000': 'A.toSorted((a, b) => b - a)',
    'array slice, 1000': 'A.slice()',
    'array spread, 1000': '[...A]',
    'array concat, 2000': 'A.concat(A)',
    'array splice, 1000': 'A.slice().splice(500, 1)',
    'array fill, 1000': 'A.slice().fill(0)',
    'array flat, 1000 pairs': 'PAIRS.flat()',
    'array includes, 1000': 'A.includes(-1)',
    'array indexOf, 1000': 'A.indexOf(-1)',
    'array join, 1000': 'A.join()',
    'array toReversed, 1000': 'A.toReversed()',
    'Array.from(Set), 1000': 'Array.from(S1)',
    'typed array set, 1000': 'F.set(F)',
    'typed array slice, 1000': 'F.slice()',
    'typed array subarray': 'F.subarray(1)',
    'typed array fill, 1000': 'F.fill(2)',
    'typed array indexOf, 1000': 'F.indexOf(9)',
    'typed array join, 1000': 'F.join()',
    'new Uint8Array(array), 10000': 'new Uint8Array(B)',
    'replaceAll, 1000 matches': 'T.replaceAll("ab", "x")',
    'replace with /g, 1000 matches': 'T.replace(/ab/g, "x")',
    'split, 2000 parts': 'T.split(" ")',
    'isWellFormed, 6000': 'T.isWellFormed()',
    'Object.keys, 100': 'Object.keys(O)',
    'Object.entries, 100': 'Object.entries(O)',
    'Object.assign, 100': 'Object.assign({}, O)',
    'object spread, 100': '({ ...O })',
    'Set union, 1000 each': 'S1.union(S2)',
    'Set has, last of 1000': 'S1.has(999)',
    'Map get, last of 1000': 'M.get(999)',
    'TextEncoder, 6000': 'new TextEncoder().encode(T)',
    'TextDecoder, 10000': 'new TextDecoder().decode(B)',
    'btoa, 6000': 'btoa(T)',
    'atob, 8000': 'atob(E)',
    'new URL': 'new URL("https://a.b/c?d=1")',
}

const names = Object.keys(cases).filter((name) => name.includes(process.argv[2] ?? ''))
const source = `var RUN = (() => { ${setup}
return { ${names.map((name) => `${JSON.stringify(name)}: n => { for (let i = 0; i < n; i++) { ${cases[name]} } }`).join(',\n')} } })(); 0`

/** Microseconds for one call */
function time(run) {
    for (let n = 1; ;) {
        const start = performance.now()
        run(n)
        const took = performance.now() - start
        if (took > 25 || n > 1e6) return took * 1000 / n
        n *= Math.max(2, Math.min(20, Math.ceil(35 / Math.max(took, 0.05))))
    }
}

const session = createSession({ globals: true, limits: { timeMs: 60000 } })
session.evaluateSync(source)
vm.runInThisContext(source)
const rows = names.map((name) => ({
    name,
    vm: time((n) => session.evaluateSync(`RUN[${JSON.stringify(name)}](${n})`)),
    node: time((n) => RUN[name](n)),
}))
rows.sort((a, b) => b.vm - a.vm)
console.log('µs for one call'.padEnd(34) + 'VM'.padStart(9) + 'Node'.padStart(10))
for (const row of rows) console.log(row.name.padEnd(34) + row.vm.toFixed(1).padStart(9) + row.node.toFixed(2).padStart(10))
session.close()
