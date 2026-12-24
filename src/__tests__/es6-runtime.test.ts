import * as vm from 'vm'

import { compileAndRun } from '../index'

test('realm boxing survives replacement and deletion of the global Object binding', () => {
    const realm = vm.runInNewContext('globalThis')
    const original = realm.Object
    expect(compileAndRun(`
        globalThis.Object = function replacement() { throw new Error('called replacement') }
        ;[(1).toString, 'abc'[1], true.valueOf, (1n).valueOf, Symbol().valueOf, Object.name]
    `, realm)).toEqual([
        realm.Number.prototype.toString, 'b', realm.Boolean.prototype.valueOf,
        realm.BigInt.prototype.valueOf, realm.Symbol.prototype.valueOf, 'replacement',
    ])
    expect(compileAndRun(`
        delete globalThis.Object
        function boxed() { return this }
        class Example {}
        ;[typeof Object, (1).toString, boxed.call(1).constructor, ({}).constructor, Example.prototype.__proto__]
    `, realm)).toEqual(['undefined', realm.Number.prototype.toString, realm.Number, original, original.prototype])
})

test('eval and later executions reuse the original Object intrinsic for each context', () => {
    const realm = vm.runInNewContext('globalThis')
    const other = vm.runInNewContext('globalThis')
    expect(compileAndRun(`
        globalThis.Object = null
        eval("[(1).toString, Object]")
    `, realm)).toEqual([realm.Number.prototype.toString, null])
    expect(compileAndRun('(1).toString', other)).toBe(other.Number.prototype.toString)
    expect(compileAndRun('(1).toString', realm)).toBe(realm.Number.prototype.toString)
})

test('primitive iteration uses the context prototype and preserves the receiver after Object changes', async () => {
    const realm = vm.runInNewContext('globalThis')
    const result = compileAndRun(`
        String.prototype[Symbol.iterator] = function () {
            'use strict'
            return [typeof this][Symbol.iterator]()
        }
        globalThis.Object = null
        function* delegate() { yield* 'x' }
        async function collect() {
            for await (const item of 'x') return item
        }
        const items = [...'x']
        for (const item of 'x') items.push(item)
        items.push(delegate().next().value, collect())
        items
    `, realm)
    expect(await Promise.all(result)).toEqual(['string', 'string', 'string', 'string'])
})

test('implicit property access preserves primitive receivers and skips global Object getters', () => {
    const realm = vm.runInNewContext('globalThis')
    expect(compileAndRun(`
        let saved
        Object.defineProperty(Number.prototype, 'sample', {
            get() { 'use strict'; return typeof this },
            set(value) { 'use strict'; saved = this + value }
        })
        Object.defineProperty(globalThis, 'Object', { get() { throw new Error('read global Object') } })
        ;(3).sample = 4
        ;[(3).sample, saved, ({}).constructor.name]
    `, realm)).toEqual(['number', 7, 'Object'])
})

test('rest parameters create an unmapped arguments object', () => {
    const result = compileAndRun(`
        function collect(a, ...rest) {
            arguments[0] = 10
            rest[0] = 20
            return [a, arguments[0], rest[0], arguments[1], rest.length]
        }

        collect(1, 2, 3)
    `)

    expect(result).toEqual([1, 10, 20, 2, 2])
})

test('rest parameters use the provided realm Array prototype', () => {
    const context = vm.createContext({ console, require })
    const vmGlobal = vm.runInContext(`
        const g = Object.create(globalThis)
        g.globalThis = g
        g
    `, context)

    const result = compileAndRun(`
        function collect(...items) {
            return [
                items.constructor === Array,
                Array.isArray(items),
                Object.getPrototypeOf(items) === Array.prototype,
            ]
        }

        collect(1)
    `, vmGlobal)

    expect(result).toEqual([true, true, true])
})

test('arrow rest parameters work without a synthetic prelude', () => {
    expect(compileAndRun(`
        const collect = (...args) => args.join(',')
        collect('a', 'b', 'c')
    `)).toBe('a,b,c')
})

test('nullish coalescing short-circuits only null and undefined', () => {
    expect(compileAndRun(`
        let calls = 0
        function rhs() {
            calls += 1
            return 9
        }

        [null ?? rhs(), undefined ?? rhs(), 0 ?? rhs(), false ?? rhs(), '' ?? rhs(), calls]
    `)).toEqual([9, 9, 0, false, '', 2])

    expect(() => compileAndRun('0 && 0 ?? true')).toThrow(SyntaxError)
    expect(() => compileAndRun('0 ?? 0 || true')).toThrow(SyntaxError)
    expect(compileAndRun('(0 && 0) ?? true')).toBe(0)
    expect(compileAndRun('0 ?? (0 || true)')).toBe(0)
})

test('optional property and element access short-circuit nullish bases', () => {
    const createOptionalGlobal = () => vm.runInNewContext(`
        const g = Object.create(globalThis)
        g.globalThis = g
        g
    `)

    expect(compileAndRun(`
        null?.prop
    `)).toBeUndefined()

    expect(compileAndRun(`
        let keyCalls = 0
        const key = () => {
            keyCalls += 1
            return 'value'
        }

        [undefined?.[key()], keyCalls]
    `)).toEqual([undefined, 0])

    expect(compileAndRun(`
        const a = undefined
        let x = 1
        a?.b.c(++x).d
        undefined?.[++x]
        x
    `)).toBe(1)

    expect(compileAndRun(`
        const a = 'global'
        function fn() {
            const a = 'local'
            return eval?.('a')
        }
        fn()
    `, createOptionalGlobal())).toBe('global')

    expect(compileAndRun(`
        let keyCalls = 0
        const key = () => {
            keyCalls += 1
            return 'value'
        }

        [({ value: 7 })?.[key()], keyCalls]
    `)).toEqual([7, 1])

    expect(compileAndRun(`
        const slot = Symbol()
        const read = (scope, name) => scope[slot]?.[name]

        read({}, 'missing')
    `)).toBeUndefined()
})

test('logical assignment evaluates the reference once and short-circuits correctly', () => {
    expect(compileAndRun(`
        let keyCalls = 0
        let rhsCalls = 0
        const obj = { a: 0, b: 1, c: null }
        function key(name) {
            keyCalls += 1
            return name
        }
        function rhs(value) {
            rhsCalls += 1
            return value
        }

        obj[key('a')] &&= rhs(2);
        obj[key('b')] &&= rhs(3);
        obj[key('b')] ||= rhs(4);
        obj[key('a')] ||= rhs(5);
        obj[key('b')] ??= rhs(6);
        obj[key('c')] ??= rhs(7);

        [obj.a, obj.b, obj.c, keyCalls, rhsCalls]
    `)).toEqual([5, 3, 7, 6, 3])

    expect(compileAndRun(`
        var andValue = 1
        var orValue = 0
        var nullishValue

        andValue &&= function() {}
        orValue ||= class {}
        nullishValue ??= () => {}

        [andValue.name, orValue.name, nullishValue.name]
    `)).toEqual(['andValue', 'orValue', 'nullishValue'])
})

test('missing binary and compound operators evaluate through VM opcodes', () => {
    expect(compileAndRun(`
        let x = 5
        x %= 3
        x &= 3
        x |= 4
        x ^= 1
        x <<= 2
        x >>= 1
        x **= 2;

        [2 ** 3, x]
    `)).toEqual([8, 196])
})

test('sloppy legacy numeric and string literals keep JavaScript values', () => {
    expect(compileAndRun(String.raw`
        ;[
            077,
            09,
            '\1'.charCodeAt(0),
            '\8',
            '\9',
        ]
    `)).toEqual([63, 9, 1, '8', '9'])
})

test('setter default parameters keep length and parameter scope semantics', () => {
    expect(compileAndRun(`
        var x = 'outside'
        var assigned
        var probeParams
        var probeBody
        var obj = {
            set m(value = (probeParams = function() { return x }, 42)) {
                var x = 'inside'
                assigned = value
                probeBody = function() { return x }
            }
        }

        obj.m = undefined
        var objectSetter = Object.getOwnPropertyDescriptor(obj, 'm').set

        class C {
            set m(value = 42) {
                this.value = value
            }
        }
        var classSetter = Object.getOwnPropertyDescriptor(C.prototype, 'm').set
        var c = new C()
        c.m = undefined

        ;[assigned, c.value, objectSetter.length, classSetter.length, probeParams(), probeBody()]
    `)).toEqual([42, 42, 0, 0, 'outside', 'inside'])
})

