'use strict'
const fs = require('fs')
const path = require('path')

const ROOT = path.resolve(__dirname, '..')
const BUNDLE_PATH = path.join(ROOT, 'lib', 'compiler-with-typescript.cjs')
const WASM_PATH = path.join(ROOT, 'lib', 'wasm-lab', 'core-rust-linear.wasm')

const { compile } = require(path.join(ROOT, 'lib', 'compiler'))
const { RustVmSession } = require(path.join(ROOT, 'lib', 'rust-vm'))
const { Program, writeWords } = require(path.join(ROOT, 'lib', 'embed', 'image'))

const TEST_CASES = [
    { name: 'arith', code: '1 + 1', opts: { evalMode: true } },
    {
        name: 'control_and_closures',
        code: 'function fib(n){let a=0,b=1;for(let i=0;i<n;i++){[a,b]=[b,a+b];}return a;} fib(10);',
        opts: { evalMode: true },
    },
    {
        name: 'classes_private_static',
        code: 'class B{#x=1;constructor(v){this.#x=v;}get x(){return this.#x;}} class S extends B{static c=0;#y;constructor(v,w){super(v);this.#y=w;S.c++;}sum(){return this.x+this.#y;}} new S(10,32).sum();',
        opts: { evalMode: true },
    },
    {
        name: 'async_gen_destructure_optional',
        code: 'async function* gen(xs){for(const {a=1,b} of xs){yield await Promise.resolve((a??0)+(b?.v??2));}} gen([{b:{v:5}},{}]);',
        opts: { evalMode: true },
    },
    {
        name: 'bigint_regex_try_using',
        code: 'const big=(1n<<64n)-1n;const re=/(?<w>\\w+)/gu;function f(r){using x=r;try{return big+1n;}catch(e){return e;}finally{re.test("abc");}} f(null);',
        opts: { evalMode: true },
    },
]

