// Load before each suite so direct imports and the public API use the same backend.
const fs = require('node:fs')
const { nativeCompile, nativeModule } = require('../src/embed/native-compiler')
const wasm = new WebAssembly.Module(fs.readFileSync(require.resolve('../lib/wasm-lab/flat-js-compiler.wasm')))
const compile = nativeCompile(wasm)
const compileModule = nativeModule(wasm)
jest.doMock('../src/compiler/compile', () => ({ compile }))
jest.doMock('../src/compiler/module', () => ({ compileModule, validateScript(source) { compile(source) } }))
