'use strict'

// Checks that portable snapshots work between two builds of the VM that differ a little, in both directions.
// It copies the sources to crates/flat-js-vm/target/other-build, changes them, builds that, and compares it with lib/.
// Run `npm run build` and `npm run build:rust-vm` before. `--keep` uses the other build from the last time.
const assert = require('node:assert/strict')
const { execFileSync } = require('node:child_process')
const { createHash } = require('node:crypto')
const fs = require('node:fs')
const path = require('node:path')

const root = path.resolve(__dirname, '..')
const other = path.join(root, 'crates/flat-js-vm/target/other-build')

/** What a later version might do. Each entry is a file, a text in it, and what comes instead. */
const CHANGES = [
    // Other places and numbers from the first object on
    ['crates/flat-js-vm/src/builtins/realm.rs', '    let object_proto = heap.alloc(',
        `    for i in 0..7 {
        strings.intern_str(&format!("other string {i}"));
        heap.alloc(HeapObj::Object(JsObject::new(None)));
    }
    let object_proto = heap.alloc(`],
    // Another layout
    ['crates/flat-js-vm/src/heap/schema.rs', '        zones, live_count,', '        padding, zones, live_count,'],
    ['crates/flat-js-vm/src/heap.rs', '    pub last_wait: u32,\n', '    pub padding: [u64; 5],\n    pub last_wait: u32,\n'],
    ['crates/flat-js-vm/src/heap.rs', '            zones: Default::default(),\n', '            zones: Default::default(),\n            padding: [7; 5],\n'],
    // Another built-in, and another internal object
    ['crates/flat-js-vm/builtins-js/stdlib/array.js', '// --- Array.prototype.sort & toSorted ---\n',
        `const newInternal = { __proto__: null, a: [1, 2], f: (x) => x + 1 };
def(arrProto, "brandNew", function brandNew(a, b) { return newInternal.f(a); });
// --- Array.prototype.sort & toSorted ---
`],
    // Another native function, before the others
    ['crates/flat-js-vm/src/builtins/ids.rs', 'pub const B_', 'pub const B_OTHER_BUILD: u16 = 999;\npub const B_'],
    ['src/embed/guest/kernel.js', '    let nextId = 1\n',
        '    const addedLater = { __proto__: null, list: [], f: (x) => x }\n    let nextId = 1 + addedLater.list.length\n'],
]

function buildOther() {
    const run = (command, args) => execFileSync(command, args, {
        cwd: other, stdio: ['ignore', 'ignore', 'inherit'],
        // Quick to build
        env: { ...process.env, CARGO_PROFILE_RELEASE_LTO: 'false', CARGO_PROFILE_RELEASE_CODEGEN_UNITS: '16', CARGO_PROFILE_RELEASE_OPT_LEVEL: '1' },
    })
    const target = path.join(other, 'crates/flat-js-vm/target')
    for (const name of fs.existsSync(other) ? fs.readdirSync(other) : []) {
        if (name !== 'crates') fs.rmSync(path.join(other, name), { recursive: true })
    }
    const files = execFileSync('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard', 'src', 'crates', 'scripts', 'tsconfig.json', 'tsconfig-es6.json'], { cwd: root, encoding: 'utf8' })
    for (const file of files.split('\0')) {
        if (!file || file.startsWith('src/__tests__') || !fs.existsSync(path.join(root, file))) continue
        const to = path.join(other, file)
        const bytes = fs.readFileSync(path.join(root, file))
        // Keep the times, so that the compiler has less to do
        if (fs.existsSync(to) && fs.readFileSync(to).equals(bytes)) continue
        fs.mkdirSync(path.dirname(to), { recursive: true })
        fs.writeFileSync(to, bytes)
    }
    fs.mkdirSync(path.join(other, 'web'), { recursive: true })
    for (const [file, from, to] of CHANGES) {
        const text = fs.readFileSync(path.join(other, file), 'utf8').replaceAll('\r\n', '\n')
        assert(text.includes(from), `${file} has no ${JSON.stringify(from)}`)
        fs.writeFileSync(path.join(other, file), text.replace(from, () => to))
    }
    const node = (...args) => run(process.execPath, args)
    node('scripts/build-runtime-inline.js')
    const flags = []
    if (process.argv.includes('--native-compiler')) {
        const file = 'lib/wasm-lab/flat-js-compiler.wasm'
        fs.mkdirSync(path.dirname(path.join(other, file)), { recursive: true })
        fs.copyFileSync(path.join(root, file), path.join(other, file))
        flags.push('--native-compiler')
    }
    node('scripts/build-vm-builtins.cjs', ...flags)
    node('scripts/build-embed-prelude.cjs', ...flags)
    node('scripts/build-runtime-inline.js')
    node('scripts/build-rust-vm.js')
    assert(fs.existsSync(target))
}