test('static constructor class elements are ordinary static members', async () => {
    expect(await compileAndRun(`
        (async function () {
            class Method {
                constructor() {
                    this.instance = true
                }

                static constructor(a, b) {
                    return this.name + a + b
                }
            }

            class AsyncMethod {
                static async constructor(value) {
                    return value + 1
                }
            }

            class GeneratorMethod {
                static *constructor(value) {
                    yield value
                    return value + 1
                }
            }

            class AccessorMethod {
                static get constructor() {
                    return this.saved
                }

                static set constructor(value = 'default') {
                    this.saved = value
                }
            }

            var methodDescriptor = Object.getOwnPropertyDescriptor(Method, 'constructor')
            var constructError = false
            try {
                new Method.constructor()
            } catch (error) {
                constructError = error.constructor === TypeError
            }

            var iterator = GeneratorMethod.constructor(2)
            AccessorMethod.constructor = 'saved'

            return [
                new Method().instance,
                Method.constructor('a', 'b'),
                methodDescriptor.value.length,
                methodDescriptor.value.name,
                methodDescriptor.value.hasOwnProperty('prototype'),
                constructError,
                await AsyncMethod.constructor(4),
                GeneratorMethod.constructor.name,
                iterator.next().value,
                iterator.next().value,
                AccessorMethod.constructor,
            ]
        })()
    `)).toEqual([true, 'Methodab', 2, 'constructor', false, true, 5, 'constructor', 2, 3, 'saved'])
})

test('object literal methods remain sloppy outside strict source', () => {
    expect(compileAndRun(`
        var values = []
        var obj = {
            m(yield) {
                values.push(yield)
                return this === globalThis
            },
            n(eval) {
                return eval
            }
        }

        values.push(obj.m.call(null, 'yield-name'))
        values.push(obj.n('eval-name'))
        values
    `)).toEqual(['yield-name', true, 'eval-name'])
})

test('spread calls preserve direct eval semantics', () => {
    expect(compileAndRun(`
        const src = ['40 + 2']
        eval(...src)
    `)).toBe(42)
})

test('direct eval inherits lexical new.target and super context', () => {
    expect(compileAndRun(`
        var seenNewTarget
        function CaptureNewTarget() {
            seenNewTarget = eval('new.target')
        }

        CaptureNewTarget()
        var plainCall = seenNewTarget
        new CaptureNewTarget()

        var proto = { value: 262 }
        var obj = {
            method() {
                return eval('super.value')
            }
        }
        Object.setPrototypeOf(obj, proto)

        class Base {
            constructor() {
                this.count = 1
            }

            value() {
                return 'base'
            }
        }

        class Derived extends Base {
            constructor() {
                (() => super())()
                this.after = 2
            }

            method() {
                return (() => super.value())()
            }
        }

        var derived = new Derived()

        ;[
            plainCall,
            seenNewTarget === CaptureNewTarget,
            obj.method(),
            derived.count,
            derived.after,
            derived.method(),
        ]
    `)).toEqual([undefined, true, 262, 1, 2, 'base'])

    expect(() => compileAndRun(`
        (() => eval('new.target'))()
    `)).toThrow(SyntaxError)

    expect(() => compileAndRun(`
        function invalid() {
            return eval('super.value')
        }
        invalid()
    `)).toThrow(SyntaxError)

    expect(() => compileAndRun(`
        class InvalidBase {
            constructor() {
                super()
            }
        }
    `)).toThrow(SyntaxError)

    expect(() => compileAndRun(`
        class Base {}
        class InvalidNested extends Base {
            method() {
                function nested() {
                    return super.value
                }
                return nested()
            }
        }
    `)).toThrow(SyntaxError)
})

test('super calls and references keep spec evaluation order', () => {
    expect(compileAndRun(`
        var superCallCount = 0
        class A {
            constructor() {
                superCallCount++
            }
        }

        class B extends A {
            constructor() {
                super()
                this.af = _ => super()
            }
        }

        var b = new B()
        var repeatedSuperError = false
        try {
            b.af()
        } catch (error) {
            repeatedSuperError = error.constructor === ReferenceError
        }

        var count = 0
        class NullBase {
            static assignName() {
                super.x = count += 1
            }

            static assignComputed() {
                super[0] = count += 2
            }

            static remove() {
                delete super.x
            }
        }

        Object.setPrototypeOf(NullBase, null)

        var nameAssignError = false
        var computedAssignError = false
        var deleteError = false
        try {
            NullBase.assignName()
        } catch (error) {
            nameAssignError = error.constructor === TypeError
        }
        try {
            NullBase.assignComputed()
        } catch (error) {
            computedAssignError = error.constructor === TypeError
        }
        try {
            NullBase.remove()
        } catch (error) {
            deleteError = error.constructor === ReferenceError
        }

        var iter = {
            [Symbol.iterator]() {
                return this
            },
            next() {
                return { done: false }
            },
            return() {
                this.f()
                return { done: true }
            },
        }

        class C extends class {} {
            constructor() {
                iter.f = () => super()
                for (var k of iter) {
                    return
                }
            }
        }

        var closedSuper = new C()

        ;[
            repeatedSuperError,
            superCallCount,
            nameAssignError,
            computedAssignError,
            deleteError,
            count,
            typeof closedSuper,
        ]
    `)).toEqual([true, 2, true, true, true, 3, 'object'])
})

test('calls resolve callees before evaluating arguments', () => {
    const missingMemberGlobal = Object.create(globalThis)
    missingMemberGlobal.globalThis = missingMemberGlobal
    expect(() => compileAndRun(`
        globalThis.missingArgCalled = false
        function missingArg() {
            globalThis.missingArgCalled = true
        }

        ;({}).missing.deep(missingArg())
    `, missingMemberGlobal)).toThrow(TypeError)
    expect(missingMemberGlobal.missingArgCalled).toBe(false)

    expect(compileAndRun(`
        const order = []
        const target = {
            get method() {
                order.push('get')
                return function(value) {
                    order.push('call:' + value)
                }
            }
        }
        function arg() {
            order.push('arg')
            return 'value'
        }
        target.method(arg())

        order.join(',')
    `)).toBe('get,arg,call:value')

    const missingIdentifierGlobal = Object.create(globalThis)
    missingIdentifierGlobal.globalThis = missingIdentifierGlobal
    expect(() => compileAndRun(`
        globalThis.called = false
        function arg() {
            globalThis.called = true
        }

        missing(arg())
    `, missingIdentifierGlobal)).toThrow(ReferenceError)
    expect(missingIdentifierGlobal.called).toBe(false)
})

test('strict directives require raw use strict string literals', () => {
    expect(compileAndRun(`
        function strictFn() {
            'use strict'
            return this === undefined
        }
        strictFn.call(undefined)
    `)).toBe(true)

    expect(compileAndRun(String.raw`
        function escapedSpace() {
            'use\u0020strict'
            return this !== undefined
        }
        escapedSpace.call(undefined)
    `)).toBe(true)

    expect(compileAndRun(String.raw`
        function lineContinuation() {
            'use str\
ict'
            return this !== undefined
        }
        lineContinuation.call(undefined)
    `)).toBe(true)
})

test('spread works for new, super, and super property calls', () => {
    const result = compileAndRun(`
        class Base {
            constructor(...args) {
                this.values = args
            }

            sum(...args) {
                return this.values[0] + args[0] + args[1]
            }
        }

        class Derived extends Base {
            constructor(...args) {
                super(...args)
            }

            sumTwice(...args) {
                return super.sum(...args) * 2
            }
        }

        const derived = new Derived(...[3, 4]);
        [derived.values.join(','), derived.sumTwice(...[5, 6])]
    `)

    expect(result).toEqual(['3,4', 28])
})

