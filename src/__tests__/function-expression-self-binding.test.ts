import * as compiler from '../compiler'
import * as runtime from '../runtime'
import { compileAndRun } from '../index'
import { evalRustVm } from '../rust-vm'

test('named function expression self binding shadows outer minified variable names', () => {
    const code = `
(function(){
    var t = false
    var seen = 0
    var self = {
        add: function() {
            return (function t(args) {
                Array.prototype.forEach.call(args, function(arg) {
                    if (arg && arg.length && typeof arg !== 'string') {
                        t(arg)
                    } else {
                        seen++
                    }
                })
            }(arguments), this)
        }
    }
    self.add([1])
    return seen
})()
`

    const [program] = compiler.compile(code, { evalMode: true })

    expect(runtime.run(program, 0, globalThis, [])).toBe(1)
})

test('named function expression self binding is immutable', () => {
    expect(compileAndRun(`
        var ref = function BindingIdentifier() {
            BindingIdentifier = 1
            ;(() => {
                BindingIdentifier = 2
            })()
            eval('BindingIdentifier = 3')
            return BindingIdentifier
        }

        ref() === ref
    `)).toBe(true)

    expect(() => compileAndRun(`
        'use strict'
        var ref = function BindingIdentifier() {
            BindingIdentifier = 1
        }

        ref()
    `)).toThrow(TypeError)
})


test.each([
    ['var foo = 1; var o = { foo: function () { return typeof foo } }; o.foo()', 'number'],
    ['var foo = 1; class A { foo = function () { return typeof foo } } new A().foo()', 'number'],
    ['var foo = 1; var o = { foo: function* () { yield typeof foo } }; o.foo().next().value', 'number'],
    ['var o = { bar9: function () { return typeof bar9 } }; o.bar9() + o.bar9.name', 'undefinedbar9'],
    ['(function f(f) { return typeof f })()', 'undefined'],
    ['(function f() { var f; return typeof f })()', 'undefined'],
    ['(function f() { function f() { return 1 } return f() })()', 1],
    ['(function f(a = typeof f) { return a })()', 'function'],
])('only the own name of a function expression is bound, unless hidden: %s', (code, expected) => {
    expect(compileAndRun(code)).toBe(expected)
    expect(evalRustVm(code)).toBe(expected)
})
