import { createSession } from '../embed/node'

const MB = 1024 * 1024

const chain = (length: number) => `let o = {}; for (let i = 0; i < ${length}; i++) o = Object.create(new Proxy(o, {}));`
const loop = (handler = '{}') => `const o = { here: 1 }; Object.setPrototypeOf(o, new Proxy(o, ${handler}));`

const STACK = 'RangeError: Maximum call stack size exceeded'
const BUFFER = 'RangeError: Array buffer allocation failed'
const TEXT = 'RangeError: Invalid string length'
const BIGINT = 'RangeError: Maximum BigInt size exceeded'

/** Code of a function, what it returns or the error, and how much memory the session may use */
const CASES: [string, string, unknown, number?][] = [
    ['a proxy that inherits from itself', `${loop()} return o.missing`, STACK],
    ['a property before that proxy', `${loop()} return o.here`, 1],
    ['a method call through that proxy', `${loop()} return o.missing()`, STACK],
    ['super through that proxy', `${loop()} class A { m() { return super.q } } Object.setPrototypeOf(A.prototype, o); return new A().m()`, STACK],
    ['a trap that ends the loop', `let n = 0; ${loop('{ get: (t, k) => ++n < 5 ? Reflect.get(t, k) : n }')} return o.missing`, 5],
    ['2,000 proxies that inherit from each other', `${chain(2000)} return o.missing`, undefined],
    ['20,000 of them', `${chain(20000)} return o.missing`, STACK],
    ['20,000 proxies of proxies', `let o = {}; for (let i = 0; i < 20000; i++) o = new Proxy(o, {}); return o.missing`, STACK],
    ['a getter behind many proxies', `let o = { get me() { return this } }; for (let i = 0; i < 500; i++) o = Object.create(new Proxy(o, {})); return o.me === o`, true],

    ['a typed array whose size does not fit 32 bits', 'return new Float64Array(2 ** 29)', BUFFER],
    ['one that is as long as possible', 'return new Int32Array(2 ** 30)', BUFFER],
    ['an endless one', 'return new Uint8Array(2 ** 53 - 1)', BUFFER],
    ['a typed array larger than an ArrayBuffer may be', 'return new Uint8Array(80 * 2 ** 20).length', 80 * MB],
    ['a wider copy of a typed array', 'const a = new Uint8Array(8e6); return new Float64Array(a)', BUFFER, 48],
    ['a copy of a typed array', 'const a = new Uint8Array(1e6); a[5] = 7; return new Float64Array(a)[5]', 7, 48],
    ['a longer buffer', 'const b = new ArrayBuffer(8); try { b.transfer(60 * 2 ** 20) } catch (e) { return `${e}, ${b.detached}` }', `${BUFFER}, false`, 32],
    ['a buffer that shrinks', 'return new ArrayBuffer(9e6).transfer(4).byteLength', 4, 32],

    ['asUintN of a negative number', 'return BigInt.asUintN(2 ** 30, -1n)', BIGINT],
    ['asIntN of a negative number', 'return BigInt.asIntN(2 ** 28, -(1n << 900000n)) === -(1n << 900000n)', true],
    ['asUintN with a million bits', 'return BigInt.asUintN(1e6, -1n) === (1n << 1000000n) - 1n', true],

    ['concat', 'const s = "ab".repeat(4e6); return s.concat(s, s, s, s, s, s, s).length', 64e6, 64],
    ['concat over the longest string', 'const s = "ab".repeat(16e6), t = s.concat(s, s, s, s, s, s, s); return t.concat(t, t)', TEXT],
    ['encodeURIComponent', 'return encodeURIComponent("\\u{1F600}".repeat(2e6))', TEXT, 64],
    ['encodeURIComponent that fits', 'return encodeURIComponent("\\u{1F600}".repeat(1e5)) === "%F0%9F%98%80".repeat(1e5)', true, 64],
    ['decodeURIComponent', 'return decodeURIComponent("ab".repeat(6e6))', TEXT, 64],
    ['normalize', 'return "\\uFDFA".repeat(4e6).normalize("NFKD")', TEXT, 64],
    ['normalize that fits', 'return "\\uFDFA".repeat(1e5).normalize("NFKD").length', 18e5, 64],
]

test.each(CASES)('%s', (_, code, expected, megabytes = 256) => {
    const session = createSession({ limits: { memoryBytes: megabytes * MB } })
    expect(session.evaluateSync(`(() => { try { ${code} } catch (e) { return String(e) } })()`)).toBe(expected)
    expect(session.evaluateSync('40 + 2')).toBe(42)
    session.close()
})

test.each([
    'new ArrayBuffer(1e6)', 'new Uint8Array(1e6)', 'new Uint8Array(5e6)', 'new Float64Array(small)', 'large.slice()', 'large.buffer.slice(1)',
    'new ArrayBuffer(8).transfer(2e6)', 'encodeURIComponent(text)', 'text.normalize("NFD")', '"ab".repeat(1e6 + i)', 'large.with(5, 6)',
])('garbage does not count as used memory: %s', code => {
    const session = createSession({ limits: { memoryBytes: 32 * MB } })
    expect(session.evaluateSync(`(() => {
        const small = new Uint8Array(3e5), large = new Uint8Array(1e6), text = 'é'.repeat(2e5)
        let i = 0
        for (; i < 60; i++) ${code}
        return i
    })()`)).toBe(60)
    session.close()
})

test('long copies between typed arrays', () => {
    const session = createSession()
    expect(session.evaluateSync(`(() => {
        const a = Uint16Array.from({ length: 10001 }, (_, i) => i), b = new Float32Array(10010)
        b.set(a, 9)
        const same = new Uint8Array(a.buffer.slice(0))
        same.copyWithin(3, 0)
        return [b[8], b[9], b[4104], b[4105], b[4106], b[10009], a.slice(5).every((x, i) => x === i + 5), same[3 + 9000] === new Uint8Array(a.buffer)[9000]].join()
    })()`)).toBe('0,0,4095,4096,4097,10000,true,true')
    session.close()
})
