'use strict'
const fs = require('node:fs')
const assert = require('node:assert/strict')
const { compile, run } = require('../lib')
const { getProgramSource, getProgramFunctionSpans } = require('../lib/compiler/shared')
const { createSession } = require('../lib/embed/node')
const { compile: native, compileModule: nativeModule } = require('./compiler-backend.cjs').compilerBackend(true)
const { compileModule } = require('../lib/modules')

function checkBundledPrograms() {
    const source = require('./build-vm-builtins.cjs')
    const [words, { functions }] = native(source, { preserveRuntimeBindingNames: true })
    const bytes = fs.readFileSync('crates/flat-js-vm/src/precompiled_builtins.bin')
    assert.equal(words.length * 4, bytes.length)
    for (let i = 0; i < words.length; i++) assert.equal(words[i] | 0, bytes.readInt32LE(4 * i), 'Built-in word ' + i)
    assert.equal(functions, fs.readFileSync('crates/flat-js-vm/src/builtin_functions.txt', 'utf8').replaceAll('\r\n', '\n'))
    const { generate, output } = require('./build-embed-prelude.cjs')
    assert.equal(generate({ compile: native }, { compileModule: nativeModule }), fs.readFileSync(output, 'utf8').replaceAll('\r\n', '\n'))
    console.log(`Matched all ${words.length} built-in words, the function table and the embed prelude`)
}

