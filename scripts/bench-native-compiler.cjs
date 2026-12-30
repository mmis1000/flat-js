'use strict'
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { compile } = require('../lib/compiler')
const { getProgramFunctionSpans } = require('../lib/compiler/shared')
const { nativeCompile, readCompilation } = require('../lib/embed/native-compiler')

const root = path.resolve(__dirname, '..')
const cli = path.join(root, 'crates/flat-js-compiler/target/release', process.platform === 'win32' ? 'flat_js_compile.exe' : 'flat_js_compile')
const wasm = nativeCompile(new WebAssembly.Module(fs.readFileSync(require.resolve('flat-js-next/wasm/compiler'))))
const entries = [
    ['builtins', require('./build-vm-builtins.cjs'), { preserveRuntimeBindingNames: true }],
    ['kernel', fs.readFileSync(path.join(root, 'src/embed/guest/kernel.js'), 'utf8'), { evalMode: true, preserveRuntimeBindingNames: true }],
]
if (process.argv[2]) entries.push(['bench-v8', fs.readFileSync(process.argv[2], 'utf8'), { evalMode: true }])
const rounds = Number(process.env.ROUNDS || 5)
assert(Number.isSafeInteger(rounds) && rounds > 0)

function command(source, options) {
    const args = []
    if (options.evalMode) args.push('--eval-mode')
    if (options.preserveRuntimeBindingNames) args.push('--preserve-names')
    const buffer = execFileSync(cli, args, { input: source, maxBuffer: 128 * 1024 * 1024 })
    return readCompilation(new Uint32Array(buffer.buffer, buffer.byteOffset, buffer.length / 4), source)
}

for (const [name, source, options] of entries) {
    const reference = compile(source, options)
    const times = {}
    for (const [engine, fn] of Object.entries({ TypeScript: compile, WASM: wasm, CLI: command })) {
        const actual = fn(source, options)
        assert.deepEqual(actual, reference, name + ' ' + engine)
        assert.deepEqual(getProgramFunctionSpans(actual[0]), getProgramFunctionSpans(reference[0]))
        const samples = []
        for (let i = 0; i < rounds; i++) {
            const start = performance.now()
            fn(source, options)
            samples.push(performance.now() - start)
        }
        times[engine] = samples.sort((a, b) => a - b)[Math.floor(rounds / 2)].toFixed(1)
    }
    console.log(name, reference[0].length, 'words, median ms including output and CLI startup', times)
}
