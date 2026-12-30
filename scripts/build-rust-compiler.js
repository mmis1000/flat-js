'use strict'
const { execFileSync, spawnSync } = require('node:child_process')
const fs = require('node:fs')
const path = require('node:path')
const { gzipSync } = require('node:zlib')

const cwd = path.resolve(__dirname, '../crates/flat-js-compiler')
const target = 'wasm32-unknown-unknown'
const profile = 'release-small'

const out = path.resolve(__dirname, '../lib/wasm-lab')
const optimizer = process.env.WASM_OPT || 'wasm-opt'
const js = optimizer.includes('node_modules') || optimizer.endsWith('.js')
const command = js ? process.execPath : optimizer
const args = js ? [optimizer] : []
const available = spawnSync(command, [...args, '--version']).status === 0
if (!available && process.env.WASM_OPT) throw new Error('Cannot run WASM_OPT')
if (!available) console.log('wasm-opt unavailable, measuring Cargo output')
fs.mkdirSync(out, { recursive: true })

function build(slim) {
    const targetDir = slim ? 'target/slim' : 'target'
    const input = path.join(cwd, targetDir, target, profile, 'flat_js_compiler.wasm')
    const name = slim ? 'flat-js-compiler-slim.wasm' : 'flat-js-compiler.wasm'
    execFileSync('cargo', ['build', '--locked', '--target', target, '--profile', profile, '--target-dir', targetDir,
        ...(slim ? ['--no-default-features'] : []), '--features', 'wasm'], { cwd, stdio: 'inherit' })
    const raw = fs.readFileSync(input)
    const output = path.join(out, name)
    const optimized = path.join(cwd, 'target', name)
    if (available) execFileSync(command, [...args, input, '--all-features', '-Oz', '-o', optimized], { stdio: 'inherit' })
    const bytes = available ? fs.readFileSync(optimized) : raw
    const { exports } = new WebAssembly.Instance(new WebAssembly.Module(bytes))
    for (const symbol of ['compiler_compile_module', 'compiler_compile_eval']) {
        if ((typeof exports[symbol] === 'function') === slim) throw Error('Unexpected compiler exports for ' + name)
    }
    const ptr = exports.compiler_input(3)
    new Uint16Array(exports.memory.buffer, ptr, 3).set([49, 43, 50])
    const length = exports.compiler_compile_script(1)
    const result = new Uint32Array(exports.memory.buffer, exports.compiler_output(), length)
    if (result[0] !== 1 || result[1] !== 0 || result[2] !== 24 || result[3] !== 28) throw Error('Compiler smoke test failed')
    exports.compiler_release_output()
    fs.writeFileSync(output, bytes)
    console.log(`${name}  raw ${raw.length}  raw gzip ${gzipSync(raw).length}  final ${bytes.length}  gzip ${gzipSync(bytes).length}`)
    return bytes.length
}
const full = build(false)
if (process.argv.includes('--slim') && build(true) >= full) throw Error('Slim compiler did not shrink')