const cases = [
    '', '1+2', 'false; -0; 2.5; "a"; 123n', '0x10n+1n', '2**3**2', '2**31', '1e500', '"🍐";"🍐"',
    '"\\uD800"', '"\ud800"', '"a\udfff" + "b"', 'null', 'undefined', 'typeof unknown', 'typeof (1+1)',
    '1 && 0 || 5', 'null ?? 3', 'false ? 42 : -2', 'void 3', '!true', '((1, 2), 3)', '1,2,3',
    'let x=2; x', 'var a=3, b=4; a+b', 'const x=2; x*3', 'let x; x', 'var x; var x; x',
    '"use strict";\nlet x=1;\n x', 'if (true) 1; else 2', 'if(false) { 1; }', 'throw 3', 'unknown',
    'let x; let x', '"use strict"; with (obj) {}', 'const x =', 'return 1',
    "[1,2,3]",
    "[1,,3,...[4],5]",
    "({x:1}).x",
    "({[\"x\"]:3})[\"x\"]",
    "let a=1; ({a, ...{b:2}}).a",
    "({__proto__:null, x:3}).x",
    "Math.max(1,2)",
    "parseInt(\"11\")",
    "Math.max(...[1,2],3)",
    "new Array(2).length",
    "/ab+/ig.test(\"aBB\")",
    "let o={}; o.x=1; o.x++; o.x",
    "let x=0; ++x; x+=4; x",
    "let a=2; a **= 2; a",
    "let n=3;while(n){n--;} n",
    "let x=2; do {--x} while(x); x",
    "let n=4;while(n){n--;if(n===2)continue; if(!n) break;} n",
    "delete ({x:1}).x",
    "delete 2",
    "function f(a,b){let y=a;return y+b} f(1,2)",
    "let a = x=>x+1; a(1)",
    "let a = function f(x){return x}; a(1)",
    "let f=function(x){return x*2};f(2)",
    "function add(a) {return b=>a+b} add(2)(4)",
    "function f(x){return x? f(x-1)+1:0} f(4)",
    "function f(a){function g(b){return a+b}return g(1)} f(4)",
    "(function x(x){return x})(5)",
    "(()=>42)()",
    "function a(){return;} a()",
    "let s=\"🍐\"; function f(){return s} f.toString()",
    "function f(){var x=1;return x} f()",
    "let a=()=>3; a.name",
    "function f(n){var x=0;while(n--){x+=n}return x}f(4)",
    "function f(){let a=7;a%=3;return a++} f()",
    "let a=0; a ||= 2; a",
    "function f(x){return typeof x} f(1)",
    "let x=1; `hi ${x}!`",
    "function* f(){yield 1;yield* [2]} [...f()]",
    "async function f(){await 1} typeof f",
    "function f(){let x=1; return ()=>++x} f()()",
    "try{throw 2}catch(e){e+1}finally{4}",
    "function f(){try{return 1}finally{return 3}} f()",
    "function f(x){try{throw 3}catch(e){return e+x}}f(4)",
    "try {1} finally {2}",
    "try {throw 1} catch {2}",
    "with({x:2}){x+2}",
    "let x=1; {let x=2;x;} x",
    "function f(a){let x=1;{let b=3; return a+x+b}} f(2)",
    "let sum=0;for(let i=0;i<4;i++){sum+=i;}sum",
    "for(var i=0;i<4;i++); i",
    "function f(){let n=0; for(let i=0;i<5;i++) n+=i;return n} f()",
    "function f(x){switch(x){case 1:return x;default: break;}}f(1)",
    "let n=0; outer:for(let i=0;i<5;i++){if(i===3)break outer;n+=i}n",
    "let n=2;while(n){try{break}finally{n--}} n",
    "let o={m(x){return x+1}};o.m(2)",
    "let o={get x(){return 2}};o.x",
    "let o={f: x=>x};o.f(3)",
    "let o={f:function(x){return x}};o.f(3)",
    "/(/",
    "/* test */ function f(){} f.name",
    "class A {} new A() instanceof A",
    "class A {x=2; static y=1; static {this.z=3} m(){return this.x}} new A().m()",
    "class A{} class B extends A { constructor(){super()} #x; #m(){return this.#x}} new B() instanceof A",
    "class C {static foo(){return 2}} C.foo()",
    "let C=class {a=5; get x(){return this.a}}; new C().x",
    "class C { #x=1; m(o){return #x in o} } new C().m({})",
    "class A{m(){return 1}} class B extends A {m(){return super.m()}} new B().m()",
    "class C {constructor(x){this.x=x}} new C(3).x",
    "let d=x=>x; @d class A { @d m(){} } A.name",
    "function f(x=1){return x} f()",
    "function f(a,b=a){return b} f(3)",
    "function f(x=1){var x;return x} f()",
    "function f(...args){return args.length} f(1,2)",
    "function f([x]){return x} f([2])",
    "function f({a:x=1}){return x} f({})",
    "let [x]=[1];x",
    "let [a,,b,...r]=[1,2,3,4];a+b+r[0]",
    "const {a,b:c,...r}={a:1,b:2,c:3}; a+c+r.c",
    "const [[x],[y=1]]=[[2],[]]; x+y",
    "let {[\"x\"]:x}= {x:3};x",
    "let f=(a=1)=>a; f()",
    "let f=({x},[y])=>x+y; f({x:2},[3])",
    "function f(a=1){let x=2;return a+x}f()",
    "for(let x of [1,2]) x",
    "let n=0; for(const [a,b] of [[1,2]])n+=a+b; n",
    "for(var x in {a:2}) x",
    "function f(){let s=0;for (let x of [1,2])s+=x;return s} f()",
    "for (const x of [1,2]){if(x===1)continue;break}",
    "function f(){for (var x of [1])return x} f()",
    "async function f(){for await (const a of [1])return a} typeof f",
    "{using x=null; 1}",
    "let x; for(x of [1,2]){} x",
    "let a,b; [a,b]=[2,3]; a+b",
    "let a;({a=1}={});a",
    "let o={}; [o.x]=[2];o.x",
    "let a,b; ({a,...b}={a:1,y:2}); b.y",
    "function f(){let x; [x]=[1];return x} f()",
    "let x;for([x] of [[2]]){}x",
    "let x; ([x]=[1])[0]",
    "try {throw [1]}catch([x]){x}",
    "function f(){try{throw {x:2}} catch({x}){return x}} f()",
    "try{throw 1}catch{}",
    "{function f(){}} f()",
    "if(1) function f(){}; f()",
    "function g(){{function f(){}}return f()}g()",
    "\"use strict\"; {function f(){return 1} f()}",
    "{function f(){return 1}function f(){return 2}} f()",
    "let x=null; x?.foo.bar",
    "let o={m(){return 1}};o?.m?.()",
    "let o={x:1};delete o?.x",
    "null?.x?.y",
    "(null?.x)()",
    "String.raw`test ${2}`",
    "let tag=(a,b)=>a[0]+b;tag`a${1}b`",
    "let C = class { [() => { }]() {return 1} }; (new C())[() => { }]()",
    "class C {static /*before*/ foo(){} } C.foo.name",
    "function f(){var a={a:10};with(a){return ()=>a}} f()()",
    "let x=function n(){var n;return n}; x()",
    "let a; (a)=function(){};a.name",
    "class C {static #f=()=>1;static x=this.#f.name} C.x",
    "f()=2",
    "f()++",
    "++f()",
    "for(f() of []){}",
    "f()+=1",
    "(f())=2",
    "\"use strict\";f()=1",
    "f()||=1",
    "[f()]=[1]",
    "(a+b)=3",
    "a?.b()=2",
    "let x;[(x)=()=>1]=[];x.name",
    "let x;({a:(x)=()=>1}={});x.name",
    "function f(x){switch(x){case 0: let k=1;break;}} f(0)",
    "({m(){label: function f(){return 1};return f()}}).m()",
    "function f() {try {class A { [Object.preventExtensions({}).p = 4]() {} }} catch(e) {return e.name}} f()",
    "(function f() { function f() { return 1 } return f() })()",
    "function f(x=1){return y+x} let y=2; f()",
    "let a\n  await a",
    "with({}){let p=1;{let q=2;p+q}}",
    "with({}){let p=1;(()=>p)()}",
    "const s=\"\\\ud800\"; s",
    "String.raw`\ud800`",
    "String.raw`a\ud800${42}x\udfff`",
    "String.raw`\\\ud800`",
    "String.raw`a\r\nb\rc`",
    "/\\\ud800/g",
    "var a = \"é\"; (() => \"\ud800\")()",
    "class C{ \"\ud800\"(){return 2}}",
    "function f(){return 1}\n (function(){return f() = 3})()",
    "(function(){ return (0, function(){}) })()()",
    "class C { static [ /* ] */ \"k\" /* [ */ ]() { return 2 } } C.k()",
    "let o = {[()=>1]:2}; Object.keys(o)[0]",
    "let x = 1; ++ /* ( */ (x); (x) /* ) */ --; x",
    "let o = {k:1}; delete (o.k)",
    "let o = {}; (o.k) = 1; (o.k)++",
    "function f(){switch (()=>1) {default: let x=2;return ()=>x;}} f()()",
    "function f(x){ class C { [(() => x)()] = 2; } return new C()[x] } f(\"x\")",
    "// note  \nfunction f(){return 7} f()",
]
function outcome(fn) {
    try { return { value: fn() } }
    catch (err) { return { thrown: err instanceof Error ? err.name : err } }
}
function rust(words) {
    const session = createSession({ compiler: null })
    try {
        return session.evaluateSync({ name: 'test', source: getProgramSource(words),
            words, spans: Array.from(getProgramFunctionSpans(words) || []), lines: [] })
    } finally { session.close() }
}
function js(words) {
    return run(words, 0, Object.create(globalThis), [], undefined, [], () => { throw Error('Unexpected compile') })
}
function compare(source, options, executeBoth = false) {
    const expected = outcome(() => compile(source, options))
    if (!expected.value) {
        assert.equal(expected.thrown, 'SyntaxError')
        assert.deepEqual(outcome(() => native(source, options)), expected)
        return
    }
    const [ref, debug] = expected.value
    const [words, info] = native(source, options)
    assert.deepEqual(words, ref)
    assert.deepEqual(info, debug)
    assert.equal(getProgramSource(words), getProgramSource(ref))
    assert.deepEqual(getProgramFunctionSpans(words), getProgramFunctionSpans(ref))
    if (executeBoth) for (const execute of [rust, js]) {
        assert.deepEqual(outcome(() => execute(words)), outcome(() => execute(ref)))
    }
}
const modules = [
    'export default 2', 'import x from "f"; export const a=x', 'export function f(){}',
    'export default function () {return 1}', 'export * from "a"; export * as b from "b"',
    'import {x as y} from "a"; export {y}', 'import defer * as ns from "a"; export {ns}',
    'import data from "a" with {type:"json"}; export {default as y} from "a" with {type:"json"}',
    'export const x=await f()', 'export default import.meta.url', 'import("a")',
]
function compareModule(source) {
    for (const range of [false, true]) {
        const expected = outcome(() => compileModule(source, { range }))
        const actual = outcome(() => nativeModule(source, { range }))
        if (expected.thrown) assert.equal(expected.thrown, 'SyntaxError')
        assert.deepEqual(actual, expected)
        if (actual.value) {
            const { requests, imports, exports, stars } = actual.value
            for (const ref of [...imports.values(), ...exports.values()]) {
                if (typeof ref !== 'string') assert.ok(requests.includes(ref.request))
            }
            for (const request of stars) assert.ok(requests.includes(request))
            const words = actual.value.program, ref = expected.value.program
            assert.equal(getProgramSource(words), getProgramSource(ref))
            assert.deepEqual(getProgramFunctionSpans(words), getProgramFunctionSpans(ref))
        }
    }
}