function main() {
    if (!fs.existsSync(BUNDLE_PATH)) throw new Error('Missing bundle: ' + BUNDLE_PATH)
    console.log('1. Loading native JS compiler bundle...')
    const nativeCompiler = require(BUNDLE_PATH)
    const nativeOutputs = TEST_CASES.map(tc => {
        const [program, info] = nativeCompiler.compile(tc.code, tc.opts)
        return { name: tc.name, program, codeLength: info.codeLength }
    })

    const bundleSource = fs.readFileSync(BUNDLE_PATH, 'utf8')
    const harnessSource = `
var module = { exports: {}, children: [], paths: [] };
var exports = module.exports;
var __filename = "/compiler-with-typescript.cjs";
var __dirname = "/";
var process = { browser: true, env: {}, argv: [], platform: "linux", version: "v22.0.0", versions: { node: "22.0.0" }, cwd: function(){ return "/"; }, nextTick: function(fn){ Promise.resolve().then(fn); }, hrtime: function(){ return [0, 0]; } };
var console = { log: function(){}, warn: function(){}, error: function(){}, info: function(){}, debug: function(){} };
var setTimeout = function(){ return 0; };
var clearTimeout = function(){};
var setInterval = function(){ return 0; };
var clearInterval = function(){};
var require = function(id){
    if (id === "fs") return {};
    if (id === "path") return { sep: "/", join: function(){ return Array.prototype.join.call(arguments, "/"); }, resolve: function(){ return Array.prototype.join.call(arguments, "/"); }, dirname: function(p){ return p; }, basename: function(p){ return p; } };
    if (id === "os") return { EOL: "\\n", platform: function(){ return "linux"; }, cpus: function(){ return [{}]; } };
    if (id === "crypto") return {};
    if (id === "perf_hooks") return { performance: { now: function(){ return Date.now(); } } };
    if (id === "inspector") return {};
    throw new Error("Unsupported require: " + id);
};
module.require = require;
globalThis.module = module; globalThis.exports = exports; globalThis.require = require;
globalThis.process = process; globalThis.console = console;
globalThis.__filename = __filename; globalThis.__dirname = __dirname;
globalThis.setTimeout = setTimeout; globalThis.clearTimeout = clearTimeout;
globalThis.setInterval = setInterval; globalThis.clearInterval = clearInterval;

${bundleSource}

(function __runSelfHostEval() {
    if (typeof module.exports.compile !== "function") throw new Error("Missing compile export");
    var cases = ${JSON.stringify(TEST_CASES)};
    var out = [];
    for (var i = 0; i < cases.length; i++) {
        var tc = cases[i];
        var res = module.exports.compile(tc.code, tc.opts);
        out.push({ name: tc.name, program: res[0], codeLength: res[1].codeLength });
    }
    return JSON.stringify(out);
})();
`
    const os = require('os')
    const cachePath = path.join(os.tmpdir(), 'flat-js-selfhost-cache.bin')
    const cacheMetaPath = path.join(os.tmpdir(), 'flat-js-selfhost-cache.json')
    const useCache = process.argv.includes('--cache')
    let selfHostProgram, selfHostInfo
    if (useCache && fs.existsSync(cachePath) && fs.existsSync(cacheMetaPath)) {
        const meta = JSON.parse(fs.readFileSync(cacheMetaPath, 'utf8'))
        const buf = fs.readFileSync(cachePath)
        selfHostProgram = new Float64Array(buf.buffer, buf.byteOffset, buf.byteLength / 8)
        selfHostInfo = meta
        console.log(`2. Loaded cached selfhost bytecode: ${selfHostProgram.length} words (${selfHostInfo.codeLength} code)`)
    } else {
        console.log('2. Compiling selfhost bundle with Flat-JS...')
        const t0 = Date.now()
        ;[selfHostProgram, selfHostInfo] = compile(harnessSource, { range: false })
        console.log(`   Compiled ${selfHostProgram.length} words (${selfHostInfo.codeLength} code) in ${Date.now() - t0}ms`)
        if (useCache) {
            const f64 = Float64Array.from(selfHostProgram)
            fs.writeFileSync(cachePath, Buffer.from(f64.buffer, f64.byteOffset, f64.byteLength))
            fs.writeFileSync(cacheMetaPath, JSON.stringify({ codeLength: selfHostInfo.codeLength }))
        }
    }

    console.log('3. Loading & running inside Rust WASM VM...')
    const t1 = Date.now()
    const session = new RustVmSession(WASM_PATH)
    const exp = session.exp
    const h = session.handle
    writeWords(exp, Program.Main, selfHostProgram, h)
    const prepRc = exp.vm_prepare(h, selfHostProgram.length)
    if (prepRc !== 0) {
        const errLen = exp.vm_format_vm_error(h)
        const errPtr = exp.vm_io_buf_ptr(h)
        const errMsg = Buffer.from(exp.memory.buffer, errPtr, errLen).toString('utf8')
        throw new Error('vm_prepare failed: rc=' + prepRc + ' msg=' + errMsg)
    }
    const t2 = Date.now()
    session.runToCompletion(5_000_000)
    const bootMs = Date.now() - t2
    const evalSrc = `
(function () {
    if (typeof module.exports.compile !== "function") throw new Error("Missing compile export");
    var cases = ${JSON.stringify(TEST_CASES)};
    var out = [];
    for (var i = 0; i < cases.length; i++) {
        var tc = cases[i];
        var res = module.exports.compile(tc.code, tc.opts);
        out.push({ name: tc.name, program: res[0], codeLength: res[1].codeLength });
    }
    return JSON.stringify(out);
})();
`
    const [evalWords] = compile(evalSrc, { evalMode: true })
    writeWords(exp, Program.Extra, evalWords, h)
    const extraRc = exp.vm_prepare_extra(h, evalWords.length)
    if (extraRc !== 0) throw new Error('vm_prepare_extra failed: rc=' + extraRc)
    const t3 = Date.now()
    const rawJson = session.runToCompletion(5_000_000)
    const evalMs = Date.now() - t3
    session.dispose()
    console.log(`   Loaded in ${t2 - t1}ms, booted in ${bootMs}ms, compiled 5 cases in ${evalMs}ms`)

    const vmOutputs = JSON.parse(rawJson)
    let allIdentical = true
    for (let i = 0; i < nativeOutputs.length; i++) {
        const nat = nativeOutputs[i]
        const vm = vmOutputs[i]
        const sameLen = nat.program.length === vm.program.length && nat.codeLength === vm.codeLength
        let firstDiff = -1
        for (let j = 0; j < Math.min(nat.program.length, vm.program.length); j++) {
            if (nat.program[j] !== vm.program[j]) { firstDiff = j; break }
        }
        const ok = sameLen && firstDiff === -1
        if (!ok) {
            allIdentical = false
            const codeDiffs = []
            for (let j = 0; j < Math.min(nat.codeLength, vm.codeLength); j++) {
                if (nat.program[j] !== vm.program[j]) codeDiffs.push(`${j}: nat=${nat.program[j]} vs vm=${vm.program[j]}`)
            }
            console.log('      code diffs:', codeDiffs.slice(0, 20).join(', '))
            console.log('      nat pool:', nat.program.slice(nat.codeLength))
            console.log('      vm  pool:', vm.program.slice(vm.codeLength))
        }
        console.log(`   [${ok ? 'IDENTICAL' : 'MISMATCH '}] ${nat.name}: native=${nat.program.length}w (code=${nat.codeLength}) vs rust=${vm.program.length}w (code=${vm.codeLength})` + (firstDiff !== -1 ? ` diff@${firstDiff}` : ''))
    }
    if (!allIdentical) process.exit(1)
    console.log('\nSUCCESS: 100% IDENTICAL BYTECODE!')
}

main()
