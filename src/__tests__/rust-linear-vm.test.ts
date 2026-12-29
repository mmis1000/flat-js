import { readFileSync } from 'node:fs'
import * as path from 'node:path'
import { runInNewContext } from 'node:vm'
import {
    evalRustVm,
    RustVmSession,
    RUST_VM_STATUS_DONE,
    RUST_VM_STATUS_TIME_REQUEST,
    RUST_VM_STATUS_YIELD_FUEL,
} from '../rust-vm'

function expectSameAsNode(source: string) {
    const expected = runInNewContext(source)
    const actual = evalRustVm(source)
    if (typeof expected === 'number' && Number.isNaN(expected)) {
        expect(Number.isNaN(actual as number)).toBe(true)
    } else if (Object.is(expected, -0)) {
        expect(Object.is(actual, -0)).toBe(true)
    } else {
        expect(actual).toEqual(expected)
    }
}

test('fresh instances of a cached module isolate globals, prototypes, host functions and random state', () => {
    const make = () => new RustVmSession(undefined, { randomSeed: 25n })
    const a = make()
    a.defineHostCapability('readHost', () => 42)
    a.loadSource('globalThis.changed = readHost(); Array.prototype.tag = "first"; Math.random()')
    const sample = a.runToCompletion()
    const b = make()
    expect(a.exp.memory.buffer).not.toBe(b.exp.memory.buffer)
    b.loadSource('typeof changed === "undefined" && typeof readHost === "undefined" && !("tag" in []) && Math.random()')
    expect(b.runToCompletion()).toBe(sample)
    b.loadSource('Array.prototype.tag = "second"; globalThis.changed = -1')
    b.runToCompletion()
    const copy = RustVmSession.restore(b.snapshot())
    for (const [vm, value] of [[a, 'first42'], [b, 'second-1'], [copy, 'second-1']] as const) {
        vm.loadSource('[].tag + changed')
        expect(vm.runToCompletion()).toBe(value)
        vm.dispose()
    }
})

test('several scripts, strings and host errors', () => {
    const session = new RustVmSession()
    session.defineHostCapability('shout', text => String(text).toUpperCase())
    session.defineHostCapability('fail', () => { throw new TypeError('from the host') })
    session.loadSource('function twice(x) { return x + x }')
    session.runToCompletion()
    session.loadSource('twice(shout("a")) + (() => { try { fail() } catch (e) { return e instanceof TypeError && e.message } })()')
    expect(session.runToCompletion()).toBe('AAfrom the host')
    session.loadSource('Promise.resolve().then(() => { globalThis.late = eval("1 + 1") })')
    session.runToCompletion()
    session.drainMicrotasks()
    session.loadSource('late')
    expect(session.runToCompletion()).toBe(2)
})

function compareSlices(source: string, expected: unknown) {
    const a = new RustVmSession()
    let b = new RustVmSession()
    for (const vm of [a, b]) vm.loadSource(source)
    const position = (vm: RustVmSession) => {
        const exp = vm.exp as typeof vm.exp & { vm_current_pc(handle: number): number }
        return [exp.vm_current_prog_id(0), exp.vm_current_pc(0)]
    }
    let status: number = RUST_VM_STATUS_YIELD_FUEL
    for (let i = 0; i < 10_000; ++i) {
        const fuel = [7, 1, 2, 37, 11, 3, 16, 67, 8, 19, 29, 173][i % 12]
        for (let j = 0; j < fuel && status === RUST_VM_STATUS_YIELD_FUEL; j++) status = a.step(1)
        expect(b.step(fuel)).toBe(status)
        expect(position(b)).toEqual(position(a))
        if (status === RUST_VM_STATUS_DONE) break
        expect(status).toBe(RUST_VM_STATUS_YIELD_FUEL)
        if (i === 20) {
            const saved = b.snapshot()
            b.dispose()
            b = RustVmSession.restore(saved)
        }
    }
    expect(status).toBe(RUST_VM_STATUS_DONE)
    expect(a.readResult()).toEqual(expected)
    expect(b.readResult()).toEqual(expected)
    a.dispose()
    b.dispose()
}

test('sliced and single-instruction execution stop at the same original program positions', () => {
    compareSlices(`
        function sum(n) {
            let total = 0
            for (let i = 0; i < n; ++i) total += i
            return total
        }
        let result = 0
        for (const n of [1, 2, 3, 4, 5, 6]) result += sum(n)
        result
    `, 35)
})

test('a short slice inside a warm prologue resumes at the original literal', () => {
    const source = `
        const values = [1, 2, 3]
        let sum = 0
        for (const x of values) {
            sum += x || 0
            if (x === 1) { delete values[1]; values.push(4) }
        }
        sum
    `
    const vm = new RustVmSession()
    try {
        vm.loadSource(source)
        expect(vm.runToCompletion(2)).toBe(8)
    } finally {
        vm.dispose()
    }
    compareSlices(source, 8)
})

