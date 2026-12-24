import { runInNewContext } from 'node:vm'
import { createSession, type NodeOptions, type Session } from '../embed/node'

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
