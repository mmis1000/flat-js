import { runInNewContext } from 'node:vm'
import { createSession, restoreSession, type NodeOptions, type Session } from '../embed/node'

jest.setTimeout(60_000)

const open: Session[] = []
function start(options?: NodeOptions): Session {
    const session = createSession(options)
    open.push(session)
    return session
}
afterEach(() => { for (const session of open.splice(0)) session.close() })

// Each one has the same result in Node
test.each([
    String.raw`(() => { const ta = new Uint8Array(2); Object.preventExtensions(ta); ta.foo = 1; return 'foo' in ta })()`,
    String.raw`(() => { 'use strict'; const ta = new Uint8Array(2); Object.preventExtensions(ta); try { ta.foo = 1 } catch (e) { return e.name } })()`,
    String.raw`(() => { 'use strict'; const a = Object.preventExtensions([1]); try { a.foo = 1 } catch (e) { return e.name } })()`,
    String.raw`(() => { 'use strict'; const a = Object.preventExtensions(/a/); try { a.foo = 1 } catch (e) { return e.name } })()`,
    String.raw`(() => { const log = []; const p = new Proxy({}, { set(t, k, v, r) { log.push(String(k)); return true } }); for (const o of [[], new Uint8Array(1), /a/, {}, () => {}, new Map]) { Object.setPrototypeOf(o, p); o.foo = 1; log.push(Object.hasOwn(o, 'foo')) } return log.join() })()`,
    String.raw`(() => { const log = []; const p = new Proxy({}, { set(t, k, v, r) { log.push(String(k)); return true } }); for (const o of [[], {}, () => {}]) { Object.setPrototypeOf(o, p); o[3] = 1; log.push(Object.hasOwn(o, 3)) } return log.join() })()`,
    String.raw`(() => { const o = []; Object.setPrototypeOf(o, new Uint8Array(2)); o[1] = 5; o[7] = 5; o['-0'] = 1; return JSON.stringify([o.length, Object.keys(o)]) })()`,
    String.raw`(() => { const o = Object.create(new Uint8Array(2)); o[1] = 5; o[7] = 5; o['-0'] = 1; o['1.5'] = 1; o.x = 1; return JSON.stringify(Object.keys(o)) })()`,
    String.raw`(() => { class A { set(v) { super.foo = v } } const a = Object.preventExtensions(new A); try { a.set(1) } catch (e) { return e.name + ('foo' in a) } })()`,
    String.raw`(() => { class A extends Array { set(k, v) { super[k] = v } } const a = new A; a.set(0, 5); a.set(3, 6); a.set('x', 1); const r = [a.length, a[0], a[3], a.x]; a.set('length', 1); return r.concat(a.length, a[3]).join() })()`,
    String.raw`(() => { class A extends RegExp { s(k, v) { super[k] = v } } const a = new A('a'); a.s('lastIndex', 3); Object.preventExtensions(a); try { a.s('x', 1) } catch (e) { return a.lastIndex + e.name } })()`,
    String.raw`(() => { const o = { s(v) { super.x = v }, get x() { return 1 } }; o.s(1); return o.x })()`,
    String.raw`(() => { 'use strict'; const o = { s(v) { super.x = v }, get x() { return 1 } }; try { o.s(1) } catch (e) { return e.name } })()`,
    String.raw`(() => { const o = { s(v) { super.x = v } }; Object.setPrototypeOf(o, Object.freeze({ x: 1 })); o.s(2); return Object.hasOwn(o, 'x') })()`,
    String.raw`(() => { let got; const o = { s(v) { super.x = v } }; Object.setPrototypeOf(o, { set x(v) { got = [this === o, v] } }); o.s(2); return String(got) })()`,
    String.raw`(() => { const o = { s(v) { super.x = v } }; Object.defineProperty(o, 'x', { value: 1, writable: true, enumerable: false }); o.s(2); return JSON.stringify(Object.getOwnPropertyDescriptor(o, 'x')) })()`,
    String.raw`(() => { let got; Object.defineProperty(Number.prototype, 'zz', { set(v) { 'use strict'; got = typeof this + v }, configurable: true }); (5).zz = 2; delete Number.prototype.zz; return got })()`,
    String.raw`(() => { 'use strict'; try { (5).q = 2 } catch (e) { return e.name } })()`,
    String.raw`(() => { 'use strict'; try { 'abc'[0] = 2 } catch (e) { return e.name } })()`,
    String.raw`(() => { 'use strict'; try { 'abc'.length = 2 } catch (e) { return e.name } })()`,
    String.raw`(() => { (5).q = 2; 'abc'[0] = 'x'; return 'ok' })()`,
    String.raw`(function (a, b) { arguments[0] = 9; b = 7; arguments.x = 1; return [a, arguments[1], arguments.x].join() })(1, 2)`,
    String.raw`(function (a) { Object.defineProperty(arguments, '0', { writable: false }); arguments[0] = 5; return [a, arguments[0]].join() })(1)`,
    String.raw`(() => { const a = [1, 2, 3]; Object.defineProperty(a, 1, { enumerable: false }); a[1] = 9; return JSON.stringify(Object.getOwnPropertyDescriptor(a, 1)) })()`,
    String.raw`(() => { const a = [1, 2, 3]; Object.defineProperty(a, 1, { writable: false }); a[1] = 9; return a[1] })()`,
    String.raw`(() => { 'use strict'; const a = Object.freeze([1]); try { a[0] = 2 } catch (e) { return e.name } })()`,
    String.raw`(() => { 'use strict'; const a = Object.defineProperty([1], 'length', { writable: false }); const r = []; for (const f of [() => { a[1] = 2 }, () => { a.length = 0 }, () => { a.length = 1 }]) try { f(); r.push('ok') } catch (e) { r.push(e.name) } return r.join() })()`,
    String.raw`(() => { const a = []; let got; Object.defineProperty(Array.prototype, 2, { set(v) { got = v }, configurable: true }); a[2] = 5; delete Array.prototype[2]; return [got, a.length].join() })()`,
    String.raw`(() => { Object.defineProperty(Object.prototype, 'ro', { value: 1, configurable: true }); const r = [[], {}, new Uint8Array(1), /a/, new Map, () => {}].map(o => { o.ro = 2; return Object.hasOwn(o, 'ro') }); delete Object.prototype.ro; return r.join() })()`,
    String.raw`(() => { let n = 0; Object.defineProperty(Object.prototype, 'st', { set(v) { n += v }, configurable: true }); [[], {}, new Uint8Array(1), /a/, new Map, () => {}, 5, 'a', true].forEach(o => { o.st = 1 }); delete Object.prototype.st; return n })()`,
    String.raw`(() => { const a = [1,2,3]; a.length = '2'; a.foo = 1; return JSON.stringify([a, a.foo]) })()`,
    String.raw`(() => { try { [].length = -1 } catch (e) { return e.name } })()`,
    String.raw`(() => { globalThis.gg = 1; gg = 2; return [gg, globalThis.gg].join() })()`,
    String.raw`(() => { const o = Object.create([1, 2]); o[0] = 5; o.length = 9; return JSON.stringify([Object.keys(o), o.length]) })()`,
    String.raw`(() => { const o = Object.create(new String('ab')); o[0] = 'x'; o[5] = 1; return Object.keys(o).join() })()`,
    String.raw`(() => { const s = new String('ab'); s[0] = 'x'; s[5] = 1; s.length = 9; return s[0] + Object.keys(s).join() + s.length })()`,
    String.raw`(() => { class A extends Array { s(v) { 'use strict'; super[0] = v } } const a = Object.freeze(new A); try { a.s(1) } catch (e) { return e.name + a.length } })()`,
])('property write %#', source => {
    // Values of the other realm have other prototypes
    expect(JSON.stringify(start().evaluateSync(source))).toBe(JSON.stringify(runInNewContext(source)))
})