test('combined receiver reads keep the active binding, method receiver and accessor order', () => {
    const source = `
        const log = []
        class Parent {
            constructor(x) { this.x = x }
            f(y) { return this.x + y }
        }
        class Child extends Parent {
            constructor(x) {
                const read = () => this.x
                try { read() } catch (e) { log.push(e.name) }
                super(x)
                this.read = read
            }
            sum(y) { const left = this.x; return left + this.f(y) + super.f(this.x) }
        }
        const a = new Child(2), b = new Child(5)
        const sum = a.sum
        for (let i = 0; i < 8; i++) {
            if (i === 4) Object.defineProperty(a, "x", {
                get() { log.push(this === a); return i }
            })
            log.push(sum.call(i % 2 ? b : a, i), a.read.call(b))
        }
        function sloppy() { return typeof this + this.valueOf() }
        function strict() { "use strict"; return typeof this + this.valueOf() }
        for (const x of [2, false, "text"]) log.push(sloppy.call(x), strict.call(x))
        log.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('eval reads the receiver from its lexical environment after repeated method calls', () => {
    expectSameAsNode(`
        const out = []
        function read() { const f = () => this.x; out.push(f(), eval("this.x"), eval("(() => this.x)()")) }
        for (let i = 0; i < 8; ++i) read.call({ x: i })
        out.join("|")
    `)
})

test('warm calls get fresh arguments with the correct parameter aliases and callee descriptor', () => {
    const source = `
        const log = []
        const plain = function () { return arguments }
        function mapped(x) {
            x++
            arguments[0]++
            return x
        }
        function strict(x) {
            "use strict"
            const list = arguments
            x++
            list[0] += 10
            try { list.callee } catch (e) { log.push(e.name) }
            return [x, list[0], list === arguments, list[Symbol.iterator] === Array.prototype.values]
        }
        function Box() {
            this.read = () => [arguments[0], arguments.length, new.target === Box]
        }
        const boxes = []
        for (let n = 0; n < 7; ++n) {
            const a = plain(n, 2), b = plain(n + 1)
            a[0] = 33
            log.push(a !== b, b[0], a.callee === plain, a.callee.name, Object.getOwnPropertyNames(b), mapped(n), strict(n))
            boxes.push(new Box(n, n + 1))
        }
        JSON.stringify([log, boxes.map(b => b.read())])
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('forwarded calls recheck changing lists, receivers and targets before entering a frame', () => {
    const source = `
        const log = []
        function read(a, b) { return [this.k, a, b, arguments.length] }
        function forward(fn, ctx, args) {
            const before = ctx.k
            const a = fn.apply(ctx, args)
            const b = Reflect.apply(fn, ctx, args)
            return [before, a, b, fn.call(ctx, 42), ctx.k]
        }
        const list = [1, 2], ctx = { k: 3 }
        let fn = read
        for (let i = 0; i < 10; ++i) {
            if (i === 4) list.push(...Array(16).fill(0))
            if (i === 5) {
                list.length = 2
                delete list[0]
                Object.setPrototypeOf(list, { get 0() { ctx.k++; list[1]++; return -1 } })
            }
            if (i === 6) fn = read.bind({ k: 4 })
            if (i === 7) fn = new Proxy(read, { apply(f, t, a) { log.push(a.length); return Reflect.apply(f, t, a) } })
            if (i === 8) Object.defineProperty(list, "1", { get() { throw ctx.k } })
            try { log.push(forward(fn, ctx, list)) } catch (e) { log.push("caught", e) }
        }
        JSON.stringify(log)
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('apply and construct observe only the requested argument indices, in order', () => {
    const source = `
        const out = []
        function pair(a, b) { return this.x + ":" + a + ":" + b + ":" + arguments.length }
        function Item(a, b) { this.sum = a + b }
        function exercise() {
            "use strict"
            const a = arguments
            const ctx = {x: 4}
            Object.defineProperty(a, Symbol.iterator, {get() { throw "iterator" }})
            Object.defineProperty(a, 99, {get() { throw "unrelated" }})
            out.push(pair.apply(ctx, a), Reflect.apply(pair, ctx, a), Reflect.construct(Item, a).sum)
            a.length = 1
            out.push(pair.apply(ctx, a))
            a.length = 2
            delete a[0]
            a[0] = 8
            out.push(pair.apply(ctx, a))
            Object.defineProperty(a, 0, {configurable: true, get() { out.push("zero"); a[1]++; return 11 }})
            out.push(Reflect.apply(pair, ctx, a))
            delete a[0]
            Object.setPrototypeOf(a, { get 0() { out.push("inherited"); return 9 } })
            out.push(Reflect.construct(Item, a).sum)
            Object.defineProperty(a, "length", {get() { out.push("length"); return 2 }})
            try { Reflect.apply(0, ctx, a) } catch (e) { out.push(e.name) }
            try { Reflect.construct(Item, a, () => {}) } catch (e) { out.push(e.name) }
            out.push(pair.apply(ctx, a))
        }
        function mapped(x, x) {
            x = 17
            out.push(pair.apply({x: 1}, arguments))
            Object.defineProperty(arguments, 1, {value: 23, writable: false})
            x = 25
            out.push(pair.apply({x: 2}, arguments))
        }
        exercise(5, 7)
        mapped(2, 3)
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('instanceof rechecks prototypes, custom methods, bound targets and proxy traps', () => {
    const source = `
        const out = []
        function C() {}
        const first = new C(), bound = C.bind(null)
        const check = x => { out.push(x instanceof C, x instanceof bound) }
        check(first)
        C.prototype = {}
        check(first)
        let next = Object.create(C.prototype)
        check(next)
        for (let n = 0; n < 12; n++) next = Object.create(next)
        check(next)
        const {proxy, revoke} = Proxy.revocable({}, {
            getPrototypeOf() { out.push("getPrototypeOf"); return C.prototype }
        })
        check(proxy)
        revoke()
        try { check(proxy) } catch (e) { out.push(e.name) }
        const override = { get [Symbol.hasInstance]() {
            out.push("method")
            return function(x) { return this === C && x === first }
        }}
        Object.setPrototypeOf(C, override)
        check(first)
        Object.setPrototypeOf(C, Function.prototype)
        Object.defineProperty(C, Symbol.hasInstance, {configurable: true, value: x => x === 10})
        check(10)
        delete C[Symbol.hasInstance]
        C.prototype = 1
        check(10)
        try { check(first) } catch (e) { out.push(e.name) }
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('typeof and loose equality keep TDZ checks and observable coercions', () => {
    const source = `
        const out = []
        function compare(v, w) {
            try { out.push(typeof later); let later } catch (e) { out.push(e.name) }
            try { out.push(typeof v, typeof w, v == w, w != v) } catch (e) { out.push(e.name) }
        }
        const obj = { [Symbol.toPrimitive](hint) { out.push(hint); return 3 } }
        compare(null, undefined); compare(null, obj); compare(-0, 0)
        compare(3n, "3"); compare(obj, 3); compare(obj, obj); compare(NaN, NaN)
        compare(Symbol(), { valueOf() { throw new RangeError() } })
        const re = /z/g
        re.lastIndex = 2
        Object.defineProperty(re, "lastIndex", {writable: false})
        try { (function() { "use strict"; re.lastIndex = 4 })() } catch (e) { out.push(e.name) }
        Object.defineProperty(re, "exec", {get() { out.push(this === re); return 9 }})
        out.push(re.lastIndex, re.exec)
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('global writes check the live property and keep lexical bindings separate', () => {
    const source = `
        const out = []
        var mirrored = 2
        let lexical = 4
        globalThis.lexical = 19
        function assign(n) {
            "use strict"
            mirrored = n
            lexical = n + 1
            out.push(mirrored, globalThis.mirrored, lexical, globalThis.lexical)
            globalThis.mirrored = n + 2
            out.push(mirrored, ++mirrored, globalThis.mirrored)
        }
        for (let i = 0; i < 3; i++) assign(i)
        globalThis.dynamic = 1
        function change() {
            Object.defineProperty(globalThis, "dynamic", {
                get() { out.push("read"); return 8 },
                set(x) { out.push("write", x, this === globalThis) },
                configurable: true
            })
            return 7
        }
        dynamic = change()
        out.push(dynamic++)
        delete globalThis.dynamic
        globalThis.dynamic = 15
        const shadow = {dynamic: 5, [Symbol.unscopables]: {dynamic: false}}
        with (shadow) {
            dynamic = 6
            shadow[Symbol.unscopables].dynamic = true
            dynamic = 7
        }
        out.push(shadow.dynamic, dynamic)
        Object.defineProperty(globalThis, "dynamic", {writable: false})
        try { (function() { "use strict"; dynamic = 20 })() } catch (e) { out.push(e.name) }
        out.push(dynamic)
        try { (function() { "use strict"; missingGlobal = (globalThis.missingGlobal = 9) })() }
        catch (e) { out.push(e.name) }
        out.push(missingGlobal)
        out.join("|")
    `
    // GetIdentifierReference fixes the strict reference before the RHS
    // creates missingGlobal. PutValue then throws and the new property remains.
    const expected = [
        '0|0|1|19|2|3|3', '1|1|2|19|3|4|4', '2|2|3|19|4|5|5',
        'write|7|true|read|write|9|true|8', '6|7|TypeError|7|ReferenceError|9',
    ].join('|')
    compareSlices(source, expected)
    expect(evalRustVm(source)).toBe(expected)
    expectSameAsNode(`
        var x = 1
        function shadow() { eval("var x = 8"); ++x; return x }
        let a = shadow()
        eval("x = 12")
        a + ":" + x + ":" + globalThis.x
    `)
})

test('dynamic updates preserve conversion, inherited access and prefix and postfix results', () => {
    const source = `
        const out = []
        function update(o, k) {
            try { const old = o[k]++; out.push(old, Object.is(old, -0), ++o[k], o[k]--, --o[k], o[k]) }
            catch (e) { out.push(e.name) }
        }
        for (const x of [-0, 7, 1.5, NaN, 2147483647, "3", 12n, Symbol()]) update({x}, "x")
        update(Object.create({x: 5}), "x")
        update(Object.freeze({x: 7}), "x")
        update({x: { valueOf() { out.push("value"); return 2 } }}, "x")
        const proto = {get x() { out.push("get"); return 3 }, set x(n) { out.push("set", n) }}
        update(Object.create(proto), "x")
        update(new Proxy({x: 9}, {
            get(t, k) { out.push("proxy get"); return t[k] },
            set(t, k, n) { out.push("proxy set", n); t[k] = n; return true }
        }), "x")
        update([4, 9], 1)
        update(new Uint8Array([255]), 0)
        update(new Float32Array([-0]), 0)
        update(/z/g, "lastIndex")
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('string positions stay wide through bounds checks and preserve UTF-16 units', () => {
    const source = `
        const s = "a😀漢\\ud800z"
        const out = []
        for (const i of [0, 1, 2, 3, 4, 5, -1, -3, 1.9, -.9, 2 ** 32, 2 ** 32 + 1,
            -(2 ** 32), Infinity, -Infinity, NaN, undefined]) {
            out.push(s.charAt(i), s.at(i), s.charCodeAt(i), s.codePointAt(i),
                s.slice(i, -1), s.substring(i, 3), s.slice(1, i), s.substring(0, i))
        }
        const str = { toString() { out.push("receiver"); return s } }
        const start = { valueOf() { out.push("start"); return 1 } }
        const end = { valueOf() { out.push("end"); return 3 } }
        out.push(String.prototype.slice.call(str, start, end), s.codePointAt(start))
        for (const pos of [Symbol(), 1n]) {
            try { s.charCodeAt(pos) } catch (e) { out.push(e.name) }
        }
        String.prototype.charCodeAt = i => i * 3
        out.push(s.charCodeAt(3))
        JSON.stringify(out)
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('Latin-1 matching preserves captures, indices, backreferences and UTF-16 offsets', () => {
    const source = String.raw`
        const log = []
        for (const text of ["ÉèÉÉaÀ", "Ääaa", "aÆÇÉÂéé", "µΜKk", "Ŋ🔥Ée", "\ud800é\udc00"]) {
            for (const re of [/(?<letter>[à-ÿ])(.)?/dgi, /(.)\1/dgiu, /(?<=É)./dgiu, /[\p{Letter}&&\p{ASCII}]/dgiv]) {
                const m = re.exec(text)
                log.push([m && [m.index, m[0], m[1], m.groups, m.indices, m.indices.groups], re.lastIndex])
            }
            log.push(text.replace(/é/giu, "O"), text.split(/é/iu))
        }
        const re = /(?<a>é)|(x)/dgi
        const a = re.exec("Éx"), b = re.exec("Éx")
        log.push(a.indices[1] === a.indices.groups.a, b.groups.a === undefined, a.groups !== b.groups,
            Object.keys(a), Object.keys(a.indices), Object.getPrototypeOf(a.groups) === null)
        JSON.stringify(log)
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
    // With iv, Kelvin sign and k have the same simple case fold. The
    // operands of a set intersection are folded before intersection.
    compareSlices(String.raw`/[\p{Letter}&&\p{ASCII}]/iv.exec("µΜKk").index`, 2)
    // UnicodeSets with IgnoreCase folds every character in a string disjunction.
    compareSlices(String.raw`"Ää".replace(/[\q{ä}]/giv, "X")`, 'XX')
})

test('short literal replacements honor live flags, symbol methods, empty matches and lastIndex', () => {
    const source = `
        const log = []
        const re = /(ä)/gi
        re.lastIndex = 2
        const text = "BxäÄ"
        log.push(text.replace(re, "é"), re.lastIndex, RegExp.$1, RegExp.leftContext)
        log.push(text.replace(/(?:)/g, "-"), "🔥a".replace(/(?:)/gu, "界"), "é".replace(/x/g, ""))
        log.push("aaa".replace(/a/g, "$&!"), "aaa".replace(/a/g, (_, i) => String(i)))
        const proto = RegExp.prototype
        const replace = proto[Symbol.replace], exec = proto.exec
        proto[Symbol.replace] = function (s, v) { log.push(this === re); return "hook" }
        log.push(text.replace(re, "x"))
        proto[Symbol.replace] = replace
        proto.exec = function (s) { log.push(this.lastIndex); return exec.call(this, s) }
        log.push(text.replace(re, "x"))
        proto.exec = exec
        const plain = /x/
        plain.lastIndex = { valueOf() { log.push("index"); return 1 } }
        log.push(text.replace(plain, "z"))
        Object.defineProperty(re, "lastIndex", { writable: false })
        try { text.replace(re, "") } catch (e) { log.push(e.name) }
        JSON.stringify(log)
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
    compareSlices(`
        let count = 0
        const proto = RegExp.prototype
        const get = Object.getOwnPropertyDescriptor(proto, "flags").get
        Object.defineProperty(proto, "flags", { get() { count++; return get.call(this) } })
        "aaaa".replace(/a/g, "x") + count
    `, 'xxxx1')
})

test('large replacements stop at the work limit before allocating the output', () => {
    const vm = new RustVmSession()
    try {
        vm.exp.vm_set_limits(0, 1000, 1e8, 6000)
        vm.loadSource('"a".repeat(999).replace(/(?:)/g, "x".repeat(999)).length')
        vm.exp.vm_compact(0)
        const before = vm.exp.vm_memory_used()
        expect(() => vm.runToCompletion(1_000_000)).toThrow('LimitExceeded(Work)')
        expect(vm.exp.vm_memory_used() - before).toBeLessThan(999_999)
    } finally {
        vm.dispose()
    }
})

test('RegExp calls recheck exec, flags and symbol methods without changing public identities', () => {
    const source = `
        const out = []
        const p = RegExp.prototype, original = p.exec, test = p.test
        const r = /(?<word>a)(b)/gdi
        for (let i = 0; i < 6; i++) {
            out.push(r.flags, r.test("Abab"), r.lastIndex, RegExp.$1)
            const m = r.exec("Abab")
            out.push(m?.groups.word, m?.indices.groups.word, r.lastIndex)
        }
        r.lastIndex = { valueOf() { throw new Error("global match must reset the index first") } }
        out.push("Abab".match(r), r.lastIndex, RegExp.$1, r[Symbol.match]("ab"), r.lastIndex)
        out.push("a😀b".match(/(?:)/gu).length, "Xab".match(/(?<x>a)b/d).indices.groups.x)
        const sticky = /a/y
        sticky.lastIndex = 1
        out.push("ba".match(sticky).index, sticky.lastIndex, "ba".match(sticky), sticky.lastIndex)
        const frozen = Object.freeze(/a/g)
        try { "a".match(frozen) } catch (e) { out.push(e.name) }
        p.exec = function(s) { out.push(this === r, s); return null }
        out.push(r.test("ab"), "ab".match(r))
        p.exec = original
        r.lastIndex = { valueOf() { out.push("index"); return 0 } }
        out.push(r.exec({ toString() { out.push("string"); return "ab" } }).index)
        const flags = Object.getOwnPropertyDescriptor(p, "flags")
        Object.defineProperty(p, "flags", { get() { out.push("flags"); return "dgi" }, configurable: true })
        out.push("Ab".match(r))
        Object.defineProperty(p, "flags", flags)
        const match = p[Symbol.match]
        Object.defineProperty(p, Symbol.match, {
            get() { out.push("prototype match"); return match }, configurable: true
        })
        out.push("Ab".match(r))
        Object.defineProperty(p, "global", { get() { out.push("global"); return false } })
        out.push(r.flags, "Abab".match(r).index)
        Object.defineProperty(r, Symbol.match, {
            get() { out.push("get match"); return function(s) { return this === r && s } }
        })
        out.push("z".match(r))
        r[Symbol.replace] = function(s, t) { return t + s }
        out.push("ab".replace(r, "x"))
        const fake = {test, exec() { return {} }}
        out.push(fake.test(""), r.test === test, r.exec === original)
        out.join("|")
    `
    const expected = runInNewContext(source)
    compareSlices(source, expected)
    expect(evalRustVm(source)).toBe(expected)
    const debug = new RustVmSession()
    const exp = debug.exp as typeof debug.exp & { vm_set_debug_enabled(handle: number, enabled: number): void }
    exp.vm_set_debug_enabled(0, 1)
    debug.loadSource(source)
    expect(debug.runToCompletion()).toBe(expected)
    debug.dispose()
})

test('numeric operations convert booleans and nullish operands and preserve observable conversions', () => {
    const source = `
        (function() {
            const log = []
            function add(x, y) { return x + y }
            function product(x, y) { return x * y }
            function less(x, y) { return x < y }
            const a = [true, null, false, true]
            for (let i = 0; i < 6; i++) {
                let s = null
                for (const v of a) s += v
                log.push(a.reduce(add, 0), s, less(null, true), less(undefined, false),
                    Object.is(product(-4, false), -0), 1 / null, -1 / false, add(true, undefined),
                    true << true, undefined | true, null >>> false, add(true, "0"))
            }
            const left = {valueOf() {log.push("left"); return true}}
            const right = {[Symbol.toPrimitive](hint) {log.push(hint); return 5}}
            log.push(add(left, right), product(null, right), less("2", "10"))
            for (const v of [1n, Symbol()]) {
                try {log.push(add(false, v))} catch (e) {log.push(e.name)}
            }
            return log.join("|")
        })()
    `
    compareSlices(source, runInNewContext(source))
})

test('numeric loops and postfix updates preserve result bits and the depth limit of apply', () => {
    const cases = [
        ['let s = 0, half = .5; for (let i = 0; i < 4; i++) s += half', '4 / 2'],
        ['let s = 0; for (const v of [.5, .5, .5, .5]) s += v', '4 / 2'],
        ['let s = 2147483647; for (const v of [1, -2147483646]) s += v', '4 / 2'],
        ['let s = 32, d = 2; for (let i = 0; i < 4; i++) s /= d', '4 / 2'],
        ['let s = true; s += true', '4 / 2'],
        ['let o = {v: 4 / 2}; let s = o.v++', '2'],
        ['let a = [4 / 2]; let s = a[0]--', '2'],
        ['globalThis.v = 4 / 2; let s = v++', '2'],
    ]
    for (const fuel of [1, 100_000]) {
        const vm = new RustVmSession()
        vm.exp.vm_set_limits(0, 1, 500_000_000, 400_000_000)
        for (const [body, reference] of cases) {
            vm.loadSource(reference)
            expect(vm.runToCompletion(fuel)).toBe(2)
            const bits = vm.exp.vm_result_bits(0)
            const run = (suffix: string) => {
                vm.loadSource(`(function() { "use strict"; ${body}; ${suffix} })(2, 9)`)
                return vm.runToCompletion(fuel)
            }
            expect(run('return s')).toBe(2)
            expect(vm.exp.vm_result_bits(0)).toBe(bits)
            const apply = () => run('arguments.length = s; let n = Math.max.apply(null, arguments); return n')
            // A floating-point length takes the general JS path and needs an extra frame.
            if (reference === '2') expect(apply()).toBe(9)
            else expect(apply).toThrow(/RangeError/)
        }
        vm.dispose()
    }
})

test('counted numeric updates keep rounding, aliases, overflow and the last loop binding', () => {
    const source = `
        const out = []
        function calc(n, scale) {
            let s = 0.25, product = -0, fixed = 1
            for (let i = 0; i < n; ++i) s += i
            for (var j = 37; j > n; --j) s -= j
            for (let k = 20; k >= 0; k--) product *= scale
            for (let k = 0; k <= n; k++) fixed /= scale
            out.push(s, j, Object.is(product, -0), fixed)
            let m = 64
            for (let i = 0; i < m; i++) m -= i
            for (var p = 1; p < 33; p++) p += p
            for (var z = 2147483630; z < 2147483651; z++) s += z
            for (let t = -2147483630; t > -2147483651; --t) s += t
            out.push(m, p, s, z)
        }
        calc(16.5, 1.0000001)
        calc(28, -1)
        calc(5, { valueOf() { out.push("number"); return 0.5 } })
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('numeric iteration resumes at the first hole, conversion or abrupt completion', () => {
    const source = `
        const out = []
        function collect(a) {
            let sum = 0.5
            for (const v of a) sum += v
            for (let v of a) sum -= v
            return sum
        }
        const a = Array.from({length: 57}, (_, i) => i / 3)
        out.push(collect(a))
        const proto = Object.create(Array.prototype)
        Object.defineProperty(proto, 21, {get() { out.push("hole"); return 4 }})
        delete a[21]
        Object.setPrototypeOf(a, proto)
        a[35] = {valueOf() { out.push("convert"); a[40] = 11; return 7 }}
        out.push(collect(a))
        const it = a.values()
        it.return = () => { out.push("closed"); return {} }
        a[29] = {valueOf() { it.next(); throw 42 }}
        try { collect(it) } catch (e) { out.push(e, it.next().value) }
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('paired reads and updates keep the original coercion order, exceptions and suspension points', () => {
    const source = `
        const out = []
        function pair(a, b) {
            if (a < b) out.push("less")
            out.push(a + b, a * b, a / b, a ^ b)
            a += b; a -= b; a *= b; a /= b
            out.push(a)
        }
        for (let i = 0; i < 15; i++) pair(i, i + 1)
        pair(-0, -1); pair(2147483647, 1); pair(NaN, 2)
        pair({valueOf(){out.push("a"); return 2}}, {valueOf(){out.push("b"); return 4}})
        function invalid(n) {
            const c = 1
            try { c += n } catch (e) { out.push(e.name) }
            try { if (n >= x) out.push("bad"); let x = 2 } catch(e) { out.push(e.name) }
            try { n *= x; let x = 2 } catch(e) { out.push(e.name) }
        }
        invalid(3); invalid(4)
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('indexed reads and writes fall back on holes, inherited setters and restricted elements', () => {
    const source = `
        const log = []
        function read(a, i) { return a[i] }
        function write(a, i, x) { "use strict"; return a[i] = x }
        const a = [1, 2, 3]
        for (let i = 0; i < 12; ++i) log.push(write(a, i % 3, i), read(a, i % 3))
        const proto = {
            get 1() { log.push(this === a); return 20 },
            set 1(x) { log.push(this === a, x) }
        }
        Object.setPrototypeOf(a, proto)
        delete a[1]
        log.push(write(a, 1, 4), read(a, 1))
        Object.defineProperty(a, 2, { value: 21, writable: false })
        Object.preventExtensions(a)
        for (const i of [0, 1, 2, 3, -1]) {
            try { log.push(write(a, i, 42)) } catch (e) { log.push(e.name) }
            log.push(read(a, i))
        }
        const sparse = []
        sparse[4294967294] = 10
        sparse[-2] = 11
        log.push(read(sparse, -2), read(sparse, 4294967294), sparse.length)
        log.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('static stores and shifts retain expression results, errors and conversion order', () => {
    const source = `
        const out = []
        function f(x, k) {
            out.push(x ^= k, x |= k, x &= k, x <<= k, x >>= k, x >>>= k, x)
        }
        for (const x of [-0, -1, 0.5, 2 ** 33, Infinity, NaN, null, true]) f(x, 33)
        const a = { valueOf() { out.push("a"); return -2 } }
        const b = { valueOf() { out.push("b"); return 0 } }
        function shift(x, k) { return x >>>= k }
        for (const x of [-1, -1, -1, a, 1n, Symbol()]) {
            try { out.push(shift(x, b)) } catch (e) { out.push(e.name) }
        }
        function assign(x, y) {
            const z = 4
            try { z = x ^ y } catch (e) { out.push(e.name) }
            try { z >>>= y } catch (e) { out.push(e.name) }
            try { later = x & y } catch (e) { out.push(e.name) }
            let later
            out.push(z, later)
        }
        assign(7, 1); assign(8, 1); assign(9, 1)
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('indexing uses the current buffer length for fixed and tracking typed arrays', () => {
    const source = `
        const buf = new ArrayBuffer(24, { maxByteLength: 64 })
        const a = new Uint16Array(buf, 4, 6)
        const b = new Uint16Array(buf, 4)
        const log = []
        function access(t, i, v) { t[i] = v; return t[i] }
        for (const n of [16, 15, 8, 3, 4, 19, 0, 30]) {
            buf.resize(n)
            for (const t of [a,b]) log.push(t.length, access(t, 0, n), access(t, 5, n + 1))
        }
        log.push(access(b, 4, { valueOf() { buf.resize(8); return 7 } }))
        buf.transfer()
        log.push(access(a, 0, 42), access(b, 0, 42))
        log.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('typed array methods keep the witnessed length across shared growth and honor offset views', () => {
    const source = `
        const memory = new SharedArrayBuffer(8, { maxByteLength: 12 })
        const tracking = new Int16Array(memory, 2)
        const fixed = new Int16Array(memory, 2, 3)
        tracking.set([4, 2, 6])
        const joined = tracking.join({ toString() {
            memory.grow(12)
            tracking.set([8, 9], 3)
            return ':'
        } })
        const reversed = tracking.toReversed()
        const log = [joined, reversed.join(), fixed.toReversed().join(), tracking.join()]
        fixed.reverse()
        log.push(tracking.join())
        fixed.sort()
        log.push(tracking.join())
        tracking.reverse()
        log.push(tracking.join(), reversed.join())
        tracking.sort()
        log.push(tracking.join())
        const privateMemory = new ArrayBuffer(4, { maxByteLength: 8 })
        const shrinking = new Uint8Array(privateMemory)
        shrinking.set([1, 2, 3, 4])
        log.push(shrinking.join({ toString() { privateMemory.resize(2); return '-' } }))
        log.join('|')
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('compound properties write to the live destination after the right hand side', () => {
    const source = `
        const out = []
        function update(o, k, delta) { "use strict"; return o[k] += delta() }
        const p = { n: 1 }
        const a = [1]
        const t = new Uint8Array([254])
        for (let i = 0; i < 8; i++) {
            const delta = () => 2
            out.push(update(p, "n", delta), update(a, 0, delta), update(t, 0, delta), t[0])
        }
        out.push(update(p, "n", () => {
            Object.defineProperty(p, "n", { set(n) { out.push(this === p, n) }, configurable: true })
            return 1
        }))
        Object.setPrototypeOf(a, { set 0(n) { out.push(this === a, n) } })
        out.push(update(a, 0, () => { delete a[0]; return 2 }))
        try { update(t, 0, () => 2n) } catch (e) { out.push(e.name) }
        const obj = { value: 1 }
        try { update(obj, "value", () => { Object.freeze(obj); return 2 }) } catch (e) { out.push(e.name) }
        const q = { x: 0, y: 1, z: -1 }
        for (let i = 0; i < 8; ++i) {
            out.push(Object.is(q.x *= -1, -0), q.y -= 3, q.z >>>= i)
        }
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('dense iteration keeps the original next method, refreshes elements and closes on an abrupt exit', () => {
    const source = `
        const trace = []
        const list = [0, 1, 2, 3, 4, 5, 6]
        const iterator = list.values()
        const proto = Object.getPrototypeOf(iterator)
        const saved = proto.next
        list[Symbol.iterator] = () => iterator
        proto.return = function() { trace.push("close"); return {} }
        try {
            for (const v of list) {
                trace.push(v)
                if (v === 1) {
                    proto.next = () => { throw "replaced" }
                    list[2] = 20
                    Object.defineProperty(list, "3", {get() { trace.push("get"); return 30 }})
                    delete list[4]
                    list.push(7)
                }
                if (v === 6) break
            }
        } finally { proto.next = saved }
        trace.push(iterator.next().value, iterator.next().done)
        const closures = []
        for (let n of [2, 4, 6, 8]) {
            closures.push(() => n)
            n++
        }
        for (let i = closures.length - 1; i >= 0; i--) trace.push(closures[i]())
        trace.join()
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('literal writes preserve descriptors, negative zero and the order of binding reads', () => {
    const source = `
        "use strict"
        function update(p, v, log) {
            p.x = v
            p.y = -0
            p.z = "text"
            try { p.bad = later; let later } catch (e) { log.push(e.name) }
            log.push(p.x, 1/p.y, p.z)
        }
        const out = [], obj = {x:0, y:1}
        for (let i = 0; i < 20; ++i) update(obj, i, out)
        Object.defineProperty(obj, "x", {set(v){out.push("set", v)}})
        update(obj, 2, out)
        update(new Proxy(obj, {set(t, k, v) {out.push(k); return true}}), 5, out)
        try { update(Object.freeze({}), 1, out) } catch (e) { out.push(e.name) }
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('short calls read live parameters, captures and own data or fall back before observable work', () => {
    const source = `
        const out = []
        function add(a, b) { return a + b }
        function last(x, x) { return x }
        const make = n => x => x + n
        const one = make(1), two = make(2)
        const p = { x: 7, f(a) { return a + this.x } }
        const q = { x: 9, f: p.f }
        const half = n => n * 0.5
        const zero = _ => -0
        for (let i = 0; i < 25; i++) {
            out.push(add(i,i), last(i), last(1,i), one(i), two(i), p.f(i), q.f(i), half(i), 1/zero(i))
        }
        Object.defineProperty(p, "x", {get(){out.push("get"); return 12}})
        out.push(p.f(2))
        const r = new Proxy(q, {get(t,k){out.push(k);return t[k]}})
        out.push(r.f(20))
        out.push(add({ valueOf(){out.push("coerce");return 2} }, 3), add("x", 4), add(1n, 3n))
        try { add(1n, 3) } catch (e) { out.push(e.name) }
        function before() {
            const f = () => x
            for (let i = 0; i < 8; ++i) {
                try { f() } catch (e) { out.push(e.name) }
            }
            let x = 14
            return f()
        }
        out.push(before())
        function counter(n) {
            return [x => n += x, x => { n *= x }, () => n]
        }
        const a = counter(2), b = counter(7)
        for (let i = 0; i < 10; ++i) out.push(a[0](i), b[0](i), a[1](2), a[2](), b[2]())
        out.push(a[0]({valueOf(){out.push("rhs"); return 4}}), b[0]("test"))
        const initial = 3
        const frozen = n => initial += n
        for (let i = 0; i < 10; i++) {
            try { frozen(4) } catch(e) { out.push(e.name) }
        }
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('nested reads in short functions recheck fields, array entries and the receiver on each call', () => {
    const source = `
        const seen = []
        class List {
            constructor(values) { this.values = values }
            size() { return this.values.length }
            at(i) { return this.values[i] }
        }
        const list = new List([1, 2, 3])
        for (let i = 0; i < 8; i++) seen.push(list.at(i % 3), list.size())
        Object.defineProperty(list.values, 1, { configurable: true, get() { seen.push("own"); return 7 } })
        seen.push(list.at(1))
        delete list.values[1]
        Object.setPrototypeOf(list.values, { get 1() { seen.push("inherited"); return 8 } })
        seen.push(list.at(1), list.at({ toString() { seen.push("key"); return "0" } }))
        list.values.length = 2 ** 32 - 1
        seen.push(list.size())
        list.values = new Proxy([4, 5], { get(t, k) { seen.push(k); return t[k] } })
        seen.push(list.at(1), list.size())
        const items = Array.from({length: 18}, (_, i) => ({ p: { n: i } }))
        Object.defineProperty(items[12].p, "n", { get() {
            seen.push("nested")
            items[17].p.n = 31
            return 12
        } })
        seen.push(items.map(item => item.p.n))
        seen.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('short getters use the live receiver, preserve method context and fall back before side effects', () => {
    const source = `
        const out = []
        const proto = {
            get x() { return this.n + 1 },
            get run() { return this.handler }
        }
        const obj = Object.create(proto)
        obj.handler = function(v) { return this.n + v }
        for (let i = 0; i < 12; ++i) {
            obj.n = i
            out.push(obj.x, obj.run(2))
        }
        Object.defineProperty(obj, "n", {
            configurable: true, get() { out.push("n"); return { valueOf() { out.push("value"); return 5 } } }
        })
        out.push(obj.x)
        Object.defineProperty(obj, "n", { get() { out.push("throw"); throw 7 } })
        try { obj.x } catch (e) { out.push(e) }
        Object.setPrototypeOf(obj, { get x() { return 100 } })
        out.push(obj.x)
        const proxied = new Proxy(obj, { get(t, k, r) { out.push(k); return Reflect.get(t, k, r) } })
        out.push(proxied.x)
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('numeric guards return early only on the selected branch with all fuel accounted for', () => {
    const source = `
        const out = []
        function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2) }
        function guarded(a, x) { if (x <= 4) return a.p; return 0 }
        function last(x, x) { return x >= 2 ? x : -1 }
        const p = { p: 7 }
        out.push(fib(9), [1, 2, 3, 0, 8, 9, 4, 1].map(x => x < 5 ? x : 22))
        for (let i = 0; i < 12; ++i) {
            if (i === 7) Object.defineProperty(p, "p", { get() { out.push("read"); return i } })
            out.push(guarded(p, i % 6), last(0, i % 4))
        }
        out.push(guarded(p, {valueOf() { out.push("convert"); return 3 }}), guarded(p, NaN))
        try { guarded(p, Symbol()) } catch (e) { out.push(e.name) }
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('nested calls keep separate bindings on return, construction and exceptional exits', () => {
    const source = `
        const log = []
        function tail(x, stop) { "use strict"; return end(x, stop) }
        function end(x, stop) { if (stop) throw x; return x * 2 }
        function Row(n, stop) {
            const k = n + 1
            this.result = n ? visit(n - 1, stop, k) + k : tail(k, stop)
        }
        function visit(n, stop, a, b, c, d, e, f, g) {
            const first = a + n
            const child = new Row(n, stop)
            return first + child.result + (g || 0)
        }
        function wrap(i) {
            const local = i * 10
            try { log.push(visit(5, i === 5, i, 1, 2, 3, 4, 5, 6) + local) }
            catch (e) { log.push(e + local) }
            finally { log.push(local) }
            return () => local
        }
        const reads = []
        for (let i = 0; i < 8; ++i) reads.push(wrap(i))
        log.join() + "/" + reads.map(f => f()).join()
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('deep calls can publish their scopes for a host call under a tight heap limit', () => {
    for (const fuel of [1_031, 7_500, 1_000_000]) {
        const vm = new RustVmSession()
        let hits = 0
        vm.defineHostCapability('pause', () => ++hits)
        vm.loadSource(`
            (function () {
                function sum(n) { return n === 0 ? pause() : n + sum(n - 1) }
                return sum(5000)
            })()
        `)
        vm.exp.vm_set_limits(0, 20_000, 5.5 * 1024 * 1024, 400_000_000)
        expect(vm.runToCompletion(fuel)).toBe(12_502_501)
        expect(hits).toBe(1)
        vm.dispose()
    }
})

test('single stepping deep calls keeps uncached binding lists private', () => {
    const vm = new RustVmSession()
    vm.defineHostCapability('pause', () => 1)
    vm.loadSource(`
        (function () {
            function sum(n) {
                let a, b, c, d, e, f, g, h, i, j
                return n ? n + sum(n - 1) : pause(n)
            }
            return sum(5000)
        })()
    `)
    vm.exp.vm_set_limits(0, 20_000, 5.5 * 1024 * 1024, 400_000_000)
    expect(vm.runToCompletion(1)).toBe(12_502_501)
    vm.dispose()
})

test('recursive calls can publish locals between groups of allocations', () => {
    for (const [count, setup, term] of [
        [1250, '', 'n'],
        [1000, '"use strict"', 'arguments[0]'],
        [1000, 'const item = new Item()', 'n'],
    ] as const) {
        // Shift the next collection across the allocations in one activation.
        for (let offset = 0; offset < 5; ++offset) {
            const vm = new RustVmSession()
            vm.defineHostCapability('pause', () => 1)
            vm.loadSource(`
                (function () {
                    const keep = [${Array(offset).fill('{}').join(',')}]
                    function Item() {}
                    function sum(n) {
                        ${setup}
                        const pair = [{}, {}]
                        return n ? ${term} + sum(n - 1) : pause(n)
                    }
                    return sum(${count}) + keep.length
                })()
            `)
            vm.exp.vm_set_limits(0, 10_000, 5 * 1024 * 1024, 400_000_000)
            expect(vm.runToCompletion(1_000_000)).toBe(count * (count + 1) / 2 + 1 + offset)
            vm.dispose()
        }
    }
})

test('strict local and computed tail calls release frames while the debugger retains them', () => {
    for (const fuel of [1, 41, 100_000]) {
        for (const debug of [false, true]) {
            const vm = new RustVmSession()
            vm.exp.vm_set_limits(0, 16, 500_000_000, 400_000_000)
            const exp = vm.exp as typeof vm.exp & { vm_set_debug_enabled(handle: number, enabled: number): void }
            exp.vm_set_debug_enabled(0, +debug)
            vm.loadSource(`
                (function() {
                    "use strict"
                    function f(n, v) {
                        if (!n) return this === undefined && v
                        return n % 2 ? f(n - 1, v + 1) : (0, g)(n - 1, v + 1)
                    }
                    const g = (n, v) => (n % 3 ? f : forward)(n, v)
                    function forward(n, v) { return f(n, v) }
                    function nested(n) { return n > 0 ? nested(n - 1) + 1 : 0 }
                    function cleanup(n) { if (n) try { return cleanup(n - 1) } finally { ++count } }
                    let count = 0
                    const out = []
                    for (const fn of [f, f.bind(null), new Proxy(f, {}), nested, cleanup]) {
                        try { out.push(fn(120, 3)) } catch (e) { out.push(e.name) }
                    }
                    out.push(count > 0)
                    return out.join()
                })()
            `)
            const value = debug ? 'RangeError' : '123'
            expect(vm.runToCompletion(fuel)).toBe([value, value, value, 'RangeError', 'RangeError', true].join())
            vm.dispose()
        }
    }
})

test('a short call still observes the depth limit after warming up', () => {
    for (const fuel of [1, 100_000]) {
        const vm = new RustVmSession()
        vm.exp.vm_set_limits(0, 2, 0x7fff_ffff, 400_000_000)
        vm.loadSource(`
            function plus(x) { return x + 1 }
            function deeper(n) { return n ? deeper(n - 1) : plus(n) }
            for (let i = 0; i < 12; i++) plus(i)
            try { deeper(1) } catch (e) { e.name }
        `)
        expect(vm.runToCompletion(fuel)).toBe('RangeError')
        vm.dispose()
    }
})

test('warm constructor calls observe changes of prototype and new.target and respect return values', () => {
    const source = `
        const out = []
        function C(v) {
            if (!new.target) return "call"
            this.v = v
            this.direct = new.target === C
            if (v === 12) return {v: -1}
            return 2
        }
        function Other() {}
        for (let i = 0; i < 16; i++) {
            if (i === 4) C.prototype = {a:41}
            if (i === 8) C.prototype = null
            if (i === 11) C.prototype = {a:59}
            const c = new C(i)
            out.push(c.v, c.a, c.direct, Object.getPrototypeOf(c) === Object.prototype, C(i))
        }
        const indirect = Reflect.construct(C, [7], Other)
        out.push(indirect.direct, indirect instanceof Other)
        const proxy = new Proxy(C, {construct(t, args){out.push("construct");return new t(...args)}})
        out.push(new proxy(10).v)
        class Sub extends C { #field = 10; read(){return this.#field + this.v} }
        const derived = new Sub(5)
        out.push(derived.direct, derived.read())
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('simple constructor layouts read fresh arguments and recheck every inherited field', () => {
    const source = `
        const out = []
        function Record(a, b) {
            "use strict"
            this.a = a
            this.b = b
            this.label = "field"
            this.sign = -0
            this.active = false
            this.parent = null
        }
        for (let i = 0; i < 25; i++) {
            if (i === 7) Record.prototype = {set b(v) { out.push("set", this.a, v); this.seen = true }}
            if (i === 9) Object.defineProperty(Record.prototype, "label", {value: "readonly"})
            if (i === 10) Record.prototype = new Proxy({}, {
                set(t, key, v, receiver) {
                    out.push("proxy", key)
                    return Reflect.set(t, key, v, receiver)
                }
            })
            if (i === 11) Record.prototype = null
            if (i === 13) Record.prototype = {}
            try {
                const b = {}
                const p = i % 2 ? new Record(i, b) : new Record(i)
                out.push(p.a, p.b === b, p.seen, p.active, p.parent, Object.is(p.sign, -0), Object.keys(p).join())
            } catch (e) { out.push(e.name) }
        }
        function Duplicate(x, x) { this.x = x }
        function Proto(x) { this.__proto__ = x }
        for (let i = 0; i < 7; i++) {
            out.push(new Duplicate(i, i + 1).x, new Duplicate(i).x, new Proto({x:i}).x)
        }
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('iteration environments stop being reusable when a binding escapes', () => {
    const loop = (capture: string) => `
        const fns = [], out = []
        for (let i = 0; i < 16; ++i) {
            const p = { x: i * 2 }
            if (i === 4) fns.push(() => [i, p.x])
            if (i === 9) fns.push(${capture})
            out.push(p.x)
        }
        for (let x of [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]) {
            ++x
            if (x === 4 || x === 9) fns.push(() => ++x)
            if (x === 6) continue
            out.push(x)
        }
        for (const x of [10, 11, 12, 13, 14, 15, 16, 17]) {
            try {
                if (x === 12) continue
                if (x === 16) break
            } finally {
                if (x === 14) fns.push(() => x)
                out.push(-x)
            }
        }
        JSON.stringify([out, fns.map(f => f()), fns.map(f => f())])
    `
    const source = loop('() => [i, p.x]')
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
    expectSameAsNode(loop('eval("() => [i, p.x]")'))
})

test('normal loop completion skips iterator close and abrupt completion performs it once', () => {
    const source = `
        const log = []
        const proto = Object.getPrototypeOf([][Symbol.iterator]())
        const a = [1,2,3,4,5,6]
        Object.defineProperty(proto, "return", {configurable: true, get() {
            log.push("get")
            return function() { log.push(this.next().value); return {} }
        }})
        for (const x of a) log.push(x)
        for (const x of a) { if (x === 4) break }
        try { for (const x of a) { if (x === 5) throw x } } catch (e) { log.push(e) }
        delete proto.return
        log.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('the same read, write and call sites follow descriptor and prototype changes', () => {
    const source = `
        const out = []
        const a = { f(){ return this.x + 1 } }, b = { f(){ return this.x + 2 } }
        const ps = [{x:1}, {b:2,x:3}, {a:1,b:2,x:4}, {a:1,b:2,c:3,x:5}]
        for (const p of ps) Object.setPrototypeOf(p, a)
        function step(p) { "use strict"; p.x = p.x + 1; out.push(p.x, p.f()) }
        for (let i = 0; i < 24; ++i) step(ps[i % 4])
        Object.setPrototypeOf(ps[0], b)
        step(ps[0])
        b.f = function(){ return this.x * 2 }
        step(ps[0])
        Object.defineProperty(a, "f", { get() { out.push("get"); return () => this.x * 3 } })
        step(ps[2])
        delete ps[1].x
        Object.defineProperty(a, "x", { get() { return 7 }, set(v) { out.push("set", v) } })
        step(ps[1])
        Object.defineProperty(ps[2], "x", { value: 77, writable: false })
        try { step(ps[2]) } catch (e) { out.push(e.name) }
        Object.preventExtensions(ps[3])
        step(ps[3])
        delete ps[3].x
        Object.setPrototypeOf(a, new Proxy({}, { get(){ out.push("proxy") } }))
        step(ps[3])
        const q = Object.create(new Proxy({}, {
            get(t, k) { out.push("proxy get", k); return k === "x" ? 10 : () => 6 },
            set(t, k, v) { out.push("proxy set", k, v); return true }
        }))
        step(q)
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('a cached property miss follows the live prototype and preserves the receiver', () => {
    const source = `
        const values = []
        function read(o, key) { return o[key] }
        const left = { tag: 1 }, right = { tag: 2 }
        const parent = { get field() { return this.tag + 10 } }
        const alternate = new Proxy({ field: 20 }, {
            get(target, key, receiver) {
                values.push(key)
                return receiver.tag + target[key]
            }
        })
        Object.setPrototypeOf(left, parent)
        Object.setPrototypeOf(right, null)
        for (let i = 0; i < 20; ++i) {
            if (i === 4) Object.setPrototypeOf(right, alternate)
            if (i === 8) Object.setPrototypeOf(left, { field: 5 })
            if (i === 12) right.field = 7
            if (i === 16) delete right.field
            values.push(read(left, "field"), read(right, "field"))
        }
        values.join()
    `
    compareSlices(source, runInNewContext(source))
})

test('ordinary layouts grow through inline storage and keep live descriptors after conversion', () => {
    const fields = Array.from({ length: 64 }, (_, i) => 'p' + i)
    const source = `
        function Record(v) { ${fields.map(k => 'this.' + k + ' = v').join('; ')} }
        const log = []
        function read(o) { return o.p0 + o.p3 + o.p4 + o.p31 + o.p63 }
        for (let i = 0; i < 10; ++i) {
            const a = new Record(i)
            const b = new Record(i + 1)
            const d = Object.getOwnPropertyDescriptor(a, "p3")
            a.p3++
            a.p64 = 5
            a.p65 = 6
            delete a.p0
            a.p0 = 2
            Object.defineProperty(b, "p4", { get() { return this.p63 + 3 } })
            log.push(d.value, a.p3, b.p3, read(a), read(b), Object.keys(a).slice(-3), Object.keys(b).length)
            if (i === 5) Object.defineProperty(Record.prototype, "p63", {
                set(v) { this.alt = v + 1 }, get() { return this.alt }
            })
        }
        const c = { p0: 0 }
        for (let i = 1; i <= 66; ++i) {
            const key = "p" + i
            c[key] = i
            if ([3, 4, 5, 63, 64, 65].includes(i)) {
                const d = Object.getOwnPropertyDescriptor(c, key)
                c[key] += 100
                log.push(d.value, Object.getOwnPropertyDescriptor(c, key).value, Object.keys(c).length)
            }
        }
        JSON.stringify([log, read(c)])
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('prototype reads check every link and the current descriptor at a reused dictionary position', () => {
    const source = `
        const out = []
        const base = { x: 7, y: 8, f() { return this.k + this.x } }
        const parent = Object.create(base)
        const a = { __proto__: parent, k: 10 }, b = { __proto__: parent, k: 20 }
        const { proxy, revoke } = Proxy.revocable(base, {
            get(o, k, receiver) { out.push("trap", k, receiver.k); return Reflect.get(o, k, receiver) }
        })
        function read(o, k) { return [o.x, o[k], o.f()] }
        for (let i = 0; i < 12; ++i) {
            if (i === 3) Object.defineProperty(parent, "x", { value: 4, writable: true, configurable: true })
            if (i === 4) parent.x = 5
            if (i === 5) Object.defineProperty(parent, "x", {
                get() { out.push("x", this.k); return this.k }, configurable: true
            })
            if (i === 6) { delete parent.x; parent.y = 12 }
            if (i === 7) Object.setPrototypeOf(parent, proxy)
            if (i === 8) revoke()
            if (i === 9) Object.setPrototypeOf(parent, base)
            if (i === 10) b.f = function () { return -this.k }
            if (i === 11) delete base.f
            for (const o of [a, b]) {
                try { out.push(read(o, i % 2 === 0 ? "x" : "y")) } catch (e) { out.push(e.name) }
            }
        }
        JSON.stringify(out)
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('shared data properties preserve key order, descriptors, identity and JSON semantics', () => {
    const source = `
        function make(i) { return { z:i, "11":i, "4":i, a:i, z:i+1 } }
        const a = make(4), b = make(9), out = []
        out.push(JSON.stringify(a), Object.getOwnPropertyNames(a), Object.getOwnPropertyDescriptor(a, "z").value)
        a.z = -0
        out.push(Object.is(Object.getOwnPropertyDescriptor(a, "z").value, -0), b.z)
        delete a.a
        a.c = 3
        a.a = 7
        const sym = Symbol("id")
        a[sym] = 8
        Object.defineProperty(a, "c", {enumerable:false})
        out.push(Object.keys(a), Object.getOwnPropertyNames(a), Reflect.ownKeys(a).at(-1) === sym)
        for (let i = 0; i < 40; i++) b["p" + i] = i
        Object.seal(b)
        b.p38++
        out.push(b.p38, delete b.p38, Object.isSealed(b), Object.keys(b).join())
        const p = JSON.parse('{"x":1,"2":3,"__proto__":5,"x":4,"1":6}')
        out.push(JSON.stringify(p), Object.getPrototypeOf(p) === Object.prototype)
        const f = Object.freeze(make(5))
        out.push(Reflect.set(f, "z", 0), f.z)
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('dense callbacks keep completed iterations when a later element needs JavaScript', () => {
    const source = `
        const out = []
        function test() {
            const a = Array.from({length: 48}, (_, i) => i)
            let sum = 0
            a.forEach(x => { sum += x })
            out.push(sum, a.filter(x => x % 3).reduce((s, x) => s + x, 0))
            out.push(a.map((x, i) => i - x).join())
            a[32] = { valueOf() { out.push("convert"); delete a[36]; a[39] = 90; return 51 } }
            out.push(a.map(x => x + 1).join())
            const records = a.map((x, i) => ({k: i % 5, i}))
            records[23] = { get k() { out.push("getter"); return 6 } }
            records[25] = new Proxy({k: 4}, {get(t, k) { out.push(k); return t[k] }})
            out.push(records.map(p => p.k).join())
            const b = Array.from({length: 32}, (_, i) => i)
            b[22] = 1n
            try { b.forEach(x => { sum += x }) } catch (e) { out.push(sum, e.name) }
        }
        test()
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('short comparisons preserve stable object order and resume at an observable property', () => {
    const source = `
        const out = []
        const data = Array.from({length: 65}, (_, i) => ({k: i * 7 % 9, i}))
        const byKey = (a, b) => a.k - b.k
        out.push(data.toSorted(byKey).map(x => x.i).join())
        let seen = false
        Object.defineProperty(data[39], "k", { get() { seen = true; return -1 } })
        out.push(data.sort(byKey).map(x => x.i).join(), seen)
        const nums = Array.from({length: 64}, (_, i) => i * 3 % 11)
        nums[41] = {valueOf() { throw new RangeError() }}
        try { nums.sort((a, b) => a - b) } catch (e) { out.push(e.name) }
        out.push(nums[0], nums[1], nums[63])
        out.join("|")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('long dense maps retain their per-write native work limit', () => {
    const vm = new RustVmSession()
    vm.loadSource('const list = new Array(2000).fill(3)')
    vm.runToCompletion()
    vm.loadSource('list.map(x => x + 1)')
    vm.exp.vm_set_limits(0, 1000, 1e8, 100_000)
    expect(() => vm.runToCompletion(1_000_000)).toThrow('LimitExceeded(Work)')
    vm.dispose()
})

test('merge comparisons can reenter sorting and throw during conversion', () => {
    const source = `
        const out = []
        for (const n of [0, 1, 2, 3, 4, 7, 9, 13, 16, 17]) {
            const a = Array.from({length:n}, (_, i) => ({k: (i * 7) % 4, i}))
            const sorted = a.toSorted((x, y) => ({ valueOf() { return x.k - y.k } }))
            out.push(sorted.map(o => o.i).join())
        }
        const a = [3, , 1, undefined, 2, 1]
        let once = true
        a.sort((x, y) => {
            if (once) {
                once = false
                a[0] = 77
                out.push(new Int16Array([4, 0, 3]).sort((x, y) => y - x).join())
            }
            return x - y
        })
        out.push(a.join(), 4 in a, 5 in a)
        try { a.sort(() => 1n) } catch (e) { out.push(e.name) }
        out.push(a.toSorted(() => NaN).join(), a.join())
        out.join("/")
    `
    compareSlices(source, runInNewContext(source))
    expectSameAsNode(source)
})

test('single steps preserve outer binding references, uninitialized reads and short-circuit assignments', () => {
    const source = `
        const out = []
        function run(first) {
            let saved
            function change(value) {
                saved ??= next
                next += value
                return [saved, next, first]
            }
            try { change(42) } catch (e) { out.push(e.name) }
            let next = first
            for (let i = 0; i < 12; ++i) {
                const before = next
                out.push(...change(i), before, Object.is(saved, -0))
                if (i === 6) saved = null
            }
        }
        run(-0)
        run(1.25)
        out.join()
    `
    compareSlices(source, runInNewContext(source))
})

test('single steps read fresh and cached literals across eval and generator calls', () => {
    const source = `
        function values() {
            return [1 / -0, 1 / 0, 0.125, -9, 42, 12345678901234567890n, "a\\ud800b"].join("|")
        }
        function* pairs(a = values()) { yield a; yield values() }
        const out = []
        for (let i = 0; i < 4; ++i) out.push(values(), ...pairs(), eval("values()"))
        JSON.stringify(out)
    `
    const vm = new RustVmSession()
    vm.loadSource(source)
    expect(vm.runToCompletion(1)).toBe(runInNewContext(source))
    vm.dispose()
})

test('typed array searches handle offset views, duplicate matches and partial groups in both directions', () => {
    const program = (scalar: boolean) => `
        const out = []
        for (const C of [Uint8Array, Int16Array, Uint32Array, Float16Array, Float32Array, Float64Array, BigInt64Array]) {
            const asValue = C === BigInt64Array ? BigInt : Number
            const a = new C([-2, 3, -2, 5, 7, -2, -2, 4, 7, 3, 7, 3, 3, -2, 9].map(x => asValue(x)))
            for (let len = 0; len < a.length; ++len) {
                const view = a.subarray(1, 1 + len)
                const list = ${scalar ? 'Array.from(view)' : 'view'}
                for (const key of [asValue(-2), asValue(7), asValue(9), asValue(6)]) {
                    for (const from of [-5, -1, 0, 1, 3, len - 1, len]) {
                        out.push(list.indexOf(key, from), list.lastIndexOf(key, from), list.includes(key, from))
                    }
                }
            }
        }
        out.join()
    `
    expect(evalRustVm(program(false))).toBe(runInNewContext(program(true)))
})

test('Float16 searches compare exact values, signed zeros and different NaN payloads', () => {
    expect(evalRustVm(`
        const bits = new Uint16Array([0xbc00, 0x8000, 0, 0x7e01, 0xfc01, 1, 0xfc00])
        const a = new Float16Array(bits.buffer)
        ;[a.includes(-1), a.indexOf(-1), a.lastIndexOf(-1), a.indexOf(-1.0001),
          a.indexOf(0), a.lastIndexOf(-0), a.includes(NaN), a.indexOf(NaN),
          a.indexOf(2 ** -24), a.indexOf(-Infinity)].join()
    `)).toBe('true,0,0,-1,1,2,true,-1,5,6')
})

test('a large argument list can cross several stack growth boundaries', () => {
    const args = Array.from({ length: 8201 }, (_, i) => i).join(',')
    expectSameAsNode(`function last() { return arguments[8200] } last(${args})`)
})

test.each([
    ['conditional jumps with object coercion, changing types and a TDZ error', `
        let out = [], calls = 0
        function check(x) { if (x < 3) return true; if (x >= 4) return false; return x }
        for (const v of [1, 5, 2.5, -0, "0", false, 2n, NaN, { valueOf() { calls++; return 1 } }]) out.push(check(v))
        try { if (y < 1) out.push(y); let y = 0 } catch (e) { out.push(e.name) }
        out.push(calls); out.join()
    `],
    ['named functions keep their own identity and activation', `
        const make = n => function inner(x) { return x > 0 ? inner(x-1) : [n, inner] }
        const a = make(1), b = make(2)
        const out = []
        for (let i = 0; i < 8; i++) out.push(a(i)[1] === a, b(i)[1] === b, a(i)[0], b(i)[0])
        out.join()
    `],
    ['different receivers, duplicate parameters, missing arguments and captured loop bindings', `
        function pick(x, x, z) { var local = x; return [this.n, x, z, local].join(":") }
        let out = [], fns = []
        for (let i = 0; i < 12; ++i) {
            const p = { n:i, pick }
            out.push(p.pick(i, i + 1, i + 2), p.pick(i))
            fns.push(() => i)
        }
        out.join() + "/" + fns.map(f => f()).join()
    `],
    ['fresh closures and home objects at the same function entry', `
        function make(x) {
            const base = {get y() { return x }}
            return { __proto__:base, value(z) { return super.y + z + x } }
        }
        const items = []
        for (let i = 0; i < 10; i++) items.push(make(i))
        items.map((p, i) => p.value(i)).join()
    `],
    ['changing data properties, order, prototypes and accessors at a warm site', `
        'use strict'
        const p = { a:0, b:1, x:2 }, q = { x:3, b:4 }
        function read(o) { return o.x }
        function write(o, v) { o.x = v }
        const out = []
        for (let i = 0; i < 30; i++) { write(p, i); out.push(read(p), read(q)) }
        delete p.b; p.b = 5
        delete p.x; Object.setPrototypeOf(p, { x:6 }); out.push(read(p))
        Object.defineProperty(p, "x", { configurable:true, get() { return this.b }, set(v) { this.b = v + 1 } })
        write(p, 7); out.push(read(p))
        Object.defineProperty(p, "x", { value:8, writable:false })
        try { write(p, 9) } catch (e) { out.push(e.name) }
        out.push(read(p), read(new Proxy(p, {get() { return 99 }})))
        out.join()
    `],
    ['built-in iterators reflect holes, prototype lookups and mutations', `
        const a = [1, 2, 3, 4], out = []
        const proto = Object.create(Array.prototype, {1:{get() { out.push("getter"); return 7 }}})
        Object.setPrototypeOf(a, proto)
        for (const v of a) {
            out.push(v)
            if (v === 1) { delete a[1]; delete a[2]; a.push(8) }
        }
        const m = new Map([[1, 10], [2, 20]])
        for (const [k, v] of m) {
            out.push(k, v)
            if (k === 1) { m.delete(2); m.set(3, 30) }
        }
        for (const c of "A😂B") out.push(c)
        out.join()
    `],
    ['a custom iterator observes next, result getters and close on break or throw', `
        const trace = []
        const custom = {
            [Symbol.iterator]() {
                let i = 0
                return {
                    next() { return { get value() { trace.push("value"); return ++i }, get done() { trace.push("done"); return i > 2 } } },
                    return() { trace.push("closed"); return {} }
                }
            }
        }
        for (let round = 0; round < 4; round++) {
            try {
                for (const value of custom) {
                    trace.push(value)
                    if (round === 1) break
                    if (round === 2) throw "stop"
                }
            } catch (error) { trace.push(error) } finally { trace.push("finally") }
        }
        trace.join()
    `],
    ['inherited array elements and mutation during callbacks', `
        const a = [1, 2, 3, 4, 5], out = []
        const proto = Object.create(Array.prototype)
        Object.setPrototypeOf(a, proto)
        a.forEach((x, i) => {
            out.push(x)
            if (i === 0) { delete a[1]; proto[1] = 12; delete a[2] }
            if (i === 3) { delete a[4]; Object.defineProperty(proto, "4", { get() { return 14 } }) }
        })
        out.join()
    `],
    ['callbacks preserve hole checks, mutation order and species hooks', `
        const log = []
        class A extends Array {
            static get [Symbol.species]() {
                return function(n) {
                    log.push("created:" + n)
                    return new Proxy([], {defineProperty(o, k, d) {
                        log.push("set:" + k)
                        return Reflect.defineProperty(o, k, d)
                    }})
                }
            }
        }
        for (const name of ["map", "filter", "forEach", "some", "every", "reduce"]) {
            const a = new A(1, 2, 3, 4, 5)
            delete a[1]
            const target = new Proxy(a, {has(o,k){log.push("has:" + k);return k in o}})
            function cb(v, i) {
                log.push(v)
                if (i === 0) { delete a[2]; a[0] = 8; a[3] = 14; a.push(6) }
                return name !== "some"
            }
            const result = name === "reduce" ? target.reduce((s,v,i)=>s+cb(v,i),0) : target[name](cb)
            log.push(String(result))
        }
        log.join("/")
    `],
    ['sort checks the destination again after comparison', `
        "use strict"
        const log = []
        for (const mode of ["getter", "setter", "frozen", "shorter", "longer"]) {
            const a = [3, 2, 1]
            let changed = false
            try {
                a.sort((x, y) => {
                    if (!changed) {
                        changed = true
                        if (mode === "getter") Object.defineProperty(a, 1, {get() {return 42}})
                        if (mode === "setter") {
                            delete a[1]
                            Object.setPrototypeOf(a, Object.create(Array.prototype, {1:{set(x){log.push("setter",x)}}}))
                        }
                        if (mode === "frozen") Object.freeze(a)
                        if (mode === "shorter") a.length = 1
                        if (mode === "longer") a.push(77)
                    }
                    return x - y
                })
            } catch (e) { log.push(e.name) }
            log.push(a.join(), Object.hasOwn(a, 1))
        }
        const pairs = [{id:1}, {id:2}, {id:3}, {id:4}, {id:5}]
        log.push(pairs.toSorted(() => -0).map(v=>v.id).join())
        log.join("/")
    `],
    ['resizable and detached views, conversions and numeric kinds', `
        const buf = new ArrayBuffer(8, {maxByteLength:16})
        const a = new Uint16Array(buf, 2), b = new BigInt64Array(1), out = []
        for (let i = 0; i < 10; i++) { a[1] = i; b[0] = BigInt(i); out.push(a[1], b[0]) }
        buf.resize(2); a[1] = 99; out.push(a[1])
        buf.resize(8); a[1] = { valueOf() { return 300 } }; out.push(a[1])
        try { b[0] = 2 } catch (e) { out.push(e.name) }
        buf.transfer(); a[1] = 333; out.push(a[1])
        out.join()
    `],
    ['indexOf, lastIndexOf and includes compare numbers, objects, BigInts and holes', `
        const obj = {}, needle = 3n ** 53n, out = []
        const a = [1, 1 / 1, -0, , NaN, needle, 2 ** 40, obj, 0, NaN]
        for (const v of [1, 1 / 1, -0, 0, NaN, 3n ** 53n, 2 ** 40, obj, {}, undefined, "1"]) {
            for (const from of [-99, -4, 0, 3, 11, Infinity]) {
                out.push(a.indexOf(v, from), a.lastIndexOf(v, from), a.includes(v, from))
            }
        }
        const proto = Object.create(Array.prototype, {3:{get() { out.push("inherited"); return 9 }}})
        Object.setPrototypeOf(a, proto)
        out.push(a.indexOf(9), a.lastIndexOf(9), a.includes(9))
        out.join()
    `],
    ['holes and overlap in array copies', `
        const a = [1, , 2, 3, , 4]
        a.copyWithin(2, 0, 4)
        const b = a.toSpliced(1, 3, "new"), c = a.toReversed()
        const show = x => Object.keys(x).join("") + ":" + x.join("-")
        ;[show(a), show(b), show(c), show(a.copyWithin(0, 2)), show(a.fill(7, 4, 2))].join("/")
    `],
    ['typed-array range checks, equality and integer wrapping', `
        const values = [0, -0, 1, -1, 0.1, -0.75, 255.5, 65535, 2**32+3, -(2**40)-3.5, 2**63, 1e100, Infinity, NaN]
        const out = values.map(v => v | 0)
        for (const T of [Int8Array, Uint8ClampedArray, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array]) {
            const v = new T(values)
            out.push(v.join(" "), v.join("漢"))
            for (const n of values) out.push(v.includes(n), v.indexOf(n), v.lastIndexOf(n))
        }
        const b = new BigUint64Array([0n, -1n, 3n])
        out.push(b.join(), b.includes(-1n), b.indexOf(2n**64n), b.lastIndexOf(2n**64n-1n))
        out.join("/")
    `],
    ['typed-array copies across overlapping views and distinct buffers', `
        const a = new Uint8Array([1,2,3,4,5,6,7,8])
        a.set(a.subarray(0, 5), 2)
        const out = [a.join()]
        const b = new Uint16Array(a.buffer)
        b.set(a.subarray(0, 3), 1)
        out.push(b.join())
        const c = new Float32Array(5)
        c.set(b, 1)
        out.push(c.reverse().join())
        const bits = new Uint32Array([0x7fc01234, 0x80000000, 1])
        const d = new Float32Array(3)
        d.set(new Float32Array(bits.buffer))
        out.push(new Uint32Array(d.reverse().buffer).join())
        out.join("/")
    `],
    ['collection method receivers and replaced size accessors', `
        const m = new Map(), s = new Set(), out = []
        for (let i = 0; i < 8; i++) {
            m.set(i, i+1); s.add(i)
            out.push(m.get(i), s.has(i), m.size, s.size)
        }
        m.get = function(k) { return k * 3 }
        Object.defineProperty(s, "size", { get() { return 42 } })
        const parent = Object.create(Map.prototype, {size:{get(){ return this.get(2) }}})
        Object.setPrototypeOf(m, parent)
        out.push(m.get(3), m.size, s.size)
        try { Map.prototype.has.call(s, 0) } catch (e) { out.push(e.name) }
        try { Set.prototype.add.call(new Proxy(s, {}), 9) } catch (e) { out.push(e.name) }
        out.join()
    `],
    ['string indexes, prototype fallback and observable coercions', String.raw`
        const s = "a\uD834\uDD1Eb", log = []
        Object.defineProperty(String.prototype, "5", {get() { log.push("getter"); return "end" }})
        const pos = {valueOf() { log.push("pos"); return 1 }}
        const rhs = {[Symbol.toPrimitive](hint) { log.push(hint); return "obj" }}
        const values = [s[1], s[2], s[5], s[-1], s.slice(pos), s.substring(3, 1), s.includes("a", pos)]
        let text = s + 2 + rhs
        text += rhs
        try { text += Symbol() } catch (e) { log.push(e.name) }
        JSON.stringify([values, text, log])
    `],
    ['SameValueZero, deleted entries and set result order', `
        const obj = {}, n = 2n**80n
        const a = new Set([obj, 1, -0, NaN, n, "x", 1, 2, 3, 4, 5, 6, 7, 8])
        const b = new Set([2, NaN, 0, 1n << 80n, obj, "b", 0])
        const map = new Map([[0,1], [-0,2], [NaN,3], [n,4], [obj,5]])
        a.delete(1); a.add(1); b.delete(obj); b.add(obj)
        map.set(1n << 80n, 7); map.set(NaN, 8)
        const show = s => Array.from(s).join()
        ;[show(a.union(b)), show(a.intersection(b)), show(a.difference(b)), show(b.symmetricDifference(a)),
          a.isSupersetOf(b), b.isSubsetOf(a), a.isDisjointFrom(b), map.size, map.get(0), map.get(n), map.get(NaN)].join("/")
    `],
    ['plain and regular expression replacement with empty matches and templates', `
        const out = []
        for (const s of ["ababa", "a漢b🍎", "é", ""]) {
            for (const r of ["", "x", "漢", "$$", "$&", "x$1y"]) {
                out.push(s.replaceAll("a", r), s.replaceAll("", r), s.replace(/(a)?b/g, r), s.replace(/(?:)/gu, r))
            }
        }
        JSON.stringify(out)
    `],
    ['surrogate pairs, unpaired units, escapes and JSON number spellings', String.raw`
        const s = "aé漢\uD834\uDD1E\uD800-\uDC00\n\t\"\\"
        const obj = JSON.parse('{"a":-0,"b":-123456789,"c":1000000000,"d":1.25e3,"e":"a\\n\\u0031"}')
        const parts = [s, s.at(2), s.codePointAt(3), s.slice(4, -2), s.substring(2, 0),
            s.indexOf("é"), s.lastIndexOf("漢"), s.split("-"), s.split(""), s.trim()]
        JSON.stringify([obj, Object.is(obj.a, -0), parts, JSON.parse(JSON.stringify(parts))])
    `],
    ['objects, environments, arrays and weak tables updated between collections', `
        const owner = {}, list = [], table = new Map(), weak = new WeakMap(), out = []
        let read, temp
        for (let i = 0; i < 12; i++) {
            const captured = {n:i}
            read = () => captured.n
            owner.x = {n:i+1}
            list[0] = {n:i+2}
            table.set(owner, {n:i+3})
            weak.set(owner, {n:i+4})
            for (let j = 0; j < 9000; j++) temp = {j}
            out.push(read(), owner.x.n, list[0].n, table.get(owner).n, weak.get(owner).n, temp.j)
        }
        out.join()
    `],
])('%s', (_name, source) => expectSameAsNode(source))

describe('Rust linear-memory Wasm VM conformance', () => {
    test('arithmetic, bitwise, shifts, exponentiation, and equality', () => {
        expectSameAsNode('1 + 2 * 3 - 4 / 2')
        expectSameAsNode('(10 % 3) + (2 ** 10)')
        expectSameAsNode('(-1 >>> 0) + (0x1234 & 0xff) + (1 << 5) + (-16 >> 2) + (~5) + (3 ^ 6) + (4 | 2)')
        expectSameAsNode('(-0) === 0 && Object.is(-0, -0) && !Object.is(-0, 0) && Object.is(NaN, NaN)')
        expectSameAsNode('(null == undefined) && !(null === undefined) && ("42" == 42) && !("42" === 42)')
        expectSameAsNode('typeof 1 + "," + typeof "a" + "," + typeof true + "," + typeof null + "," + typeof undefined + "," + typeof ({}) + "," + typeof (() => {})')
        expectSameAsNode('typeof undeclaredIdentifierShouldBeUndefined')
        expectSameAsNode('let x = 5; let a = x++; let b = ++x; let c = x--; let d = --x; a * 1000 + b * 100 + c * 10 + d')
        expectSameAsNode('let x = 10; x += 5; x -= 3; x *= 2; x /= 4; x')
    })

    test('control flow, short-circuiting, switch, and loops', () => {
        expectSameAsNode(`
            let out = 0;
            for (let i = 0; i < 10; i++) {
                if (i === 3) continue;
                if (i === 8) break;
                out += i;
            }
            out
        `)
        expectSameAsNode(`
            function classify(n) {
                switch (n) {
                    case 1: return "one";
                    case 2:
                    case 3: return "two-or-three";
                    default: return "other";
                }
            }
            classify(1) + "|" + classify(2) + "|" + classify(3) + "|" + classify(9)
        `)
        expectSameAsNode('(0 || "fallback") + ":" + (1 && "ok") + ":" + (false ? "no" : "yes")')
    })

    test('closures, block scoping, TDZ, const, rest and default params', () => {
        expectSameAsNode(`
            const fns = [];
            for (let i = 0; i < 5; i++) {
                fns.push(() => i * i);
            }
            fns[0]() + fns[1]() + fns[2]() + fns[3]() + fns[4]()
        `)
        expectSameAsNode(`
            function sum(first = 10, ...rest) {
                let s = first;
                for (let i = 0; i < rest.length; i++) s += rest[i];
                return s;
            }
            sum() + sum(1, 2, 3, 4)
        `)
        expectSameAsNode(`
            let caught = "";
            try {
                const c = 1;
                c = 2;
            } catch (e) {
                caught = e.name;
            }
            caught
        `)
        expectSameAsNode(`
            let caught = "";
            try {
                let x = y;
                let y = 1;
            } catch (e) {
                caught = e.name;
            }
            caught
        `)
    })

    test('try / catch / finally unwinding across functions and returns', () => {
        expectSameAsNode(`
            const log = [];
            function inner() {
                try {
                    log.push("try");
                    throw new RangeError("boom");
                } finally {
                    log.push("inner-finally");
                }
            }
            try {
                inner();
            } catch (e) {
                log.push("catch:" + e.name + ":" + e.message);
            } finally {
                log.push("outer-finally");
            }
            log.join("|")
        `)
        expectSameAsNode(`
            let side = 0;
            function f() {
                try {
                    return 42;
                } finally {
                    side = 99;
                }
            }
            f() * 100 + side
        `)
        expectSameAsNode(`
            function overrideReturn() {
                try {
                    return 1;
                } finally {
                    return 2;
                }
            }
            overrideReturn()
        `)
    })

    test('objects, prototypes, getters/setters, spread/rest, and Object builtins', () => {
        expectSameAsNode(`
            const base = { greet() { return "hi " + this.name; } };
            const obj = Object.create(base);
            obj.name = "flat";
            obj.greet() + "|" + ("greet" in obj) + "|" + Object.hasOwn(obj, "name") + "|" + Object.hasOwn(obj, "greet")
        `)
        expectSameAsNode(`
            const o = {
                _v: 10,
                get v() { return this._v * 2; },
                set v(x) { this._v = x + 1; }
            };
            const before = o.v;
            o.v = 20;
            before + ":" + o.v
        `)
        expectSameAsNode(`
            const a = { x: 1, y: 2, z: 3 };
            const { y, ...rest } = a;
            const b = { ...rest, w: y * 10 };
            JSON.stringify(Object.keys(b)) + "|" + JSON.stringify(b)
        `)
        expectSameAsNode(`
            const o = { a: 1, b: 2 };
            delete o.a;
            ("a" in o) + ":" + ("b" in o)
        `)
    })

    test('classes, inheritance, super, and instanceof', () => {
        expectSameAsNode(`
            class Animal {
                constructor(name) {
                    this.name = name;
                }
                speak() {
                    return this.name + " makes a noise";
                }
            }
            class Dog extends Animal {
                constructor(name, breed) {
                    super(name);
                    this.breed = breed;
                }
                speak() {
                    return super.speak() + " (woof, " + this.breed + ")";
                }
            }
            const d = new Dog("Rex", "Corgi");
            d.speak() + "|" + (d instanceof Dog) + "|" + (d instanceof Animal)
        `)
    })

    test('arrays, spread, destructuring, and non-reentrant callback builtins', () => {
        expectSameAsNode(`
            const a = [1, 2, 3];
            a.push(4, 5);
            const last = a.pop();
            const first = a.shift();
            a.unshift(0);
            const b = [...a, last, first];
            b.join("-")
        `)
        expectSameAsNode(`
            const nums = [1, 2, 3, 4, 5, 6];
            const mapped = nums.map(x => x * 2);
            const evens = mapped.filter(x => x % 4 === 0);
            const sum = evens.reduce((acc, x) => acc + x, 0);
            const has8 = evens.some(x => x === 8);
            const allPos = evens.every(x => x > 0);
            const found = evens.find(x => x > 5);
            const idx = evens.findIndex(x => x > 5);
            JSON.stringify({ mapped, evens, sum, has8, allPos, found, idx })
        `)
        expectSameAsNode(`
            function add(a, b) { return this.base + a + b; }
            add.call({ base: 100 }, 20, 3) + add.apply({ base: 10 }, [4, 5])
        `)
    })

    test('for..of, for..in, strings, Math, Map, Set, WeakMap, TypedArray, JSON', () => {
        expectSameAsNode(`
            let s = 0;
            for (const x of [10, 20, 30]) s += x;
            let chars = "";
            for (const c of "abc") chars += c + ".";
            const obj = { a: 1, b: 2 };
            let keys = "";
            for (const k in obj) keys += k;
            s + "|" + chars + "|" + keys
        `)
        expectSameAsNode(`
            const s = "  Hello, World!  ".trim().toLowerCase().replace("world", "rust");
            s.startsWith("hello") + "|" + s.endsWith("rust!") + "|" + s.split(", ").join("::") + "|" + s.slice(0, 5)
        `)
        expectSameAsNode(`
            Math.floor(3.9) + Math.ceil(3.1) + Math.round(2.5) + Math.abs(-7) + Math.max(1, 9, 3) + Math.min(4, 2, 8) + Math.imul(3, 4)
        `)
        expectSameAsNode(`
            const m = new Map();
            m.set("a", 1).set("b", 2);
            const st = new Set();
            st.add(10).add(20).add(10);
            const wm = new WeakMap();
            const k = {};
            wm.set(k, 99);
            m.size + m.get("b") + st.size + (st.has(20) ? 1 : 0) + wm.get(k)
        `)
        expectSameAsNode(`
            const buf = new ArrayBuffer(16);
            const i32 = new Int32Array(buf);
            i32[0] = 42;
            i32[1] = -7;
            const f64 = new Float64Array(2);
            f64[0] = 1.5;
            f64[1] = 2.25;
            i32.length + ":" + i32[0] + ":" + i32[1] + ":" + (f64[0] + f64[1])
        `)
        expectSameAsNode(`
            const parsed = JSON.parse('{"a":[1,true,null,"hi"],"b":3.5}');
            JSON.stringify(parsed)
        `)
    })

    test('fuel-metered stepping and mid-execution binary snapshot/restore', () => {
        const sess = new RustVmSession()
        try {
            sess.loadSource(`
                const arr = [1, 2, 3, 4, 5];
                const doubled = arr.map(x => x * 2 + 1);
                let total = 0;
                for (let i = 0; i < doubled.length; i++) total += doubled[i];
                total
            `)
            // Step with small fuel so it yields mid-execution (inside Array.prototype.map!)
            const st1 = sess.step(80)
            expect(st1).toBe(RUST_VM_STATUS_YIELD_FUEL)

            const snap = sess.snapshot()
            expect(snap.byteLength).toBeGreaterThan(32)

            // Restore into an independent VM and run both to completion
            const restored = RustVmSession.restore(snap)
            try {
                const origRes = sess.runToCompletion()
                const restRes = restored.runToCompletion()
                expect(origRes).toBe(35)
                expect(restRes).toBe(35)
            } finally {
                restored.dispose()
            }
        } finally {
            sess.dispose()
        }
    })

    test('non-reentrant host-call trampoline', () => {
        const calls: unknown[][] = []
        const result = evalRustVm(
            `
                let sum = 0;
                for (let i = 1; i <= 5; i++) {
                    sum += hostMul(i, 10);
                }
                sum
            `,
            {
                hostMul: (a, b) => {
                    calls.push([a, b])
                    return (a as number) * (b as number)
                },
            },
        )
        expect(result).toBe(150)
        expect(calls).toEqual([
            [1, 10],
            [2, 10],
            [3, 10],
            [4, 10],
            [5, 10],
        ])
    })

    test('Symbol and BigInt conformance', () => {
        expectSameAsNode(`
            const s1 = Symbol("a");
            const s2 = Symbol("a");
            const g1 = Symbol.for("shared");
            const g2 = Symbol.for("shared");
            const o = { [s1]: 10, [g1]: 20 };
            (s1 !== s2) + "|" + (g1 === g2) + "|" + Symbol.keyFor(g1) + "|" + o[s1] + "|" + o[g2] + "|" + typeof Symbol.iterator + "|" + Object.getOwnPropertySymbols(o).length
        `)
        expectSameAsNode(`
            const a = 123456789012345678901234567890n;
            const b = 987654321098765432109876543210n;
            const c = (a + b).toString();
            const d = (2n ** 100n).toString();
            const e = (b / a).toString() + ":" + (b % a).toString();
            const f = (10n == 10) + ":" + (10n === 10) + ":" + (10n === 10n);
            c + "|" + d + "|" + e + "|" + f
        `)
    })

    test('eval() and Function() dynamic compilation trampoline', () => {
        expectSameAsNode(`
            let x = 10;
            const r1 = eval("x + 32");
            const fn = new Function("a", "b", "return a * b + 1");
            const r2 = fn(6, 7);
            let caught = "";
            try { eval("function ("); } catch (e) { caught = e.name; }
            r1 + "|" + r2 + "|" + caught
        `)
    })

    test('ToPrimitive coercion, boxed primitives, and Function.prototype.bind', () => {
        expectSameAsNode(`
            const a = { valueOf() { return 10; } };
            const b = { valueOf() { return {}; }, toString() { return "20"; } };
            const c = { [Symbol.toPrimitive](hint) { return hint === "number" ? 5 : "five"; } };
            function mul(x, y) { return this.k * x * y; }
            const bound = mul.bind({ k: 2 }, 3);
            (a + 5) + "|" + (1 + b) + "|" + (c * 4) + "|" + (Object(2n) + 3n).toString() + "|" + bound(7)
        `)
    })

    test('custom Symbol.iterator, Array iterators, and Generators (yield/next/return/throw)', () => {
        expectSameAsNode(`
            const range = {
                from: 1,
                to: 4,
                [Symbol.iterator]() {
                    let cur = this.from;
                    const end = this.to;
                    return {
                        next() {
                            return cur <= end ? { value: cur++, done: false } : { value: undefined, done: true };
                        }
                    };
                }
            };
            let s = 0;
            for (const x of range) s += x;
            const keys = [];
            for (const k of ["a", "b"].keys()) keys.push(k);
            const entries = [];
            for (const [i, v] of ["x", "y"].entries()) entries.push(i + ":" + v);
            s + "|" + keys.join(",") + "|" + entries.join(",")
        `)
        expectSameAsNode(`
            function* gen(start) {
                const a = yield start;
                const b = yield start + a;
                return a * b;
            }
            const g = gen(10);
            const r1 = g.next();
            const r2 = g.next(5);
            const r3 = g.next(3);
            const r4 = g.next();
            JSON.stringify([r1, r2, r3, r4])
        `)
        expectSameAsNode(`
            function* count(n) {
                for (let i = 0; i < n; i++) yield i * 2;
            }
            const out = [];
            for (const v of count(5)) out.push(v);
            out.join(",")
        `)
    })

    test('RegExp (regress), Reflect, with statement, and BigInt relational comparisons', () => {
        expectSameAsNode(`
            const re = /([a-z]+)(\\d+)/gi;
            const m1 = re.exec("foo12 bar34");
            const m2 = re.exec("foo12 bar34");
            const m3 = re.exec("foo12 bar34");
            const replaced = "a1b2c3".replace(/\\d/g, "#");
            const matched = "x10 y20".match(/\\d+/g).join(",");
            [m1[0], m1[1], m1[2], m2[0], m3 === null, replaced, matched].join("|")
        `)
        expectSameAsNode(`
            const obj = { a: 10, b: 20 };
            let sum = 0;
            with (obj) {
                sum = a + b;
            }
            const hasA = Reflect.has(obj, "a");
            Reflect.deleteProperty(obj, "a");
            sum + "|" + hasA + "|" + Reflect.has(obj, "a") + "|" + (0n < 1n) + "|" + (0n < 0.0001) + "|" + (1n < Infinity)
        `)
    })

    test('Promise, microtask queue, async/await, and all 11 TypedArrays', () => {
        const sess = new RustVmSession()
        try {
            const log: unknown[] = []
            sess.defineHostCapability('record', (v) => {
                log.push(v)
                return undefined
            })
            sess.loadSource(`
                async function compute(x) {
                    const a = await Promise.resolve(x * 2);
                    const b = await new Promise(res => res(a + 5));
                    return b;
                }
                compute(10).then(v => record(v));
                Promise.reject("err1").catch(e => record(e === "err1" ? 99 : 0));
                const f32 = new Float32Array(2);
                f32[0] = 1.5;
                const u8c = new Uint8ClampedArray(2);
                u8c[0] = 300;
                u8c[1] = -5;
                record(f32[0] + u8c[0] + u8c[1]);
                0
            `)
            sess.runToCompletion()
            sess.drainMicrotasks()
            expect(log).toEqual([256.5, 99, 25])
        } finally {
            sess.dispose()
        }
    })

    test('Promise combinators, thenables, async try/catch, Date, and globalThis sync', () => {
        const sess = new RustVmSession()
        try {
            const log: unknown[] = []
            sess.defineHostCapability('record', (v) => {
                log.push(v)
                return undefined
            })
            sess.loadSource(`
                globalThis.sharedVal = 10;
                sharedVal += 5;
                record(globalThis.sharedVal);

                const d = new Date(Date.UTC(2024, 0, 15, 12, 30, 45, 500));
                record(d.getUTCFullYear() * 100 + d.getUTCMonth() + 1);
                record(d.toISOString() === "2024-01-15T12:30:45.500Z" ? 1 : 0);

                Promise.all([Promise.resolve(1), 2, { then(res) { res(3); } }]).then(arr => {
                    record(arr[0] + arr[1] + arr[2]);
                });
                Promise.race([Promise.resolve(77), Promise.reject("no")]).then(v => record(v));
                Promise.any([Promise.reject("a"), Promise.resolve(88)]).then(v => record(v));

                async function withTry() {
                    let caught = 0;
                    try {
                        await Promise.reject(42);
                    } catch (e) {
                        caught = e;
                    } finally {
                        caught += 1;
                    }
                    return caught;
                }
                withTry().then(v => record(v));
                0
            `)
            sess.runToCompletion()
            sess.drainMicrotasks()
            expect(log).toEqual([15, 202401, 1, 77, 88, 43, 6])
        } finally {
            sess.dispose()
        }
    })

    test('Proxy, Proxy.revocable, full Reflect, and Object descriptor builtins', () => {
        expectSameAsNode(`
            const target = { a: 10 };
            const p = new Proxy(target, {
                get(t, k) { return k in t ? t[k] * 2 : -1; },
                set(t, k, v) { t[k] = v + 1; return true; },
            });
            p.b = 5;
            const r1 = p.a + "|" + p.b + "|" + p.missing;

            const fnP = new Proxy(function(x, y) { return x + y; }, {
                apply(t, thisArg, args) { return t.apply(thisArg, args) * 10; },
            });
            const r2 = fnP(2, 3);

            const rev = Proxy.revocable({ x: 1 }, {});
            const beforeRev = rev.proxy.x;
            rev.revoke();
            let revThrew = false;
            try { rev.proxy.x; } catch (e) { revThrew = e instanceof TypeError; }

            const r3 = Reflect.get({ k: 7 }, "k") + "|" + Reflect.apply((a, b) => a - b, null, [9, 4]);
            function Box(v) { this.v = v; }
            const box = Reflect.construct(Box, [42]);
            const sealed = Object.seal({ z: 1 });
            const fe = Object.fromEntries([["x", 1], ["y", 2]]);
            const arrLenDesc = Object.getOwnPropertyDescriptor([1, 2, 3], "length");
            r1 + "|" + r2 + "|" + beforeRev + "|" + revThrew + "|" + r3 + "|" + box.v + "|" + Object.isSealed(sealed) + "|" + (fe.x + fe.y) + "|" + arrLenDesc.value + "|" + arrLenDesc.writable + "|" + arrLenDesc.configurable
        `)
    })

    test('class public/private fields, private methods/accessors, static blocks, and #in', () => {
        expectSameAsNode(`
            class Counter {
                static total = 0;
                static #secret = 100;
                static {
                    Counter.total += 10;
                    Counter.#secret += 5;
                }
                count = 1;
                #value = 2;
                constructor(delta) {
                    this.#value += delta;
                }
                #double() {
                    return this.#value * 2;
                }
                get #extra() {
                    return this.#value + 1;
                }
                set #extra(v) {
                    this.#value = v;
                }
                read() {
                    this.#extra = this.#extra + 1;
                    return this.count + this.#double();
                }
                static hasPrivate(obj) {
                    return (#value in obj) + "|" + Counter.#secret + "|" + Counter.total;
                }
            }
            const c = new Counter(3);
            c.read() + "|" + Counter.hasPrivate(c) + "|" + Counter.hasPrivate({})
        `)
    })

    test('yield*, for-await-of, and Explicit Resource Management (using / Symbol.dispose / SuppressedError)', () => {
        expectSameAsNode(`
            function* inner() { yield 2; yield 3; return 99; }
            function* outer() {
                yield 1;
                yield* [10, 20];
                const ret = yield* inner();
                yield ret;
            }
            const ys = [];
            for (const x of outer()) ys.push(x);

            const order = [];
            {
                using a = { [Symbol.dispose]() { order.push("A"); } };
                using b = { [Symbol.dispose]() { order.push("B"); } };
                order.push("body");
            }
            const sup = new SuppressedError("e2", "e1", "both");
            ys.join(",") + "|" + order.join(",") + "|" + sup.error + "|" + sup.suppressed + "|" + sup.message
        `)
    })

    test('DataView, ArrayBuffer.slice, TypedArray methods, String.split(RegExp), Math.f16round/sumPrecise, URI, WeakRef, prototype getters', () => {
        expectSameAsNode(`
            const ab = new ArrayBuffer(16);
            const dv = new DataView(ab, 2, 12);
            dv.setInt16(0, 0x1234, false);
            dv.setFloat32(4, 3.5, true);
            const ta = new Uint8Array(ab, 2, 4);
            const sub = ta.subarray(0, 2);
            const splitRes = "a1b22c".split(/\\d+/).join("-");
            const enc = encodeURIComponent("a b+c");
            const dec = decodeURIComponent(enc);
            const wr = new WeakRef({ k: 7 });
            const mapSizeGetter = Object.getOwnPropertyDescriptor(Map.prototype, "size").get;
            const m = new Map([["a", 1], ["b", 2]]);
            [
                dv.getInt16(0, false),
                dv.getFloat32(4, true),
                sub[0],
                sub[1],
                ArrayBuffer.isView(dv),
                ab.slice(2, 4).byteLength,
                splitRes,
                enc,
                dec,
                wr.deref().k,
                mapSizeGetter.call(m),
                Math.f16round(1.337),
            ].join("|")
        `)
        expect(evalRustVm(`Math.sumPrecise([1e20, 1, -1e20])`)).toBe(1)
    })

    test('TC39 Decorators (class decorator, method decorator, Symbol.metadata)', () => {
        const res = evalRustVm(`
            function tag(target, ctx) {
                ctx.metadata.tagged = ctx.kind + ":" + ctx.name;
            }
            function doubleResult(fn, ctx) {
                return function(...args) {
                    return fn.apply(this, args) * 2;
                };
            }
            @tag
            class Calc {
                @doubleResult
                add(a, b) {
                    return a + b;
                }
            }
            const c = new Calc();
            c.add(3, 4) + "|" + Calc[Symbol.metadata].tagged
        `)
        expect(res).toBe('14|class:Calc')
    })

    test('AsyncGenerator (.next() returning Promises) and custom [Symbol.iterator] array spread', () => {
        const sess = new RustVmSession()
        try {
            const log: unknown[] = []
            sess.defineHostCapability('record', (v) => {
                log.push(v)
                return undefined
            })
            sess.loadSource(`
                const custom = {
                    [Symbol.iterator]() {
                        let i = 0;
                        return { next() { return i < 3 ? { value: ++i * 10, done: false } : { value: undefined, done: true }; } };
                    }
                };
                const spread = [...custom];
                record(spread[0] + spread[1] + spread[2]);

                async function* agen() {
                    const a = await Promise.resolve(5);
                    yield a;
                    yield a + 10;
                    return 99;
                }
                const g = agen();
                g.next().then(r1 => {
                    record(r1.value);
                    return g.next();
                }).then(r2 => {
                    record(r2.value);
                    return g.next();
                }).then(r3 => {
                    record(r3.done ? r3.value : -1);
                });
                0
            `)
            sess.runToCompletion()
            sess.drainMicrotasks()
            expect(log).toEqual([60, 5, 15, 99])
        } finally {
            sess.dispose()
        }
    })

    test('ECMA-402 Intl (getCanonicalLocales, supportedValuesOf, Locale, Collator, NumberFormat, PluralRules, ListFormat)', () => {
        expectSameAsNode(`
            const canon = Intl.getCanonicalLocales(["EN-us", "zh-hant-tw", "en-US"]).join(",");
            const loc = new Intl.Locale("en-Latn-US");
            const col = new Intl.Collator("en");
            const pr = new Intl.PluralRules("en");
            const lf = new Intl.ListFormat("en");
            [
                canon,
                loc.language,
                loc.script,
                loc.region,
                loc.baseName,
                col.compare("a", "b") < 0,
                pr.select(1),
                pr.select(2),
                lf.format(["a", "b", "c"]),
                Intl.supportedValuesOf("calendar").includes("iso8601"),
            ].join("|")
        `)
    })

    test('ES2026 Temporal (PlainDate, PlainTime, PlainDateTime, Duration, Instant, PlainYearMonth, PlainMonthDay, ZonedDateTime)', () => {
        const res = evalRustVm(`
            const d = new Temporal.PlainDate(2024, 2, 29);
            const t = new Temporal.PlainTime(14, 30, 15);
            const dt = new Temporal.PlainDateTime(2024, 2, 29, 14, 30, 15);
            const dur = new Temporal.Duration(1, 2, 0, 3, 4, 5, 6);
            const inst = Temporal.Instant.fromEpochMilliseconds(1700000000000);
            const ym = new Temporal.PlainYearMonth(2024, 2);
            const md = new Temporal.PlainMonthDay(2, 29);
            const zdt = new Temporal.ZonedDateTime(1700000000000000000n, "UTC");
            [
                d.toString(),
                d.inLeapYear,
                d.daysInMonth,
                d.dayOfYear,
                Temporal.PlainDate.from("2025-07-04").toString(),
                t.toString(),
                dt.toString(),
                dur.toString(),
                inst.epochMilliseconds,
                ym.toString(),
                md.toString(),
                zdt.timeZoneId,
            ].join("|")
        `)
        expect(res).toBe('2024-02-29|true|29|60|2025-07-04|14:30:15|2024-02-29T14:30:15|P1Y2M3DT4H5M6S|1700000000000|2024-02|02-29|UTC')
    })

    test('Section 5.2 precompiled JS builtins (Array.sort/toSorted/reduceRight/flatMap/findLast, groupBy, forEach, String.raw, Iterator helpers)', () => {
        expectSameAsNode(`
            const sorted = [10, 2, 30, 1].sort((a, b) => a - b).join(",");
            const toSorted = [3, 1, 2].toSorted((a, b) => b - a).join(",");
            const rr = ["a", "b", "c"].reduceRight((acc, x) => acc + x, "");
            const fm = [1, 2, 3].flatMap(x => [x, x * 10]).join(",");
            const fl = [1, 4, 3, 6, 5].findLast(x => x % 2 === 0);
            const fli = [1, 4, 3, 6, 5].findLastIndex(x => x % 2 === 0);
            const og = Object.groupBy([1, 2, 3, 4], x => x % 2 === 0 ? "even" : "odd");
            const mg = Map.groupBy([1, 2, 3, 4], x => x % 2);
            const mlog = [];
            new Map([["x", 1], ["y", 2]]).forEach((v, k) => mlog.push(k + "=" + v));
            const slog = [];
            new Set([7, 8]).forEach(v => slog.push(v));
            const raw = String.raw({ raw: ["a", "b", "c"] }, 1, 2);
            const iterRes = Iterator.from([1, 2, 3, 4, 5, 6])
                .filter(x => x % 2 === 0)
                .map(x => x * 10)
                .drop(1)
                .take(2)
                .toArray()
                .join(",");
            const iterSum = Iterator.from([1, 2, 3]).flatMap(x => [x, x]).reduce((a, b) => a + b, 0);
            [
                sorted, toSorted, rr, fm, fl, fli,
                og.even.join(","), mg.get(1).join(","),
                mlog.join(";"), slog.join(","), raw, iterRes, iterSum,
            ].join("|")
        `)
    })

    test('JS-implemented builtins behave as native functions and __vm__ is hidden from user land', () => {
        expectSameAsNode(`
            const toStr = Function.prototype.toString;
            const dtfFmtGetter = Object.getOwnPropertyDescriptor(Intl.DateTimeFormat.prototype, "format").get;
            const dtfFmt = new Intl.DateTimeFormat().format;
            const isNative = (fn) => toStr.call(fn).includes("[native code]");
            const notCtor = (fn) => {
                try { Reflect.construct(function(){}, [], fn); return false; } catch (e) { return e instanceof TypeError; }
            };
            let evalVmBlocked = false;
            try { eval("__vm__"); } catch (e) { evalVmBlocked = e instanceof ReferenceError; }
            const ws = new WeakSet();
            const obj = {};
            ws.add(obj);
            [
                isNative(Array.prototype.sort),
                isNative(Object.assign),
                isNative(dtfFmtGetter),
                isNative(dtfFmt),
                !Array.prototype.sort.hasOwnProperty("prototype"),
                !Object.assign.hasOwnProperty("prototype"),
                !dtfFmtGetter.hasOwnProperty("prototype"),
                !dtfFmt.hasOwnProperty("prototype"),
                notCtor(Array.prototype.sort),
                notCtor(Object.assign),
                notCtor(dtfFmtGetter),
                notCtor(dtfFmt),
                typeof __vm__ === "undefined",
                !("__vm__" in globalThis),
                evalVmBlocked,
                ws.has(obj),
                ws.delete(obj),
                !ws.has(obj),
            ].join("|")
        `)
    })

    test('GC reclaims short-lived allocations under loop pressure', () => {
        const sess = new RustVmSession()
        const builtinCount = sess.gcLiveCount()
        try {
            sess.loadSource(`
                let acc = 0;
                for (let i = 0; i < 6000; i++) {
                    const tmp = { x: i, arr: [i, i + 1] };
                    acc += tmp.arr[0];
                }
                acc
            `)
            const status = sess.step(0x7fffffff)
            expect(status).toBe(RUST_VM_STATUS_DONE)
            expect(sess.readResult()).toBe((5999 * 6000) / 2)
            // After GC runs during the 6000-iteration loop, live objects must be far below 12000!
            expect(sess.gcLiveCount() - builtinCount).toBeLessThan(4000)
        } finally {
            sess.dispose()
        }
    })

    test('arguments stays observable wherever a function can reach it', () => {
        expectSameAsNode(`
            function none(a) { return a; }
            function direct(a) { a = 9; return arguments[0] + arguments.length; }
            function strictCopy(a) { 'use strict'; a = 9; return arguments[0]; }
            function viaArrow() { return (() => () => arguments[1])()(); }
            function arrowParam() { return ((x = arguments[0]) => x)(); }
            function viaEval() { return eval('arguments.length'); }
            function viaArrowEval() { return (() => eval('arguments[0]'))(); }
            function inner() { return (function () { return arguments.length; })(1, 2, 3); }
            function shadowed(arguments) { return arguments; }
            function typeOf() { return typeof arguments; }
            function assign() { arguments = 5; return arguments; }
            const o = { m() { return arguments[0]; }, get g() { return arguments.length; } };
            class C { constructor() { this.n = arguments.length; } static s() { return () => arguments[0]; } }
            [
                none(1), direct(1, 2), strictCopy(1), viaArrow(1, 2), arrowParam(7), viaEval(1, 2, 3),
                viaArrowEval(8), inner(), shadowed(4), typeOf(), assign(),
                o.m(3), o.g, new C(1, 2).n, C.s(5)(),
                Function('return arguments[1]')(1, 2),
                [...(function* () { yield arguments[0]; })(11)][0],
            ].join()
        `)
    })

    test('common-case opcode shortcuts agree with the general semantics', () => {
        expectSameAsNode(`
            var log = [];
            var g = 1; g = g + 1; globalThis.g += 5; log.push(g, globalThis.g);
            const frozen = Object.freeze([1, 2]); frozen[0] = 9; log.push(frozen[0]);
            const ro = Object.defineProperty({}, 'x', { value: 1 }); ro.x = 2; log.push(ro.x);
            const acc = { get x() { return 3; }, set x(v) { log.push('set' + v); } }; acc.x = 4; log.push(acc.x);
            const holes = [1, , 3]; holes[1] = 2; holes[-1] = 'neg'; log.push(holes.join(), holes[-1], holes['1'], holes.length);
            const child = Object.create({ y: 1 }); child.y = 2; log.push(child.y, Object.getPrototypeOf(child).y);
            with ({ w: 1 }) { w = 2; log.push(w); }
            try { tdz; let tdz = 1; } catch (e) { log.push(e.name); }
            try { const c = 1; c++; } catch (e) { log.push(e.name); }
            try { const c = 1; c += 1; } catch (e) { log.push(e.name); }
            let big = 2147483647; big++; log.push(big); big += 1; log.push(big);
            log.push(Object.is(0 * -1, -0), Object.is(-4 % 2, -0), 5 % 0, -1 >>> 0, 1 << 33, 2147483647 * 2, NaN < 1, 1.5 >= 1.5);
            log.push('a' < 'b', 1 + '2', true + 1, null >= 0, 3n * 4n === 12n);
            function deep(n) { try { return n === 0 ? 0 : 1 + deep(n - 1); } finally { log.length; } }
            log.push(deep(50));
            log.map(String).join('|')
        `)
    })

    test('GC reclaims intermediate strings of a long concatenation loop', () => {
        const sess = new RustVmSession()
        try {
            const before = sess.exp.memory.buffer.byteLength
            sess.loadSource('let s="";for(let i=0;i<30000;i++)s+=String.fromCharCode(97+i%26);s')
            const start = performance.now()
            const result = sess.runToCompletion() as string
            const elapsed = performance.now() - start
            expect(result.length).toBe(30000)
            expect(result).toBe('abcdefghijklmnopqrstuvwxyz'.repeat(1154).slice(0, 30000))
            // Keeping every intermediate string takes over 450 MB.
            expect(sess.exp.memory.buffer.byteLength - before).toBeLessThan(64 * 1024 * 1024)
            // Normally well under a second; the margin is for a loaded machine.
            expect(elapsed).toBeLessThan(5000)
        } finally {
            sess.dispose()
        }
    })

    test('GC reclaims strings in a loop that never enters a scope', () => {
        const sess = new RustVmSession()
        try {
            const before = sess.exp.memory.buffer.byteLength
            sess.loadSource('var n = 0, i = 0; while (i < 3000) { n += ("x".repeat(100000) + i).length; i++ } n')
            expect(sess.runToCompletion()).toBe(300010890)
            expect(sess.exp.memory.buffer.byteLength - before).toBeLessThan(64 * 1024 * 1024)
        } finally {
            sess.dispose()
        }
    })

    test('long concatenations behave like any other string', () => {
        expectSameAsNode(`
            const x = "x".repeat(100), y = "y".repeat(100), out = [];
            const s = x + y, t = "x".repeat(99) + ("x" + y);
            out.push(s === t, s == t, Object.is(s, t), s === x + y, s === y + x, s.length, s !== t + "z", (x + "").length);
            out.push({ [s]: 1 }[t], new Map([[t, 2]]).get(s), new Set([s, t, x + y]).size, [s].indexOf(t), t in { [s]: 0 });
            switch (t) { case y: out.push("no"); break; case s: out.push("yes") }
            out.push(/x{3}y{3}/.exec(x + y).index, (x + y).charCodeAt(150), (x + y)[99], (x + y).slice(95, 105), x + "a" < x + "b", (x + y).split("xy").length);
            out.push(!!(x + y), typeof (x + y), JSON.stringify(x + y).length, encodeURIComponent(x + "\\u4e2d").length, [...(x + "\\ud83d" + "\\ude00")].length);
            const wide = x + "\\u4e2d" + y; out.push(wide.length, wide.charCodeAt(100), wide === "x".repeat(100) + ("\\u4e2d" + y));
            let app = "", pre = "", same = "", mid = "";
            for (let i = 0; i < 5000; i++) { const c = String.fromCharCode(97 + i % 26); app += c; pre = c + pre; mid = i % 2 ? mid + c : c + mid }
            for (let i = 0; i < 5000; i++) same += String.fromCharCode(97 + i % 26);
            out.push(app === same, app === [...pre].reverse().join(""), app, pre, mid);
            let twice = "ab"; for (let i = 0; i < 12; i++) twice += twice; out.push(twice.length, twice === "ab".repeat(4096));
            out.join("|")
        `)
    })

    test('growing a string past the engine limit throws a RangeError', () => {
        expect(evalRustVm(`
            let s = "abcdefgh", n = 0, e;
            try { for (;;) { s += s; n++ } } catch (x) { e = x }
            [n, s.length, e instanceof RangeError, e.message].join()
        `)).toBe('25,268435456,true,Invalid string length')
    })

    test('building a long string takes linear time in either direction', () => {
        const sess = new RustVmSession()
        try {
            const before = sess.exp.memory.buffer.byteLength
            sess.loadSource(`
                let a = "", p = "";
                for (let i = 0; i < 200000; i++) { a += "ab"; p = "ba" + p }
                [a === p, a.length, a.charCodeAt(399999), p.charCodeAt(399999)].join()
            `)
            const start = performance.now()
            expect(sess.runToCompletion()).toBe('false,400000,98,97')
            // Copying on every step would move 80 GB.
            expect(performance.now() - start).toBeLessThan(8000)
            expect(sess.exp.memory.buffer.byteLength - before).toBeLessThan(128 * 1024 * 1024)
        } finally {
            sess.dispose()
        }
    })

    test('a snapshot keeps unread ropes compact and intact', () => {
        const sess = new RustVmSession()
        let restored: RustVmSession | undefined
        try {
            sess.loadSource(`
                let s = "\\u4e2d"; for (let i = 0; i < 20000; i++) s = i % 3 ? s + "ab" : "cd" + s;
                s.length + s.slice(13000, 13400) + s.slice(-5)
            `)
            expect(sess.step(200_000)).toBe(RUST_VM_STATUS_YIELD_FUEL)
            const snapshot = sess.snapshot()
            expect(snapshot.byteLength).toBeLessThan(8 * 1024 * 1024)
            restored = RustVmSession.restore(snapshot)
            const expected = sess.runToCompletion()
            expect(String(expected).startsWith('40001cd')).toBe(true)
            expect(restored.runToCompletion()).toBe(expected)
        } finally {
            restored?.dispose()
            sess.dispose()
        }
    })

    test('strings reachable from every kind of holder survive string GC', () => {
        // Each holder keeps strings built at runtime while the churn forces several collections.
        const source = `
            var n = 0;
            const mk = (p) => p + "-" + (++n);
            function churn() { var i = 0; while (i < 400) { ("y".repeat(100000) + i).length; i++ } }
            const key = mk("key"), sym = Symbol(mk("desc")), wk = {};
            const obj = { [key]: mk("val"), get [mk("getter")]() { return 1 } };
            const map = new Map([[mk("mk"), mk("mv")]]), set = new Set([mk("sv")]);
            const wm = new WeakMap([[wk, mk("wv")]]), arr = [mk("el")];
            const bound = function (a) { return this + a }.bind(mk("this"), mk("arg"));
            const re = new RegExp(mk("re"), "g"), boxed = Object(mk("boxed"));
            const fn = { [mk("fname")]: function () {} }, fnRef = Object.values(fn)[0];
            function* gen(x) { const l = mk("local"); try { yield l; yield x + l } finally { churn() } }
            const g = gen(mk("param")), first = g.next().value;
            const it = mk("chars")[Symbol.iterator](); it.next();
            const forIn = [];
            for (const k in { [mk("a")]: 1, [mk("b")]: 2 }) { churn(); forIn.push(k) }
            const mapped = [mk("m1"), mk("m2")].map((s) => { churn(); return s });
            const coerced = mk("lhs") + { toString() { churn(); return mk("rhs") } };
            const { [key]: _, ...rest } = { [key]: 1, get [mk("rest")]() { churn(); return mk("rv") } };
            let caught; try { try { throw mk("thrown") } finally { churn() } } catch (e) { churn(); caught = e }
            churn();
            [obj[key], key in obj, Object.keys(obj), sym.toString(), [...map], [...set], wm.get(wk), arr, bound(),
             re.source, boxed, fnRef.name, first, g.next().value, [...it].join(""), forIn, mapped, coerced,
             JSON.stringify(rest), caught].join("|")
        `
        expectSameAsNode(source)
    })

    test('snapshot taken after string GC restores with intact strings', () => {
        const sess = new RustVmSession()
        let restored: RustVmSession | undefined
        try {
            sess.loadSource(`
                let s = "", parts = {};
                for (let i = 0; i < 20000; i++) { s += "ab"; if (i % 1000 === 0) parts["k" + i] = "v" + i }
                s.length + JSON.stringify(parts)
            `)
            expect(sess.step(150_000)).toBe(RUST_VM_STATUS_YIELD_FUEL)
            restored = RustVmSession.restore(sess.snapshot())
            const expected = sess.runToCompletion()
            expect(String(expected).startsWith('40000{"k0":"v0"')).toBe(true)
            expect(restored.runToCompletion()).toBe(expected)
        } finally {
            restored?.dispose()
            sess.dispose()
        }
    })

    describe('host supplied time and randomness', () => {
        test('the clock is requested from the host each time it is read', () => {
            let now = 1_700_000_000_000
            const run = (source: string) => evalRustVm(source, undefined, { now: () => now++ })
            expect(run('Date.now() + "," + Date.now()')).toBe('1700000000000,1700000000001')
            expect(run('new Date().getTime() + "|" + new Date().toISOString()'))
                .toBe('1700000000002|2023-11-14T22:13:20.003Z')
            expect(run('new Date(5).getTime()')).toBe(5)
        })

        test.each([1, 100_000])('a proxy getter can forward to the clock or compiler with fuel %i', fuel => {
            const vm = new RustVmSession()
            vm.loadSource(`
                let calls = 0
                const handler = {get apply() {try {return undefined} finally {calls++}}}
                function run(f, x) {'use strict'; return f(x)}
                const now = run(new Proxy(Date.now, handler))
                const value = run(new Proxy(eval, handler), '21 * 2')
                const fn = run(new Proxy(Function, handler), 'return 7')
                let error
                try { run(new Proxy(eval, handler), "let =") } catch (e) { error = e.name }
                ;[now, value, fn(), calls, error].join()
            `)
            let status: number = RUST_VM_STATUS_YIELD_FUEL
            for (let i = 0; i < 10_000 && status === RUST_VM_STATUS_YIELD_FUEL; ++i) {
                status = vm.exp.vm_step(0, fuel)
            }
            expect(status).toBe(RUST_VM_STATUS_TIME_REQUEST)
            const restored = RustVmSession.restore(vm.snapshot())
            for (const session of [vm, restored]) {
                session.exp.vm_host_return_f64(0, 123)
                expect(session.runToCompletion(fuel)).toBe('123,42,7,4,SyntaxError')
                session.dispose()
            }
        })

        test.each([1, 100_000])('proxy dispatch finishes after a native getter or construct trap pauses with fuel %i', fuel => {
            let reads = 0
            const vm = new RustVmSession(undefined, { now: () => ++reads })
            vm.loadSource(`
                const Target = function() {return 99}
                const getter = (name, get) => Object.defineProperty({}, name, {get})
                const attempt = f => {try {return String(f())} catch (e) {return e.name}}
                const out = [
                    attempt(() => new Proxy(Target, getter("apply", Date.now))(1)),
                    attempt(() => new (new Proxy(Target, getter("construct", Date.now)))()),
                    attempt(() => new (new Proxy(Target, {construct: Date.now}))()),
                    attempt(() => new (new Proxy(Target, {get construct() {return Date.now}}))()),
                    attempt(() => new Proxy(Target, getter("apply", Function))(2)),
                    attempt(() => new (new Proxy(Target, getter("construct", Function)))()),
                ]
                out.join()
            `)
            expect(vm.runToCompletion(fuel)).toBe('TypeError,TypeError,TypeError,TypeError,undefined,TypeError')
            expect(reads).toBe(4)
            vm.dispose()
        })

        test('the clock can be read from a microtask', () => {
            const sess = new RustVmSession(undefined, { now: () => 42 })
            try {
                const log: unknown[] = []
                sess.defineHostCapability('record', (v) => { log.push(v); return undefined })
                sess.loadSource('Promise.resolve().then(() => record(Date.now())); 0')
                sess.runToCompletion()
                sess.drainMicrotasks()
                expect(log).toEqual([42])
            } finally {
                sess.dispose()
            }
        })

        test('Math.random is determined by the seed', () => {
            const run = (randomSeed?: bigint) =>
                evalRustVm('[Math.random(), Math.random(), Math.random()].join()', undefined, { randomSeed })
            expect(run(1n)).toBe(run(1n))
            expect(run(1n)).not.toBe(run(2n))
            expect(run()).not.toBe(run())
            for (const v of String(run(3n)).split(',')) {
                expect(Number(v)).toBeGreaterThanOrEqual(0)
                expect(Number(v)).toBeLessThan(1)
            }
        })

        test('a restored snapshot continues the same random sequence', () => {
            const sess = new RustVmSession(undefined, { randomSeed: 9n })
            let restored: RustVmSession | undefined
            try {
                sess.loadSource('let n = Math.random(); for (let i = 0; i < 5000; i++) n += Math.random(); n')
                expect(sess.step(20_000)).toBe(RUST_VM_STATUS_YIELD_FUEL)
                restored = RustVmSession.restore(sess.snapshot())
                expect(restored.runToCompletion()).toBe(sess.runToCompletion())
            } finally {
                restored?.dispose()
                sess.dispose()
            }
        })
    })

    describe('builtins agree with Node', () => {
        const cases: Record<string, string> = {
            'inherited arrays': `
                const o = Object.create([7, 8]);
                [o.length, o[1], 1 in o, 5 in o, Object.create(new String("abc")).length].join()`,
            'array holes and accessors': `
                const a = [3, , 1]; let seen = 0;
                Object.defineProperty(a, 0, { get() { seen++; return 9 }, configurable: true });
                [a.indexOf(9), a.includes(undefined), 1 in a.concat(), a.slice().length, seen > 0].join()`,
            'array methods on array-likes': `
                const like = { length: 2, 0: "a", 1: "b" };
                Array.prototype.push.call(like, "c");
                [like.length, like[2], Array.prototype.map.call(like, x => x + x).join(), Array.from(like).join()].join("|")`,
            'argument conversion': `
                const n = { valueOf() { return 2 } }, s = { toString() { return "b" } };
                ["abcdef".slice(n), "abc".indexOf(s), [1, 2, 3].at(n), Math.max(n, 1), (255).toString({ valueOf: () => 16 }),
                 encodeURIComponent({ toString: () => "a b" })].join("|")`,
            'regular expressions': `
                const re = /(?<y>\\d{4})-(?<m>\\d\\d)/g;
                ["2024-05 2025-06".replace(re, "$<m>/$<y>"), [..."a1b2".matchAll(/[a-z](\\d)/g)].map(m => m[1] + m.index).join(),
                 "aBc".replace(/b/i, (m, i) => m + i), "a,b;c".split(/([,;])/).join("|"),
                 /a.c/s.flags, /x/y.test("ax")].join("#")`,
            'proxies': `
                const log = [];
                const p = new Proxy({ a: 1 }, {
                    get(t, k, r) { log.push("get " + String(k)); return Reflect.get(t, k, r) },
                    has(t, k) { log.push("has " + String(k)); return k in t },
                    ownKeys(t) { log.push("keys"); return Reflect.ownKeys(t) },
                    set(t, k, v) { log.push("set " + String(k)); t[k] = v; return true },
                });
                p.b = p.a + 1; "b" in p; ({ ...p }); Object.create(p).a;
                log.join()`,
            'dates': `
                const d = new Date(Date.UTC(2024, 0, 31, 12)); d.setUTCMonth(1);
                [d.toISOString(), new Date(NaN).getTime(), Date.parse("2024-02-30T00:00:00Z"), Date.parse("Tue, 14 Nov 2023 22:13:20 GMT"),
                 d.toUTCString(), JSON.stringify({ d })].join("|")`,
            'typed arrays': `
                const a = new Uint8Array([1, 2, 300]);
                [a.join(), a["1.5"], "1.5" in a, "-0" in a, 1 in a, delete a[9], a.with(0, 7).join(), a.subarray(1).join(),
                 Float64Array.from([1.5, 2]).map(x => x * 2).join(), new BigInt64Array([5n])[0].toString(),
                 a.toString === Array.prototype.toString].join("|")`,
            'errors': `
                class E extends TypeError {}
                const names = [];
                for (const f of [() => new AggregateError(), () => new Map([1]), () => new FinalizationRegistry(1), () => Symbol() + "",
                    () => new ArrayBuffer(-1), () => (1).toFixed(101), () => "a".repeat(-1), () => BigInt(1.5)]) {
                    try { f(); names.push("none") } catch (e) { names.push(e.name) }
                }
                [names.join(), new AggregateError(new Set([1, 2]), "m").errors.join(), new E("x", { cause: 3 }).cause, String(new E("x"))].join("|")`,
            'number and BigInt formatting': `
                [(0.000001234).toString(), (1e21).toFixed(2), (1.005).toPrecision(3), (123.456).toExponential(2),
                 (0.5).toString(2), (-255n).toString(16), BigInt.asIntN(8, 255n), Number("0x1f"), parseFloat("1.5e3x")].join("|")`,
        }
        for (const [name, source] of Object.entries(cases)) {
            test(name, () => expectSameAsNode(source))
        }
    })

    test('builtins do not go through globals and prototypes that user code can replace', () => {
        const source = readFileSync(path.join(__dirname, 'fixures/builtins-poisoned-realm.js'), 'utf8')
        expect(evalRustVm(source)).toMatch(/^checked \d+$/)
    })

    test('Atomics on every integer element type', () => {
        expectSameAsNode(`
            const i16 = new Int16Array([-1]), u32 = new Uint32Array([4294967291]), b64 = new BigInt64Array(1);
            const i32 = new Int32Array(new SharedArrayBuffer(8));
            const error = f => { try { return f() } catch (e) { return e.name } };
            [Atomics.compareExchange(i16, 0, 65535, 7), i16[0], Atomics.add(u32, 0, 6), u32[0], Atomics.add(b64, 0, 5n), b64[0],
             Atomics.exchange(b64, 0, -1n), Atomics.store(i16, 0, 65536.7), Atomics.load(i16, 0), error(() => Atomics.add(b64, 0, 1)),
             error(() => Atomics.load(new Float64Array(1), 0)), Atomics.waitAsync(i32, 0, 1).value, Atomics.waitAsync(i32, 0, 0).async,
             Atomics.notify(i32, 1), Atomics.notify(i32, 0)].join("|")
        `)
    })

    test('Atomics truncate operands, preserve store results and return the old signed or unsigned element', () => {
        expectSameAsNode(`
            const log = []
            for (const C of [Int8Array, Uint8Array, Int16Array, Uint16Array, Int32Array, Uint32Array, BigInt64Array, BigUint64Array]) {
                const big = C.BYTES_PER_ELEMENT === 8
                const all = big ? 18446744073709551615n : 4294967295.75
                const one = big ? 1n : 1
                for (const B of [ArrayBuffer, SharedArrayBuffer]) {
                    const buffer = new B(8, { maxByteLength: 24 })
                    const a = new C(buffer, 8)
                    if (B === ArrayBuffer) buffer.resize(24)
                    else buffer.grow(24)
                    log.push(Atomics.store(a, 1, all), Atomics.load(a, 1), Atomics.add(a, 1, one),
                        Atomics.sub(a, 1, one), Atomics.and(a, 1, one), Atomics.or(a, 1, all),
                        Atomics.xor(a, 1, one), Atomics.exchange(a, 1, all),
                        Atomics.compareExchange(a, 1, all, one), Atomics.compareExchange(a, 1, all, all), a[1])
                }
            }
            log.join('|')
        `)
    })

    test('Atomics.waitAsync checks the expected bits before timing out and uses byte offsets', () => {
        expectSameAsNode(`
            const memory = new SharedArrayBuffer(16)
            const wide = new BigInt64Array(memory, 8)
            const narrow = new Int32Array(memory)
            wide[0] = -1n
            const wrap = 18446744073709551615n
            const timeout = Atomics.waitAsync(wide, 0, wrap, 0)
            const mismatch = Atomics.waitAsync(wide, 0, 0n, -1)
            const wait = Atomics.waitAsync(wide, 0, wrap)
            ;[timeout.async, timeout.value, mismatch.async, mismatch.value, wait.async,
                Atomics.notify(narrow, 0), Atomics.notify(narrow, 2), Atomics.notify(wide, 0)].join('|')
        `)
    })

    test('arguments can be forwarded with apply', () => {
        expectSameAsNode(`
            function show(a, b) { return a + ":" + b + ":" + arguments.length }
            function sloppy(x) { x = 5; return show.apply(this, arguments) }
            function strict(x) { "use strict"; x = 5; return show.apply(this, arguments) }
            function holey() { delete arguments[0]; return show.apply(this, arguments) }
            [sloppy(1, 2), strict(1, 2), holey(1, 2), sloppy(), Math.max.apply(null, { length: 2, 0: 3, 1: 4 })].join("|")
        `)
    })

    test('awaiting an object whose "then" is a getter or a proxy trap', () => {
        const sess = new RustVmSession()
        try {
            const log: unknown[] = []
            sess.defineHostCapability('record', (v) => { log.push(v); return undefined })
            sess.loadSource(`
                const thenable = v => ({ get then() { return resolve => resolve(v) } });
                const proxied = v => new Proxy({ then(resolve) { resolve(v) } }, { get: (t, k) => t[k] });
                async function returned() { return thenable(3) }
                async function* yielded() { yield proxied(4) }
                (async () => {
                    record(await thenable(1));
                    record(await proxied(2));
                    record(await returned());
                    record((await yielded().next()).value);
                    try { await { get then() { throw 5 } } } catch (e) { record(e) }
                })();
                0
            `)
            sess.runToCompletion()
            sess.drainMicrotasks()
            expect(log).toEqual([1, 2, 3, 4, 5])
        } finally {
            sess.dispose()
        }
    })

    test('async generators await and close what they delegate to', () => {
        const sess = new RustVmSession()
        try {
            let out = ''
            sess.defineHostCapability('putChar', (c) => { out += String.fromCharCode(c as number); return undefined })
            sess.loadSource(`
                const log = [];
                function* sync() { try { yield Promise.resolve(1); yield Promise.reject("no") } finally { log.push("closed") } }
                async function* outer() { yield* sync() }
                (async () => {
                    try { for await (const v of outer()) log.push(v) } catch (e) { log.push(e) }
                    try { for await (const v of sync()) log.push(v) } catch (e) { log.push(e) }
                    log.push((await outer().return(Promise.resolve(3))).value);
                    await outer().next.call(1).catch(e => log.push(e.name));
                    for (const c of log.join()) putChar(c.charCodeAt(0));
                })();
                0
            `)
            sess.runToCompletion()
            sess.drainMicrotasks()
            expect(out).toBe('1,closed,no,1,closed,no,3,TypeError')
        } finally {
            sess.dispose()
        }
    })

    describe('arrays with large indexes', () => {
        test.each([
            ['set, read and list', 'const a = []; a[5000000] = 1; a[4294967294] = 2; a[4294967295] = 3; JSON.stringify([a.length, a[5000000], a[4294967294], a[7], Object.keys(a), 5000000 in a, 5000001 in a])'],
            ['set length', 'const a = [1, 2]; a.length = 4294967295; const long = a.length; a.length = 1; JSON.stringify([long, a.length, a])'],
            ['push past the largest length', 'const a = []; a.length = 4294967295; let r; try { a.push(1) } catch (e) { r = [e.name, a.length, a[4294967295]] } JSON.stringify(r)'],
            ['delete and define', 'const a = []; a[3e6] = 1; delete a[3e6]; Object.defineProperty(a, 4e6, { get() { return 7 }, configurable: true }); JSON.stringify([a.length, 3e6 in a, a[4e6], Object.keys(a).length])'],
            ['freeze', '"use strict"; const a = [1]; a[3e6] = 1; Object.freeze(a); let r; try { a[3e6] = 2 } catch (e) { r = e.name } JSON.stringify([r, a[3e6], Object.isFrozen(a)])'],
            ['for-in, spread and pop', 'const a = [1]; a[2e6] = 5; const keys = []; for (const k in a) keys.push(k); JSON.stringify([keys, [...a].length, a.pop(), a.length])'],
            ['fill in up to the far element', 'const a = []; a[1000005] = "x"; for (let i = 0; i < 1000005; i++) a[i] = i; a.push("y"); JSON.stringify([a.length, a[0], a[1000004], a[1000005], a[1000006]])'],
            ['subclass', 'class A extends Array {} const a = new A(); a[3e6] = 1; JSON.stringify([a.length, a instanceof A, Array.isArray(a)])'],
        ])('%s', (_name, source) => expectSameAsNode(source))

        test('only the elements that exist are visited', () => {
            expect(evalRustVm(`
                const a = [1]; a[3e9] = 5;
                let sum = 0; a.forEach((v, i) => { sum += i });
                const tail = a.slice(2999999999);
                JSON.stringify([sum, a.indexOf(5), a.lastIndexOf(1), a.filter(x => x), a.reduce((x, y) => x + y), tail.length, tail[1]])
            `)).toBe('[3000000000,3000000000,0,[1,5],6,2,5]')
        })

        test('far elements survive garbage collection', () => {
            expect(evalRustVm(`
                const a = []; a[3e9] = { v: ["kept"] };
                for (let i = 0; i < 300000; i++) ({ i, s: "x" + i });
                a[3e9].v[0]
            `)).toBe('kept')
        })
    })

    test.each([
        ['Function converts its arguments', 'JSON.stringify([Function({ toString() { return "a" } }, "return a")(5), (() => { try { Function(Symbol()) } catch (e) { return e.name } })(), new (class extends Function {})("return 3")(), Function("a", "b", "return a*b").toString()])'],
        ['Array.prototype is an array', 'JSON.stringify([Array.isArray(Array.prototype), Array.prototype.length, {}.toString.call(Array.prototype)])'],
        ['a field that cannot be added throws in the code that creates the instance', `
            class B { constructor(o) { return o } }
            class C extends B { x = 1 }
            const log = [];
            function f() { try { new C(Object.freeze({})); log.push("no") } catch (e) { log.push(e.name) } log.push("end") }
            f(); try { new C(Object.freeze({})) } catch (e) { log.push(e.name) }
            log.join()`],
        ['new reads the prototype through a proxy', `
            const log = [], proto = { z: 9 };
            function F(a) { this.a = a; this.same = new.target === p }
            const p = new Proxy(F, { get(t, k, r) { log.push(String(k)); return k === "prototype" ? proto : Reflect.get(t, k, r) } });
            const o = new p(4);
            let gone = Proxy.revocable(function () {}, { get() { gone.revoke() } }), error;
            try { new gone.proxy } catch (e) { error = e.name }
            JSON.stringify([log, o.a, o.z, o.same, error])`],
        ['an array element write reaches a proxy in the prototype chain', `
            let seen; const a = new Array(1);
            Object.setPrototypeOf(a, new Proxy({}, { set(t, k, v, r) { seen = [k, v, r === a]; return true } }));
            a[0] = 1; JSON.stringify([seen, Object.keys(a)])`],
        ['a typed array ends the lookup of an index', `
            const ta = new Uint8Array(1); Object.setPrototypeOf(ta, new Proxy({}, { has() { throw new Error("has") } }));
            const o = Object.create(new Uint8Array(1)); o[5] = 1;
            JSON.stringify([0 in ta, 5 in ta, Object.keys(o)])`],
    ])('%s', (_name, source) => expectSameAsNode(source))

    // Node 24 still allows this
    test('private members need an extensible object', () => {
        expect(evalRustVm(`
            class B { constructor(o) { return o } }
            class C extends B { #x = 1; static has(o) { return #x in o } }
            class D extends B { #m() {} static has(o) { return #m in o } }
            class Again extends B { #x = 1 }
            const o = Object.preventExtensions({}), r = [];
            for (const K of [C, D]) { try { new K(o); r.push("added") } catch (e) { r.push(e.name) } r.push(K.has(o)) }
            const twice = {}; new Again(twice);
            try { new Again(twice) } catch (e) { r.push(e.name) }
            JSON.stringify(r)
        `)).toBe('["TypeError",false,"TypeError",false,"TypeError"]')
    })
})
