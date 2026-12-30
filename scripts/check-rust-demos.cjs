'use strict'

// Inspect the scripts each production page actually includes. Monaco has its own
// language workers, and the JavaScript demo still needs the TypeScript compiler.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const dist = path.resolve(__dirname, '../dist-web')
const read = file => fs.readFileSync(path.join(dist, file))
const compiler = fs.readdirSync(dist).find(file => file.endsWith('.wasm')
    && WebAssembly.Module.exports(new WebAssembly.Module(read(file))).some(e => e.name === 'compiler_compile_module'))
assert.ok(compiler, 'Missing standalone Rust compiler in the web build')

const chunks = new Map()
function inspect(file) {
    if (!chunks.has(file)) {
        const { sources } = JSON.parse(read(file + '.map'))
        const jsCompiler = sources.find(s => /\/(?:node_modules\/(?:typescript|acorn|acorn-import-phases)\/|src\/compiler\/(?:compile|module)\.ts$)/.test(s))
        assert.ok(!jsCompiler, file + ' imports ' + jsCompiler)
        chunks.set(file, {
            wasm: read(file).includes(compiler),
            adapter: sources.some(s => s.endsWith('/src/embed/native-compiler.ts')),
        })
    }
    return chunks.get(file)
}

for (const page of ['rust.html', 'rust-repl.html', 'fork-demo.html']) {
    const scripts = [...read(page).toString().matchAll(/<script\b[^>]*\bsrc="([^"]+)"/g)]
    const linked = scripts.map(([, file]) => inspect(file))
    assert.ok(linked.some(m => m.wasm) && linked.some(m => m.adapter), page + ' is missing the native compiler')
    console.log(page, 'uses', compiler)
}
