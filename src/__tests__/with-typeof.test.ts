import { createSession } from '../embed/node'
import { compile } from '../compiler'
import { run } from '../runtime'

const PROXY = `
    const log = []
    const p = new Proxy({}, {
        has(_, key) { log.push('has ' + String(key)); return key === 'a' || key === 'fn' },
        get(_, key) { log.push('get ' + String(key)); return key === 'fn' ? () => 1 : key === 'a' ? 7 : undefined },
    })
`
const ASKS = ['has a', 'get Symbol(Symbol.unscopables)', 'has a', 'get a'].join()

/** Code that sets `r` in a sloppy function, and the value of `r`, or the name of the error */
const CASES: [string, string, string][] = [
    ['a proxy that has it', `${PROXY} with (p) { log.push(typeof a) } r = log.filter(x => !x.endsWith(' log')).join()`, `${ASKS},number`],
    ['a function of a proxy', `${PROXY} with (p) { var t = typeof fn } r = t`, 'function'],
    ['a proxy that does not have it', `${PROXY} let x = 'outer'; with (p) { var t = typeof x } r = t`, 'string'],
    ['a proxy, and nothing else has it', `${PROXY} with (p) { var t = typeof nowhere } r = t`, 'undefined'],
    ['two proxies', `${PROXY} with (p) with (new Proxy({}, { has: () => false })) { var t = typeof a } r = t`, 'number'],
    ['a proxy without traps', 'with (new Proxy({ a: true }, {})) { var t = typeof a } r = t', 'boolean'],
    ['a proxy under a function', `${PROXY} with (p) { var g = () => typeof a } r = g()`, 'number'],
    ['a getter', 'with ({ get a() { return 1n } }) { var t = typeof a } r = t', 'bigint'],
    ['a getter of unscopables', 'with ({ a: 1, get [Symbol.unscopables]() { return {} } }) { var t = typeof a } r = t', 'number'],
    ['a getter that hides it', 'with ({ a: 1, get [Symbol.unscopables]() { return { a: true } } }) { var t = typeof a } r = t', 'undefined'],
    ['a trap that throws', 'with (new Proxy({}, { has() { throw new RangeError } })) { typeof a }', 'RangeError'],
    ['a getter that throws', 'with ({ get a() { throw new RangeError } }) { typeof a }', 'RangeError'],
    ['a variable that is not there yet', 'with ({}) { typeof later } let later = 1', 'ReferenceError'],
    ['a variable that is not there yet but hidden', 'with ({ later: 1 }) { r = typeof later } let later = 2', 'number'],
    ['a revoked proxy', 'const { proxy, revoke } = Proxy.revocable({}, {}); with (proxy) { revoke(); typeof a }', 'TypeError'],
]

const wrap = (code: string) => `(function () { var r; try { (function () { ${code} })() } catch (e) { return e.name } return r })()`

test.each(CASES)('typeof in with: %s', (_, code, expected) => {
    const session = createSession()
    expect(session.evaluateSync(wrap(code))).toBe(expected)
    session.close()
    expect(run(compile(wrap(code), { evalMode: true })[0], 0, globalThis, [{ Proxy, Symbol, RangeError, String }])).toBe(expected)
})