/** What runs before the snapshot, and what has to give the same afterwards in both builds */
const CASES = {
    'data': ['var a = 1, b = "x".repeat(300) + "é😀"; let c = { d: [1, , { e: 3n }, -0, NaN] }; function f() { return a + b + c.d[2].e }', '[f(), c.d.length, 1 in c.d, Object.is(c.d[3], -0)]'],
    'classes': ['class A { #p = 1; static s = 2; get p() { return this.#p } inc() { this.#p++ } } class B extends A { constructor() { super(); this.inc() } } var o = new B', 'o.inc(); [o.p, A.s, o instanceof A, new B().p]'],
    'collections': ['var m = new Map([[1n, "a"], ["k", 2], [NaN, 3]]); m.delete("k"); var it = m.values(); it.next(); var w = new WeakMap([[m, 1]]); var s = new Set([1, m])', '[m.get(1n), it.next().value, w.get(m), s.has(m), m.size]'],
    'regular expressions': ['var r = /a(?<n>b+)/gi; r.lastIndex = 1; "xabb".match(/b+/)', '[r.exec("abab").index, r.source, r.flags, RegExp.lastMatch]'],
    'changed built-ins': ['Array.prototype.sum = function () { return this.reduce((a, b) => a + b, 0) }; delete Math.max; Object.freeze(JSON); var old = Map.prototype.get; Map.prototype.get = function (k) { return [old.call(this, k)] }', '[[1, 2].sum(), typeof Math.max, Object.isFrozen(JSON), new Map([[1, 2]]).get(1), Object.keys(Array.prototype)]'],
    'generators': ['function* g() { let i = 0; try { while (true) i += yield [i, ...[i]] } finally { yield "end" } } var h = g(); h.next(); h.next(5)', '[h.next(2).value, h.return(1).value, h.next().done]'],
    'Intl and Temporal': ['var n = new Intl.NumberFormat("de"); var d = Temporal.PlainDate.from("2024-02-29[u-ca=hebrew]")', '[n.format(1234.5), d.add({ years: 1 }).toString(), new Temporal.Duration(1) instanceof Temporal.Duration]'],
    'Temporal only': ['function mine() {} Object.defineProperty(Temporal, "extra", { value: mine }); 0', '[Temporal.extra === mine, new Intl.PluralRules("en").select(1)]'],
    'symbols and proxies': ['var q = Symbol("q"); var ob = { [q]: 1, [Symbol.for("z")]: 2, [Symbol.iterator]: 3 }; var px = new Proxy({}, { get: (t, k) => k })', '[ob[q], ob[Symbol.for("z")], q.description, px.hello, Object.getOwnPropertySymbols(ob).length]'],
    'functions that built-ins made': ['var p = Promise.withResolvers(); var bound = parseInt.bind(null, "12"); var out = []; Promise.all([p.promise, 2]).then(v => out.push(...v)); var st = new DisposableStack(); st.defer(() => out.push("gone"))', 'p.resolve(1); st.dispose(); [bound(), out.join()]'],
    'natives': ['var maps = [Math.min, Array.prototype.map, Date.now].map(f => ({ f })); var d = new Date(5); var u8 = new Uint8Array([1, 2]); var dv = new DataView(u8.buffer, 1)', '[maps[0].f(3, 1), maps[1].f === [].map, d.getTime(), u8[1], dv.getUint8(0)]'],
    'realms': ['var sr = new ShadowRealm; sr.evaluate("var v = 5; Array.prototype.x = 7; function up() { return ++v }"); var up = sr.evaluate("up"); up()', '[up(), sr.evaluate("[].x"), [].x === undefined]'],
    'globals of realms': ['Temporal; var sr = new ShadowRealm; sr.evaluate("var d = Temporal.PlainDate.from(`2024-01-31`); 0"); var sr2 = new ShadowRealm; sr2.evaluate("Intl; 0")', '[sr.evaluate("d.add({ months: 1 }).toString()"), sr2.evaluate("new Intl.NumberFormat(`de`).format(1.5)"), typeof Temporal.Now]'],
    'finished async functions of built-ins': ['var kept = []; Array.fromAsync([1, Promise.resolve(2)]).then(v => kept.push(...v)); var rs = (async () => { await using x = { [Symbol.asyncDispose]() { kept.push(3) } } })()', 'kept.join()'],
    'finished generators': ['function* g() { yield 1 } var h = g(); var all = [...h]; class R { static make() { return new this } } var r = R.make()', '[h.next().done, all.length, r instanceof R]'],
    'errors': ['var err; try { null.x } catch (e) { err = e }', '[err instanceof TypeError, err.message, typeof err.stack]'],
    'globals of the host': ['var u = new URL("http://a/b?c=1"); var ac = new AbortController(); var hits = 0; ac.signal.addEventListener("abort", () => hits++); var et = new EventTarget()', 'ac.abort(); [u.href, u.searchParams.get("c"), hits, ac.signal.aborted]'],
}

