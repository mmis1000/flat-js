'use strict'
// Run in a fresh process so an eager compiler import cannot hide in the module cache.
const fs = require('node:fs')
const assert = require('node:assert/strict')
const { createSession, restoreSession, createNativeCompiler, serializeBytecode, deserializeBytecode } = require('flat-js-next/embed')
const { linkedCompiler } = require('flat-js-next/embed/native-compiler')
const load = file => new WebAssembly.Module(fs.readFileSync(file))
const standalone = load(require.resolve('flat-js-next/wasm/compiler'))
const compiler = createNativeCompiler(standalone)
const configurations = [{ compiler }]
if (process.argv[2]) configurations.push({ wasm: load(process.argv[2]), compiler: null, compileInVm: true })

function checkCompilerMemory(wasm) {
    // Compile without loading the bytecode so only compiler allocations affect the count.
    const vm = new WebAssembly.Instance(wasm).exports
    const compiler = linkedCompiler(vm)
    const before = vm.vm_memory_used()
    const code = '1;'.repeat(20000)
    compiler.script(code, 'large.js')
    assert.equal(vm.vm_memory_used(), before, 'script buffers')
    compiler.module('export const v = 1;', 'mod.js')
    assert.equal(vm.vm_memory_used(), before, 'module buffers')
    compiler.eval('this.#x', { flags: 1, privateNames: ['#x'], bodyStart: 0 })
    assert.equal(vm.vm_memory_used(), before, 'eval buffers')
    assert.throws(() => compiler.script('/*' + 'a'.repeat(1024 * 1024) + '*/ (', 'invalid.js'), SyntaxError)
    assert.equal(vm.vm_memory_used(), before, 'syntax error buffers')
}

async function check(options) {
    if (options.compileInVm) checkCompilerMemory(options.wasm)
    const s = createSession({ ...options, modules: { load: () => 'export const answer = 42' } })
    try {
        assert.equal(s.evaluateSync('function f(a){return eval("a+1")} f(41)'), 42)
        assert.equal(s.evaluateSync('new Function("x", "return x * 2")(21)'), 42)
        assert.equal(s.evaluateSync('class A { #x=7; get(){return eval("this.#x")} } new A().get()'), 7)
        assert.equal(s.evaluateSync('class B {m(){return 2}} class C extends B {m(){return eval("super.m()")}} new C().m()'), 2)
        assert.equal(s.evaluateSync('try{eval("(")}catch(e){e.name}'), 'SyntaxError')
        assert.equal(s.evaluateSync('eval("Object.is(-0,0)")'), false)
        assert.equal(s.evaluateSync('class Base { constructor(){ this.n=42 } } class Derived extends Base { constructor(){eval("super()")} } new Derived().n'), 42)
        assert.equal(s.evaluateSync('function strict(){ "use strict"; return eval("let await = 42; await") } strict()'), 42)
        assert.equal(await s.evaluate('Promise.resolve(41).then(x => eval("x+1"))'), 42)
        assert.equal(s.evaluateSync('eval("(function demo(){return 42})").toString()'), 'function demo(){return 42}')
        assert.equal(s.evaluateSync('Object.is(-0, -0)'), true)
        assert.equal(s.evaluateSync(deserializeBytecode(serializeBytecode(compiler.script('-0', 'zero.js')))), -0)
        await s.evaluateModule('import { answer } from "./dep.js"; globalThis.value = await Promise.resolve(answer)', { url: 'app:/main.js' })
        assert.equal(s.evaluateSync('value'), 42)
        const restored = restoreSession(s.snapshot(), options)
        try { assert.equal(restored.evaluateSync('eval("value+1")'), 43) }
        finally { restored.close() }
    } finally { s.close() }
    const denied = createSession({ ...options, allowEval: false })
    try {
        assert.equal(denied.evaluateSync('try{eval("3")}catch(e){e.name}'), 'SyntaxError')
    } finally { denied.close() }
}

async function main() {
    for (const options of configurations) await check(options)
    const loaded = Object.keys(require.cache).filter(file => /[\\/]node_modules[\\/](typescript|acorn|acorn-import-phases)[\\/]/.test(file))
    assert.deepEqual(loaded, [])
    console.log('Native embed passed for', configurations.length, 'configuration(s)')
}
main().catch(error => { console.error(error); process.exitCode = 1 })
