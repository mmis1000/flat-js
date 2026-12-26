import { readFileSync } from 'fs'
import { join } from 'path'
import { compile } from '../compiler'
import { createRustSession } from '../../web/rust-host'
import { VM_STATUS } from '../../web/rust-vm-adapter'

const wasm = new WebAssembly.Module(readFileSync(join(__dirname, '../../lib/wasm-lab/core-rust-linear.wasm')))

function pausedIn(code: string) {
    const session = createRustSession(wasm, { functions: {}, setup: '(host, publish) => publish("fromHost", 1)' })
    session.setDebugEnabled(true)
    session.loadExtraProgram(compile(code, { range: true, evalMode: true })[0])
    let status: number
    do status = session.step(5000); while (status === VM_STATUS.YIELD_FUEL)
    expect(status).toBe(VM_STATUS.DEBUGGER_PAUSE)
    return session
}

test('the global scope lists the global variables, with the ones of the program first', () => {
    const session = pausedIn(`
        var counter = 1
        globalThis.nested = { a: { b: { c: 3 } } }
        Object.defineProperty(globalThis, 'computed', { get() { throw new Error('ran a getter') }, enumerable: true })
        ;(function inner(argument) { debugger })(2)
    `)
    const scopes = session.getScopes()
    expect(scopes[0].bindings.map(({ name }) => name)).toContain('argument')
    expect(scopes.filter(({ isGlobal }) => isGlobal)).toHaveLength(1)
    const { isGlobal, bindings } = scopes.at(-1)!
    expect(isGlobal).toBe(true)
    const names = bindings.map(({ name }) => name)
    expect(new Set(names).size).toBe(names.length)
    expect(names).toEqual(expect.arrayContaining(['globalThis', 'Array', 'Math', 'fromHost', 'undefined']))
    for (const name of ['counter', 'nested', 'computed']) {
        expect(names).toContain(name)
        expect(names.indexOf(name)).toBeLessThan(names.indexOf('Array'))
    }
    const global = (name: string) => bindings.find(binding => binding.name === name)!
    expect(global('counter').preview).toBe('1')
    expect(global('computed').type).toBe('accessor')

    let value = global('nested')
    for (const name of ['a', 'b']) value = session.getObjectProps(value.refId!).find(prop => prop.name === name)!
    expect(session.getObjectProps(value.refId!)).toMatchObject([{ name: 'c', preview: '3' }])
    expect(session.getObjectProps(global('Array').refId!).map(({ name }) => name)).toEqual(expect.arrayContaining(['from', 'prototype']))
    session.dispose()
})

test('the global scope is there while nothing runs', () => {
    const session = createRustSession(wasm, { functions: {}, setup: '() => {}' })
    const run = (code: string) => {
        session.loadExtraProgram(compile(code, { range: true, evalMode: true })[0])
        while (session.step(5000) === VM_STATUS.YIELD_FUEL);
        const scopes = session.getGlobalScopes()
        expect(scopes).toHaveLength(1)
        expect(scopes[0].isGlobal).toBe(true)
        return Object.fromEntries(scopes[0].bindings.map(({ name, preview }) => [name, preview]))
    }
    expect(run('let lexical = 1; var variable = 2; (() => { let hidden = 3 })()')).toMatchObject({ lexical: '1', variable: '2' })
    const later = run('lexical++; delete globalThis.Math')
    expect(later).toMatchObject({ lexical: '2', variable: '2' })
    expect(later).not.toHaveProperty('hidden')
    expect(later).not.toHaveProperty('Math')
    session.dispose()
})

test('an object lists more than a screen of properties', () => {
    const session = pausedIn('var big = {}; for (let i = 0; i < 200; i++) big["key" + i] = i; debugger')
    const big = session.getScopes().at(-1)!.bindings.find(({ name }) => name === 'big')!
    expect(session.getObjectProps(big.refId!)).toHaveLength(200)
    session.dispose()
})