const WAITING = `(async () => {
    function deep(n) { return n > 0 ? deep(n - 1) + n : host__ask(1) }
    const all = [await host__later(0)]
    all.push(deep(3))
    const timer = new Promise(done => setTimeout(done, 5, 'timer'))
    await host__later('timer')
    all.push(await timer)
    for await (const x of [host__later(2), 3]) all.push(x)
    await host__later('done')
    return all.join()
})()`

async function check() {
    const builds = [path.join(root, 'lib'), path.join(other, 'lib')].map(lib => require(path.join(lib, 'embed/node.js')))
    const [one, two] = builds
    const options = { globals: true, randomSeed: 1n }
    if (process.argv.includes('--native-compiler')) {
        const bytes = fs.readFileSync(path.join(root, 'lib/wasm-lab/flat-js-compiler.wasm'))
        options.compiler = one.createNativeCompiler(new WebAssembly.Module(bytes))
    }
    assert.notDeepEqual(...[root, other].map(dir => createHash('sha256').update(fs.readFileSync(path.join(dir, 'lib/wasm-lab/core-rust-linear.wasm'))).digest('hex')))
    assert.equal(two.createSession(options).evaluateSync('[].brandNew(1)'), 2)
    assert.throws(() => two.restoreSession(one.createSession(options).snapshot()), /another version/)

    let count = 0
    for (const [from, to, direction] of [[one, two, 'to the other build'], [two, one, 'back'], [one, one, 'to the same build']]) {
        const move = (session, more) => {
            const copy = to.restoreSession(session.snapshot({ portable: true }), { ...options, ...more })
            count++
            session.close()
            return copy
        }
        for (const [name, [first, then]] of Object.entries(CASES)) {
            const expected = one.createSession(options)
            expected.evaluateSync(first)
            const session = from.createSession(options)
            session.evaluateSync(first)
            assert.deepEqual(move(session).evaluateSync(then), expected.evaluateSync(then), `${name}, ${direction}`)
        }

        // Each call holds the guest at a known point even when the host misses a timer tick.
        for (const place of [0, 1, 'timer', 2, 'done']) {
            let session = from.createSession({ ...options, onHostCall() {} })
            session.injectHostFunction('ask')
            session.injectHostFunction('later', { deferred: true })
            let result
            let isDone = false
            const watch = job => job.then(value => { result = value }, () => {})
            watch(session.evaluate(WAITING))
            for (let turns = 0; result === undefined; turns++) {
                assert(turns < 5000, `the waiting session does not finish, ${direction}`)
                await new Promise(done => setTimeout(done, 1))
                if (result !== undefined) break
                const [call] = session.pendingHostCalls
                if (!call) continue
                if (call.args[0] === place) {
                    if (!call.deferred && from !== to) {
                        // The function that sent it is code of the embedding API
                        assert.throws(() => move(session), /while functions of the embedding API ran/)
                    } else {
                        try {
                            session = move(session, { onHostCall() {} })
                        } catch (error) {
                            // A time slice can end while the embedding API is still running.
                            assert.match(error.message, /while functions of the embedding API ran|still has scripts to run/)
                            continue
                        }
                        assert.deepEqual(session.pendingHostCalls, [call])
                        watch(session.unfinished[0])
                    }
                    isDone = true
                }
                session.resolveHostCall(call.callId, call.name + call.args[0])
            }
            assert(isDone, `it never moved, ${place}, ${direction}`)
            assert.equal(result, 'later0,ask1123,timer,later2,3', `${place}, ${direction}`)
            session.close()
        }

        // Only the same built-ins can go on in the middle of themselves
        const inside = from.createSession({ ...options, onHostCall() {} })
        inside.injectHostFunction('ask')
        inside.evaluate('[2, 1].sort((a, b) => host__ask(a) - b)').catch(() => {})
        while (inside.pendingHostCalls.length === 0) await new Promise(done => setTimeout(done, 1))
        if (from === to) move(inside, { onHostCall() {} }).close()
        else assert.throws(() => move(inside), /while .* ran, and they changed/)
    }

    // What the other one does not have
    const user = two.createSession()
    user.evaluateSync('var f = Array.prototype.brandNew')
    assert.throws(() => one.restoreSession(user.snapshot({ portable: true })), /needs \.brandNew/)
    console.log(`${count} snapshots moved between two builds`)
}

if (!process.argv.includes('--keep')) buildOther()
check().then(() => process.exit(0), error => { console.error(error); process.exit(1) })
