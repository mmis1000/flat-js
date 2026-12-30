'use strict'

const fs = require('node:fs')
const path = require('node:path')
const { checkBuiltins } = require('./check-vm-builtins.cjs')

const dir = path.resolve(__dirname, '../crates/flat-js-vm/builtins-js')
const read = (name) => ({ path: path.join(dir, name), text: fs.readFileSync(path.join(dir, name), 'utf8') })

// The files in `stdlib` share one scope: together they are the body of one function. The order matters, because a file
// may capture what an earlier one defines.
const STDLIB = [
    'core', 'array', 'string', 'collections', 'iterator', 'typed-array', 'buffer', 'module', 'promise', 'json', 'object',
    'disposable', 'proxy',
]
const scopes = [
    { files: STDLIB.map((name) => read(`stdlib/${name}.js`)), shared: true },
    ...['fallbacks', 'regexp', 'annexb', 'temporal', 'intl'].map((name) => ({ files: [read(`${name}.js`)] })),
]

let problemCount = 0
const sources = scopes.map(({ files, shared }) => {
    const text = files.map((file) => file.text.replace(/\n?$/, '\n')).join('')
    for (const { line, kind, text: code } of checkBuiltins(files[0].path, text)) {
        let start = 1
        const file = files.find((file) => {
            const count = file.text.replace(/\n?$/, '\n').split('\n').length - 1
            if (line < start + count) return true
            start += count
        })
        console.error(`${file.path}:${line - start + 1}: user code can change this ${kind}: ${code}`)
        problemCount++
    }
    return shared ? `(function stdlib() {\n"use strict";\n${text}})();\n` : text
})
if (problemCount > 0) process.exit(1)

const outPath = path.resolve(__dirname, '../crates/flat-js-vm/src/precompiled_builtins.bin')

// Snapshots refer to variables by name
const source = sources.join('\n')
if (require.main !== module) {
    module.exports = source
    return
}
const { compile } = require('./compiler-backend.cjs').compilerBackend()
const [words, { functions }] = compile(source, { preserveRuntimeBindingNames: true })

// Read by `Vm::boot_precompiled_builtins`: one little-endian i32 per word
const bytes = Buffer.alloc(words.length * 4)
words.forEach((word, i) => bytes.writeInt32LE(word, i * 4))
fs.writeFileSync(outPath, bytes)
fs.writeFileSync(path.join(path.dirname(outPath), 'builtin_functions.txt'), functions)
console.log(`Generated ${path.relative(process.cwd(), outPath)}: ${words.length} words (${(bytes.length / 1024).toFixed(1)} KB)`)