// Programs may replace the array iterator, put setters on Array.prototype or fields on Object.prototype. The language
// has to use these where the specification says so, and the built-ins must not where it doesn't.
test.each([
    String.raw`(()=>{Array.prototype[Symbol.iterator]=()=>{throw Error('hit')};const a=(...r)=>r.length;try{return a(...[])}catch(e){return e.message}})()`,
    String.raw`(()=>{Array.prototype[Symbol.iterator]=()=>{throw Error('hit')};try{return Math.max(...[1,2])}catch(e){return e.message}})()`,
    String.raw`(()=>{Array.prototype[Symbol.iterator]=()=>{throw Error('hit')};try{return [...[1,2]].length}catch(e){return e.message}})()`,
    String.raw`(()=>{Array.prototype[Symbol.iterator]=()=>{throw Error('hit')};try{return new Date(...[1,2]).length}catch(e){return e.message}})()`,
    String.raw`(()=>{Object.defineProperty(Array.prototype,Symbol.iterator,{value(){throw Error('hit')},configurable:true});try{return Math.max(...[1,2])}catch(e){return e.message}})()`,
    String.raw`(()=>{let s='';const T=f=>{try{f();s+='-,'}catch(e){s+=e.message+','}};const P=Object.getPrototypeOf([][Symbol.iterator]());P.next=()=>{throw Error('hit')};T(()=>Math.max(...[1]));T(()=>[...[1]]);T(()=>{for(const x of [1]);});T(()=>{const [x]=[1]});T(()=>new Set([1]));T(()=>new Map([[1,1]]));T(()=>Array.from([1]));T(()=>[...(function*(){yield*[1]})()]);T(()=>new Uint8Array([1]));T(()=>Object.fromEntries([[1,1]]));T(()=>new WeakSet([{}]));return s})()`,
    String.raw`(()=>{let s='';const T=f=>{try{f();s+='-,'}catch(e){s+=e.message+','}};String.prototype[Symbol.iterator]=()=>{throw Error('hit')};T(()=>[..."ab"]);T(()=>Math.max(..."12"));T(()=>{for(const x of "a");});T(()=>{const [x]="a"});T(()=>Array.from("a"));T(()=>new Set("a"));T(()=>[...(function*(){yield*"a"})()]);return s})()`,
    String.raw`(()=>{let s='';const T=f=>{try{f();s+='-,'}catch(e){s+=e.message+','}};const P=Object.getPrototypeOf(""[Symbol.iterator]());P.next=()=>{throw Error('hit')};T(()=>[..."ab"]);T(()=>Math.max(..."12"));T(()=>{for(const x of "a");});T(()=>Array.from("a"));T(()=>new Set("a"));T(()=>[...(function*(){yield*"a"})()]);return s})()`,
    String.raw`(()=>{let s='';const T=f=>{try{f();s+='-,'}catch(e){s+=e.message+','}};const P=Object.getPrototypeOf(new Set().values()),Q=Object.getPrototypeOf(new Map().entries());P.next=Q.next=()=>{throw Error('hit')};T(()=>[...new Set([1])]);T(()=>{for(const x of new Map([[1,1]]));});T(()=>new Set(new Set([1])));T(()=>Array.from(new Set([1])));T(()=>new Map(new Map([[1,1]])));T(()=>[...(function*(){yield*new Set([1])})()]);return s})()`,
    String.raw`(()=>{let s='';for(let i=0;i<4;i++)Object.defineProperty(Array.prototype,i,{set(v){s+=i+':'+v+','},configurable:true});const a=[1,2];a.push(3);const b=[1,2];b.unshift(0);const c=[];c.push(7,8);return s+[a.length,b.length,c.length]+Object.keys(b)})()`,
    String.raw`(()=>{let s='';Object.defineProperty(Object.prototype,2,{set(v){s+=v+','},configurable:true});const a=[1,2];a.push(3);const b=[1,2,,4];b.reverse();const c=[1,2,,];c.fill(5);const d=[3,,,1];d.sort();const e=[1,2,3,4];delete e[2];e.copyWithin(2,0);const g=[1,2,3];delete g[2];g.splice(0,0,9);class X extends Array{};const x=new X(1,2);x.push(4);return s+x.length})()`,
    String.raw`(()=>{let s='';const T=f=>{try{f();s+='-,'}catch(e){s+=e.name+','}};Object.defineProperty(Array.prototype,'0',{value:1,writable:false,configurable:true});T(()=>[].push(1));T(()=>[].unshift(1));T(()=>[1].map(x=>x));T(()=>[1].with(0,2));T(()=>[1].toReversed());T(()=>[1].toSpliced(0,0,3));T(()=>[...[1]]);T(()=>{const [...q]=[1];return q});T(()=>{let q;[...q]=[1];return q});T(()=>Array.of(1));T(()=>JSON.parse('[1]'));T(()=>'a'.split(''));T(()=>/a/.exec('a'));T(()=>((...z)=>z)(1));T(()=>[1].concat([2]));T(()=>[1].sort());delete Array.prototype[0];T(()=>[].push(1));return s})()`,
    "(()=>{let s='';Object.defineProperty(Object.prototype,'0',{set(v){s+=v+','},configurable:true});let [...q]=[1];const {...z}={0:1};const o={};o[0]=5;const w=((...z)=>z)(1);const [,...t]=[1,2];(function(){return arguments})(1);String.raw`a${1}`;return s+Object.keys(z)+q[0]+t[0]})()",
    String.raw`(()=>{let n=0;const it={[Symbol.iterator](){let i=0;return{get next(){n++;return()=>({done:i>2,value:i++})}}}};const a=[...it],b=n;n=0;let s=0;for(const x of it)s+=x;const c=n;n=0;Math.max(...it);return [a,b,c,n,s]})()`,
    String.raw`(()=>{const it=new Proxy([1,2],{});const p={[Symbol.iterator](){let i=0;return new Proxy({},{get:(t,k)=>k==='next'?()=>({done:i>1,value:i++}):undefined})}};return [[...it],[...p],Math.max(...p)]})()`,
    String.raw`(()=>[[..."a\ud800b\u{1f600}"].map(x=>x.length+':'+x.charCodeAt(0)),[...new Map([[1,2]])],[...new Uint8Array([1,2])],[...[1,,3]]])()`,
    String.raw`(()=>{let s='';for(const v of [1,1.5,true,Symbol.iterator,null,undefined])try{[...v]}catch(e){s+=e.name+','}return s})()`,
    String.raw`(()=>{const a=[1,2];const r=[];for(const x of a){if(a.length<4)a.push(9);r[r.length]=x}const b=[1,2,3];const it=b[Symbol.iterator]();it.next();const c=[...it];return [r,c,[...it]]})()`,
    String.raw`(()=>{Object.defineProperty(Object.prototype,'value',{value:9,configurable:true});let t='';const o={get y(){return 3}};t+=typeof o.__lookupGetter__('y');const d=Object.getOwnPropertyDescriptor(new Uint8Array(1),'0');t+=Object.getPrototypeOf(d)===Object.prototype;t+=Reflect.get(new Proxy(o,{}),'y');t+=Object.isFrozen(Object.freeze(new Proxy({q:1},{})));delete Object.prototype.value;return t})()`,
    String.raw`(()=>{Object.defineProperty(Object.prototype,'enumerable',{value:false,configurable:true});const o=Object.freeze({a:1,b:2});const p=Object.seal(new Proxy({a:1},{}));const r=[Object.keys(o),Object.keys(p)];delete Object.prototype.enumerable;return r})()`,
    String.raw`(()=>{let s='';for(let i=0;i<3;i++)Object.defineProperty(Object.prototype,i,{set(v){s+='!'},configurable:true});JSON.stringify([1,{a:2}]);Object.entries({a:1});new Uint8Array([1,2]).filter(x=>x);[1,2].values().map(x=>x).toArray();Object.values({a:1});"a-b".split("-");/a/d.exec("a");"ab".match(/./g);Object.groupBy([1],x=>x);[1,[2]].flat();[1].concat(2);Array.from({length:2});return s})()`,
    String.raw`(()=>{const M=Object.getPrototypeOf(new Map().keys()),N=Object.getPrototypeOf(new Set().keys());N.next=M.next;try{return [...new Set([1])]}catch(e){return e.name}})()`,
    String.raw`(async () => { const { reject, promise } = Promise.withResolvers(); reject(1); const all = Promise.any([promise]); Array.prototype[Symbol.iterator] = () => { throw Error('hit') }; try { await all } catch (e) { return [e.name, e instanceof AggregateError, e.errors, e.message] } })()`,
    // Steps without a call of a script function must not nest
    `(() => { Object.defineProperty(Array.prototype, 5, { get: () => 'p', configurable: true }); const a = [...Array(200000)]; return [a.length, a[4], a[5]] })()`,
    `(() => { let i = 0; const p = { [Symbol.iterator]: () => ({ next: () => new Proxy({ done: i > 2, value: i++ }, {}) }) }; return [[...p], [...{ [Symbol.iterator]: () => ({ next: () => new Proxy({}, { get: (t, k) => k === 'done' ? i++ > 6 : 'v' }) }) }]] })()`,
    String.raw`(() => { Object.defineProperty(Array.prototype, 1, { get: () => 'p', configurable: true }); const r=[]; for (const x of [0,,2]) r[r.length]=x; function* g(){ yield* [0,,2] } const it=g(); return [r[1], it.next().value, it.next().value, it.next().value] })()`,
    String.raw`(() => { const a=[0]; Object.defineProperty(a, 1, { get: () => 'q' }); return [[...a], Math.max(...[1]), new Set(a).size, [...a.entries()][1], [...new Proxy([1,2],{get:(t,k,r)=>Reflect.get(t,k,r)})]] })()`,
    String.raw`(() => { let n = 0; try { return [...{ [Symbol.iterator]: () => ({ next: () => { if (n++ > 5) throw Error('endless'); return 1 } }) }] } catch (e) { return e.name } })()`,
    String.raw`(() => { const log = []; const p = new Proxy([1, 2], { get(t, k, r) { log.push(typeof t + String(k) + (r === p)); return t[k] } }); return [[...p], Math.max(...p), log] })()`,
    String.raw`(()=>{let s='';for(let i=0;i<8;i++)Object.defineProperty(Object.prototype,i,{get(){s+='get'+i+';';return 50},set(){s+='set'+i+';'},configurable:true});const r=[];const T=f=>{const d=new Date(0);let v;try{v=f(d)}catch(e){v=e.name}s+=v+'|'};T(d=>d.setFullYear());T(d=>d.setUTCFullYear(50));T(d=>d.setUTCFullYear(50,1));T(d=>d.setUTCHours());T(d=>d.setUTCHours(1,2));T(d=>d.setMilliseconds());T(d=>d.setUTCDate(3));T(d=>d.setUTCMonth());T(d=>{d.setTime(NaN);return d.setUTCFullYear(2000)});T(d=>{d.setTime(NaN);return d.setUTCHours(1)});return s})()`,
    String.raw`(()=>{const P=Object.getPrototypeOf([].values()),o=P.next;let n='';Object.defineProperty(P,'next',{configurable:true,get(){n+=this===P?'P':'i';return o}});new Uint8Array([1,2]);n+=';';Uint8Array.from([1,2]);return n})()`,
    String.raw`(()=>{const r=/a/;r[Symbol.match]=undefined;return ['a'.match(r),'a'.match(/a/)]})()`,
    String.raw`(()=>{const r=/a/;r[Symbol.search]=undefined;return 'a'.search(r)})()`,
    String.raw`(()=>{const r=/a/g;r[Symbol.matchAll]=undefined;return [...'a'.matchAll(r)].length})()`,
    String.raw`(()=>{let n=0;const e=RegExp.prototype.exec;const r=/b/;Object.defineProperty(r,'exec',{value:e});RegExp.prototype.exec=function(s){n++;return e.call(this,s)};return [r[Symbol.split]('abc'),n]})()`,
    String.raw`(()=>{let n='';const e=RegExp.prototype.exec;const r=/a/;Object.defineProperty(r,'exec',{get(){n+='x';return e}});'aa'.replace(r,'b');n+=';';const g=/a/g;Object.defineProperty(g,'exec',{get(){n+='x';return e}});'aaa'.match(g);n+=';';'aaa'.replace(g,'b');n+=';';g.test('aaa');n+=';';'a'.search(g);return n})()`,
    String.raw`(()=>{const log=[];const o={flags:'',exec(){log.push('exec');return null},get lastIndex(){log.push('li');return 0},set lastIndex(v){log.push('sli')}};RegExp.prototype[Symbol.replace].call(o,'a','b');return log})()`,
    String.raw`(()=>{const log=[];const N=new Proxy(function(){},{get(t,k){log.push('p:'+String(k));return t[k]}});Reflect.construct(function(){},{get length(){log.push('len');return 0}},N);return log})()`,
    String.raw`(()=>{const log=[];const p=new Proxy([3,,1],{has(t,k){log.push('h'+String(k));return k in t},deleteProperty(t,k){log.push('d'+String(k));return delete t[k]}});Array.prototype.sort.call(p);return log})()`,
    String.raw`(()=>{Object.defineProperty(Object.prototype,'service',{configurable:true,value:'NumberFormat'});try{return new Intl.NumberFormat('en').format(1)}finally{delete Object.prototype.service}})()`,
    String.raw`(()=>{const s=Symbol.hasInstance;function F(){};Object.defineProperty(F,s,{value:()=>true});const B=F.bind();return 1 instanceof B})()`,
    String.raw`(()=>{let r=[];const d=new Date(0);try{d[Symbol.toPrimitive]({toString(){r.push('ts');return 'x'}})}catch(e){r.push(e.name)}return r})()`,
    String.raw`(()=>{try{return new Intl.RelativeTimeFormat('en').format(1,'')}catch(e){return e.name}})()`,
    String.raw`(()=>{let hit=0;Object.defineProperty(String.prototype,'-1',{configurable:true,get(){hit++;return 's'}});try{new Intl.RelativeTimeFormat('en').format(1,'')}catch(e){}return hit})()`,
    String.raw`(()=>{const N=Intl.NumberFormat;const o=Object.create(N.prototype);N.call(o);delete Intl.NumberFormat;try{return N.prototype.resolvedOptions.call(o).locale.length>0}catch(e){return e.name}})()`,
    String.raw`(()=>{let hit=0;Object.defineProperty(Array.prototype,0,{configurable:true,get(){hit++;return ()=>{}}});let r;try{Reflect.construct(Promise,[],new Proxy(function(){},{}));r='ok'}catch(e){r=e.name}delete Array.prototype[0];return [r,hit]})()`,
    String.raw`(()=>{const log=[];const list=new Proxy(['a','a','b'],{get(t,k){log.push(String(k));return t[k]}});try{Object.keys(new Proxy({},{ownKeys:()=>list}))}catch(e){log.push(e.name)}try{Reflect.ownKeys(new Proxy({},{ownKeys:()=>({length:1n})}))}catch(e){log.push(e.name)}return log})()`,
    String.raw`(()=>{const r=/(b)/g;return ['abcb'.replace(r,'x'),'abcb'.match(r),'abcb'.split(/b/),'abc'.search(/c/),'abc'.search('c'),'a.c'.match('.').index,'aab'.match().index,'x'.search(undefined),[...'a1b2'.matchAll(/\d/g)].length,[...'a1b2'.matchAll('[a-z]')].length]})()`,
    String.raw`(()=>{class R extends RegExp{exec(s){return super.exec(s)}}return ['abcb'.replace(new R('b','g'),'x'),'abcb'.split(new R('b'))]})()`,
    String.raw`(()=>{class R extends RegExp{};return ['abcb'.replace(new R('b','g'),'x'),'abcb'.split(new R('b')),'abcb'.match(new R('b','g'))]})()`,
    String.raw`(()=>{class A{};const B=A.bind(),C=B.bind();return [new A instanceof B,new A instanceof C,({}) instanceof C,1 instanceof C]})()`,
    String.raw`[[3,1,,2].sort(),[undefined,3,,1].sort().length,Array.prototype.sort.call({length:3,0:'b',2:'a'})]`,
    String.raw`(()=>{try{Reflect.construct(function(){},[],()=>1)}catch(e){return e.name}})()`,
    String.raw`(()=>{try{Reflect.construct(()=>1,[])}catch(e){return e.name}})()`,
])('replaced iterators and setters: %s', async (source) => {
    expect(JSON.stringify(await start().evaluate(source))).toBe(JSON.stringify(await runInNewContext(source)))
})

