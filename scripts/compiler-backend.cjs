'use strict'
const fs = require('node:fs')
const path = require('node:path')

// Workers receive an already compiled module. Command-line tools use the packaged binary.
function compilerBackend(native = process.argv.includes('--native-compiler')) {
    if (!native) return { compile: require('../lib/compiler').compile, compileModule: require('../lib/compiler/module').compileModule }
    const { nativeCompile, nativeModule } = require('../lib/embed/native-compiler')
    const wasm = native === true
        ? new WebAssembly.Module(fs.readFileSync(process.env.COMPILER_WASM || path.resolve(__dirname, '../lib/wasm-lab/flat-js-compiler.wasm')))
        : native
    return { compile: nativeCompile(wasm), compileModule: nativeModule(wasm) }
}

module.exports = { compilerBackend }
