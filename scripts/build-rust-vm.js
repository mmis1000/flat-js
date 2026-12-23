'use strict'

// Builds crates/flat-js-vm and places the module where src/rust-vm.ts and the web pages load it.
// Requires cargo with the wasm32-unknown-unknown target installed.
const { execFileSync } = require('node:child_process')
const fs = require('node:fs')
const path = require('node:path')

const crate = path.resolve(__dirname, '../crates/flat-js-vm')
const targetDir = path.join(crate, 'target')
const output = path.resolve(__dirname, '../lib/wasm-lab/core-rust-linear.wasm')

execFileSync('cargo', [
    'build', '--release', '--locked',
    '--target', 'wasm32-unknown-unknown',
    '--manifest-path', path.join(crate, 'Cargo.toml'),
    '--target-dir', targetDir,
], { stdio: 'inherit' })

fs.mkdirSync(path.dirname(output), { recursive: true })
fs.copyFileSync(path.join(targetDir, 'wasm32-unknown-unknown/release/flat_js_vm.wasm'), output)
console.log(`${path.relative(process.cwd(), output)}: ${fs.statSync(output).size} bytes`)
