import { runInNewContext } from 'node:vm'
import { compile } from '../compiler'
import { compileAndRun } from '../index'
import { evalRustVm } from '../rust-vm'

const programs: Record<string, string> = {
    'a function in a block is hoisted to its block, then copied out': `(function () {
        var seen = [typeof f]
        { seen.push(typeof f); f = 2; function f() {} seen.push(f) }
        seen.push(f)
        return seen.join()
    })()`,
    'a function in a strict block is hoisted within it': `(function () {
        'use strict'
        let seen
        { seen = f(); function f() { return 3 } }
        return seen + typeof f
    })()`,
    'each entry creates a new function': `(function () {
        var all = []
        for (var i = 0; i < 2; i++) { { function f() { return f } } all.push(f) }
        return all[0] !== all[1] && all[0]() === all[0]
    })()`,
    'let, parameters, loops and destructured catch bindings prevent the copy': `(function (p) {
        let a = 1
        { function a() {} function p() {} }
        for (let b = 0; b < 1; b++) { function b2() {} { function b() {} } }
        try { throw {} } catch ({ c }) { { function c() {} } }
        return [a, p, typeof b, typeof b2, typeof c].join()
    })(9)`,
    'a simple catch binding does not': `(function () {
        try { throw 1 } catch (e) { { function e() {} } }
        return typeof e
    })()`,
    'the copy bypasses with': `(function () {
        const o = { f: 1 }
        with (o) { { function f() {} } }
        return typeof f + typeof o.f
    })()`,
    'if branches, switch cases and labels': `(function () {
        if (1) function a() { return 1 } else function a() { return 2 }
        switch (1) { case 0: function b() { return 3 } case 1: var early = b() }
        return [a(), early, typeof b, c(), typeof d].join()
        c: function c() { return 4 }
        { d: function d() {} }
    })()`,
    'async and generator functions stay in the block': `(function () {
        { async function a() {} function* b() {} }
        return typeof a + typeof b
    })()`,
    'eval hoists into the function': `(function () {
        eval('{ function q() { return 7 } }')
        return q() + String(delete q) + typeof q
    })()`,
    'eval skips a conflicting function': `(function () {
        let q = 1
        { eval('{ function q() {} }') }
        return typeof q
    })()`,
    'eval may repeat a catch parameter': `(function () {
        try { throw 1 } catch (e) { eval('var e = 2; for (var z of [1]);'); return e }
    })()`,
    'scripts hoist too': `var before = typeof g; { function g() {} } before + typeof g`,
    'for-in with an initializer': `(function () { for (var a = 5 in {}); return a })()`,
    'calls as assignment targets': `(function () {
        var calls = 0
        function f() { calls++ }
        return ['f() += x', 'f()++', '--f()', 'for (f() in { a: 1 });', 'for (f() of [1]);'].map((code) => {
            try { eval(code) } catch (error) { return error.name }
        }).join() + calls
    })()`,
    'HTML-like comments': `var n = 3, sum = 0 <!-- comment
        /* a
        */ --> comment
        --> comment
        while (n --> 0) sum += n
        sum + '<!--' + /-->/.source`,
}

for (const [name, source] of Object.entries(programs)) {
    test(name, () => {
        const expected = runInNewContext(source)
        expect(compileAndRun(source)).toEqual(expected)
        expect(evalRustVm(source)).toEqual(expected)
    })
}

test('the arguments object is not replaced', () => {
    // V8 differs from the specification here.
    const source = '(function () { { function arguments() {} } return typeof arguments })()'
    expect(compileAndRun(source)).toBe('object')
    expect(evalRustVm(source)).toBe('object')
})

test('early errors remain', () => {
    for (const source of [
        '"use strict"; f()++', 'f() ??= 1', 'f?.()++', 'import("a")++', '"use strict"; for (var a = 1 in {});',
        'for (let a = 1 in {});', '{ function f() {} let f }', '{ function f() {} var f }', '{ l: function f() {} let f }',
        '{ async function f() {} function f() {} }', '"use strict"; { function f() {} function f() {} }',
        'let f; let f',
    ]) {
        expect(() => compile(source)).toThrow(SyntaxError)
    }
    expect(() => compile('<!-- x', { moduleBody: true })).toThrow()
})

test('legacy string, date and RegExp members', () => {
    for (const source of [
        `escape('a b\\u0100+') + unescape('%u0100%41%zz')`,
        `'abcdef'.substr(-3, 2) + 'x'.anchor('"') + 'y'.big()`,
        `new Date(1999, 5).getYear() + ',' + (Date.prototype.toGMTString === Date.prototype.toUTCString)`,
        `/(b)(c)?/.exec('abd'); [RegExp.$1, RegExp.$2, RegExp['$&'], RegExp['$\`'], RegExp["$'"], RegExp.input].join('|')`,
        `var r = /a/g; r.lastIndex = 1; r.compile('b', 'i'); r + r.lastIndex`,
    ]) {
        expect(evalRustVm(source)).toEqual(runInNewContext(source))
    }
})
