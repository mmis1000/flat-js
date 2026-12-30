'use strict'

// Builds crates/flat-js-vm and places the module where src/rust-vm.ts and the web pages load it.
// Requires cargo with the wasm32-unknown-unknown target installed.
const { execFileSync } = require('node:child_process')
const { createHash } = require('node:crypto')
const fs = require('node:fs')
const path = require('node:path')

const crate = path.resolve(__dirname, '../crates/flat-js-vm')
const parallel = process.argv.includes('--parallel')
const compiler = process.argv.includes('--compiler')
const features = []
if (parallel) features.push('parallel')
if (compiler) features.push('compiler')
const variant = features.join('-')
const targetDir = path.join(crate, 'target', variant)
const output = path.resolve(__dirname, '../lib/wasm-lab', `core-rust-${variant || 'linear'}.wasm`)

execFileSync('cargo', [
    'build', '--release', '--locked',
    ...(features.length ? ['--features', features.join(',')] : []),
    '--target', 'wasm32-unknown-unknown',
    '--target-dir', targetDir,
], { cwd: crate, stdio: 'inherit' })

fs.mkdirSync(path.dirname(output), { recursive: true })
// Images of a VM's memory only fit the same build. A module cannot see its own bytes, so it gets a custom section with
// their hash, which `src/embed/image.ts` compares.
let binary = path.join(targetDir, 'wasm32-unknown-unknown/release/flat_js_vm.wasm')
if (parallel) {
    const patched = path.join(targetDir, 'parallel.wasm')
    execFileSync('cargo', ['run', '--locked', '--', binary, patched], { cwd: path.resolve(crate, '../parallel-glue'), stdio: 'inherit' })
    binary = patched
}
const wasm = fs.readFileSync(binary)
new WebAssembly.Module(wasm)
const name = Buffer.from('flat-js-build')
const section = Buffer.concat([Buffer.from([name.length]), name, createHash('sha256').update(wasm).digest()])
if (section.length > 127) throw new Error('The length of the section would need more than one byte')
fs.writeFileSync(output, Buffer.concat([wasm, Buffer.from([0, section.length]), section]))
console.log(`${path.relative(process.cwd(), output)}: ${fs.statSync(output).size} bytes`)