test.each([
    '[Int8Array,Uint8Array,Uint8ClampedArray,Int16Array,Uint16Array,Int32Array,Uint32Array,Float32Array,Float64Array].map(C=>new C([3,-1,70000,0,2.5,-3e9,1]).sort().join())',
    '[BigInt64Array,BigUint64Array].map(C=>new C([3n,-1n,0n,1n<<40n,-(1n<<62n)]).sort().join())',
    '[...new Float64Array([NaN,1,0,-0,-Infinity,NaN,Infinity,-0,-1]).sort()].map(x=>Object.is(x,-0)?"-0":String(x))',
    '(()=>{const b=new ArrayBuffer(6),all=new Uint8Array(b);all.set([9,5,4,3,2,1]);new Uint8Array(b,1,3).sort();return [...all]})()',
    '(()=>{const a=new Uint8Array([3,1,2]),b=a.toSorted();return [a.join(),b.join()]})()',
    '[10,9,1,"1",true,null,undefined,-1,1.5,1e21,"","b","\\xe9","\\u{1f600}","\\uff5e","a"].sort()',
    '["1",1,"1",1].sort().map(x=>typeof x)',
    '[10n,9n,"1",2].sort().map(String)',
    '(()=>{const log=[];const o=n=>({toString(){log.push(n);return n}});return [[o("b"),"a"].sort().map(String).join(),log.length>0]})()',
    '(()=>{try{[1,Symbol()].sort()}catch(e){return e.name}})()',
    // Halfway between two shortest forms
    '[-787.14288330078125,201.142852783203125,938.2857055664063,2**-24+1,5e-324,0.1+0.2].map(x=>[String(x),x.toExponential(),JSON.stringify(x)])',
])('sorting and number text: %s', (source) => {
    expect(JSON.stringify(start().evaluateSync(source))).toBe(JSON.stringify(runInNewContext(source)))
})