let failed = 0
for (const source of modules) {
    try { compareModule(source) }
    catch (err) {
        console.error(source, err.message.slice(0, 550))
        failed++
    }
}
for (const source of cases) {
    try {
        compare(source, {})
        compare(source, { debug: true })
        compare(source, { preserveRuntimeBindingNames: true })
        compare(source, { evalMode: true, range: true }, true)
    } catch (e) {
        console.error(JSON.stringify(source), e.message.slice(0, 550))
        failed++
    }
}
// Use the same wrappers as the Rust spec tests. Their Jest suites handle execution
// with the appropriate realms, module loader and persistent sessions.
const fixtures = Object.values(require('../src/__tests__/fixures/rust-spec-cases.json')).flat()
for (const { kind, code, files = {} } of fixtures) {
    try {
        for (const source of Object.values(files)) compareModule(source)
        if (kind === 'module') compareModule(code)
        else for (const text of [code].flat()) {
            const guarded = `(() => { try { return (function () { ${text} })() } catch (e) { return "throws " + e.name } })()`
            const source = kind === 'realm' ? `JSON.stringify(${guarded})` : kind === 'body' ? guarded : text
            compare(source, { evalMode: true })
            compare(source, { evalMode: true, range: true })
            compare(source, { preserveRuntimeBindingNames: true })
        }
    } catch (err) {
        console.error(JSON.stringify(code).slice(0, 250), err.message.slice(0, 550))
        failed++
    }
}
const evalCases = [
    ['let await = 1; await', { withStrict: true }],
    ['using x = null', { withStrict: true }],
    ['import.meta', { withStrict: true }],
    ['() => super.x', { allowDirectEvalSuperProperty: true }],
    ['function f(){return super.x}', { allowDirectEvalSuperProperty: true }],
    ...[false, true].flatMap(allowDirectEvalSuperCall =>
        [false, true].flatMap(allowDirectEvalSuperProperty =>
            ['super()', 'super.x', '() => super()'].map(source =>
                [source, { allowDirectEvalSuperCall, allowDirectEvalSuperProperty }]))),
    ['() => new.target', { allowDirectEvalNewTarget: true }],
    ['() => arguments', { inClassInitializer: true }],
    ['function f(){return arguments}', { inClassInitializer: true }],
    ['this.#x', { hasPrivateName: name => name === '#x' }],
    ['this.#y', { hasPrivateName: name => name === '#x' }],
]
for (const [source, context] of evalCases) {
    try { compare(source, { ...context, runtimeEval: true, evalMode: true, range: true }) }
    catch (err) {
        console.error(source, err.message.slice(0, 550))
        failed++
    }
}
const total = cases.length + modules.length + fixtures.length + evalCases.length
console.log(`${total - failed}/${total} matched`)
if (failed) process.exitCode = 1
checkBundledPrograms()