test('super property references use home object and receiver semantics', () => {
    const result = compileAndRun(`
        const log = []
        const proto = {
            p: 'ok',
            get value() {
                return this.marker
            },
            method(v) {
                this.count += v
                return this.count
            },
            set saved(v) {
                this.savedThis = this
                this.savedValue = v
            }
        }
        const changedProto = { p: 'bad' }
        const obj = {
            __proto__: proto,
            marker: 'obj',
            count: 1,
            run(key) {
                log.push(super.value)
                log.push(super.method(2))
                super.saved = 7
                return () => super[key]
            }
        }
        const key = {
            toString() {
                Object.setPrototypeOf(obj, changedProto)
                return 'p'
            }
        }

        const read = obj.run(key);
        [
            log.join(','),
            obj.savedThis === obj,
            obj.savedValue,
            read(),
            Object.getPrototypeOf(obj) === changedProto
        ]
    `)

    expect(result).toEqual(['obj,3', true, 7, 'ok', true])
})

test('static super properties and object spread in super arguments keep stack shape', () => {
    const result = compileAndRun(`
        class Parent {
            static get x() {
                return 2
            }
            constructor(obj) {
                this.keyCount = Object.keys(obj).length
            }
        }
        class Child extends Parent {
            constructor() {
                super({...null})
            }
            static read() {
                return super.x
            }
        }

        const child = new Child();
        [Child.read(), child.keyCount]
    `)

    expect(result).toEqual([2, 0])
})

test('super calls bind this once and evaluate to the constructed receiver', () => {
    const result = compileAndRun(`
        const customThis = { custom: true }
        let value
        let secondSuperError
        function Parent() {
            return customThis
        }
        class Child extends Parent {
            constructor() {
                value = super()
                try {
                    super()
                } catch (err) {
                    secondSuperError = err
                }
            }
        }

        new Child();
        [value === customThis, secondSuperError instanceof ReferenceError]
    `)

    expect(result).toEqual([true, true])
})

test('super constructor lookup is dynamic after argument evaluation', () => {
    const result = compileAndRun(`
        let evaluatedArg = false
        let caught
        class C extends Object {
            constructor() {
                try {
                    super(evaluatedArg = true)
                } catch (err) {
                    caught = err
                }
            }
        }

        Object.setPrototypeOf(C, parseInt)
        try {
            new C();
        } catch (err) {}

        [evaluatedArg, caught instanceof TypeError]
    `)

    expect(result).toEqual([true, true])
})

test('extends null and sloppy object super assignment follow super reference rules', () => {
    const result = compileAndRun(`
        let nullProtoError
        class NullBase extends null {
            method() {
                try {
                    super.x
                } catch (err) {
                    nullProtoError = err
                }
            }
        }
        NullBase.prototype.method();

        const obj = {
            method() {
                super.x = 8
                Object.freeze(obj)
                super.y = 9
            }
        }
        obj.method();

        [
            nullProtoError instanceof TypeError,
            Object.prototype.hasOwnProperty.call(obj, 'x'),
            Object.prototype.hasOwnProperty.call(obj, 'y')
        ]
    `)

    expect(result).toEqual([true, true, false])
})

test('class and method function objects expose ECMAScript shape', () => {
    const result = compileAndRun(`
        class C {
            method() {}
            get value() {}
            set value(v) {}
        }
        const instance = new C()
        const accessor = Object.getOwnPropertyDescriptor(C.prototype, 'value')
        const classPrototype = Object.getOwnPropertyDescriptor(C, 'prototype')
        const objectMethod = { method() {} }.method;

        [
            classPrototype.writable,
            Object.prototype.hasOwnProperty.call(instance.method, 'prototype'),
            Object.prototype.hasOwnProperty.call(instance.method, 'caller'),
            Object.prototype.hasOwnProperty.call(instance.method, 'arguments'),
            Object.prototype.hasOwnProperty.call(accessor.get, 'prototype'),
            Object.prototype.hasOwnProperty.call(accessor.set, 'prototype'),
            Object.prototype.hasOwnProperty.call(objectMethod, 'prototype'),
            Object.prototype.hasOwnProperty.call(objectMethod, 'caller')
        ]
    `)

    expect(result).toEqual([false, false, false, false, false, false, false, false])
})

test('class constructors require new and derived constructors reject primitive returns', () => {
    const result = compileAndRun(`
        let callError
        let returnError
        let catchReturnError
        let boundGeneratorError
        let boundGeneratorPrototypeReached = false
        class Base {}
        class Derived extends Base {
            constructor() {
                super()
                return 0
            }
        }
        class CatchDerived extends Base {
            constructor() {
                super()
                try {
                    return 0
                } catch (err) {
                    return {}
                }
            }
        }
        const BoundGenerator = (function* () {}).bind()
        Object.defineProperty(BoundGenerator, 'prototype', {
            get() {
                boundGeneratorPrototypeReached = true
                return {}
            }
        })

        try {
            Base()
        } catch (err) {
            callError = err
        }
        try {
            new Derived()
        } catch (err) {
            returnError = err
        }
        try {
            new CatchDerived()
        } catch (err) {
            catchReturnError = err
        }
        try {
            class Bad extends BoundGenerator {}
        } catch (err) {
            boundGeneratorError = err
        }

        [
            callError instanceof TypeError,
            returnError instanceof TypeError,
            catchReturnError instanceof TypeError,
            boundGeneratorError instanceof TypeError,
            boundGeneratorPrototypeReached
        ]
    `)

    expect(result).toEqual([true, true, true, true, false])
})

test('derived classes resolve heritage bindings through the class scope', () => {
    const result = compileAndRun(`
        function make(Constructor) {
            class Typed extends Constructor {}
            const arr = new Typed(2)
            return [
                arr.length,
                arr instanceof Typed,
                Object.getPrototypeOf(Typed.prototype) === Constructor.prototype
            ]
        }
        make(Float64Array)
    `)

    expect(result).toEqual([2, true, true])
})

test('GeneratorFunction subclasses create callable generator functions', () => {
    const result = compileAndRun(`
        var GeneratorFunction = Object.getPrototypeOf(function* () {}).constructor
        class GFn extends GeneratorFunction {}

        var gfn = new GFn('a', 'yield a; yield a * 2;')
        var iter = gfn(21)
        var prototypeDescriptor = Object.getOwnPropertyDescriptor(gfn, 'prototype')

        ;[
            iter.next().value,
            iter.next().value,
            gfn.length,
            gfn.name,
            prototypeDescriptor.writable,
            prototypeDescriptor.enumerable,
            prototypeDescriptor.configurable,
            gfn instanceof GFn
        ]
    `)

    expect(result).toEqual([21, 42, 1, 'anonymous', true, false, false, true])
})

test('anonymous class expressions infer names from variable initializers', () => {
    const result = compileAndRun(`
        var C = class {};
        let D = class {};
        const E = class {};
        [C.name, D.name, E.name]
    `)

    expect(result).toEqual(['C', 'D', 'E'])
})

test('anonymous function and class assignments infer names from identifier targets', () => {
    const result = compileAndRun(`
        var fn
        var arrow
        var gen
        var cls
        var cover
        var xCover
        var lhsCover

        fn = function() {}
        arrow = () => {}
        gen = function*() {}
        cls = class {}
        cover = (function() {})
        xCover = (0, function() {})
        ;(lhsCover) = function() {}

        ;[fn.name, arrow.name, gen.name, cls.name, cover.name, xCover.name, lhsCover.name]
    `)

    expect(result).toEqual(['fn', 'arrow', 'gen', 'cls', 'cover', '', ''])
})

test('class name bindings are inner immutable bindings', () => {
    const result = compileAndRun(`
        var outer = 'outside'
        var Expr = class outer {
            method() {
                return outer
            }
            update() {
                outer = null
            }
        }

        var exprBefore = outer
        var exprMethod = new Expr().method() === Expr
        var exprAssignError
        try {
            new Expr().update()
        } catch (err) {
            exprAssignError = err
        }

        var declaredBefore
        var declaredMethod
        var declaredAssignError
        class Declared {
            method() {
                return Declared
            }
            update() {
                Declared = null
            }
        }
        var DeclaredRef = Declared
        Declared = 'changed outside'
        declaredBefore = Declared
        declaredMethod = new DeclaredRef().method() === DeclaredRef
        try {
            new DeclaredRef().update()
        } catch (err) {
            declaredAssignError = err
        }

        var heritageProbe
        var Heritage = class Heritage extends (
            heritageProbe = function() { return Heritage },
            Object
        ) {}

        var heritageError
        try {
            class Bad extends Bad {}
        } catch (err) {
            heritageError = err
        }

        [
            exprBefore,
            exprMethod,
            exprAssignError instanceof TypeError,
            declaredBefore,
            declaredMethod,
            declaredAssignError instanceof TypeError,
            heritageProbe() === Heritage,
            heritageError instanceof ReferenceError
        ]
    `)

    expect(result).toEqual(['outside', true, true, 'changed outside', true, true, true, true])
})

