import { runInNewContext } from 'node:vm'
import { compile } from '../compiler'
import { compileAndRun } from '../index'
import { evalRustVm } from '../rust-vm'

// Each program has the same result in Node and in both runtimes
const programs: Record<string, string> = {
    'a var of a nested function does not conflict with the block around it': `(function () {
        const seen = []
        { let a = 1; function f() { var a = 3; return a } seen.push(a, f()) }
        switch (0) { case 0: let b = 1; function g() { var b = 4; return b } seen.push(b, g()) }
        class C { static { let c = 1; function h() { var c = 5; return c } seen.push(c, h()) } }
        return seen.join()
    })()`,
    'a destructured catch reads and writes the outer variables': `(function () {
        const seen = []
        let a = 5, x = 6
        try { throw [2] } catch ([x]) { seen.push(x, a); a = x }
        try { throw { y: 3 } } catch ({ y }) { { function inner() {} } a += y; x++ }
        try { throw [1, 2] } catch ([, z = a]) { seen.push((() => z + a)()) }
        try { throw 1 } catch ({}) { seen.push(a) }
        try { throw [] } catch ([]) { seen.push(a) }
        return seen.concat(a, x).join()
    })()`,
    'a jump out of nested try statements restores the scope': `(function () {
        const seen = []
        let x = 1, i = 0
        while (true) { try { let x = 2; try { break } catch {} } catch {} }
        seen.push(x)
        lab: { try { let x = 3; try { break lab } finally {} } catch {} }
        seen.push(x)
        while (i++ < 1) { try { let x = 4; try { continue } catch {} } catch {} }
        seen.push(x)
        while (true) { try { throw 5 } catch (x) { try { try { break } catch {} } catch {} } }
        seen.push(x)
        lab: { try { let x = 6; try { let x = 7; try { break lab } catch {} } catch {} } finally { seen.push(x) } }
        lab: { try {} finally { let x = 8; try { let x = 9; try { break lab } catch {} } catch {} } }
        return seen.concat(x).join()
    })()`,
    'the same jumps with variables that are found by name': `(function () {
        let x = 1
        while (true) { try { let x = 2; try { break } catch {} } catch {} }
        return eval('x')
    })()`,
    'a var starts with the value of its parameter': `(function () {
        const seen = []
        seen.push((function (x = 5, f = () => x) { var x; let a = x; x = 7; return [a, f(), x] })())
        seen.push((function ({ x, y } = { x: 2, y: 3 }) { var y, z, x; return [x, y, z] })())
        seen.push((function (a = 1) { var arguments; return arguments.length })(1, 2))
        seen.push(((x = 1) => { var x; return x })())
        seen.push((function (x = 1) { var x; function x() {} return typeof x })())
        seen.push([...(function* (x = 1) { var x; yield x })()])
        seen.push((function (x = 1) { var x; return eval('x') })())
        seen.push(new (class { constructor(x = 8) { var x; this.x = x } })().x)
        return JSON.stringify(seen)
    })()`,
    'an async generator that yields a thenable compiles': `(function () {
        const i = (async function* () { yield 1; yield { then(r) { r(2) } } })()
        return typeof i.next
    })()`,
    'text that looks like a let statement stays as it is': `(function () {
        return JSON.stringify([\`a: let // x
b\`, String.raw\`if(a) let // text
b\`, 'if (a) let // text'])
    })()`,
    'a let statement ends at a line break': `(function () {
        var let = 2, seen = [], b = 1
        if (b) let // comment
        seen.push(1)
        lab: let // comment
        seen.push(2)
        with ({}) let // comment
        seen.push(3)
        for (; b--;) let // comment
        seen.push(4)
        return seen.join()
    })()`,
    'spreading an array fills its holes': `(function () {
        const a = [...Array(2)], b = [, 1, ...[1, , 3], , 7, ,]
        return JSON.stringify([a.length, 0 in a, Object.keys(a), b.length, Object.keys(b), 3 in b])
    })()`,
    'a sealed array keeps one value for each element': `(function () {
        const a = Object.seal([1, , 3])
        a[0] = 5
        Reflect.set(a, 2, 6)
        const seen = [a[0], [...a], a.map(x => x), a.length, JSON.stringify(a), Object.values(a), Object.isSealed(a), 1 in a]
        seen.push(Object.getOwnPropertyDescriptor(a, 0), a.indexOf(6), delete a[0])
        Object.assign(a, { 0: 7 })
        Object.freeze(a)
        a[0] = 8
        return JSON.stringify(seen.concat(a[0], Object.isFrozen(a)))
    })()`,
    'a comment that continues a let expression': `var let = 5; label: let // comment
        + 3`,
}

test.each(Object.entries(programs))('%s', (_, source) => {
    const expected = runInNewContext(source)
    expect(compileAndRun(source)).toEqual(expected)
    expect(evalRustVm(source)).toEqual(expected)
})

test('conflicts of a var with the block around it remain errors', () => {
    for (const source of ['{ let a; var a }', '{ let a; { var a } }', 'switch (0) { case 0: let a; var a }', '{ let f; if (1) for (var f of []); }']) {
        expect(() => compile(source)).toThrow(SyntaxError)
    }
})

test('regular expression literals do not depend on the host', () => {
    for (const source of ['/(?i:a)/.test("A")', '/(?<a>x)|(?<a>y)/.exec("y").groups.a === "y"', '/[\\p{L}--[a-z]]/v.test("A")', '/\\1(a)\\8/.test("a8")']) {
        expect(evalRustVm(source)).toBe(true)
    }
    for (const source of ['/(/', '/a/gg', '/a/uv', '/(?<a>x)(?<a>y)/', '/\\p{Nope}/u']) {
        expect(() => compile(`if (false) ${source}`)).toThrow(SyntaxError)
    }
})
