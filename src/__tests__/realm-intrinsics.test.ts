import * as vm from 'vm'
import { compileAndRun, createModuleLoader, run } from '../index'
import { compile } from '../compiler'
import { createVmAsyncSession } from '../serialization'

function createRealm() {
    const realm = vm.runInNewContext('globalThis')
    compileAndRun('0', realm)
    return realm
}

function blockReads(realm: any, ...names: string[]) {
    for (const name of names) {
        Object.defineProperty(realm, name, {
            configurable: true,
            get() { throw new Error('read ' + name) },
        })
    }
}

test('initializing a context skips accessors and leaves explicit reads observable', () => {
    const realm = Object.create(globalThis)
    blockReads(realm, 'Array', 'RegExp', 'Function', 'Promise', 'eval', 'Reflect', 'TypeError')
    expect(compileAndRun('Math.abs(-2) + [].length + /x/.source.length', realm)).toBe(3)
    expect(() => compileAndRun('Array', realm)).toThrow('read Array')
})

test('implicit arrays, templates and regexp literals keep the original prototypes', () => {
    const realm = createRealm()
    const { Array, RegExp } = realm
    const iterator = Array.prototype[Symbol.iterator]
    blockReads(realm, 'Array', 'RegExp')
    Array.prototype[Symbol.iterator] = null
    const result = compileAndRun(`
        function collect(...rest) {
            return { rest, iterator: arguments[Symbol.iterator] }
        }
        function tag(strings) { return strings }
        ;({ array: [], ...collect(1), template: tag\`abc\`, regex: /x/i })
    `, realm)
    for (const value of [result.array, result.rest, result.template, result.template.raw]) {
        expect(Object.getPrototypeOf(value)).toBe(Array.prototype)
    }
    expect(result.iterator).toBe(iterator)
    expect(Object.getPrototypeOf(result.regex)).toBe(RegExp.prototype)
    expect(result.regex.test('X')).toBe(true)
})

test('function creation and ordinary calls skip mutable dispatch bindings', () => {
    const realm = createRealm()
    const prototype = realm.Function.prototype
    blockReads(realm, 'eval', 'Function', 'Reflect')
    const result = compileAndRun(`
        function f() { return Math.abs(-3) }
        class C {}
        function* g() { yield 4 }
        ;({ f, C, value: f(), item: g().next().value })
    `, realm)
    expect(Object.getPrototypeOf(result.f)).toBe(prototype)
    expect(Object.getPrototypeOf(result.C)).toBe(prototype)
    expect(result.value).toBe(3)
    expect(result.item).toBe(4)
})

test('explicit global calls use replacements and saved intrinsics keep VM behavior', () => {
    const realm = createRealm()
    realm.replacement = () => 12
    expect(compileAndRun(`
        const savedEval = eval, SavedFunction = Function
        Reflect.construct = replacement
        globalThis.eval = globalThis.Function = globalThis.Array = globalThis.RegExp = replacement
        ;[eval("1"), Function("2"), Array(), RegExp(), Reflect.construct(), savedEval("3"), SavedFunction("return 4")()]
    `, realm)).toEqual([12, 12, 12, 12, 12, 3, 4])
})

test('an eval in the same context preserves the original intrinsics across deletion', () => {
    const realm = createRealm()
    const array = realm.Array
    const regex = realm.RegExp
    expect(compileAndRun(`
        delete globalThis.Array
        delete globalThis.RegExp
        eval("[[].constructor, /x/.constructor, typeof Array, typeof RegExp]")
    `, realm)).toEqual([array, regex, 'undefined', 'undefined'])
    expect(compileAndRun('typeof Array', realm)).toBe('undefined')
})

test('implicit errors use the original constructors without reading global error bindings', () => {
    const realm = createRealm()
    const { TypeError, ReferenceError, RangeError, SyntaxError } = realm
    blockReads(realm, 'TypeError', 'ReferenceError', 'RangeError', 'SyntaxError', 'Error')
    const result = compileAndRun(`
        const errors = []
        try { null.x } catch (e) { errors.push(e.constructor) }
        try { missingName } catch (e) { errors.push(e.constructor) }
        try { [].length = -1 } catch (e) { errors.push(e.constructor) }
        try { eval("let = ;") } catch (e) { errors.push(e.constructor) }
        try { (function () { 'use strict'; return arguments.callee })() } catch (e) { errors.push(e.constructor) }
        errors
    `, realm)
    expect(result).toEqual([TypeError, ReferenceError, RangeError, SyntaxError, TypeError])
})