test.each([
    String.raw`['$2:$1','$$','$&$&',"$'",'$`+'\x60'+String.raw`','$0','$00','$01','$3','$12','$','x$','$<n>','é$1','一$2'].map(r=>'a=1; é=2; bc=34'.replace(/(\w+)=(\d+)/g,r))`,
    String.raw`['$<k>','$<z>','$<>','$<k','$<k>$<'].map(r=>'xaby'.replace(/(?:(?<k>a)|(?<k>b))/g,r))`,
    String.raw`['$1$2','$10','$11','$011'].map(r=>'abcdefghijk'.replace(/(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)/,r))`,
    String.raw`['[$1]','[$&]'].map(r=>['ac'.replace(/(b)?/g,r),'\u{1f600}'.replace(/(?:)/gu,r),'aab'.replace(/(a)/gy,r),'aab'.replaceAll(/(a)/g,r)])`,
    String.raw`(()=>{'xay'.replace(/(a)/g,'$1$1');return [RegExp.$1,RegExp.leftContext]})()`,
    String.raw`(()=>{const r=/(a)/g;r.exec=()=>null;return 'a'.replace(r,'$1$1')})()`,
    String.raw`(()=>{Object.defineProperty(Object.prototype,'z',{get(){return 'hit'},configurable:true});return 'a'.replace(/(?<k>a)/,'$<z>')})()`,
    '(()=>{try{return "x".repeat(1e3).replace(/x/g,"$&"+"y".repeat(1e6)).length}catch(e){return e.name}})()',
])('replacements with $: %s', (source) => {
    expect(JSON.stringify(start().evaluateSync(source))).toBe(JSON.stringify(runInNewContext(source)))
})