test('tagged templates keep cooked/raw strings, freezing, and per-site identity', () => {
    const result = compileAndRun(`
        function tag(strings) {
            return strings
        }

        function getTemplate() {
            return tag\`a\\nb\`
        }

        const first = getTemplate()
        const second = getTemplate();

        [
            first === second,
            first[0] === 'a\\nb',
            first.raw[0] === 'a\\\\nb',
            Object.isFrozen(first),
            Object.isFrozen(first.raw),
        ]
    `)

    expect(result).toEqual([true, true, true, true, true])
})

test('tagged templates preserve invalid escapes and normalize raw line terminators', () => {
    expect(compileAndRun(
        "(strings => [strings[0], strings.raw[0]])`\\01`"
    )).toEqual([undefined, '\\01'])

    expect(compileAndRun(
        "(strings => [strings[0], strings.raw[0]])`\\\r\n\\\n\\\r`"
    )).toEqual(['', '\\\n\\\n\\\n'])

    expect(compileAndRun(
        "(strings => [strings[0], strings.raw[0]])`\r\n\n\r`"
    )).toEqual(['\n\n\n', '\n\n\n'])
})

test('tagged template method calls preserve this', () => {
    expect(compileAndRun(`
        const obj = {
            value: 7,
            tag(strings) {
                return [this.value, strings[0]]
            }
        }

        obj.tag\`ok\`
    `)).toEqual([7, 'ok'])
})

test('tagged templates reuse the same object identity at one call site', () => {
    expect(compileAndRun(`
        const id = (a) => a
        const m = new Map()

        for (let i = 0; i < 10; i++) {
            m.set(id\`\`, \`\`)
        }

        [...m.keys()].length
    `)).toBe(1)
})

test('destructuring declarations initialize array and object bindings', () => {
    expect(compileAndRun(`
        const { a, b = 2 } = { a: 1 };
        let [x, , y = 4, ...rest] = [10, 20, undefined, 30, 40];

        [a, b, x, y, rest.join(',')]
    `)).toEqual([1, 2, 10, 4, '30,40'])
})

test('object binding rest copies own enumerable leftovers', () => {
    expect(compileAndRun(`
        var source = { a: 1, b: 2 };
        var { a: first, ...rest } = source;
        [first, typeof rest, Object.keys(rest).join(',')]
    `)).toEqual([1, 'object', 'b'])
})

test('object binding rest supports computed exclusions and skips non-enumerable keys', () => {
    expect(compileAndRun(`
        var key = 'a'
        var getterCalls = 0
        var source = {}
        Object.defineProperty(source, 'a', {
            enumerable: true,
            get() {
                getterCalls += 1
                return 1
            }
        })
        Object.defineProperty(source, 'hidden', {
            enumerable: false,
            value: 2
        })
        source.b = 3

        var { [key]: first, ...rest } = source;
        [first, getterCalls, Object.keys(rest).join(','), 'hidden' in rest, rest.b]
    `)).toEqual([1, 1, 'b', false, 3])
})

test('destructuring assignment patterns work for arrays and objects', () => {
    expect(compileAndRun(`
        var a = 0;
        var b = 0;
        var c = 0;
        var rest = [];

        ([a, b = 3, ...rest] = [1, undefined, 4, 5]);
        ({ a: c, b } = { a: 9, b: 2 });

        [a, b, c, rest.join(',')]
    `)).toEqual([1, 2, 9, '4,5'])
})

test('destructuring assignment supports mixed nested rest object patterns', () => {
    expect(compileAndRun(`
        let b, c;
        ([, ...{ '2': b, ...c }] = [1, 2, 3, 4]);

        [b, Array.isArray(c), c[0], c[1], c.length]
    `)).toEqual([4, false, 2, 3, undefined])
})

test('array binding closes iterators that are not exhausted', () => {
    expect(compileAndRun(`
        let doneCallCount = 0
        const iter = {
            [Symbol.iterator]() {
                return {
                    next() {
                        return { value: 1, done: false }
                    },
                    return() {
                        doneCallCount += 1
                        return {}
                    }
                }
            }
        }

        const [x] = iter
        doneCallCount
    `)).toBe(1)
})

test('array binding does not close iterators once exhausted', () => {
    expect(compileAndRun(`
        let doneCallCount = 0
        const iter = {
            [Symbol.iterator]() {
                let index = 0
                return {
                    next() {
                        index += 1
                        return index === 1
                            ? { value: 1, done: false }
                            : { value: undefined, done: true }
                    },
                    return() {
                        doneCallCount += 1
                        return {}
                    }
                }
            }
        }

        let [x, y] = iter
        doneCallCount
    `)).toBe(0)
})

test('array assignment rest closes iterators when assignment-target evaluation throws', () => {
    expect(compileAndRun(`
        var nextCount = 0
        var returnCount = 0
        var iterable = {}
        var iterator = {
            next() {
                nextCount += 1
                return { done: true }
            },
            return() {
                returnCount += 1
                return {}
            }
        }
        var thrower = function() {
            throw new Error('boom')
        }
        iterable[Symbol.iterator] = function() {
            return iterator
        }

        try {
            0, [...{}[thrower()]] = iterable
        } catch (e) {}

        [nextCount, returnCount]
    `)).toEqual([0, 1])
})

test('array assignment rest materializes undefined values from holey arrays', () => {
    expect(compileAndRun(`
        var x = null
        let length
        var vals = [,];

        [...{ 0: x, length }] = vals;

        [x === undefined, length]
    `)).toEqual([true, 1])
})

test('array iterator close requires an object return result on normal completion', () => {
    expect(() => compileAndRun(`
        const iter = {
            [Symbol.iterator]() {
                return {
                    next() {
                        return { value: 1, done: false }
                    },
                    return() {
                        return null
                    }
                }
            }
        }

        const [x] = iter
    `)).toThrow(TypeError)
})

test('destructuring assignment evaluates iterator done before coercing the property key', () => {
    expect(compileAndRun(`
        var log = [];

        function source() {
            log.push('source');
            var iterator = {
                next: function() {
                    log.push('iterator-step');
                    return {
                        get done() {
                            log.push('iterator-done');
                            return true;
                        },
                        get value() {
                            log.push('iterator-value');
                        }
                    };
                }
            };
            var source = {};
            source[Symbol.iterator] = function() {
                log.push('iterator');
                return iterator;
            };
            return source;
        }

        function target() {
            log.push('target');
            return target = {
                set q(v) {
                    log.push('set');
                }
            };
        }

        function targetKey() {
            log.push('target-key');
            return {
                toString: function() {
                    log.push('target-key-tostring');
                    return 'q';
                }
            };
        }

        ([target()[targetKey()]] = source());
        log;
    `)).toEqual([
        'source',
        'iterator',
        'target',
        'target-key',
        'iterator-step',
        'iterator-done',
        'target-key-tostring',
        'set',
    ])
})

test('generator return closes iterators during destructuring assignment suspension', () => {
    expect(compileAndRun(`
        var returnCount = 0
        var iterable = {}
        var iterator = {
            next() {
                return { done: false, value: undefined }
            },
            return() {
                returnCount += 1
                return {}
            }
        }
        iterable[Symbol.iterator] = function() {
            return iterator
        }

        function* g() {
            var vals = iterable
            var result
            result = [ {} = yield ] = vals
        }

        var result
        var iter = g()
        iter.next()
        result = iter.return(777);

        [returnCount, result.value, result.done]
    `)).toEqual([1, 777, true])
})

test('generator return close errors override the pending return result in destructuring assignment', () => {
    expect(() => compileAndRun(`
        var iterable = {}
        var iterator = {
            next() {
                return { done: false, value: undefined }
            },
            return() {
                throw new Error('close')
            }
        }
        iterable[Symbol.iterator] = function() {
            return iterator
        }

        function* g() {
            var vals = iterable
            var result
            result = [ {} = yield ] = vals
        }

        var result
        var iter = g()
        iter.next()
        result = iter.return(777);
    `)).toThrow('close')
})

