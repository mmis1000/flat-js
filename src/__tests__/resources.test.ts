import { compileAndRun } from '../index'

const run = (source: string) => compileAndRun(source, Object.create(globalThis))

test('resource disposal unwinds before iterator close on return', () => {
    expect(run(`
        let log = []
        function* items() {
            try { yield { [Symbol.dispose](){ log.push('dispose') } } }
            finally { log.push('close') }
        }
        function first(){ for (using item of items()) return 42 }
        log.push(first())
        log
    `)).toEqual(['dispose', 'close', 42])
})

test('resource loops preserve the current binding on continue and break', () => {
    expect(run(`
        let log = []
        for (using x of [1,2,3].map(n => ({ n, [Symbol.dispose](){ log.push(n) } }))) {
            if (x.n === 1) continue
            break
        }
        log
    `)).toEqual([1, 2])
})

test('async disposal rejection preserves the thrown value and continues cleanup', async () => {
    await expect(run(`
        (async () => {
            let log = []
            try {
                using a = { [Symbol.dispose](){ log.push('last') } }
                await using b = { async [Symbol.asyncDispose](){ await 0; throw 42 } }
                throw 1
            } catch (e) { log.push(e.error, e.suppressed) }
            return log
        })()
    `)).resolves.toEqual(['last', 42, 1])
})

test('for await waits for resource disposal and async iterator close on break', async () => {
    await expect(run(`
        (async () => {
            const log = []
            const iterator = {
                [Symbol.asyncIterator]() { return this },
                async next() { return { value: { async [Symbol.asyncDispose]() { await 0; log.push('dispose') } } } },
                async return() { await 0; log.push('close'); return { done: true } }
            }
            for await (await using item of iterator) break
            log.push('end')
            return log
        })()
    `)).resolves.toEqual(['dispose', 'close', 'end'])
})

test('hosts without SuppressedError retain both errors and finish cleanup', () => {
    const realm = Object.assign(Object.create(globalThis), { SuppressedError: undefined })
    const result = compileAndRun(`
        let cleaned = false
        try {
            using first = { [Symbol.dispose]() { cleaned = true } }
            using second = { [Symbol.dispose]() { throw 2 } }
            throw 1
        } catch (e) {
            [cleaned, e instanceof Error, e.name, e.error, e.suppressed, Object.keys(e)]
        }
    `, realm)
    expect(result).toEqual([true, true, 'SuppressedError', 2, 1, []])
})
