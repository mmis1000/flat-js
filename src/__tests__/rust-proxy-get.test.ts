import { createSession } from '../embed/node'

/** The trap makes the property fixed only while it runs, so the check has to come after it */
const FIXES = 'get(t, k) { Object.defineProperty(t, k, { value: 1 }); return RESULT }'

const run = (target: string, result: string, use: string, trap = FIXES) => {
    const session = createSession()
    const code = `(() => {
        const p = new Proxy(${target}, { ${trap.replace('RESULT', () => result)} })
        try { return String((() => { ${use} })()) } catch (e) { return e.name }
    })()`
    const value = session.evaluateSync(code)
    session.close()
    return value
}

test.each([
    ['{}', '2', 'return p.a'],
    ['{}', '() => 5', 'return p.a()'],
    ['[]', '2', 'return p[0]'],
    ['{}', '2', 'const { a } = p; return a'],
    ['{}', '2', 'return Object.create(p).a'],
    ['{}', '2', 'return ({ __proto__: p, m() { return super.a } }).m()'],
    ['{}', '2', 'return Reflect.get(p, "a")'],
    ['{}', '2', 'return p.a++'],
    ['{}', 'function* () {}', 'for (const x of p);'],
    ['{}', 'function* () {}', 'return [...p]'],
    ['{}', '() => "x"', 'return `${p}`'],
    ['function () {}', '() => true', 'return 1 instanceof p'],
    ['{}', '-0', 'return p.a', 'get(t, k) { Object.defineProperty(t, k, { value: 0 }); return RESULT }'],
    ['{}', '2', 'return p.a', 'get(t, k) { Object.defineProperty(t, k, { set() {} }); return RESULT }'],
    ['{}', '2', 'return p.a', 'get(t, k) { try { return RESULT } finally { Object.defineProperty(t, k, { value: 1 }) } }'],
])('a get trap on %s cannot return %s for a property that it fixed: %s', (target, result, use, trap = FIXES) => {
    expect(run(target, result, use, trap)).toBe('TypeError')
})

test('a get trap can return the value of a fixed property', () => {
    expect(run('{}', '1', 'return p.a')).toBe('1')
    expect(run('{}', 'NaN', 'return p.a', 'get(t, k) { Object.defineProperty(t, k, { value: NaN }); return RESULT }')).toBe('NaN')
    expect(run('{ a: 7 }', '', 'return p.a', 'get: Reflect.get')).toBe('7')
    expect(run('{}', '', 'return p.a.next().value', '*get() { yield 3 }')).toBe('3')
})