test('generator throw preserves the original abrupt completion when iterator close also throws', () => {
    expect(compileAndRun(`
        var returnCount = 0
        var iterable = {}
        var iterator = {
            next() {
                return { done: false, value: undefined }
            },
            return() {
                returnCount += 1
                throw new Error('close')
            }
        }
        iterable[Symbol.iterator] = function() {
            return iterator
        }

        function* g() {
            var vals = iterable
            var result
            result = [ {} = yield ] = vals
        }

        var result
        var iter = g()
        iter.next()

        try {
            result = iter.throw(new Error('outer'));
        } catch (error) {
            [returnCount, error.message]
        }
    `)).toEqual([1, 'outer'])
})

test('destructured and default parameters keep arguments unmapped', () => {
    expect(compileAndRun(`
        function collect(a = 1, { b } = { b: a + 1 }, ...rest) {
            arguments[0] = 10
            return [a, b, arguments[0], rest.join(',')]
        }

        collect(undefined, undefined, 3, 4)
    `)).toEqual([1, 2, 10, '3,4'])
})

test('parameter defaults observe parameter TDZ before body activation', () => {
    expect(compileAndRun(`
        var callCount = 0
        try {
            (function (x = x) {
                callCount += 1
            })()
        } catch (error) {
            [error instanceof ReferenceError, callCount]
        }
    `)).toEqual([true, 0])

    expect(compileAndRun(`
        var callCount = 0
        try {
            (function (x = y, y) {
                callCount += 1
            })()
        } catch (error) {
            [error instanceof ReferenceError, callCount]
        }
    `)).toEqual([true, 0])
})

test('block function declarations capture active block scopes', () => {
    expect(compileAndRun(`
        function collect(one) {
            var x = one + 1
            let y = one + 2
            const u = one + 4
            {
                let z = one + 3
                const v = one + 5
                function f() {
                    return [one, x, y, z, u, v]
                }
                return f()
            }
        }

        collect(1)
    `)).toEqual([1, 2, 3, 4, 5, 6])

    expect(compileAndRun(`
        {
            function getBeforeInitialization() { return x + 1 }
            try {
                getBeforeInitialization()
            } catch (error) {
                error instanceof ReferenceError
            }
            let x
        }
    `)).toBe(true)

    expect(compileAndRun(`
        {
            function setBeforeInitialization() { x = 1 }
            try {
                setBeforeInitialization()
            } catch (error) {
                error instanceof ReferenceError
            }
            let x
        }
    `)).toBe(true)
})

test('parameter defaults cannot see body function bindings before body activation', () => {
    expect(() => compileAndRun(`
        {
            const a = (b = __paramBodyFunction) => {
                function __paramBodyFunction() {}
                return b
            }

            a()
        }
    `)).toThrow(/__paramBodyFunction is not defined/)
})

test('parameter defaults cannot see body var bindings before body activation', () => {
    expect(() => compileAndRun(`
        {
            const a = (b = __paramBodyVar) => {
                var __paramBodyVar = 1
                return b
            }

            a()
        }
    `)).toThrow(/__paramBodyVar is not defined/)
})

test('closures created during parameter defaults do not capture future body bindings', () => {
    expect(() => compileAndRun(`
        {
            const a = (read = () => __paramClosureBodyFunction) => {
                function __paramClosureBodyFunction() {}
                return read()
            }

            a()
        }
    `)).toThrow(/__paramClosureBodyFunction is not defined/)
})

test('direct eval in parameter defaults writes var bindings into the function variable environment', () => {
    expect(compileAndRun(`
        {
            const a = function (b1 = eval('var c = 1; c')) {
                return [b1, c]
            }

            a()
        }
    `)).toEqual([1, 1])
})

test('later parameter defaults read eval-created vars before falling back to outer bindings', () => {
    expect(compileAndRun(`
        {
            const c = 3;
            const a = (b1 = eval('var c = 1; 0'), b2 = c + 1) => [b1, b2];
            const result = a();

            [result[0], result[1], c]
        }
    `)).toEqual([0, 2, 3])
})

test('closures in parameter defaults observe eval-created parameter vars', () => {
    expect(compileAndRun(`
        var x = 'outside'
        var probe1, probe2, probeBody

        ;(function(
            _ = probe1 = function() { return x },
            ...[__ = (eval('var x = "inside"'), probe2 = function() { return x })]
        ) {
            probeBody = function() { return x }
        })();

        [probe1(), probe2(), probeBody()]
    `)).toEqual(['inside', 'inside', 'inside'])
})

test('sloppy direct eval rejects var declarations over lexical eval environments', () => {
    expect(compileAndRun(`
        var callCount = 0
        try {
            (function(a = eval('var a = 42')) {
                callCount += 1
            })()
        } catch (error) {
            [error instanceof SyntaxError, callCount]
        }
    `)).toEqual([true, 0])

    expect(compileAndRun(`
        try {
            (function() {
                let x
                eval('var x')
            })()
        } catch (error) {
            error instanceof SyntaxError
        }
    `)).toBe(true)
})

test('sloppy direct eval rejects arguments var in parameter eval environments', () => {
    expect(compileAndRun(`
        var callCount = 0
        try {
            (function(p = eval('var arguments')) {
                callCount += 1
            })()
        } catch (error) {
            [error instanceof SyntaxError, callCount]
        }
    `)).toEqual([true, 0])
})

test('eval declaration instantiation uses eval lexical and variable environments', () => {
    const global = Object.create(globalThis)
    global.globalThis = global

    expect(compileAndRun(`
        var initialExisting, localInitial, localDeleted, strictFunctionType
        var __flatEvalExisting = 23

        eval('let __flatEvalLexical = 1')
        var lexicalHidden = typeof __flatEvalLexical === 'undefined'

        let __flatEvalOutside = 23
        eval('let __flatEvalOutside; let __flatEvalHidden = 1')
        var directEvalLexicalHidden = typeof __flatEvalHidden === 'undefined'
        ;(0, eval)('let __flatEvalOutside; let __flatIndirectEvalHidden = 1')
        var indirectEvalLexicalHidden = typeof __flatIndirectEvalHidden === 'undefined'

        eval('initialExisting = __flatEvalExisting; var __flatEvalExisting = 45')
        var existingDescriptor = Object.getOwnPropertyDescriptor(globalThis, '__flatEvalExisting')

        eval('var __flatEvalNew = 11')
        var newDescriptor = Object.getOwnPropertyDescriptor(globalThis, '__flatEvalNew')

        ;(function () {
            eval('localInitial = __flatEvalLocal; delete __flatEvalLocal; localDeleted = function () { try { __flatEvalLocal; return false } catch (error) { return error instanceof ReferenceError } }; var __flatEvalLocal')
        })()

        ;(function () {
            eval('"use strict"; function __flatStrictEvalFunction () {}')
            strictFunctionType = typeof __flatStrictEvalFunction
        })()

        var out = [
            lexicalHidden,
            initialExisting,
            __flatEvalExisting,
            existingDescriptor.configurable,
            globalThis.__flatEvalNew,
            newDescriptor.configurable,
            localInitial,
            localDeleted(),
            strictFunctionType,
            directEvalLexicalHidden,
            indirectEvalLexicalHidden
        ]
        delete globalThis.__flatEvalNew
        out
    `, global)).toEqual([true, 23, 45, false, 11, true, undefined, true, 'undefined', true, true])
})

