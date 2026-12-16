import { compileAndRun } from '../index'

const evaluate = (source: string) => compileAndRun(source, Object.create(globalThis))

test('computed keys precede static initialization and later methods and fields are available', () => {
    expect(evaluate(`
        const log = []
        class A {
            static first = (log.push('first'), new this().value)
            static [log.push('key')] = this.answer()
            value = 7
            static answer() { log.push('method'); return 42 }
        }
        [A.first, A[1], log.join(',')]
    `)).toEqual([7, 42, 'key,first,method'])
    expect(() => evaluate('class A { [A]() {} }')).toThrow(ReferenceError)
})

test('abrupt static initialization stops later initializers', () => {
    expect(evaluate(`
        let seen = 0
        try { class A { static first = missing; static next = seen++ } } catch {}
        seen
    `)).toBe(0)
})

test('field names are available at creation, including computed, private and symbol names', () => {
    expect(evaluate(`
        const key = Symbol('s')
        let count = 0
        class A {
            [key] = () => 1
            static [++count] = (function () {})
            #fn = async function* () {}
            named = function original() {}
            nested = class { static seen = this.name }
            read() { return this.#fn.name }
        }
        const a = new A()
        new A();
        [a[key].name, A[1].name, a.read(), a.named.name, a.nested.seen, count]
    `)).toEqual(['[s]', '1', '#fn', 'original', 'nested', 1])
})

test('static blocks interleave with fields, isolate var and support super, hoisting and new.target', () => {
    expect(evaluate(`
        class Parent { static get seed() { return 4 } }
        class A extends Parent {
            static n = 1
            static {
                var local = super.seed
                this.n += f()
                function f(){ return local }
            }
            static m = this.n
            static { this.n++; this.scope = [typeof local, new.target, this === A] }
        }
        [A.m, A.n, ...A.scope]
    `)).toEqual([5, 6, 'undefined', undefined, true])
    expect(() => evaluate('class A { static { throw new RangeError() } }')).toThrow(RangeError)
})

test('private methods and accessor pairs are branded before fields', () => {
    expect(evaluate(`
        class Base { answer(){ return 41 } }
        class A extends Base {
            value = this.#answer()
            #answer(){ return super.answer() + 1 }
            get #n(){ return this.value }
            set #n(x){ this.value = x }
            static first = this.#x
            static get #x(){ return 7 }
            inc(){ this.#n++; return this.#n }
            getFn(){ return this.#answer }
        }
        const a = new A()
        const b = new A()
        ;[a.inc(), b.value, A.first, a.getFn() === b.getFn(), a.getFn().name, Object.keys(a)]
    `)).toEqual([43, 42, 7, true, '#answer', ['value']])
    expect(() => evaluate('class A { #m(){} f(){this.#m = 1} }; new A().f()')).toThrow(TypeError)
    expect(() => evaluate('class A { static #x(){} static f(){this.#x()} }; class B extends A {}; B.f()')).toThrow(TypeError)
})

test('optional private access guards the receiver, preserves this and skips arguments', () => {
    expect(evaluate(`
        let calls = 0
        class A {
            #value = 3
            #fn(x) { return this.#value + x }
            get #optional(){ return null }
            static read(o){ return [o?.#value, o?.#fn?.(++calls), o?.#optional?.(++calls)] }
        }
        ;[A.read(null), A.read(new A()), calls]
    `)).toEqual([[undefined, undefined, undefined], [3, 4, undefined], 1])
    expect(() => evaluate('class A { #x; read(o){return o?.#x} }; new A().read({})')).toThrow(TypeError)
})

test('private destructuring updates the branded target and direct eval inherits private names', () => {
    expect(evaluate(`
        class A {
            #value
            read() { [this.#value] = [9]; return eval('this.#value') }
        }
        new A().read()
    `)).toBe(9)
    expect(() => evaluate('class A { read(o){return o?.#missing} }')).toThrow(SyntaxError)
    expect(() => evaluate('class A { static { eval("arguments") } }')).toThrow(SyntaxError)
    expect(() => evaluate('class A { get #x(){} static set #x(v){} }')).toThrow(SyntaxError)
})

test('nested methods keep their own arguments and can assign to their outer names', () => {
    expect(evaluate(`
        let method
        class A { static { new class { method() { method = arguments[0] } }().method(42) } }
        method
    `)).toBe(42)
})

test.each([
    'class A { #x; f(){ delete (this.#x) } }',
    'class A { #x; f(){ return super.#x } }',
    'class A { static { return } }',
    'class A { static { class B { [arguments]() {} } } }',
    'class A { static { await 1 } }',
    'class A { static "prototype" }',
    'class A { "constructor" }',
])('rejects invalid class syntax before execution in %s', source => {
    expect(() => evaluate(source)).toThrow(SyntaxError)
})

test('super in a nested arrow initializes the declaring class before returning', () => {
    expect(evaluate(`
        class A extends Object {
            value = this.#read()
            #read(){ return 7 }
            constructor(){ (() => super())() }
        }
        class B extends A { other = this.value + 1 }
        new B().other
    `)).toBe(8)
})
