import * as vm from 'vm'
import { compileAndRun, compile, getExecution } from '../index'
import { Fields, nativeAwait, registerRealmAwait } from '../runtime'
import { getGeneratorFunctionIntrinsicsForSerialization } from '../runtime/execution'
import { createHostRegistry, createVmAsyncSession, restoreExecution, snapshotExecution } from '../serialization'

function context() {
    const realm = vm.createContext(vm.constants.DONT_CONTEXTIFY)
    registerRealmAwait(realm, vm.runInContext('(' + nativeAwait.toString() + ')', realm))
    return realm
}

test.each(['', 'async '])('%sgenerator results and helpers inherit from the defining realm', async prefix => {
    const realm = context()
    const gen = compileAndRun('(' + prefix + 'function*(){yield {}; return 2})', realm)
    const it = gen()
    for (const fn of [gen.constructor, it.next, it.return, it.throw, it[Symbol.iterator] ?? it[Symbol.asyncIterator]]) {
        expect(fn).toBeInstanceOf(realm.Function)
    }
    for (const step of [await it.next(), await it.next(), await it.next(), await gen().return(3)]) {
        expect(Object.getPrototypeOf(step)).toBe(realm.Object.prototype)
    }
    const caller = context()
    caller.gen = gen
    const results: unknown[] = []
    caller.send = (result: unknown) => results.push(result)
    await compileAndRun(`(async () => {
        const iter = gen()
        send(await iter.next()); send(await iter.next()); send(await iter.next())
        send(await gen().return(3))
    })()`, caller)
    expect(results).toHaveLength(4)
    for (const step of results) expect(Object.getPrototypeOf(step)).toBe(realm.Object.prototype)
})

test('delegation preserves externally supplied iterator results', () => {
    const realm = context()
    const supplied = { value: 10, done: false }
    realm.source = { [Symbol.iterator]: () => ({ next: () => supplied }) }
    expect(compileAndRun('(function*(){yield* source})().next()', realm)).toBe(supplied)
})

test('decorator helpers, auto-accessors and strict arguments accessors have realm prototypes', () => {
    const realm = context()
    const functions: Function[] = []
    const objects: object[] = []
    realm.decorate = (value: any, ctx: any) => {
        objects.push(ctx)
        functions.push(ctx.addInitializer)
        if (ctx.access) {
            objects.push(ctx.access)
            functions.push(...Object.values(ctx.access) as Function[])
        }
        if (ctx.kind === 'accessor') objects.push(value)
    }
    const getters = compileAndRun(`
        @decorate class C { @decorate accessor x = 2; @decorate f() {} }
        const desc = Object.getOwnPropertyDescriptor(C.prototype, 'x')
        function f(){ 'use strict'; return Object.getOwnPropertyDescriptor(arguments, 'callee') }
        ;[desc.get, desc.set, f().get, f().set]
    `, realm)
    expect(objects).toHaveLength(6)
    for (const value of objects) expect(Object.getPrototypeOf(value)).toBe(realm.Object.prototype)
    for (const fn of [...functions, ...getters]) expect(Object.getPrototypeOf(fn)).toBe(realm.Function.prototype)
    expect(() => getters[2]()).toThrow(realm.TypeError)
})

test('proxy trap arrays and descriptors use the VM realm without changing payloads', () => {
    const realm = context()
    const payload = realm.payload = {}
    const arrays: any[][] = []
    const descriptors: object[] = []
    realm.handler = {
        apply(_: unknown, self: unknown, args: any[]) { arrays.push(args) },
        construct(_: unknown, args: any[]) { arrays.push(args); return {} },
        defineProperty(_: unknown, key: string, desc: object) { descriptors.push(desc); return true },
    }
    compileAndRun(`
        const p = new Proxy(function(){}, handler)
        const q = new Proxy({}, handler)
        globalThis.Reflect = null
        p(payload); new p(payload); q.x = payload
    `, realm)
    expect(arrays).toHaveLength(2)
    for (const args of arrays) {
        expect(args).toBeInstanceOf(realm.Array)
        expect(args[0]).toBe(payload)
    }
    expect(descriptors[0]).toBeInstanceOf(realm.Object)
    expect(payload).toBeInstanceOf(Object)
})

test('session functions and promise failures belong to the session realm', () => {
    const realm = context()
    const helpers: Function[] = []
    realm.observe = (...values: Function[]) => { helpers.push(...values) }
    const [program] = compile(`
        observe(vmSleep, Promise.resolve, Promise.reject, Promise.prototype.then, Promise.prototype.catch)
        let settle
        const p = new Promise((resolve, reject) => { observe(resolve, reject); settle = resolve })
        p.catch(observe)
        settle(p)
    `)
    createVmAsyncSession(program, { globalThis: realm, compileFunction: compile }).runUntilIdleOrPause()
    expect(helpers).toHaveLength(8)
    expect(helpers.pop()).toBeInstanceOf(realm.TypeError)
    for (const fn of helpers) expect(fn).toBeInstanceOf(realm.Function)
})

test('restored generators use the registered realm when stepped by VM and host', () => {
    const realm = context()
    const gen = getGeneratorFunctionIntrinsicsForSerialization(realm)
    const hostRegistry = createHostRegistry(Object.entries({
        global: realm, object: realm.Object.prototype, array: realm.Array.prototype,
        iterator: realm.Array.prototype[Symbol.iterator], fn: realm.Function.prototype,
        gen: gen.prototype, genFn: gen.functionPrototype, genCtor: gen.constructor,
    }))
    const [program] = compile(`
        function* seq() { yield 1; yield 2; return 3 }
        const it = seq()
        it.next()
        debugger
        globalThis.step = it.next()
        globalThis.saved = it
        globalThis.fresh = seq()
    `, { range: true })
    let paused = false
    const execution = getExecution(program, 0, realm, [], undefined, [], () => () => { paused = true }, compile)
    while (!paused) if (execution[Fields.step]()[Fields.done]) throw new Error('missing pause')
    const restored = restoreExecution(snapshotExecution(execution, { hostRegistry }), { hostRegistry, compileFunction: compile })
    while (!restored[Fields.step]()[Fields.done]) {}
    expect(realm.step.value).toBe(2)
    for (const it of [realm.saved, realm.fresh]) {
        expect(it.next).toBeInstanceOf(realm.Function)
        expect(it.next()).toBeInstanceOf(realm.Object)
    }
    expect(realm.step).toBeInstanceOf(realm.Object)
})

test('a host caller can finish a live generator first stepped in the VM', () => {
    const realm = context()
    const it = compileAndRun('const it = (function*(){yield 1;return 2})(); it.next(); it', realm)
    const step = it.next()
    expect(step).toEqual({ value: 2, done: true })
    expect(step).toBeInstanceOf(realm.Object)
})

test('async functions without a registered helper still inherit the context Function prototype', () => {
    const realm = vm.createContext(vm.constants.DONT_CONTEXTIFY)
    expect(compileAndRun('(async () => 1)', realm)).toBeInstanceOf(realm.Function)
})