// The native versions of these methods have to notice when a program can tell the difference
test.each([
    // Species and constructors
    '(()=>{class A extends Array{};const a=A.from([3,1,2]);return [a.slice(1),a.concat([1]),a.splice(0,1),a.flat(),a.toReversed(),a.with(0,1)].map(x=>x.constructor.name+x)})()',
    '(()=>{const a=[1,2];a.constructor={[Symbol.species]:function(n){this.n=n}};return [a.slice(),a.splice(0,1),a.concat(3),a.flat()].map(x=>[x.n,Array.isArray(x)])})()',
    '(()=>{const log=[];Object.defineProperty(Array,Symbol.species,{get(){log.push("s");return this}});return [[1].slice(),[1].concat(2),[[1]].flat(),[1].splice(0),log]})()',
    '(()=>{Array.prototype.constructor=undefined;return [[1].slice(),[1].concat(2)]})()',
    '(()=>{function C(...a){this.a=a};return [Array.from.call(C,[1,2]).a,Array.from.call(Object,[1])[0]]})()',
    // Elements on the prototypes, holes and descriptors
    '(()=>{Array.prototype[1]="p";const a=[1,,3];return [a.slice(),a.concat([4,,6]),a.includes("p"),a.lastIndexOf("p"),a.at(1),a.toReversed(),a.with(0,0),a.flat(),a.splice(0,2),JSON.stringify([1,,3])]})()',
    '(()=>{const log=[];Object.defineProperty(Array.prototype,3,{set(v){log.push(v)},configurable:true});const a=[1,2,3];a.splice(1,0,9);const b=new Array(5).fill(7);return [log,a.length,b.length]})()',
    '[new Array(3).fill(0),[1,,3].slice(),[1,,3].toSpliced(1,0,5),[1,,3].splice(1,1),0 in [,1].concat([,2]),[,[,1]].flat(),[,1].copyWithin(1,0)].map(a=>[a.length,Object.keys(a)])',
    '(()=>{"use strict";const f=Object.freeze([1,2,3]);const t=g=>{try{return g()}catch(e){return e.name}};return [f.slice(),f.concat(4),f.includes(2),t(()=>f.fill(0)),t(()=>f.splice(0,1)),t(()=>f.copyWithin(0,1)),f]})()',
    '[Object.keys(Object.freeze([7,8])),Object.values(Object.freeze([7,8])),Object.entries(Object.seal([7])),Object.getOwnPropertyNames(Object.freeze([7,8]))]',
    '[new Uint8Array([5,6]),Object.assign(new Float64Array([1]),{x:1})].map(o=>[Object.keys(o),Object.values(o),Object.entries(o),Object.getOwnPropertyNames(o),JSON.stringify(o)])',
    // Arguments that need a conversion, or that change the array
    '(()=>{const a=[1,2,3,4];return [a.slice({valueOf(){a.length=2;return 0}}),a.fill(9,"1"),a.at("1"),a.includes(9,true),a.with("0",5)]})()',
    '(()=>{try{return [1].slice(1n)}catch(e){return e.name}})()',
    '[[1,2,3].slice(2**32),[1,2,3].slice(-(2**32)-1),[1,2].includes(1,2**32),[1,2,3].splice(-Infinity,Infinity),[1,2,3].toSpliced(),[1,2,3].splice(),[1,2,3].splice(undefined)]',
    // Spreadable, arrays in proxies, arrays in themselves
    '(()=>{const o={length:2,0:"a",1:"b",[Symbol.isConcatSpreadable]:true},n=[1];n[Symbol.isConcatSpreadable]=false;return [[0].concat(o),[0].concat(n).length,[0].concat(new Proxy([1,2],{}))]})()',
    '(()=>{Array.prototype[Symbol.isConcatSpreadable]=false;return [1].concat([2]).length})()',
    '(()=>{const a=[1];a.push(a);try{return a.flat(Infinity)}catch(e){return e.name}})()',
    '[[1,[2,[3,[4]]]].flat(2),[1,[2]].flat(0),[1,[2]].flat(NaN),[[new Proxy([1,2],{})]].flat(2),[[],[[]]].flat()]',
    // Sets
    '(()=>{const log=[],has=Set.prototype.has;Set.prototype.has=function(x){log.push(x);return has.call(this,x)};return [[...new Set([1,2]).intersection(new Set([2,3,4]))],log]})()',
    '(()=>{const s=new Set([1,2]);Object.defineProperty(s,"size",{value:0});return [[...new Set([2,3]).union(s)],[...new Set([2,3]).difference(s)]]})()',
    '(()=>{class S extends Set{};const u=new S([1]).union(new S([2]));return [u.constructor===Set,[...u]]})()',
    '(()=>{const a=new Set([NaN,-0,"a"+"b",1.0]),b=new Set([1,"ab",0,NaN,2]);return [[...a.symmetricDifference(b)],a.isSubsetOf(b),b.isSupersetOf(a),[...b.intersection(a)].map(String),[...a.difference(b)],a.isDisjointFrom(new Set([2]))]})()',
    '(()=>{const a=new Set([1n,2n]),b=new Set([2n,3n]);return [[...a.union(b)],[...a.intersection(b)],[...a.symmetricDifference(b)]].map(String)})()',
    '(()=>{Set.prototype[Symbol.iterator]=function*(){yield "x"};return [Array.from(new Set([1])),Array.from(new Map([[1,2]]))]})()',
    '(()=>{Array.prototype[Symbol.iterator]=function*(){yield "x"};return Array.from([1,2])[0]})()',
    // JSON
    '(()=>{Object.prototype.toJSON=function(k){return "j"+k};return JSON.stringify({a:{}})+JSON.stringify([[]])})()',
    '(()=>{class A{toJSON(){return 1}};class B{x=1};return JSON.stringify([new A,new B,{a:new Date(0)},Object.create({toJSON:()=>2})])})()',
    '(()=>{const log=[];const o={get b(){log.push("b");return 1},a:new Proxy({z:1},{get(t,k){log.push(String(k));return t[k]}})};return [JSON.stringify(o),log]})()',
    '[JSON.stringify({b:1,2:1,a:1,1:1}),JSON.stringify([undefined,()=>1,Symbol()]),JSON.stringify({a:undefined,b:()=>1}),JSON.stringify([new String("s"),new Number(1),Object(false),NaN,-0])]',
    '[JSON.stringify({a:[1,{b:[]},{}],c:{d:null}},null,2),JSON.stringify([[1]],null,"--"),JSON.stringify({a:"\\ud800\\u2028\\"\\n"}," "),JSON.stringify({a:1,b:2},["b"])]',
    '(()=>{const a={};a.a=a;const t=f=>{try{return f()}catch(e){return e.name}};return [t(()=>JSON.stringify(a)),t(()=>JSON.stringify({a:1n})),JSON.stringify([JSON.rawJSON("1e3")])]})()',
    '(()=>{let a=[];for(let i=0;i<1500;i++)a=[a];return JSON.stringify(a).length})()',
    // Strings
    String.raw`[['a$1','$&$&','$$','$<a>',"$'",'$`+'\x60'+String.raw`'].map(r=>['xabab'.replace('ab',r),'xabab'.replaceAll('ab',r),'ab'.replaceAll('',r)]),'aaa'.replaceAll('aa','b'),'a'.replaceAll('b','c')]`,
    '["\\ud800","a\\udc00","\\ud83d\\ude00","\\ude00\\ud83d","x"].map(s=>[s.isWellFormed(),s.toWellFormed(),["b",s].join("-")])',
    // Typed arrays
    '(()=>{class T extends Uint8Array{static get [Symbol.species](){return Uint16Array}};const t=new T([1,2,3]);return [t.slice(1).constructor.name,t.toReversed().constructor.name]})()',
    '(()=>{const b=new ArrayBuffer(8),a=new Uint8Array(b);a.set([1,2,3,4,5,6,7,8]);a.constructor={[Symbol.species]:function(){return new Uint8Array(b,2)}};a.slice(0,6);return a.join()})()',
    '(()=>{const a=new Uint8Array([1,2,3,4,5]);a.set(a.subarray(0,3),1);const f=new Float32Array([1.5,-1,300]);const c=new Uint8ClampedArray(3);c.set(f);return [a.join(),c.join(),new Int8Array(f).join(),new Uint8ClampedArray(2).fill(2.5).join()]})()',
    '(()=>{const b=new ArrayBuffer(4,{maxByteLength:8}),a=new Uint8Array(b);const shrink=v=>({valueOf(){b.resize(2);return v},toString(){b.resize(1);return "-"}});return [a.includes(undefined,shrink(0)),a.fill(7,shrink(0)).join(),a.join(shrink())]})()',
    '(()=>{const f=new Float64Array([NaN,-0,1]);return [f.includes(NaN),f.indexOf(NaN),f.indexOf(0),f.lastIndexOf(1,-1),f.indexOf("1"),new BigUint64Array([5n]).indexOf(2n**64n+5n),new BigInt64Array([-5n]).includes(-5n)]})()',
])('native methods of plain objects: %s', (source) => {
    expect(JSON.stringify(start().evaluateSync(source))).toBe(JSON.stringify(runInNewContext(source)))
})

