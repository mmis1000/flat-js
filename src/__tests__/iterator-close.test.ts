import { readFileSync } from 'node:fs'
import * as path from 'node:path'
import { createContext, runInContext } from 'node:vm'
import { compile } from '../compiler'
import { run } from '../runtime'
import { evalRustVm, RustVmSession } from '../rust-vm'

const fixture = (name: string) => readFileSync(path.join(__dirname, 'fixures', name), 'utf8')

const runInNode = (source: string) => new Promise<unknown[]>((resolve) => {
    runInContext(source, createContext({ report: resolve }))
})

const runInTsVm = (source: string) => new Promise<unknown[]>((resolve) => {
    const [program] = compile(source)
    run(program, 0, globalThis, [{ __proto__: null, globalThis: { report: resolve } }])
})

// Host functions only take primitives, so the log arrives as JSON, one code unit at a time
const runInRustVm = (source: string) => {
    let json = ''
    const session = new RustVmSession()
    session.defineHostCapability('emit', (unit) => { json += String.fromCharCode(unit as number); return 0 })
    session.loadSource(`
        globalThis.report = (log) => {
            const text = JSON.stringify(log);
            for (let i = 0; i < text.length; i++) emit(text.charCodeAt(i));
        };
        ${source}
    `)
    session.runToCompletion()
    session.drainMicrotasks()
    return Promise.resolve(JSON.parse(json) as unknown[])
}

for (const [name, runner] of [['TypeScript VM', runInTsVm], ['Rust VM', runInRustVm]] as const) {
    describe(name, () => {
        test.each(['iterator-close.js', 'iterator-close-async.js'])('%s behaves as in Node', async (file) => {
            const source = fixture(file)
            expect([...await runner(source)]).toEqual([...await runInNode(source)])
        })

        test('a loop with `using` disposes, then closes', async () => {
            const log = await runner(`
                const log = [];
                const source = { [Symbol.iterator]: () => ({
                    next: () => ({ done: false, value: { [Symbol.dispose]() { log.push("dispose") } } }),
                    return() { log.push("close"); return {} },
                }) };
                const boom = () => { throw Error("boom") };
                for (using x of source) break;
                (() => { for (using x of source) return })();
                try { for (using x of source) boom() } catch (e) { log.push(e.message) }
                try { for (const x of source) { using y = x; boom() } } catch (e) { log.push(e.message) }
                globalThis.report(log);
            `)
            expect([...log]).toEqual(['dispose', 'close', 'dispose', 'close', 'dispose', 'close', 'boom', 'dispose', 'close', 'boom'])
        })

        test('an iterator without `next` can be opened and closed', async () => {
            const log = await runner(`
                const log = [];
                const iter = Object.assign(() => {}, { return() { log.push("close"); return {} } });
                const source = { [Symbol.iterator]: () => iter };
                const [] = source;
                const boom = () => { throw Error("boom") };
                try { [boom().x] = source } catch (e) { log.push(e.message) }
                try { const [a] = source } catch (e) { log.push(e instanceof TypeError) }
                globalThis.report(log);
            `)
            expect([...log]).toEqual(['close', 'close', 'boom', true])
        })

        test('closures in an arrow function with an expression body see its parameters', async () => {
            const log = await runner(`
                const outer = 5;
                globalThis.report([
                    ((n = 3) => () => n)()(), ((m, n = m) => [() => n + outer])(1)[0](),
                    (([n = 4]) => () => () => n)([])()(), ((a = 1) => (b = a) => () => a + b + outer)()(2)(),
                ]);
            `)
            expect([...log]).toEqual([3, 6, 4, 8])
        })
    })
}

test('destructuring does not read globals', () => {
    expect(evalRustVm(`
        const report = (f) => { try { return f() } catch (e) { return Object.getPrototypeOf(e) === proto } };
        const proto = TypeError.prototype;
        globalThis.Symbol = globalThis.TypeError = null;
        const [a, b] = [1, 2];
        [a, b, report(() => { const {} = null }), report(() => { const [x] = 5 })].join();
    `)).toBe('1,2,true,true')
})
