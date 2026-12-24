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
])('replaced iterators and setters: %s', async (source) => {
    expect(JSON.stringify(await start().evaluate(source))).toBe(JSON.stringify(await runInNewContext(source)))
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
