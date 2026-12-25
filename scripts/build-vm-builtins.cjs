'use strict'

const fs = require('node:fs')
const path = require('node:path')
const { compile } = require('../lib/compiler')
const { checkBuiltins } = require('./check-vm-builtins.cjs')

const srcPaths = [
    path.resolve(__dirname, '../crates/flat-js-vm/builtins-js/stdlib.js'),
    path.resolve(__dirname, '../crates/flat-js-vm/builtins-js/fallbacks.js'),
    path.resolve(__dirname, '../crates/flat-js-vm/builtins-js/regexp.js'),
    path.resolve(__dirname, '../crates/flat-js-vm/builtins-js/annexb.js'),
    path.resolve(__dirname, '../crates/flat-js-vm/builtins-js/temporal.js'),
    path.resolve(__dirname, '../crates/flat-js-vm/builtins-js/intl.js'),
]
// Intl is a partial implementation that doesn't follow this rule yet
const unchecked = []
let problemCount = 0
for (const p of srcPaths) {
    if (unchecked.includes(path.basename(p))) continue
    for (const { line, kind, text } of checkBuiltins(p, fs.readFileSync(p, 'utf8'))) {
        console.error(`${p}:${line}: user code can change this ${kind}: ${text}`)
        problemCount++
    }
}
if (problemCount > 0) process.exit(1)

const outPath = path.resolve(__dirname, '../crates/flat-js-vm/src/precompiled_builtins.bin')

const src = srcPaths.map(p => fs.readFileSync(p, 'utf8')).join('\n')
const [words] = compile(src)

// Read by `Vm::boot_precompiled_builtins`: one little-endian i32 per word
const bytes = Buffer.alloc(words.length * 4)
words.forEach((word, i) => bytes.writeInt32LE(word, i * 4))
fs.writeFileSync(outPath, bytes)
console.log(`Generated ${path.relative(process.cwd(), outPath)}: ${words.length} words (${(bytes.length / 1024).toFixed(1)} KB)`)
