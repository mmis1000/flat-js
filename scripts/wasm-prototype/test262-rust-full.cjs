'use strict'

const fs = require('node:fs')
const path = require('node:path')
const os = require('node:os')
const { Worker, parentPort, workerData } = require('node:worker_threads')
const TestStream = require('test262-stream')

const TEST262_DIR = path.resolve(__dirname, '../../node_modules/test262')
const WASM_PATH = path.resolve(__dirname, '../../lib/wasm-lab/core-rust-linear.wasm')

if (parentPort) {
    const { compile } = require('../../lib/compiler')
    const { compileModule } = require('../../lib/modules')
    const wasmBytes = fs.readFileSync(WASM_PATH)
    const mod = new WebAssembly.Module(wasmBytes)
    const exp = new WebAssembly.Instance(mod).exports
    const dec = new TextDecoder()
    const enc = new TextEncoder()

    const harnessCache = new Map()
    function loadHarness(name) {
        if (!harnessCache.has(name)) {
            harnessCache.set(name, fs.readFileSync(path.join(TEST262_DIR, 'harness', name), 'utf8'))
        }
        return harnessCache.get(name)
    }

    const $262Prelude = `var $262 = { global: globalThis, evalScript: function(s) { __t262_mark_script(); return (0, eval)(s); }, createRealm: function() { return $262; }, gc: function() {}, detachArrayBuffer: function(ab) { if (ab && typeof ab.transfer === 'function') ab.transfer(); } };\n`
    const baseHarness = `${loadHarness('sta.js')}\n${loadHarness('assert.js')}\n${$262Prelude}`

    function runOne(test) {
        const { attrs, contents, scenario } = test
        const isAsync = !!attrs.flags.async
        const isRaw = !!attrs.flags.raw
        const isModule = !!attrs.flags.module
        const isStrict = scenario === 'strict mode'

        let preludeSrc = ''
        if (!isRaw) {
            if (isStrict && !isModule) preludeSrc += '"use strict";\n'
            preludeSrc += baseHarness
            if (isAsync) {
                preludeSrc += `var $DONE = globalThis.$DONE = function $DONE(err) { if (err) { __t262_done(1, err); } else { __t262_done(0); } };\n`
            }
            if (Array.isArray(attrs.includes)) {
                for (const inc of attrs.includes) {
                    if (inc === 'sta.js' || inc === 'assert.js') continue
                    try { preludeSrc += loadHarness(inc) + '\n' } catch {}
                }
            }
        }

        let preludeWords = null
        let words
        let hasAwait = false
        try {
            if (isModule) {
                const mod = compileModule(contents)
                words = mod.program
                hasAwait = !!mod.hasAwait
                if (preludeSrc) {
                    preludeSrc += `\nglobalThis.assert = assert; globalThis.Test262Error = Test262Error; globalThis.$DONOTEVALUATE = $DONOTEVALUATE; globalThis.$262 = $262;\n`
                    ;[preludeWords] = compile(preludeSrc, { evalMode: true })
                }
            } else {
                ;[words] = compile(preludeSrc + contents, { evalMode: true })
            }
        } catch (e) {
            return { ok: false, phase: 'parse', error: `${e.name || 'SyntaxError'}: ${e.message}` }
        }

        const h = exp.vm_new()
        try {
            if (typeof exp.vm_define_host_global === 'function') {
                if (isAsync) {
                    const nameBytes = enc.encode('__t262_done')
                    const namePtr = exp.vm_io_buf_alloc(h, nameBytes.length)
                    new Uint8Array(exp.memory.buffer, namePtr, nameBytes.length).set(nameBytes)
                    exp.vm_define_host_global(h, nameBytes.length, 1)
                }
                if (!isRaw) {
                    const mBytes = enc.encode('__t262_mark_script')
                    const mPtr = exp.vm_io_buf_alloc(h, mBytes.length)
                    new Uint8Array(exp.memory.buffer, mPtr, mBytes.length).set(mBytes)
                    exp.vm_define_host_global(h, mBytes.length, 2)
                }
            }
            if (preludeWords) {
                for (let i = 0; i < preludeWords.length; i++) exp.vm_put_word(h, i, preludeWords[i])
                if (exp.vm_prepare(h, preludeWords.length) !== 0) {
                    return { ok: false, phase: 'runtime', error: 'vm_prepare prelude failed' }
                }
                let pfuel = 0
                while (true) {
                    const pst = exp.vm_step(h, 500_000)
                    pfuel += 500_000
                    if (pst === 0) break
                    if (pst === 1 && pfuel < 2_000_000) continue
                    return { ok: false, phase: 'runtime', error: 'prelude failed' }
                }
                for (let i = 0; i < words.length; i++) exp.vm_put_extra_word(h, i, words[i])
                if (exp.vm_prepare_extra(h, words.length) !== 0) {
                    return { ok: false, phase: 'runtime', error: 'vm_prepare_extra failed' }
                }
            } else {
                for (let i = 0; i < words.length; i++) exp.vm_put_word(h, i, words[i])
                if (exp.vm_prepare(h, words.length) !== 0) {
                    return { ok: false, phase: 'runtime', error: 'vm_prepare failed' }
                }
            }
            let compileCount = 0
            let totalFuel = 0
            const maxFuel = 150_000_000
            let asyncDoneCalled = false
            let asyncFailed = false
            let asyncErrorMsg = 'AsyncTestFailure'
            let draining = false
            while (true) {
                const st = draining
                    ? exp.vm_drain_microtasks(h, 500_000)
                    : exp.vm_step(h, 500_000)
                totalFuel += 500_000
                if (st === 0) {
                    if ((isAsync || hasAwait) && !draining && typeof exp.vm_drain_microtasks === 'function') {
                        draining = true
                        continue
                    }
                    if (isAsync) {
                        if (asyncFailed) return { ok: false, phase: 'runtime', error: asyncErrorMsg }
                        if (!asyncDoneCalled) return { ok: false, phase: 'runtime', error: 'AsyncTestDidNotCallDone' }
                    }
                    return { ok: true }
                }
                if (st === 1) {
                    if (totalFuel >= maxFuel) {
                        return { ok: false, phase: 'runtime', error: 'FuelExhausted' }
                    }
                    continue
                }
                if (st === 2) {
                    const hostId = exp.vm_host_call_id(h)
                    if (hostId === 1) {
                        const arg0Bits = exp.vm_host_call_arg_bits(h, 0)
                        // Int32(1) has payload 1; Int32(0) has payload 0
                        const flag = Number(arg0Bits & 0xffff_ffffn)
                        asyncDoneCalled = true
                        if (flag !== 0) {
                            asyncFailed = true
                            if (typeof exp.vm_host_call_arg_string === 'function') {
                                const elen = exp.vm_host_call_arg_string(h, 1)
                                const eptr = exp.vm_io_buf_ptr(h)
                                const msg = dec.decode(new Uint8Array(exp.memory.buffer, eptr, elen))
                                if (msg) asyncErrorMsg = `Async: ${msg}`
                            }
                        }
                    } else if (hostId === 2 && typeof exp.vm_set_next_eval_script === 'function') {
                        exp.vm_set_next_eval_script(h, 1)
                    }
                    exp.vm_host_return_bits(h, 0xfff8_0000_0000_0000n)
                    continue
                }
                if (st === 4) {
                    if (++compileCount > 500) return { ok: false, phase: 'runtime', error: 'CompileLoopLimit' }
                    const len = exp.vm_compile_source(h)
                    const ptr = exp.vm_io_buf_ptr(h)
                    const evalSrc = dec.decode(new Uint8Array(exp.memory.buffer, ptr, len))
                    try {
                        const [evalWords] = compile(evalSrc, { evalMode: true })
                        for (let i = 0; i < evalWords.length; i++) exp.vm_compile_put_word(h, i, evalWords[i])
                        if (exp.vm_compile_finish(h, evalWords.length) !== 0) {
                            return { ok: false, phase: 'runtime', error: 'vm_compile_finish failed' }
                        }
                    } catch (e) {
                        const msgBytes = enc.encode(String(e?.message || e))
                        const msgPtr = exp.vm_io_buf_alloc(h, msgBytes.length)
                        new Uint8Array(exp.memory.buffer, msgPtr, msgBytes.length).set(msgBytes)
                        const fst = exp.vm_compile_fail(h, msgBytes.length)
                        if (fst === 3) {
                            const elen = exp.vm_format_error(h)
                            const eptr = exp.vm_io_buf_ptr(h)
                            return { ok: false, phase: 'runtime', error: dec.decode(new Uint8Array(exp.memory.buffer, eptr, elen)) }
                        }
                    }
                    continue
                }
                if (st === 3) {
                    const len = exp.vm_format_error(h)
                    const ptr = exp.vm_io_buf_ptr(h)
                    return { ok: false, phase: 'runtime', error: dec.decode(new Uint8Array(exp.memory.buffer, ptr, len)) }
                }
                const elen = exp.vm_format_vm_error(h)
                const eptr = exp.vm_io_buf_ptr(h)
                return { ok: false, phase: 'runtime', error: dec.decode(new Uint8Array(exp.memory.buffer, eptr, elen)) }
            }
        } finally {
            exp.vm_free(h)
        }
    }

    parentPort.on('message', (test) => {
        const res = runOne(test)
        let ok = false
        if (test.attrs.negative) {
            if (!res.ok) {
                const expectedType = test.attrs.negative.type
                ok = !expectedType || res.error.includes(expectedType)
            }
        } else {
            ok = res.ok
        }
        parentPort.postMessage({ ok, error: ok ? null : (res.error || 'ExpectedErrorButPassed') })
    })
} else {
    main().catch((e) => {
        console.error(e)
        process.exitCode = 1
    })
}