test('global script declarations use global environment record semantics', () => {
    const createGlobal = () => vm.runInNewContext(`
        const g = Object.create(globalThis)
        g.globalThis = g
        g
    `)

    const lexicalGlobal = createGlobal()
    compileAndRun(`
        let __flatGlobalLet = 1
        const __flatGlobalConst = 3
        class __flatGlobalClass {}
    `, lexicalGlobal)
    expect(compileAndRun(`
        var constAssignmentThrows = false
        try {
            __flatGlobalConst = 4
        } catch (error) {
            constAssignmentThrows = error instanceof TypeError
        }

        __flatGlobalLet = 2
        __flatGlobalClass = 5
        var out = [
            __flatGlobalLet,
            __flatGlobalConst,
            __flatGlobalClass,
            constAssignmentThrows,
            this.hasOwnProperty('__flatGlobalLet'),
            this.hasOwnProperty('__flatGlobalConst'),
            this.hasOwnProperty('__flatGlobalClass')
        ]
        out
    `, lexicalGlobal)).toEqual([2, 3, 5, true, false, false, false])

    expect(compileAndRun(`
        let Array
        const descriptor = Object.getOwnPropertyDescriptor(this, 'Array')
        var out = [Array, typeof this.Array, descriptor.configurable, descriptor.enumerable, descriptor.writable]
        out
    `, createGlobal())).toEqual([undefined, 'function', true, false, true])

    const varGlobal = createGlobal()
    compileAndRun('var __flatGlobalVar;', varGlobal)
    expect(Object.getOwnPropertyDescriptor(varGlobal, '__flatGlobalVar')).toMatchObject({
        value: undefined,
        writable: true,
        enumerable: true,
        configurable: false,
    })

    expect(compileAndRun(`
        this.__flatGlobalDeclaredVar = 'baloon'
        var out = [__flatGlobalDeclaredVar]
        var __flatGlobalDeclaredVar
        out.push(__flatGlobalDeclaredVar)
        out
    `, createGlobal())).toEqual(['baloon', 'baloon'])

    expect(compileAndRun(`
        var obj = { test262id: 1 }
        with (obj) {
            var test262id = delete obj.test262id
        }
        [obj.test262id, test262id]
    `, createGlobal())).toEqual([true, undefined])

    const evalVarGlobal = createGlobal()
    compileAndRun(`
        eval('var __flatEvalVar; function __flatEvalFn() {}')
    `, evalVarGlobal)
    expect(compileAndRun(`
        let __flatEvalVar = 1
        const __flatEvalFn = 2
        var out = [__flatEvalVar, __flatEvalFn]
        out
    `, evalVarGlobal)).toEqual([1, 2])

    const collisionGlobal = createGlobal()
    compileAndRun('let __flatCollision;', collisionGlobal)
    expect(() => compileAndRun('var __flatCollision;', collisionGlobal)).toThrow(/already been declared/)

    const nonExtensibleGlobal = createGlobal()
    compileAndRun('Object.preventExtensions(this)', nonExtensibleGlobal)
    expect(() => compileAndRun('var __flatMissingGlobal;', nonExtensibleGlobal)).toThrow(/Cannot declare global variable/)
    expect(Object.prototype.hasOwnProperty.call(nonExtensibleGlobal, '__flatMissingGlobal')).toBe(false)

    expect(compileAndRun(`
        class __flatTypeofClass {}
        let __flatTypeofLet
        var out = [typeof __flatTypeofClass, typeof __flatTypeofLet]
        out
    `, createGlobal())).toEqual(['function', 'undefined'])

    expect(() => compileAndRun(`
        typeof __flatTypeofTdz
        let __flatTypeofTdz
    `, createGlobal())).toThrow(/Cannot access/)
})

test('parameter-expression functions resolve captured outer block bindings', () => {
    expect(compileAndRun(`
        {
            const add = (a, b) => a + b
            const seed = 5
            const expr = (value, fallback = seed) => add(value, fallback)
            const block = (value, fallback = seed) => {
                return add(value, fallback)
            }

            [expr(1), block(2)]
        }
    `)).toEqual([6, 7])

    expect(compileAndRun(`
        {
            const read = () => 1
            const parent = (unused = 0) => {
                return {
                    step(debug = false) {
                        try {
                            const tag = 1
                            switch (tag) {
                                case 1:
                                    return read()
                            }
                        } catch (error) {
                            return error && error.message || error
                        }
                    }
                }.step()
            }

            parent()
        }
    `)).toBe(1)
})

test('catch binding patterns destructure the thrown value', () => {
    expect(compileAndRun(`
        try {
            throw { a: 1, b: 2 }
        } catch ({ a, b }) {
            [a, b]
        }
    `)).toEqual([1, 2])
})

test('runtime throw positions do not change enumerable thrown object shape', () => {
    let thrown: any
    try {
        compileAndRun(`
        function Test262Error(message) {
            this.message = message || ''
        }

        throw new Test262Error()
    `)
    } catch (error) {
        thrown = error
    }

    expect(Object.keys(thrown)).toEqual(['message'])
    expect(Object.prototype.propertyIsEnumerable.call(thrown, 'pos')).toBe(false)
    expect('pos' in thrown).toBe(true)

    const sealed = Object.preventExtensions({ message: 'sealed' })
    const globalThis = Object.create(global)
    globalThis.globalThis = globalThis
    globalThis.thrown = sealed

    try {
        compileAndRun('throw thrown', globalThis)
    } catch (error) {
        thrown = error
    }

    expect(thrown).toBe(sealed)
})

test('destructured catch parameter initializers and catch block closures use distinct lexical scopes', () => {
    expect(compileAndRun(`
        var probeParam, probeBlock
        let x = 'outside'

        try {
            throw []
        } catch ([_ = probeParam = function () { return x }]) {
            probeBlock = function () { return x }
            let x = 'inside'
        }

        [probeParam(), probeBlock()]
    `)).toEqual(['outside', 'inside'])
})

test('simple catch bindings shadow parameter-expression scopes', () => {
    expect(compileAndRun(`
        const fn = (error = false) => {
            try {
                throw 'caught'
            } catch (error) {
                return error
            }
        }

        fn()
    `)).toBe('caught')
})

test('array and object literals use the provided realm prototypes', () => {
    const context = vm.createContext({ console, require })
    const vmGlobal = vm.runInContext(`
        const g = Object.create(globalThis)
        g.globalThis = g
        g
    `, context)

    const result = compileAndRun(`
        delete Array.prototype[Symbol.iterator]

        let threwTypeError = false
        try {
            const [x] = []
        } catch (e) {
            threwTypeError = e.constructor === TypeError
        }

        [
            Object.getPrototypeOf([]) === Array.prototype,
            Object.getPrototypeOf({}) === Object.prototype,
            threwTypeError,
        ]
    `, vmGlobal)

    expect(result).toEqual([true, true, true])
})

test('array literal elements define own properties over inherited readonly indexes', () => {
    const context = vm.createContext({ console, require })
    const vmGlobal = vm.runInContext(`
        const g = Object.create(globalThis)
        g.globalThis = g
        g
    `, context)

    const result = compileAndRun(`
        let first
        let second
        Object.defineProperty(Array.prototype, '0', {
            value: 100,
            writable: false,
            configurable: true,
        })
        Object.defineProperty(Array.prototype, '1', {
            value: 200,
            writable: false,
            configurable: true,
        })

        try {
            const one = [101]
            const two = [101, 12]
            first = [one.hasOwnProperty('0'), one[0]]
            second = [two.hasOwnProperty('1'), two[1]]
        } finally {
            delete Array.prototype[0]
            delete Array.prototype[1]
        }

        [first, second]
    `, vmGlobal)

    expect(result).toEqual([[true, 101], [true, 12]])
})

test('ordinary function prototype objects use the provided realm Object prototype', () => {
    const context = vm.createContext({ console, require })
    const vmGlobal = vm.runInContext(`
        const g = Object.create(globalThis)
        g.globalThis = g
        g
    `, context)

    const result = compileAndRun(`
        function MyFunct() {}
        const instance = new MyFunct();

        [
            instance instanceof MyFunct,
            instance instanceof Object,
            instance instanceof Function,
            Object.getPrototypeOf(MyFunct.prototype) === Object.prototype,
            MyFunct.prototype.constructor === MyFunct,
        ]
    `, vmGlobal)

    expect(result).toEqual([true, true, false, true, true])
})

test('strict functions inherit poisoned caller and arguments accessors', () => {
    expect(compileAndRun(`
        function declared() { 'use strict' }
        const expression = function() { 'use strict' }
        const constructed = Function("'use strict';")

        function probe(fn, key) {
            let readThrows = false
            let writeThrows = false
            try {
                fn[key]
            } catch (error) {
                readThrows = error instanceof TypeError
            }
            try {
                fn[key] = 1
            } catch (error) {
                writeThrows = error instanceof TypeError
            }
            return [fn.hasOwnProperty(key), readThrows, writeThrows]
        }

        [
            probe(declared, 'caller'),
            probe(expression, 'caller'),
            probe(constructed, 'caller'),
            probe(declared, 'arguments'),
            probe(expression, 'arguments'),
            probe(constructed, 'arguments'),
        ]
    `)).toEqual([
        [false, true, true],
        [false, true, true],
        [false, true, true],
        [false, true, true],
        [false, true, true],
        [false, true, true],
    ])
})