test('native methods count their work', () => {
    const grow = 'let a = [1, 2, 3, 4, 5, 6, 7, 8, 9]; for (let i = 0; i < 40; i++) a = [a, a];'
    for (const source of [`${grow} JSON.stringify(a).length`, `${grow} a.flat(Infinity).length`]) {
        expect(() => start({ limits: { timeMs: 300, memoryBytes: 100 * 2 ** 20 } }).evaluateSync(source)).toThrow()
    }
})

test('getters and setters on Object.prototype do not reach what Node lacks', () => {
    expect(start().evaluateSync(`
        let log = ''
        for (const k of [0, 1, 2, 3, 'year', 'month', 'monthCode', 'day', 'era', 'eraYear']) {
            Object.defineProperty(Object.prototype, k, { set() { log += k + ';' }, configurable: true })
        }
        const date = Temporal.PlainDate.from('2020-01-31')
        const results = [
            Uint8Array.fromBase64('AQID').join(), Uint8Array.fromHex('0102').join(),
            String(date.with({ month: 3 })), String(date.with({ day: 5 })), String(date.withCalendar('gregory').with({ era: 'ce', eraYear: 5 })),
            String(date.toPlainYearMonth().with({ month: 3 })), String(date.toPlainMonthDay().with({ day: 3 })),
        ]
        results.join() + log
    `)).toBe('1,2,3,1,2,2020-03-31,2020-01-05,0005-01-31[u-ca=gregory],2020-03,01-03')
})