async function main() {
    const paths = process.argv.slice(2)
    if (!paths.length) {
        paths.push('test/harness', 'test/language', 'test/built-ins', 'test/staging', 'test/intl402')
    }
    const stream = new TestStream(TEST262_DIR, { paths, omitRuntime: true })
    const iterator = stream[Symbol.asyncIterator]()
    const numWorkers = Math.min(8, Math.max(2, os.cpus().length - 1))

    let passed = 0
    let failed = 0
    const reasons = new Map()
    const reasonExample = new Map()
    const t0 = Date.now()

    async function workerLoop() {
        let worker = null
        try {
            while (true) {
                const { done, value: test } = await iterator.next()
                if (done) break
                if (!worker) worker = new Worker(__filename)
                const result = await new Promise((resolve) => {
                    const timer = setTimeout(() => resolve({ ok: false, error: 'WorkerTimeout', timedOut: true }), 8000)
                    const onMsg = (msg) => {
                        clearTimeout(timer)
                        worker.removeListener('error', onErr)
                        resolve(msg)
                    }
                    const onErr = (err) => {
                        clearTimeout(timer)
                        worker.removeListener('message', onMsg)
                        resolve({ ok: false, error: String(err), timedOut: true })
                    }
                    worker.once('message', onMsg)
                    worker.once('error', onErr)
                    worker.postMessage({
                        file: test.file,
                        attrs: test.attrs,
                        contents: test.contents,
                        scenario: test.scenario,
                    })
                })
                if (result.timedOut) {
                    await worker.terminate()
                    worker = null
                }
                if (result.ok) {
                    passed++
                } else {
                    failed++
                    const key = String(result.error || 'Unknown').split('\n')[0].slice(0, 96)
                    reasons.set(key, (reasons.get(key) || 0) + 1)
                    if (!reasonExample.has(key)) reasonExample.set(key, `${test.file} (${test.scenario})`)
                }
                const total = passed + failed
                if (total % 2000 === 0) {
                    const dt = ((Date.now() - t0) / 1000).toFixed(1)
                    console.log(`  [${dt}s] ${passed}/${total} passed (${((passed / total) * 100).toFixed(1)}%), ${failed} failed`)
                }
            }
        } finally {
            if (worker) await worker.terminate()
        }
    }

    await Promise.all(Array.from({ length: numWorkers }, workerLoop))
    const total = passed + failed
    const dt = ((Date.now() - t0) / 1000).toFixed(1)
    console.log(`\nFULL TEST262 [${paths.join(', ')}] in ${dt}s: ${passed}/${total} passed (${((passed / Math.max(1, total)) * 100).toFixed(2)}%), ${failed} failed`)
    const top = [...reasons.entries()].sort((a, b) => b[1] - a[1]).slice(0, 25)
    if (top.length > 0) {
        console.log('Top 25 failure reasons:')
        for (const [k, v] of top) {
            console.log(`  ${String(v).padStart(6)}  ${k}  [${reasonExample.get(k)}]`)
        }
    }
    if (failed > 0) process.exitCode = 1
}