test('regexp literals use the provided realm constructor', () => {
    const context = vm.createContext({ console, require })
    const vmGlobal = vm.runInContext(`
        const g = Object.create(globalThis)
        g.globalThis = g
        g
    `, context)

    const result = compileAndRun(`
        [
            /(?:)/ instanceof RegExp,
            Object.getPrototypeOf(/a/) === RegExp.prototype,
            /a/.constructor === RegExp,
        ]
    `, vmGlobal)

    expect(result).toEqual([true, true, true])
})

test('object literal __proto__ data properties mutate only non-computed prototypes', () => {
    expect(compileAndRun(`
        const proto = { marker: 1 }
        const value = { own: true }
        const nullProto = { __proto__: null }
        const objectProto = { __proto__: proto }
        const primitiveProto = { __proto__: 1 }
        const computedProto = { ['__proto__']: value }
        const functionProto = { __proto__: function () {} };

        [
            Object.getPrototypeOf(nullProto) === null,
            Object.getOwnPropertyDescriptor(nullProto, '__proto__') === undefined,
            Object.getPrototypeOf(objectProto) === proto,
            Object.getOwnPropertyDescriptor(objectProto, '__proto__') === undefined,
            Object.getPrototypeOf(primitiveProto) === Object.prototype,
            Object.getOwnPropertyDescriptor(primitiveProto, '__proto__') === undefined,
            Object.prototype.hasOwnProperty.call(computedProto, '__proto__'),
            computedProto.__proto__ === value,
            Object.getPrototypeOf(functionProto).name
        ]
    `)).toEqual([true, true, true, true, true, true, true, true, ''])
})

test('duplicate non-computed __proto__ data properties are rejected', () => {
    expect(() => compileAndRun(`
        ({
            __proto__: null,
            other: null,
            '__proto__': null,
        })
    `)).toThrow(SyntaxError)

    expect(compileAndRun(`
        var __proto__ = 2
        var proto = {}
        var obj = {
            __proto__: proto,
            ['__proto__']: 1,
            __proto__,
            __proto__() {},
            get __proto__() { return 3 },
            set __proto__(value) {},
        };

        [
            Object.getPrototypeOf(obj) === proto,
            Object.getOwnPropertyDescriptor(obj, '__proto__').get() === 3
        ]
    `)).toEqual([true, true])
})

test('computed object literal keys are coerced before value evaluation', () => {
    expect(compileAndRun(`
        const log = []
        const key = {
            toString() {
                log.push('key')
                return 'id'
            }
        }

        const obj = {
            [key]: (log.push('value'), 1),
        };

        [log.join(','), Object.keys(obj).join(','), obj.id]
    `)).toEqual(['key,value', 'id', 1])
})

test('BigInt literal property names use numeric string keys', () => {
    expect(compileAndRun(`
        const big = { 999999999999999999n: true }
        const methods = { 1n() { return 'bar' } }
        class C { 1n() { return 'baz' } }
        let { 1n: value } = { '1': 'foo' };

        [
            big['999999999999999999'],
            methods['1'](),
            new C()['1'](),
            value,
        ]
    `)).toEqual([true, 'bar', 'baz', 'foo'])
})

test('object property named evaluation covers anonymous functions and classes', () => {
    expect(compileAndRun(`
        const namedSym = Symbol('test262')
        const anonSym = Symbol()
        const obj = {
            id: function () {},
            arrow: () => {},
            gen: function* () {},
            cls: class {},
            xId: (0, function () {}),
            [anonSym]: function () {},
            [namedSym]: class {},
        };

        [
            obj.id.name,
            obj.arrow.name,
            obj.gen.name,
            obj.cls.name,
            obj.xId.name === 'xId',
            obj[anonSym].name,
            obj[namedSym].name
        ]
    `)).toEqual(['id', 'arrow', 'gen', 'cls', false, '', '[test262]'])
})

test('object method and accessor names use property keys', () => {
    expect(compileAndRun(`
        const namedSym = Symbol('desc')
        const anonSym = Symbol()
        const obj = {
            id() {},
            *gen() {},
            get value() { return 1 },
            set value(v) {},
            [namedSym]() {},
            get [anonSym]() { return 1 },
        };

        const valueDesc = Object.getOwnPropertyDescriptor(obj, 'value')
        const anonDesc = Object.getOwnPropertyDescriptor(obj, anonSym);

        [
            obj.id.name,
            obj.gen.name,
            valueDesc.get.name,
            valueDesc.set.name,
            obj[namedSym].name,
            anonDesc.get.name
        ]
    `)).toEqual(['id', 'gen', 'get value', 'set value', '[desc]', 'get '])
})

test('arrow binding initializers infer names from binding identifiers', () => {
    expect(compileAndRun(`
        const a = () => {}
        const b = () => {}

        [a.name, b.name]
    `)).toEqual(['a', 'b'])
})

test('update expressions use ToNumeric and preserve prefix/postfix results', () => {
    expect(compileAndRun(`
        (() => {
            let stringValue = '1'
            let stringOld = stringValue++
            let objectValue = { valueOf() { return 1.5 } }
            let objectOld = objectValue++
            let boolValue = false
            let boolOld = boolValue++
            let nullValue = null
            let nullOld = nullValue--
            let bigintValue = 1n
            let bigintOld = bigintValue++
            let parenthesized = '2'
            let parenthesizedOld = (parenthesized)++

            return [
                stringOld, stringValue,
                objectOld, objectValue,
                boolOld, boolValue,
                nullOld, nullValue,
                bigintOld, bigintValue,
                parenthesizedOld, parenthesized,
            ]
        })()
    `)).toEqual([1, 2, 1.5, 2.5, 0, 1, 0, -1, 1n, 2n, 2, 3])

    expect(compileAndRun(`
        (() => {
            let stringValue = '1'
            let nanValue = 'x'
            let bigintValue = 2n

            return [
                ++stringValue,
                Number.isNaN(++nanValue),
                --bigintValue,
            ]
        })()
    `)).toEqual([2, true, 1n])
})

test('computed update and delete references coerce property keys once', () => {
    expect(compileAndRun(`
        (() => {
            const log = []
            const base = { 1: 1, gone: 2 }
            const updateKey = {
                toString() {
                    log.push('update')
                    return 1
                }
            }
            const deleteKey = {
                toString() {
                    log.push('delete')
                    return 'gone'
                }
            }

            const old = base[updateKey]++
            const deleted = delete base[deleteKey]

            return [old, base[1], deleted, 'gone' in base, log.join(',')]
        })()
    `)).toEqual([1, 2, true, false, 'update,delete'])
})

test('computed assignment delays property-key coercion until after rhs evaluation', () => {
    expect(compileAndRun(`
        (() => {
            const log = []
            const base = {}
            const key = {
                toString() {
                    log.push('key')
                    return 'x'
                }
            }
            function value() {
                log.push('value')
                return 5
            }

            base[key] = value()
            return [base.x, log.join(',')]
        })()
    `)).toEqual([5, 'value,key'])

    expect(compileAndRun(`
        (() => {
            const key = {
                toString() {
                    throw new RangeError('key')
                }
            }
            function value() {
                throw new TypeError('value')
            }

            try {
                null[key] = value()
            } catch (error) {
                return error instanceof TypeError
            }
        })()
    `)).toBe(true)
})

test('nullish update bases throw before key coercion after evaluating the key expression', () => {
    expect(compileAndRun(`
        (() => {
            let called = false
            const prop = {
                toString() {
                    called = true
                    return 'x'
                }
            }

            try {
                ++null[prop]
            } catch (error) {
                return [error instanceof TypeError, called]
            }
        })()
    `)).toEqual([true, false])

    expect(compileAndRun(`
        (() => {
            let called = false
            function prop() {
                called = true
                throw new RangeError('key')
            }

            try {
                ++null[prop()]
            } catch (error) {
                return [error instanceof RangeError, called]
            }
        })()
    `)).toEqual([true, true])
})