test('internal records and lists stay out of reach of the program', async () => {
    expect(start().evaluateSync(`
        const seen = []
        for (const k of ['cal', 'service', '__t262_import']) {
            Object.defineProperty(Object.prototype, k, { get() { seen.push(k) }, configurable: true })
        }
        const attempt = (f) => { try { return String(f()) } catch (e) { return e.name } }
        const time = new Temporal.PlainTime()
        attempt(() => Temporal.PlainDate.from(time))
        attempt(() => new Temporal.PlainDate(2020, 1, 1).withCalendar(time))
        attempt(() => Intl.NumberFormat.prototype.resolvedOptions.call(time))
        attempt(() => Intl.getCanonicalLocales([time]))
        import('x').catch(() => {})
        Object.defineProperty(Object.getPrototypeOf(Uint8Array.prototype), 'length', { get: () => 0 })
        const bytes = new Uint8Array(3)
        seen.push(bytes.setFromHex('0102').written, bytes.setFromBase64('AQID').written)
        seen
    `)).toEqual([2, 3])
    expect(await start().evaluate(`(async () => {
        const log = []
        const proxy = new Proxy({ a: 1 }, { getOwnPropertyDescriptor(t, k) { log.push(k); return Reflect.getOwnPropertyDescriptor(t, k) } })
        const { a } = await Promise.allKeyed(proxy)
        const steps = { [Symbol.iterator]() { let n = 0; return { next: () => ({ get done() { log.push('done'); return n++ === 1 }, get value() { log.push('value'); return n } }) } } }
        return [a, await Array.fromAsync(steps), log.join()]
    })()`)).toEqual([1, [1], 'a,done,value,done,value'])
})