test('host errors retain their data when mapped to the original realm constructors', () => {
    const realm = createRealm()
    const constructors = [realm.Error, realm.EvalError, realm.URIError, realm.AggregateError]
    blockReads(realm, 'Error', 'EvalError', 'URIError', 'AggregateError')
    const errors = [new Error('a'), new EvalError('b'), new URIError('c'), new AggregateError([1, 2], 'd')]
    realm.fail = (index: number) => { throw errors[index] }
    const mapped = compileAndRun(`
        const result = []
        for (let i = 0; i < 4; i++) {
            try { fail(i) } catch (e) { result.push(e) }
        }
        result
    `, realm)
    constructors.forEach((ctor, index) => {
        expect(mapped[index]).toBeInstanceOf(ctor)
        expect(mapped[index].message).toBe(errors[index].message)
    })
    expect(mapped[3].errors).toEqual([1, 2])
})

test('resource disposal uses captured SuppressedError or the original fallback Error', () => {
    for (const SuppressedError of [class extends Error {
        constructor(public error: unknown, public suppressed: unknown) { super() }
    }, undefined]) {
        const realm = Object.assign(Object.create(globalThis), { SuppressedError })
        compileAndRun('0', realm)
        blockReads(realm, 'SuppressedError', 'Error')
        const error = compileAndRun(`
            try { using item = { [Symbol.dispose]() { throw 2 } }; throw 1 }
            catch (e) { e }
        `, realm)
        expect(error).toBeInstanceOf(SuppressedError ?? Error)
        expect(error.error).toBe(2)
        expect(error.suppressed).toBe(1)
    }
})

test('async functions and async generators retain the context Promise', async () => {
    const realm = createRealm()
    const original = realm.Promise
    blockReads(realm, 'Promise')
    const { value, step } = compileAndRun(`
        async function* gen() { yield 8 }
        ;({ value: (async () => await 7)(), step: gen().next() })
    `, realm)
    expect(value).toBeInstanceOf(original)
    expect(step).toBeInstanceOf(original)
    expect(await value).toBe(7)
    expect(await step).toEqual({ value: 8, done: false })
})

test('module loaders reuse captured Promise methods and error constructors', async () => {
    const realm = createRealm()
    const original = realm.Promise
    const typeError = realm.TypeError
    blockReads(realm, 'Promise', 'TypeError')
    blockReads(original, 'resolve')
    const loader = createModuleLoader({ globalThis: realm, load: () => 'export default await 9' })
    expect(() => loader.evaluateSync(loader.link('entry'))).toThrow(typeError)
    const imported = loader.runScript('import("entry")', 'script')
    expect(imported).toBeInstanceOf(original)
    expect((await imported).default).toBe(9)
    await expect(loader.runScript('import("entry", null)', 'script')).rejects.toBeInstanceOf(typeError)
})

test('async sessions keep their own scheduler and the original function prototype', () => {
    const realm = createRealm()
    const prototype = realm.Function.prototype
    blockReads(realm, 'Function')
    const [program] = compile('Promise.resolve(5).then(x => { globalThis.result = x })')
    const session = createVmAsyncSession(program, { globalThis: realm, compileFunction: compile })
    expect(Object.getPrototypeOf(session.Promise)).toBe(prototype)
    session.runUntilIdleOrPause()
    expect(realm.result).toBe(5)
})

test('call, apply and bind from another VM context keep function redirects', () => {
    const owner = createRealm()
    const caller = createRealm()
    caller.target = owner.Math.abs
    const redirects = new WeakMap<Function, Function>([[caller.target, (n = 0) => 10 + n]])
    const [program] = compile(`
        const bound = target.bind(null, 3)
        ;[target.call(null, 1), target.apply(null, {0: 2, length: 1}), bound(),
          target.apply(null, null), Function.prototype.call.call(target, null, 4),
          bound instanceof target.constructor, bound.name, bound.length]
    `, { evalMode: true })
    expect(run(program, 0, caller, [], undefined, [], compile, redirects))
        .toEqual([11, 12, 13, 10, 14, true, 'bound abs', 0])
})

test('apply uses native argument conversion and replacements stay observable', () => {
    const realm = createRealm()
    const result = compileAndRun(`
        function collect(...args) { return args.length }
        const original = Function.prototype.apply
        const empty = collect.apply(null)
        const count = collect.apply(null, {length: 1.9})
        let rejected = false
        try { collect.apply(null, 'abc') } catch (e) { rejected = e instanceof TypeError }
        Function.prototype.apply = () => 42
        ;[empty, count, rejected, collect.apply(null, []), original.call(collect, null, [1, 2])]
    `, realm)
    expect(result).toEqual([0, 1, true, 42, 2])
})