test('destructuring assignment allows duplicate __proto__ property names', () => {
    const context = vm.createContext({ console, require })
    const vmGlobal = vm.runInContext(`
        const g = Object.create(globalThis)
        g.globalThis = g
        g
    `, context)

    expect(compileAndRun(`
        var value = Object.defineProperty({}, '__proto__', { value: 123 })
        var x
        var y

        ;({ __proto__: x, __proto__: y } = value);

        [x, y]
    `, vmGlobal)).toEqual([123, 123])
})

test('delete uses ECMAScript delete results for globals and properties', () => {
    const context = vm.createContext({ console, require })
    const vmGlobal = vm.runInContext(`
        const g = Object.create(globalThis)
        g.globalThis = g
        g
    `, context)

    expect(compileAndRun(`
        var declared = 1
        implicit = 2
        this.assigned = 3
        Object.defineProperty(this, 'fixed', {
            value: 4,
            configurable: false,
        })

        const deleteDeclared = delete declared
        const deleteDeclaredViaThis = delete this.declared
        const deleteImplicit = delete implicit
        const implicitType = typeof implicit
        const deleteAssigned = delete this.assigned
        const deleteFixed = delete this.fixed;

        [
            deleteDeclared,
            deleteDeclaredViaThis,
            deleteImplicit,
            implicitType,
            deleteAssigned,
            deleteFixed,
            'declared' in this,
            'assigned' in this,
        ]
    `, vmGlobal)).toEqual([false, false, true, 'undefined', true, false, true, false])

    expect(compileAndRun(`
        [
            delete NaN,
            delete 'Test262'[100],
        ]
    `, vmGlobal)).toEqual([false, true])

    expect(() => compileAndRun(`
        (function() {
            'use strict'
            const obj = {}
            Object.defineProperty(obj, 'x', {
                value: 1,
                configurable: false,
            })
            delete obj.x
        })()
    `)).toThrow(TypeError)
})

test('delete super references throw before property key coercion', () => {
    expect(compileAndRun(`
        let coerced = false
        const key = {
            toString() {
                coerced = true
                return 'method'
            }
        }
        const base = {
            method() {}
        }
        const obj = {
            __proto__: base,
            method() {
                try {
                    delete super[key]
                } catch (error) {
                    return [error instanceof ReferenceError, coerced]
                }
            }
        }

        obj.method()
    `)).toEqual([true, false])
})

test('strict update re-checks unresolved globals during PutValue', () => {
    const context = vm.createContext({ console, require })
    const vmGlobal = vm.runInContext(`
        const g = Object.create(globalThis)
        g.globalThis = g
        g
    `, context)

    expect(compileAndRun(`
        Object.defineProperty(this, 'x', {
            configurable: true,
            get() {
                delete this.x
                return 2
            }
        })

        let thrown = false
        ;(function() {
            'use strict'
            try {
                ++x
            } catch (error) {
                thrown = error instanceof ReferenceError
            }
        })();

        [thrown, 'x' in this]
    `, vmGlobal)).toEqual([true, false])
})

test('sloppy writes to readonly global value properties do not throw', () => {
    const context = vm.createContext({ console, require })
    const vmGlobal = vm.runInContext(`
        const g = Object.create(globalThis)
        g.globalThis = g
        g
    `, context)

    expect(() => compileAndRun(`
        var Infinity = 1
        Infinity = 'changed'
        var NaN = 2
        NaN = 'changed'
        var undefined = 3
        undefined = 'changed'

        1
    `, vmGlobal)).not.toThrow()
})

test('strict delete and invalid update targets are early errors', () => {
    expect(() => compileAndRun(`
        'use strict'
        delete target
    `)).toThrow(SyntaxError)

    expect(() => compileAndRun(`
        this++
    `)).toThrow(SyntaxError)

    expect(() => compileAndRun(`
        function f() {
            new.target++
        }
    `)).toThrow(SyntaxError)

    expect(() => compileAndRun(`
        'use strict'
        eval++
    `)).toThrow(SyntaxError)

    expect(() => compileAndRun(`
        'use strict'
        arguments--
    `)).toThrow(SyntaxError)
})

test('semantic diagnostics for JavaScript early errors are compile errors', () => {
    for (const source of [
        `
            'use strict'
            arguments &&= 20
        `,
        `
            'use strict';
            (eval) = 20
        `,
        `
            'use strict';
            (arguments) = 20
        `,
        `
            1 ||= 20
        `,
        `
            const obj = {}
            obj?.value = 1
        `,
        `
            const tag = () => {}
            tag?.\`value\`
        `,
        `
            function f(...args,) {}
        `,
        `
            continue
        `,
        `
            break missing
        `,
        `
            return 1
        `,
        `
            switch (1) {
                default:
                    break
                default:
                    break
            }
        `,
        `
            'use strict'
            for (var x = 1 in {}) {}
        `,
        `
            'use strict'
            function target() {}
            for (target() in {}) {}
        `,
        `
            'use strict'
            function target() {}
            for (target() of []) {}
        `,
        `
            function nonSimple(a = 1) {
                'use strict'
            }
        `,
        `
            function* g(a = yield 1) {}
        `,
        `
            class Base {
                get value(param) {
                    return param
                }
            }
        `,
        `
            class Base {
                constructor() {
                    super()
                }
            }
        `,
        `
            class DuplicateConstructor {
                constructor() {}
                constructor(value) {}
            }
        `,
        `
            function f() {
                class C {
                    x = arguments
                }
            }
        `,
        `
            function f() {
                class C {
                    x = () => arguments
                }
            }
        `,
        `
            function f() {
                class C {
                    static {
                        arguments
                    }
                }
            }
        `,
        `
            var C = class {
                x = () => arguments
            }
        `,
        `
            class C {
                static {
                    arguments
                }
            }
        `,
        `
            class C {
                x = class {
                    y = arguments
                }
            }
        `,
        `
            'use strict'
            {
                async function duplicateName() {}
                class duplicateName {}
            }
        `,
        `
            let duplicate
            let duplicate
        `,
        `
            /(?<known>.)\\k<missing>/u
        `,
    ]) {
        expect(() => compileAndRun(source)).toThrow(SyntaxError)
    }

    expect(compileAndRun(`
        if (true);
        7
    `)).toBe(7)

    expect(compileAndRun(`
        ({ value: 1, value: 2 }).value
    `)).toBe(2)

    expect(() => compileAndRun(`
        missingSemanticCheck += 1
    `)).toThrow(ReferenceError)

    expect(() => compileAndRun(`
        class C {
            x = function () {
                return arguments
            }
        }
    `)).not.toThrow()
})

test('destructuring default initializers infer names for anonymous functions and classes', () => {
    expect(compileAndRun(`
        let [a = function(){}, b = () => {}, c = class {}, d = async function(){}, e = function*(){}] = []
        let { f = function(){}, g = class {} } = {}
        var h
        var i

        ([h = function(){}] = []);
        ({ i = class {} } = {});

        function collect([j = function(){}] = []) {
            return j.name
        }

        [a.name, b.name, c.name, d.name, e.name, f.name, g.name, h.name, i.name, collect()]
    `)).toEqual(['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j'])
})

test('generator parameter destructuring errors throw at call time', () => {
    expect(compileAndRun(`
        const arg = []
        Object.defineProperty(arg, Symbol.iterator, {
            configurable: true,
            get() {
                throw new TypeError('boom')
            }
        })

        let generatorFnError = false
        let generatorMethodError = false
        let asyncGeneratorFnError = false
        let asyncGeneratorMethodError = false

        const fn = function*([x]) {}
        const asyncFn = async function*([x]) {}
        const obj = {
            *method([x]) {},
            async *asyncMethod([x]) {}
        }

        try {
            fn(arg)
        } catch (e) {
            generatorFnError = e.constructor === TypeError
        }

        try {
            obj.method(arg)
        } catch (e) {
            generatorMethodError = e.constructor === TypeError
        }

        try {
            asyncFn(arg)
        } catch (e) {
            asyncGeneratorFnError = e.constructor === TypeError
        }

        try {
            obj.asyncMethod(arg)
        } catch (e) {
            asyncGeneratorMethodError = e.constructor === TypeError
        }

        [generatorFnError, generatorMethodError, asyncGeneratorFnError, asyncGeneratorMethodError]
    `)).toEqual([true, true, true, true])
})
