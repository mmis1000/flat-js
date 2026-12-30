// Run with node measure.cjs. Set WASM_OPT to the Binaryen executable.
const fs = require('node:fs')
const { execFileSync } = require('node:child_process')
const { gzipSync } = require('node:zlib')
process.chdir(__dirname)
const tests = [
    ['class', '@dec class C { @dec accessor x = 1 }'],
    ['using', '{ using x = f() }'],
    ['await using', 'await using x = f()', true],
    ['defer', 'import defer * as ns from "./x.js"', true],
    ['attributes', 'import x from "./x.json" with { type: "json" }', true],
    ['html', '<!-- comment\n--> comment'],
    ['call target', 'f() = 1'],
    ['duplicate', 'let x; let x', false, false],
    ['strict with', '"use strict"; with (o) {}', false, false],
    ['module html', '<!-- comment', true, false],
]
const bin = 'target/wasm32-unknown-unknown/release-small/flat_js_parser_probe.wasm'
for (const features of ['', 'oxc', 'semantic', 'boa']) {
    execFileSync('cargo', ['build', '--locked', '--profile', 'release-small', '--target', 'wasm32-unknown-unknown',
        '--features', features], { stdio: 'inherit' })
    const raw = fs.readFileSync(bin)
    const path = 'target/' + (features || 'empty') + '.wasm'
    const opt = process.env.WASM_OPT || 'wasm-opt'
    const args = [bin, '--all-features', '-Oz', '-o', path]
    if (opt.endsWith('.js') || opt.includes('node_modules')) execFileSync(process.execPath, [opt, ...args])
    else execFileSync(opt, args)
    const bytes = fs.readFileSync(path)
    const { memory, input, parse } = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
    const differences = []
    if (features) for (const [name, source, module = false, expected = true] of tests) {
        const buf = Buffer.from(source)
        const ptr = input(buf.length)
        new Uint8Array(memory.buffer, ptr, buf.length).set(buf)
        if (Boolean(parse(module)) !== expected) differences.push(name)
    }
    console.log({ features, raw: raw.length, gzip: gzipSync(raw).length,
        optimized: bytes.length, optimizedGzip: gzipSync(bytes).length, differences })
}
