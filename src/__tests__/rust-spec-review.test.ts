import { createSession } from '../embed/node'

// Differences between the Rust VM and ECMA-262 that a review of the whole specification found

/** Code of a function, and what it returns or the error */
const CASES: Record<string, [string, unknown][]> = {
    'public fields of frozen objects': [
        ['let o=Object.freeze({x:1});class A{constructor(){return o}}class B extends A{x=2}try{new B()}catch(e){}return [o.x,Object.isFrozen(o),Object.getOwnPropertyDescriptor(o,"x").configurable]', [1, true, false]],
        ['class A{constructor(){return Object.freeze({x:1})}}class B extends A{x=2}return new B().x', 'throws TypeError'],
        ['class A{constructor(){return Object.seal({x:1})}}class B extends A{x=2}return new B().x', 'throws TypeError'],
        ['class A{constructor(){return Object.defineProperty({},"x",{value:1})}}class B extends A{x=2}return new B().x', 'throws TypeError'],
        ['class A{constructor(){return Object.preventExtensions(new Map())}}class B extends A{x=2}return new B().x', 'throws TypeError'],
        ['class A{constructor(){return Object.preventExtensions(function(){})}}class B extends A{x=2}return new B().x', 'throws TypeError'],
        ['const p = Object.freeze([]); class B { constructor() { return p } } class D extends B { push = 1 } try { new D() } catch (e) { return [e.name, typeof p.push, Object.keys(p)] }', ['TypeError', 'function', []]],
        [`const p = Object.freeze(function () {}); class B { constructor() { return p } } class D extends B { q = 1 } try { new D() } catch (e) { return [e.name, 'q' in p] }`, ['TypeError', false]],
    ],
    'fields of arrays': [
        ['class B extends Array{0=9}const b=new B;return [b[0],b.length,Object.keys(b)]', [9, 1, ['0']]],
        ['class A{constructor(){return []}}class B extends A{0=2}let o=new B();return [o[0],o.length]', [2, 1]],
        ['class A{constructor(){return Object.preventExtensions([1])}}class B extends A{0=2}let o=new B();return [o[0],o.length]', [2, 1]],
        ['class B extends Array{length=1}return new B().length', 'throws TypeError'],
        ['class B { constructor() { return [] } } class D extends B { 0 = 1; 1 = 2; x = 3 } const d = new D(); return [d.length, d.x, Object.keys(d)]', [2, 3, ['0', '1', 'x']]],
    ],
    'fields of typed arrays': [
        ['class B extends Uint8Array{0=9}const b=new B(1);return [b[0],b.length,Object.keys(b)]', [9, 1, ['0']]],
        ['class B extends Uint8Array{0=9}return new B(0).length', 'throws TypeError'],
        ['class A{constructor(){return new Uint8Array(1)}}class B extends A{0=2}let o=new B();return [o[0],o.length]', [2, 1]],
        ['class A{constructor(){return new Uint8Array(0)}}class B extends A{0=2}let o=new B();return [o[0],o.length]', 'throws TypeError'],
    ],
    'fields of proxies': [
        ['class A{constructor(){return new Proxy({},{})}}class B extends A{x=2}Object.defineProperty=()=>{throw new RangeError()};return new B().x', 2],
        ['class A{constructor(){return new Proxy({},{})}}class B extends A{x=2}Object.defineProperty=undefined;return new B().x', 2],
    ],
    'the name of a function in a private field': [
        ['let g=({["[#x]"](){}})["[#x]"];Object.freeze(g);class C{#x=g}new C();return g.name', '[#x]'],
        [`let f=({[Symbol('#foo')](){}});let g=f[Object.getOwnPropertySymbols(f)[0]];class A{#x=g}new A;return g.name`, '[#foo]'],
        ['let g=({["[#x]"](){}})["[#x]"];class C{#x=g}new C();return g.name', '[#x]'],
    ],
    'the name of an anonymous class while it is made': [
        ['class C{x=class{static y=this.name}}let v=new C().x;return [v.name,v.y]', ['x', 'x']],
        ['class A{[Symbol("abc")]=class{}}let a=new A;return a[Object.getOwnPropertySymbols(a)[0]].name', '[abc]'],
        ['let s=Symbol("abc");class C{[s]=class {}}return new C()[s].name', '[abc]'],
        ['class C{x=class{}}return new C().x.name', 'x'],
        ['class C{static x=class{}}return C.x.name', 'x'],
        ['class C{#x=class{};m(){return this.#x.name}}return new C().m()', '#x'],
        ['let s=Symbol("z");let o={[s]:class{static y=this.name}};return [o[s].name,o[s].y]', ['[z]', '[z]']],
        ['const o = { y: (0, class {}), z: class {} }; return [o.y.name, o.z.name]', ['', 'z']],
        [`class A { static name = 'q'; static length = 5 } return [A.name, A.length]`, ['q', 5]],
    ],
    'a class that extends undefined': [
        ['class C extends undefined {} return 1', 'throws TypeError'],
        ['class X extends null {} return [Object.getPrototypeOf(X.prototype), Object.getPrototypeOf(X) === Function.prototype]', [null, true]],
        ['const e = undefined; class X extends e { constructor() { super() } }', 'throws TypeError'],
    ],
    'lookups in long prototype chains': [
        ['let p={x:1},o=p;for(let i=0;i<65;i++)o=Object.create(o);return [typeof o.x,"x" in o,Reflect.has(o,"x")]', ['number', true, true]],
        ['let o=Object.defineProperty({},"x",{value:1});for(let i=0;i<65;i++)o=Object.create(o);o.x=2;return Object.hasOwn(o,"x")', false],
        ['let p={x:1};for(let i=0;i<65;i++)p=Object.create(p);let a=[];for(let k in p)a.push(k);return a', ['x']],
        ['let v; const o = chain({ set a(x) { v = x } }); o.a = 5; return v', 5],
        ['return chain({ m() { return 7 } }).m()', 7],
        ['const o = chain({ q: 3 }); with (o) { return q }', 3],
        ['return +chain({ valueOf() { return 9 } })', 9],
        ['return [...chain({ *[Symbol.iterator]() { yield 1; yield 2 } })]', [1, 2]],
        ['let C = class { m() { return 1 } }; for (let i = 0; i < 100; i++) C = class extends C {}; return new C().m()', 1],
        ['let C = Map; for (let i = 0; i < 100; i++) C = class extends C {}; const m = new C([[1, 2]]); return [m.get(1), m instanceof Map]', [2, true]],
    ],
    'changes of long prototype chains': [
        ['let p={};for(let i=0;i<260;i++)p=Object.create(p);return Reflect.setPrototypeOf({},p)', true],
        ['let p={};for(let i=0;i<260;i++)p=Object.create(p);let a={};Object.setPrototypeOf(a,p);return Object.getPrototypeOf(a)===p', true],
    ],
    'inherited elements of typed arrays': [
        ['let o=Object.create(new Uint8Array([2]));return [o[0],0 in o,Reflect.has(o,"0")]', [2, true, true]],
        ['let t=new Uint8Array(0);Object.setPrototypeOf(t,{0:1});return 0 in Object.create(t)', false],
        ['let t=new Uint8Array([3]);Object.setPrototypeOf(t,{["1"]:10});let b=Object.create(t);return [b["1"],"1" in b,Reflect.has(b,"1"),Reflect.get(b,"1")]', [undefined, false, false, undefined]],
        ['let t=new Uint8Array([3]);Object.setPrototypeOf(t,{["-1"]:10});let b=Object.create(t);return [b["-1"],"-1" in b,Reflect.has(b,"-1"),Reflect.get(b,"-1")]', [undefined, false, false, undefined]],
        ['let t=new Uint8Array([3]);Object.setPrototypeOf(t,{["-0"]:10});let b=Object.create(t);return [b["-0"],"-0" in b,Reflect.has(b,"-0"),Reflect.get(b,"-0")]', [undefined, false, false, undefined]],
        ['let t=new Uint8Array([3]);Object.setPrototypeOf(t,{["NaN"]:10});let b=Object.create(t);return [b["NaN"],"NaN" in b,Reflect.has(b,"NaN"),Reflect.get(b,"NaN")]', [undefined, false, false, undefined]],
        ['let t=new Uint8Array([3]);Object.setPrototypeOf(t,{["Infinity"]:10});let b=Object.create(t);return [b["Infinity"],"Infinity" in b,Reflect.has(b,"Infinity"),Reflect.get(b,"Infinity")]', [undefined, false, false, undefined]],
        ['let t=new Uint8Array([3]);Object.setPrototypeOf(t,{["1.1"]:10});let b=Object.create(t);return [b["1.1"],"1.1" in b,Reflect.has(b,"1.1"),Reflect.get(b,"1.1")]', [undefined, false, false, undefined]],
        ['return Object.setPrototypeOf([], new Proxy({}, { get() { return 1 } }))[0]', 1],
        ['const a = Object.setPrototypeOf([], new Uint8Array([7])); return [a[0], 0 in a, 1 in a]', [7, true, false]],
    ],
    'for-in over a primitive': [
        ['Object.prototype.foo=1;let a=[];for(let k in "ab")a.push(k);return a', ['0', '1', 'foo']],
        ['Object.prototype.foo=1;let a=[];for(let k in true)a.push(k);return a', ['foo']],
        ['Object.prototype.foo=1;let a=[];for(let k in 12)a.push(k);return a', ['foo']],
        ['Object.prototype.foo=1;let a=[];for(let k in 1n)a.push(k);return a', ['foo']],
        ['Object.prototype.foo=1;let a=[];for(let k in Symbol())a.push(k);return a', ['foo']],
    ],
    'with on a primitive': [
        ['with("a"){return toUpperCase()}', 'A'],
        ['with(1){return toFixed(1)}', '1.0'],
        ['Object.getPrototypeOf(Object("ab")).extra=123;with("ab"){return typeof extra}', 'number'],
        ['Object.getPrototypeOf(Object(true)).extra=123;with(true){return typeof extra}', 'number'],
        ['Object.getPrototypeOf(Object(42)).extra=123;with(42){return typeof extra}', 'number'],
        ['Object.getPrototypeOf(Object(1n)).extra=123;with(1n){return typeof extra}', 'number'],
        ['Object.getPrototypeOf(Object(Symbol())).extra=123;with(Symbol()){return typeof extra}', 'number'],
    ],
    'delete in a with block': [
        ['let o=new Proxy({x:1},{deleteProperty(){return false}});with(o){return delete x}', false],
        [`let log=[],o={x(){return 1}},p=new Proxy(o,{has(t,k){if(k==='x')log.push('has');return k in t},get(t,k){log.push(String(k));return t[k]},deleteProperty(t,k){log.push('del');return delete t[k]}});with(p){delete x}return [log,'x' in o]`, [['has', 'Symbol(Symbol.unscopables)', 'del'], false]],
        ['let x=1,o={x:2,get [Symbol.unscopables](){return {x:true}}};with(o){delete x}return [x,o.x]', [1, 2]],
        ['let o={x:2,get [Symbol.unscopables](){throw new RangeError()}};with(o){return delete x}', 'throws RangeError'],
        [`const o = { x: 1 }; with (o) { delete x } return 'x' in o`, false],
        ['var x = 1; with ({}) { return [delete x, typeof x] }', [false, 'number']],
    ],
    '++ and -- in a with block': [
        ['let n=0,o={x:1},p=new Proxy(o,{has(t,k){if(k==="x"&&++n===3)throw new RangeError();return k in t}});with(p){x++}return o.x', 'throws RangeError'],
        [`let log=[],o={x(){return 1}},p=new Proxy(o,{has(t,k){if(k==='x')log.push('has');return k in t},get(t,k){log.push(String(k));return t[k]},deleteProperty(t,k){log.push('del');return delete t[k]}});with(p){x++}return [log,'x' in o]`, [['has', 'Symbol(Symbol.unscopables)', 'has', 'x', 'has'], true]],
        ['let n=0,o={x:1},p=new Proxy(o,{has(t,k){if(k==="x")n++;return k in t}});with(p){x++}return [o.x,n]', [2, 3]],
        ['let n=0,o={x:1},p=new Proxy(o,{has(t,k){if(k==="x")n++;return k in t}});with(p){++x}return [o.x,n]', [2, 3]],
        ['let n=0,o={x:1},p=new Proxy(o,{has(t,k){if(k==="x")n++;return k in t}});with(p){--x}return [o.x,n]', [0, 3]],
        ['let n=0,o={x:1},p=new Proxy(o,{has(t,k){if(k==="x")n++;return k in t}});with(p){x--}return [o.x,n]', [0, 3]],
        ['const o = { x: 1 }; with (o) { x += 1; x++; ++x; x -= 1 } return o.x', 3],
    ],
    'an array iterator whose element or length throws': [
        ['let a=[1,2];Object.defineProperty(a,0,{get(){throw 0}});let i=a.values();try{i.next()}catch{}return i.next().done', false],
        ['let a=[0,1],inner,i=a.values();Object.defineProperty(a,0,{get(){inner=i.next();return 0}});i.next();return [inner.done,inner.value,i.next().done]', [false, 1, true]],
        ['let a={get length(){delete this.length;this.length=1;throw 0},0:42},i=Array.prototype.values.call(a);try{i.next()}catch{}return i.next().value', 42],
        ['const i = [1, 2, 3].values(); i.next(); return [...i]', [2, 3]],
    ],
    'a BigInt as the length of an array-like object': [
        ['let i=Array.prototype.values.call({length:1n});return i.next().done', 'throws TypeError'],
        ['let p=new Proxy([42],{get(t,k){return k==="length"?1n:t[k]}});return Uint8Array.from(p)[0]', 'throws TypeError'],
        ['let p=new Proxy([42],{get(t,k){return k==="length"?1n:t[k]}});return new Uint8Array(p)[0]', 'throws TypeError'],
    ],
    'Array.fromAsync opens the iterator first': [
        ['let log=[];Array.fromAsync.call(function(){log.push(1)},{[Symbol.iterator](){throw 0}}).catch(()=>{});return log', []],
        [`let log=[];function C(){log.push('ctor')}Array.fromAsync.call(C,{[Symbol.iterator](){log.push('iter');return {next(){return {done:true}}}}});return log`, ['iter', 'ctor']],
        [`let log=[];function C(){log.push('ctor')}Array.fromAsync.call(C,{[Symbol.asyncIterator](){log.push('iter');return {next(){return {done:true}}}}});return log`, ['iter', 'ctor']],
    ],
    'Set.prototype.difference with a `has` that changes the set': [
        ['let s=new Set([1,2]);return [...s.difference({size:2,keys(){},has(){s.delete(2);return true}})]', []],
    ],
    'Promise.try': [
        ['let p=Promise.resolve(0);return Promise.try(()=>p)===p', true],
        ['let log=[];class C extends Promise{constructor(f){log.push("ctor");super(f)}} C.try(()=>log.push("cb"));return log', ['cb', 'ctor']],
        ['function C(f){f(()=>{throw new RangeError()},()=>{})}Promise.try.call(C,()=>1);return 1', 'throws RangeError'],
    ],
    'JSON.stringify with a revoked proxy as the replacer': [
        ['let {proxy,revoke}=Proxy.revocable(()=>{},{});revoke();let o=new Number();o.valueOf=()=>{throw new RangeError()};return JSON.stringify(1,proxy,o)', 'throws RangeError'],
        ['let {proxy,revoke}=Proxy.revocable(()=>{},{});revoke();let n=0;try{JSON.stringify({toJSON(){n++;return 1}},proxy)}catch(e){return [n,e.name]}', [1, 'TypeError']],
    ],
    'parseInt rounds once': [
        ['return parseInt("90071992547409930")-Number("90071992547409930")', 0],
        [`return [parseInt('1'.repeat(1100), 2), parseInt('0x' + 'f'.repeat(20)), parseInt('z', 36), parseInt('12px')]`, [Infinity, 1.2089258196146292e+24, 35, 12]],
    ],
    'small numbers in another radix': [
        ['return (2**-21).toString(2)', '0.000000000000000000001'],
        ['return [(0.1).toString(2), (1 / 3).toString(3), (-255.5).toString(36), (2 ** 70).toString(3)]', ['0.0001100110011001100110011001100110011001100110011001101', '0.1', '-73.i', '101210022122111122111122201121110200000000000']],
    ],
    'surrogates without their other half': [
        ['return "\\ud800".repeat(2).charCodeAt(0)', 55296],
        ['return "\\ud800".toLowerCase().charCodeAt(0)', 55296],
        ['return "\\ud800".toUpperCase().charCodeAt(0)', 55296],
        ['return "\\ud800".normalize().charCodeAt(0)', 55296],
        ['return String(Symbol("\\ud800")).charCodeAt(7)', 55296],
        ['const k = \'\\ud800\', f = { [k]() {} }[k]; return [f.name === k, f.bind().name === \'bound \' + k, String(Symbol(k)) === `Symbol(${k})`]', [true, true, true]],
    ],
    'long padding': [
        ['return ["a".padStart(1000001).length,"a".padEnd(1000001).length]', [1000001, 1000001]],
        [`return 'x'.padStart(2 ** 31)`, 'throws RangeError'],
    ],
    'the years 0 to 99 as fractions': [
        ['let d=new Date(0);d.setUTCFullYear(-0.5);return d.getUTCFullYear()', 0],
    ],
    'offsets with too many minutes': [
        ['return Number.isNaN(Date.parse("2000-01-01T00:00+00:60"))', true],
        [`return Date.parse('2020-01-01T00:00+1:00')`, NaN],
        [`return Date.parse('2020-01-01T00:00+01:30')`, 1577831400000],
    ],
    'Float16Array': [
        ['return typeof Float16Array', 'function'],
        ['return Array.from(new Float16Array([1.5, 65504, 1e9, 2 ** -24, 0.1, NaN]))', [1.5, 65504, Infinity, 5.960464477539063e-8, 0.0999755859375, NaN]],
        ['return [new Float16Array([3, 1, NaN, -2]).sort().join(), new Float16Array([1, 2]).indexOf(2), new Uint8Array(new Float16Array([3.7]))[0], Object.prototype.toString.call(new Float16Array(1))]', ['-2,1,3,NaN', 1, 3, '[object Float16Array]']],
    ],
    'SharedArrayBuffer[Symbol.species]': [
        ['class B extends SharedArrayBuffer{}return new B(4).slice(0,1) instanceof B', true],
        ['return SharedArrayBuffer[Symbol.species]===SharedArrayBuffer', true],
    ],
    'the new iterator methods': [
        ['return typeof Iterator.prototype.chunks', 'function'],
        ['return typeof Iterator.prototype.includes', 'function'],
        ['return typeof Iterator.prototype.join', 'function'],
        ['return typeof Iterator.prototype.windows', 'function'],
        ['return [...[1, 2, 3, 4, 5].values().chunks(2)]', [[1, 2], [3, 4], [5]]],
        ['return [[1, 2, 3], [1]].map((a) => [...a.values().windows(2)])', [[[1, 2], [2, 3]], []]],
        [`return [[1, 2], [1]].map((a) => [...a.values().windows(2, 'allow-partial')])`, [[[1, 2]], [[1]]]],
        [`return [[1, null, 'a', undefined].values().join('-'), [NaN].values().includes(NaN), [1, 2].values().includes(1, 1)]`, ['1--a-', true, false]],
        ['let n = 0; const i = { next() { return { value: 1, done: false } }, return() { n++; return {} }, __proto__: Iterator.prototype }; try { i.chunks(0) } catch (e) { return [e.name, n] }', ['RangeError', 1]],
    ],
    'await and return read `then` at once': [
        [`let log=[];let x={get then(){log.push('get');return r=>r(4)}};(async()=>{await x})();log.push('tail');return log.slice()`, ['get', 'tail']],
        [`let log=[];let x={get then(){log.push('get');return r=>r(4)}};(async()=>{return x})();log.push('tail');return log.slice()`, ['get', 'tail']],
        [`let log=[];let x=new Proxy({},{get(t,k){log.push(k)}});(async()=>{await x})();log.push('tail');return log.slice()`, ['then', 'tail']],
        ['let log=[];let x={get then(){log.push("old")}};(async()=>{await x})();delete x.then;return log.slice()', ['old']],
        ['return (async()=>{let log=[];let p={get then(){log.push("get");return r=>{log.push("call");r(4)}}};let q=(async()=>{log.push(await p)})();log.push("tail");await q;return log})()', ['get', 'tail', 'call', 4]],
        [`const a = [], t = { get then() { a.push('then'); return (r) => { a.push('call'); r(1) } } }; const p = (async () => { await 0; a.push('a'); await t; a.push('c'); return t })().then(() => a.push('d')); a.push('b'); return p.then(() => a)`, ['b', 'a', 'then', 'call', 'c', 'then', 'call', 'd']],
        [`const a = [], t = { get then() { a.push('then'); return (r) => r(1) } }; const p = new Proxy({}, { async get() { a.push('a'); await t; a.push('c') } }).x; a.push('b'); return p.then(() => a)`, ['a', 'then', 'b', 'c']],
        [`const a = [], t = { get then() { a.push('then'); throw 5 } }; const p = (async () => { try { await t } catch (e) { a.push(e) } })(); a.push('b'); return p.then(() => a)`, ['then', 'b', 5]],
        [`const a = [], v = { get then() { a.push('then') } }; const p = (async () => { { await using x = { [Symbol.asyncDispose]() { a.push('dispose'); return v } } } a.push('c') })(); a.push('b'); return p.then(() => a)`, ['dispose', 'then', 'b', 'c']],
    ],
    'Array.fromAsync waits for the values of a sync iterator': [
        ['return (async()=>{let a=[];let it={ [Symbol.iterator](){return this},next(){a.push("next");return {done:false,value:1}}};let p=Array.fromAsync(it,()=>{a.push("map");throw 1}).catch(()=>{});Promise.resolve().then(()=>a.push("tick"));await p;return a})()', ['next', 'tick', 'map']],
    ],
}

const HELPERS = 'const chain = (o) => { for (let i = 0; i < 100; i++) o = Object.create(o); return o };'

function run(code: string) {
    const session = createSession({ limits: { timeMs: 10_000 } })
    try {
        return session.evaluateSync(`(() => { ${HELPERS} try { return (function () { ${code} })() } catch (e) { return "throws " + e.name } })()`)
    } finally {
        session.close()
    }
}

test.each(Object.entries(CASES))('%s', (_, cases) => {
    expect(cases.map(([code]) => [code, run(code)])).toEqual(cases)
})