test('an array iterator ends when a step throws', () => {
    // As the specification says. V8 goes on instead.
    expect(start().evaluateSync(`
        let n = 0
        const list = { get length() { if (n++ === 1) throw Error('length'); return { valueOf: () => 3 } }, 0: 'a' }
        const iterator = Array.prototype.values.call(list), steps = [iterator.next().value]
        try { iterator.next() } catch (e) { steps.push(e.message) }
        steps.push(iterator.next().done)
        steps
    `)).toEqual(['a', 'length', true])
})

describe('programs that nothing uses are freed', () => {
    const SETUP = `
        var log = []
        var early = (a, b = 2) => { const o = [a, b, 'early']; return o.join('-') }
        class P { #x = 1; y = [2]; static z = 3; get x() { return this.#x } }
        class Q extends P { w = 9 }
        class R {}
        function* count() { let i = 0; while (true) yield 'g' + i++ }
        var it = count(); it.next()
        var tag = x => x, template = () => tag\`a\${1}b\`, first = template()
        setTimeout(() => log.push('timer'), 1)
        var resolve; new Promise(r => { resolve = r }).then(v => log.push('then' + v))
        var resume; (async () => { log.push('async' + await new Promise(r => { resume = r })) })()
        var FromEval = eval('class E { f = 1; toString() { return "E" + this.f } }; E')
        var fromFunction = new Function('a', 'return a * 2')
        0`
    const CHECK = `JSON.stringify([
        early(1), new Q().x, new Q().y, new Q().w, P.z, String(R), new R() instanceof R, it.next().value,
        template() === first, String(new FromEval), fromFunction(4), String(fromFunction).includes('a * 2'),
    ])`
    const RESULT = '["1-2-early",1,[2],9,3,"class R {}",true,"g1",true,"E1",8,true]'

    test('and the others keep working', async () => {
        const session = start({ globals: ['timers'], limits: { memoryBytes: 80 * 2 ** 20 } })
        session.evaluateSync(SETUP)
        // Together these take more memory than there is
        const padding = `/*${'x'.repeat(200_000)}*/`
        for (let i = 0; i < 400; i++) {
            expect(session.evaluateSync(`${padding}{ class C { a = ${i}; m() { return this.a } } new C().m() }`)).toBe(i)
        }
        expect(session.evaluateSync(`let sum = 0; for (let i = 0; i < 300; i++) sum += eval("/*" + "y".repeat(100000) + "*/" + i); sum`)).toBe(44850)
        const copy = restoreSession(session.snapshot(), { globals: ['timers'] })
        open.push(copy)
        for (const s of [session, copy]) {
            expect(s.evaluateSync(CHECK)).toBe(RESULT)
            s.evaluateSync('resolve(1); resume(2)')
            await s.idle()
            expect(s.evaluateSync('log.sort().join()')).toBe('async2,then1,timer')
        }
    })
})
