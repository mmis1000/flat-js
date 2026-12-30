'use strict'

const fs = require('node:fs')
const path = require('node:path')
const os = require('node:os')
const { Worker, parentPort, workerData } = require('node:worker_threads')

const TEST262_DIR = path.resolve(__dirname, '../node_modules/test262')
const WASM_PATH = path.resolve(__dirname, '../lib/wasm-lab/core-rust-linear.wasm')

if (parentPort) {
    const compiler = workerData?.compiler
    let { compile, compileModule } = require('./compiler-backend.cjs').compilerBackend(compiler)
    const { getProgramFunctionSpans, getProgramSource } = require('../lib/compiler/shared')
    let mismatch
    if (workerData?.compare) {
        const { compareCompiler } = require('./compare-compiler.cjs')
        const report = error => { mismatch ??= error }
        compile = compareCompiler(compile, require('../lib/compiler').compile, report)
        compileModule = compareCompiler(compileModule, require('../lib/modules').compileModule, report)
    }
    const excluded = compiler && !workerData.compare && [
        require.resolve('../lib/compiler/compile'),
        require.resolve('../lib/compiler/module'),
    ]
    function runChecked(test, closing) {
        const result = runOne(test, closing)
        if (excluded && excluded.some(file => require.cache[file])) {
            mismatch = 'Native run loaded the reference compiler'
        }
        return result
    }
    const parallel = workerData?.module && require('./test262-parallel.cjs')
    let exp = parallel ? undefined : new WebAssembly.Instance(new WebAssembly.Module(fs.readFileSync(WASM_PATH))).exports
    const dec = new TextDecoder('utf-8', { ignoreBOM: true })
    const { decodeSource, Program, writeWords } = require('../lib/embed/image.js')
    const enc = new TextEncoder()

    function attachProgramSource(h, words, progId = exp.vm_current_prog_id(h)) {
        const src = getProgramSource(words)
        const spans = getProgramFunctionSpans(words)
        if (!src || !spans || spans.length === 0) return
        const srcBytes = enc.encode(src)
        const spanBytes = new Uint8Array(spans.buffer, spans.byteOffset, spans.byteLength)
        const total = srcBytes.length + spanBytes.length
        const ptr = exp.vm_io_buf_alloc(h, total)
        const mem = new Uint8Array(exp.memory.buffer, ptr, total)
        mem.set(srcBytes, 0)
        mem.set(spanBytes, srcBytes.length)
        exp.vm_set_program_source(h, progId, srcBytes.length, (spans.length / 3) | 0)
    }

    const harnessCache = new Map()
    function loadHarness(name) {
        if (!harnessCache.has(name)) {
            harnessCache.set(name, fs.readFileSync(path.join(TEST262_DIR, 'harness', name), 'utf8'))
        }
        return harnessCache.get(name)
    }

    const $262Prelude = `var print = function() {}; var $262 = { global: globalThis, evalScript: function(s) { __t262_mark_script(); return (0, eval)(s); }, createRealm: function() { var g = typeof __t262_create_realm === 'function' ? __t262_create_realm() : globalThis; return { global: g, evalScript: function(s) { __t262_mark_script(); return g.eval(s); }, createRealm: $262.createRealm, gc: $262.gc, detachArrayBuffer: $262.detachArrayBuffer }; }, gc: function() {}, detachArrayBuffer: function(ab) { if (ab && typeof ab.transfer === 'function' && !ab.detached) ab.transfer(); } };
function __t262_import(spec, kind, attrType) {
    var payload = __t262_load_mod(String(spec), String(kind || 'eval'), attrType === undefined ? '' : String(attrType));
    if (typeof payload !== 'string') throw new SyntaxError('Cannot load module: ' + spec);
    if (payload.indexOf('ERRT:') === 0) throw new TypeError(payload.slice(5));
    if (payload.indexOf('ERR:') === 0) throw new SyntaxError(payload.slice(4));
    return { __vmModId: Number(payload.slice(4)) };
}
`
    // Keep the optional broadcast argument separate from the shared backing store.
    const agentPrelude = `
if (typeof $262 === 'undefined') globalThis.$262 = {};
$262.agent = {
    start: function (s) { __t262_agent(0, s) },
    broadcast: function (sab, id) { __t262_agent(1, sab, typeof id === 'bigint' ? 'n' + id : String(id | 0)) },
    receiveBroadcast: function (f) {
        var sab = __t262_agent(2), id = __t262_agent(7);
        f(sab, id[0] === 'n' ? BigInt(id.slice(1)) : +id);
    },
    report: function (s) { __t262_agent(3, String(s)) },
    getReport: function () { return __t262_agent(4) },
    sleep: function (ms) { __t262_agent(5, ms) },
    monotonicNow: function () { return __t262_agent(6) },
    leaving: function () { __t262_agent(8) },
};
`
    const UNDEFINED_BITS = 0xfff8_0003_0000_0000n
    /** How many instructions an agent runs before the next one does */
    const TURN = 20_000
    const NULL_BITS = 0xfff8_0002_0000_0000n
    function defineAgentCall(h) {
        const bytes = enc.encode('__t262_agent')
        const ptr = exp.vm_io_buf_alloc(h, bytes.length)
        new Uint8Array(exp.memory.buffer, ptr, bytes.length).set(bytes)
        exp.vm_define_host_global(h, bytes.length, 6)
    }
    function createCluster(mainHandle, group) {
        const text = (h, i) => {
            const length = exp.vm_host_call_arg_string(h, i)
            return decodeSource(new Uint8Array(exp.memory.buffer, exp.vm_io_buf_ptr(h), length))
        }
        const reply = (h, value) => {
            if (typeof value !== 'string') return exp.vm_host_return_bits(h, UNDEFINED_BITS)
            const bytes = enc.encode(value)
            const ptr = exp.vm_io_buf_alloc(h, bytes.length)
            new Uint8Array(exp.memory.buffer, ptr, bytes.length).set(bytes)
            exp.vm_host_return_string(h, bytes.length)
        }
        if (parallel) return parallel.createCluster(group, mainHandle, text, reply, workerData)
        // Cooperative mode runs all VMs in turns with virtual time.
        let clock = Date.now()
        const main = { h: mainHandle, seen: 0, resume: undefined }
        const agents = [main]
        const parcels = []
        const reports = []
        const start = (source) => {
            const h = exp.vm_new()
            const agent = { h, seen: parcels.length, resume: undefined, draining: false }
            exp.vm_set_can_block(h, 1)
            defineAgentCall(h)
            const [words] = compile(agentPrelude + source, { evalMode: true })
            writeWords(exp, Program.Main, words, h)
            if (exp.vm_prepare(h, words.length) !== 0) throw new Error('vm_prepare of an agent failed')
            agents.push(agent)
        }
        /** Answer `__t262_agent`, or note what has to happen first */
        const call = (agent) => {
            const { h } = agent
            const op = Number(exp.vm_host_call_arg_bits(h, 0) & 0xffff_ffffn)
            if (op === 0) {
                start(text(h, 1))
            } else if (op === 1) {
                parcels.push({ id: exp.vm_host_call_arg_shared(h, 1), value: text(h, 2) })
                const count = parcels.length
                agent.resume = () => agents.every(a => a === agent || a.isDone || a.seen >= count) && (reply(h), true)
                return
            } else if (op === 2) {
                agent.resume = () => agent.seen < parcels.length && (exp.vm_host_return_shared(h, parcels[agent.seen++].id), true)
                return
            } else if (op === 3) {
                reports.push(text(h, 1))
            } else if (op === 4) {
                return reports.length ? reply(h, reports.shift()) : exp.vm_host_return_bits(h, NULL_BITS)
            } else if (op === 5) {
                agent.until = clock + Number(text(h, 1))
                agent.resume = () => clock >= agent.until && (agent.until = undefined, reply(h), true)
                return
            } else if (op === 6) {
                return exp.vm_host_return_f64(h, ++clock)
            } else if (op === 7) {
                return reply(h, parcels[agent.seen - 1].value)
            }
            reply(h)
        }
        const tryResume = (agent) => {
            if (!agent.resume?.()) return false
            agent.resume = undefined
            return true
        }
        /** Run an agent for a while. Returns whether it did anything. */
        const run = (agent) => {
            if (agent.isDone) return false
            if (agent.resume && !tryResume(agent)) return false
            const { h } = agent
            const status = agent.draining ? exp.vm_drain_microtasks(h, TURN) : exp.vm_step(h, TURN)
            switch (status) {
                case 0:
                    if (!agent.draining) {
                        agent.draining = true
                        return true
                    }
                    if (exp.vm_wait_deadline(h) < 0 && !exp.vm_has_ended_waits(h)) agent.isDone = true
                    return false
                case 1:
                    // Time passes for the others while one is busy
                    clock++
                    return true
                case 2:
                    call(agent)
                    return true
                case 6:
                    exp.vm_host_return_f64(h, ++clock)
                    return true
                case 7: return false
            }
            // An error ends an agent, as it would a thread
            agent.isDone = true
            return true
        }
        return {
            main, call,
            get blocked() { return main.resume !== undefined },
            readClock: () => ++clock,
            /** Give the other agents a turn. Time only passes if nobody can run. Returns whether anything can still happen. */
            runOthers() {
                let isActive = tryResume(main)
                for (const agent of [...agents]) if (agent !== main && run(agent)) isActive = true
                for (const agent of agents) exp.vm_expire_waits(agent.h, clock)
                if (tryResume(main) || exp.vm_has_ended_waits(mainHandle) || isActive) return true
                const next = Math.min(...agents.filter(a => !a.isDone).flatMap(a => [a.until ?? Infinity, exp.vm_wait_deadline(a.h)]).filter(t => t >= 0))
                if (next === Infinity) return false
                clock = Math.max(clock, next)
                for (const agent of agents) exp.vm_expire_waits(agent.h, clock)
                return true
            },
            dispose() {
                for (const agent of agents) if (agent !== main) exp.vm_free(agent.h)
                for (const { id } of parcels) exp.vm_release_shared(id)
            },
        }
    }
    const baseHarness = `${loadHarness('sta.js')}\n${loadHarness('assert.js')}\n${$262Prelude}`

    const ROOT_IMPORT = `import("\\0root").then(
        function () { __t262_root(0) },
        function (e) { __t262_root(1, typeof e === 'object' && e !== null ? (e.constructor && e.constructor.name || e.name) + ': ' + e.message : String(e)) })`

    const AMBIGUOUS = Symbol('ambiguous')
    function linkAndValidateModuleGraph(entryAbsPath, entrySource, existingRecords, entryAttr, entryCompiled) {
        const records = existingRecords ? new Map(existingRecords) : new Map()
        const order = []
        function loadRec(absPath, srcOverride, reqAttr, precompiled) {
            const attrType = (reqAttr && reqAttr.type) || 'js'
            const recKey = attrType !== 'js' ? absPath + '\0' + attrType : absPath
            if (records.has(recKey)) return records.get(recKey)
            let src = srcOverride
            if (src === undefined) {
                if (!fs.existsSync(absPath)) {
                    throw new TypeError('Cannot find module: ' + absPath)
                }
                src = attrType === 'bytes' ? fs.readFileSync(absPath) : fs.readFileSync(absPath, 'utf8')
            }
            let compiled
            if (precompiled) {
                compiled = precompiled
            } else if (attrType === 'json') {
                JSON.parse(src) // validate JSON syntax per ES2025 JSON modules
                compiled = compileModule(`export default JSON.parse(${JSON.stringify(src)});`)
            } else if (attrType === 'text') {
                compiled = compileModule(`export default ${JSON.stringify(String(src))};`)
            } else if (attrType === 'bytes') {
                const bytes = Buffer.isBuffer(src) ? Array.from(src) : Array.from(Buffer.from(String(src), 'utf8'))
                compiled = compileModule(`export default new Uint8Array(new Uint8Array([${bytes.join(',')}]).buffer.transferToImmutable());`)
            } else {
                compiled = compileModule(src)
            }
            const rec = { id: absPath, src, compiled, deps: new Map() }
            records.set(recKey, rec)
            for (const req of compiled.requests) {
                if (req.phase === 'source') {
                    throw new TypeError('JavaScript modules have no source phase representation')
                }
                const depAbs = path.resolve(path.dirname(absPath), req.specifier)
                const depRec = loadRec(depAbs, undefined, req.attributes)
                rec.deps.set(req, depRec)
            }
            order.push(rec)
            return rec
        }
        const root = loadRec(entryAbsPath, entrySource, entryAttr, entryCompiled)
        function resolveExport(rec, name, seen = new Map()) {
            let names = seen.get(rec)
            if (!names) { names = new Set(); seen.set(rec, names) }
            if (names.has(name)) return undefined
            names.add(name)
            const direct = rec.compiled.exports.get(name)
            if (direct !== undefined) {
                const ref = typeof direct === 'string' ? rec.compiled.imports.get(direct) : direct
                if (!ref) return { rec, name: direct }
                const dep = rec.deps.get(ref.request)
                return ref.name === null ? { rec: dep, name: null, deferred: ref.request.phase === 'defer' } : resolveExport(dep, ref.name, seen)
            }
            if (name === 'default') return undefined
            let found = undefined
            for (const req of rec.compiled.stars) {
                const res = resolveExport(rec.deps.get(req), name, seen)
                if (res === AMBIGUOUS) return AMBIGUOUS
                if (!res) continue
                if (found && (res.rec !== found.rec || res.name !== found.name)) return AMBIGUOUS
                found = res
            }
            return found
        }
        for (const rec of order) {
            for (const val of rec.compiled.exports.values()) {
                if (typeof val !== 'string') {
                    const dep = rec.deps.get(val.request)
                    if (val.name !== null) {
                        const res = resolveExport(dep, val.name)
                        if (!res || res === AMBIGUOUS) {
                            throw new SyntaxError('Unresolved or ambiguous export: ' + val.name)
                        }
                    }
                }
            }
            for (const ref of rec.compiled.imports.values()) {
                const dep = rec.deps.get(ref.request)
                if (ref.name !== null) {
                    const res = resolveExport(dep, ref.name)
                    if (!res || res === AMBIGUOUS) {
                        throw new SyntaxError('Unresolved or ambiguous import: ' + ref.name)
                    }
                }
            }
        }
        return { root, records, order, resolveExport }
    }

    /** The modules with top-level `await` among `rec` and what it needs, which `import defer` can not defer */
    function asyncDependencies(rec, seen = new Set()) {
        if (seen.has(rec)) return []
        seen.add(rec)
        if (rec.compiled.hasAwait) return [rec]
        return rec.compiled.requests.flatMap(req => asyncDependencies(rec.deps.get(req), seen))
    }

    function runOne(test, closing) {
        const { attrs, contents, scenario, file } = test
        const testAbsPath = file ? path.resolve(TEST262_DIR, file) : path.join(TEST262_DIR, 'test', 'unknown.js')
        const isAsync = !!attrs.flags.async
        const isRaw = !!attrs.flags.raw
        const isModule = !!attrs.flags.module
        const isStrict = scenario === 'strict mode'

        const usesAgents = !isRaw && (workerData?.agent || attrs.flags.CanBlockIsTrue || contents.includes('$262.agent') ||
            attrs.includes?.includes('atomicsHelper.js') || attrs.features?.some(f => f.startsWith('Atomics')))
        let preludeSrc = ''
        if (!isRaw) {
            if (isStrict && !isModule) preludeSrc += '"use strict";\n'
            preludeSrc += baseHarness
            if (usesAgents) preludeSrc += agentPrelude
            if (contents.includes('IsHTMLDDA')) preludeSrc += '\n$262.IsHTMLDDA = __t262_mark_htmldda(() => null);\n'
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
        let linkedModules = null
        let phase = 'parse'
        try {
            if (isModule) {
                const mod = compileModule(contents)
                phase = 'resolution'
                linkedModules = linkAndValidateModuleGraph(testAbsPath, contents, undefined, undefined, mod)
                phase = 'parse'
                words = mod.program
                if (preludeSrc) {
                    preludeSrc += `\nglobalThis.assert = assert; globalThis.Test262Error = Test262Error; if (typeof $DONOTEVALUATE !== 'undefined') globalThis.$DONOTEVALUATE = $DONOTEVALUATE; globalThis.$262 = $262; globalThis.__t262_import = __t262_import;\n`
                    ;[preludeWords] = compile(preludeSrc, { evalMode: true })
                }
            } else {
                ;[words] = compile(preludeSrc + contents, { evalMode: true })
            }
        } catch (e) {
            return { ok: false, phase, error: `${e.name || 'SyntaxError'}: ${e.message}` }
        }

        const group = parallel && parallel.attach(workerData, closing)
        if (parallel) exp = group.exp
        const h = exp.vm_new()
        const cluster = usesAgents ? createCluster(h, group) : undefined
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
                    const lBytes = enc.encode('__t262_load_mod')
                    const lPtr = exp.vm_io_buf_alloc(h, lBytes.length)
                    new Uint8Array(exp.memory.buffer, lPtr, lBytes.length).set(lBytes)
                    exp.vm_define_host_global(h, lBytes.length, 3)
                    const oBytes = enc.encode('__t262_root')
                    const oPtr = exp.vm_io_buf_alloc(h, oBytes.length)
                    new Uint8Array(exp.memory.buffer, oPtr, oBytes.length).set(oBytes)
                    exp.vm_define_host_global(h, oBytes.length, 5)
                    const rBytes = enc.encode('__t262_create_realm')
                    const rPtr = exp.vm_io_buf_alloc(h, rBytes.length)
                    new Uint8Array(exp.memory.buffer, rPtr, rBytes.length).set(rBytes)
                    exp.vm_define_host_global(h, rBytes.length, 4)
                    const dBytes = enc.encode('__t262_mark_htmldda')
                    const dPtr = exp.vm_io_buf_alloc(h, dBytes.length)
                    new Uint8Array(exp.memory.buffer, dPtr, dBytes.length).set(dBytes)
                    exp.vm_define_htmldda_marker(h, dBytes.length)
                    if (usesAgents) {
                        exp.vm_set_can_block(h, attrs.flags.CanBlockIsFalse ? 0 : 1)
                        defineAgentCall(h)
                    }
                }
            }
            const modRegistry = new Map()
            const instantiateVmModules = (linked) => {
                const newRecs = linked.order.filter(r => r.vmModId === undefined)
                for (const rec of newRecs) {
                    const uBytes = enc.encode(rec.id)
                    const uPtr = exp.vm_io_buf_alloc(h, uBytes.length)
                    new Uint8Array(exp.memory.buffer, uPtr, uBytes.length).set(uBytes)
                    rec.vmModId = exp.vm_module_alloc(h, uBytes.length)
                }
                for (const rec of newRecs) {
                    const prog = rec.compiled.program
                    writeWords(exp, Program.Extra, prog, h)
                    const lrc = exp.vm_module_load_bytecode(h, rec.vmModId, rec.compiled.bodyOffset, prog.length)
                    if (lrc === 3) {
                        const len = exp.vm_format_error(h)
                        const ptr = exp.vm_io_buf_ptr(h)
                        return { ok: false, phase: 'runtime', error: decodeSource(new Uint8Array(exp.memory.buffer, ptr, len)) }
                    }
                    if (lrc !== 0) {
                        return { ok: false, phase: 'runtime', error: 'vm_module_load_bytecode failed' }
                    }
                    attachProgramSource(h, prog, exp.vm_module_prog_id(h, rec.vmModId))
                }
                const collectExportedNames = (rec, seen = new Set()) => {
                    if (seen.has(rec)) return new Set()
                    seen.add(rec)
                    const names = new Set(rec.compiled.exports.keys())
                    for (const req of rec.compiled.stars) {
                        const dep = rec.deps.get(req)
                        if (dep) {
                            for (const n of collectExportedNames(dep, seen)) {
                                if (n !== 'default') names.add(n)
                            }
                        }
                    }
                    return names
                }
                const finishNamespace = (rec, withDeferred) => {
                    let hasDeferred = false
                    const names = [...collectExportedNames(rec)].sort()
                    const nsEntries = []
                    let totalBytes = 0
                    for (const ename of names) {
                        const res = linked.resolveExport(rec, ename)
                        if (!res || res === AMBIGUOUS || !res.rec) continue
                        const eBytes = enc.encode(ename)
                        const tBytes = enc.encode(res.name === null ? '' : res.name)
                        hasDeferred ||= !!res.deferred
                        nsEntries.push({ eBytes, tModId: res.rec.vmModId | (res.deferred && withDeferred ? 1 << 31 : 0), tBytes })
                        totalBytes += 12 + eBytes.length + tBytes.length
                    }
                    const ptr = exp.vm_io_buf_alloc(h, totalBytes)
                    const mem = new Uint8Array(exp.memory.buffer, ptr, totalBytes)
                    const dv = new DataView(exp.memory.buffer, ptr, totalBytes)
                    let off = 0
                    for (const item of nsEntries) {
                        dv.setUint32(off, item.eBytes.length, true)
                        dv.setUint32(off + 4, item.tModId, true)
                        dv.setUint32(off + 8, item.tBytes.length, true)
                        off += 12
                        mem.set(item.eBytes, off)
                        off += item.eBytes.length
                        mem.set(item.tBytes, off)
                        off += item.tBytes.length
                    }
                    exp.vm_module_finish_namespace(h, rec.vmModId, nsEntries.length)
                    return hasDeferred
                }
                // Deferred namespaces need the names that their module exports
                for (const rec of newRecs.filter(rec => finishNamespace(rec, false))) finishNamespace(rec, true)
                for (const rec of newRecs) {
                    const eager = new Set(rec.compiled.requests.flatMap(req => {
                        const dep = rec.deps.get(req)
                        return req.phase === 'defer' ? asyncDependencies(dep) : [dep]
                    }))
                    const asyncDeps = asyncDependencies(rec)
                    const ids = new Uint32Array([...eager, ...asyncDeps].map(dep => dep.vmModId))
                    const dPtr = exp.vm_io_buf_alloc(h, ids.byteLength)
                    new Uint8Array(exp.memory.buffer, dPtr, ids.byteLength).set(new Uint8Array(ids.buffer))
                    exp.vm_module_set_deps(h, rec.vmModId, rec.compiled.hasAwait ? 1 : 0, eager.size, asyncDeps.length)
                    for (const [localName, ref] of rec.compiled.imports.entries()) {
                        const dep = rec.deps.get(ref.request)
                        if (!dep) continue
                        const lBytes = enc.encode(localName)
                        if (ref.name === null) {
                            const ptr = exp.vm_io_buf_alloc(h, lBytes.length)
                            new Uint8Array(exp.memory.buffer, ptr, lBytes.length).set(lBytes)
                            if (ref.request.phase === 'defer' && typeof exp.vm_module_bind_deferred_import === 'function') {
                                exp.vm_module_bind_deferred_import(h, rec.vmModId, dep.vmModId, lBytes.length)
                            } else {
                                exp.vm_module_bind_import(h, rec.vmModId, dep.vmModId, lBytes.length, 0)
                            }
                        } else {
                            const res = linked.resolveExport(dep, ref.name)
                            if (!res || res === AMBIGUOUS || !res.rec) continue
                            if (res.name === null) {
                                const ptr = exp.vm_io_buf_alloc(h, lBytes.length)
                                new Uint8Array(exp.memory.buffer, ptr, lBytes.length).set(lBytes)
                                if (res.deferred) exp.vm_module_bind_deferred_import(h, rec.vmModId, res.rec.vmModId, lBytes.length)
                                else exp.vm_module_bind_import(h, rec.vmModId, res.rec.vmModId, lBytes.length, 0)
                            } else {
                                const tBytes = enc.encode(res.name)
                                const ptr = exp.vm_io_buf_alloc(h, lBytes.length + tBytes.length)
                                const mem = new Uint8Array(exp.memory.buffer, ptr, lBytes.length + tBytes.length)
                                mem.set(lBytes, 0)
                                mem.set(tBytes, lBytes.length)
                                exp.vm_module_bind_import(h, rec.vmModId, res.rec.vmModId, lBytes.length, tBytes.length)
                            }
                        }
                    }
                }
                for (const [k, v] of linked.records.entries()) modRegistry.set(k, v)
                return null
            }
            if (preludeWords) {
                writeWords(exp, Program.Main, preludeWords, h)
                if (exp.vm_prepare(h, preludeWords.length) !== 0) {
                    return { ok: false, phase: 'runtime', error: 'vm_prepare prelude failed' }
                }
                let pfuel = 0
                let pCompiles = 0
                while (true) {
                    const pst = exp.vm_step(h, 500_000)
                    pfuel += 500_000
                    if (pst === 0) break
                    if (pst === 6) {
                        exp.vm_host_return_f64(h, Date.now())
                        continue
                    }
                    if (pst === 1 && pfuel < 4_000_000) continue
                    if (pst === 4 && ++pCompiles <= 50) {
                        const len = exp.vm_compile_source(h)
                        const ptr = exp.vm_io_buf_ptr(h)
                        const evalSrc = decodeSource(new Uint8Array(exp.memory.buffer, ptr, len))
                        const cflags = typeof exp.vm_compile_flags === 'function' ? exp.vm_compile_flags(h) : 0
                        try {
                            const [evalWords] = compile(evalSrc, {
                                evalMode: true,
                                runtimeEval: (cflags & 1) !== 0,
                                withStrict: (cflags & 2) !== 0,
                                allowDirectEvalNewTarget: (cflags & 4) !== 0,
                                allowDirectEvalSuperProperty: (cflags & 8) !== 0,
                                allowDirectEvalSuperCall: (cflags & 32) !== 0,
                                inClassInitializer: (cflags & 16) !== 0, dynamicBodyStart: exp.vm_compile_body_start(h),
                                hasPrivateName: (name) => {
                                    if (typeof exp.vm_has_private_name !== 'function') return false
                                    const b = enc.encode(name)
                                    new Uint8Array(exp.memory.buffer, exp.vm_io_buf_ptr(h), b.length).set(b)
                                    return exp.vm_has_private_name(h, b.length) !== 0
                                },
                            })
                            writeWords(exp, Program.Eval, evalWords, h)
                            if (exp.vm_compile_finish(h, evalWords.length) !== 0) {
                                return { ok: false, phase: 'runtime', error: 'prelude vm_compile_finish failed' }
                            }
                        } catch (e) {
                            if (compiler && !(e instanceof SyntaxError)) return { ok: false, phase: 'compiler', error: String(e) }
                            const msgBytes = enc.encode(String(e?.message || e))
                            const msgPtr = exp.vm_io_buf_alloc(h, msgBytes.length)
                            new Uint8Array(exp.memory.buffer, msgPtr, msgBytes.length).set(msgBytes)
                            exp.vm_compile_fail(h, msgBytes.length)
                        }
                        continue
                    }
                    if (pst === 3) {
                        const len = exp.vm_format_error(h)
                        const ptr = exp.vm_io_buf_ptr(h)
                        return { ok: false, phase: 'runtime', error: decodeSource(new Uint8Array(exp.memory.buffer, ptr, len)) }
                    }
                    return { ok: false, phase: 'runtime', error: 'prelude failed' }
                }
                if (linkedModules && typeof exp.vm_module_alloc === 'function') {
                    const instErr = instantiateVmModules(linkedModules)
                    if (instErr) return instErr
                    // The VM evaluates the graph, as it does for `import()`
                    const [start] = compile(ROOT_IMPORT, { evalMode: true })
                    writeWords(exp, Program.Extra, start, h)
                    if (exp.vm_prepare_extra(h, start.length) !== 0) {
                        return { ok: false, phase: 'runtime', error: 'vm_prepare_extra failed' }
                    }
                } else {
                    writeWords(exp, Program.Extra, words, h)
                    if (exp.vm_prepare_extra(h, words.length) !== 0) {
                        return { ok: false, phase: 'runtime', error: 'vm_prepare_extra failed' }
                    }
                    attachProgramSource(h, words)
                }
            } else {
                writeWords(exp, Program.Main, words, h)
                if (exp.vm_prepare(h, words.length) !== 0) {
                    return { ok: false, phase: 'runtime', error: 'vm_prepare failed' }
                }
                attachProgramSource(h, words)
            }
            let compileCount = 0
            let totalFuel = 0
            const maxFuel = 1_000_000_000
            let asyncDoneCalled = false
            let asyncFailed = false
            let asyncErrorMsg = 'AsyncTestFailure'
            const fuel = usesAgents ? TURN : 500_000
            let draining = false
            let rootState = 'ModuleDidNotFinish'
            cluster?.ready?.()
            while (true) {
                if (cluster?.blocked) {
                    if (!cluster.runOthers()) return { ok: false, phase: 'runtime', error: 'All agents wait for ever' }
                    if (cluster.blocked) continue
                }
                const st = draining
                    ? exp.vm_drain_microtasks(h, fuel)
                    : exp.vm_step(h, fuel)
                totalFuel += fuel
                if (st === 6) {
                    exp.vm_host_return_f64(h, cluster ? cluster.readClock() : Date.now())
                    cluster?.runOthers(draining ? 'tick' : undefined)
                    continue
                }
                if (st === 7) {
                    if (!cluster.runOthers('wait')) return { ok: false, phase: 'runtime', error: 'All agents wait for ever' }
                    continue
                }
                if (st === 0) {
                    // A promise of `Atomics.waitAsync` can still settle
                    if (draining && cluster && !asyncDoneCalled && cluster.runOthers('drain')) continue
                    if ((isAsync || linkedModules || workerData?.agent) && !draining && typeof exp.vm_drain_microtasks === 'function') {
                        draining = true
                        continue
                    }
                    if (linkedModules && !isRaw && rootState) return { ok: false, phase: 'runtime', error: rootState }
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
                    if (cluster) {
                        cluster.readClock()
                        cluster.runOthers(draining ? 'tick' : undefined)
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
                    } else if (hostId === 6) {
                        cluster.call(cluster.main)
                        continue
                    } else if (hostId === 5) {
                        const failed = Number(exp.vm_host_call_arg_bits(h, 0) & 0xffff_ffffn) !== 0
                        const elen = failed ? exp.vm_host_call_arg_string(h, 1) : 0
                        rootState = failed ? decodeSource(new Uint8Array(exp.memory.buffer, exp.vm_io_buf_ptr(h), elen)) || 'Error' : ''
                    } else if (hostId === 2 && typeof exp.vm_set_next_eval_script === 'function') {
                        exp.vm_set_next_eval_script(h, 1)
                    } else if (hostId === 3 && typeof exp.vm_host_return_string === 'function') {
                        const slen = exp.vm_host_call_arg_string(h, 0)
                        const sptr = exp.vm_io_buf_ptr(h)
                        const spec = dec.decode(new Uint8Array(exp.memory.buffer, sptr, slen))
                        const alen = exp.vm_host_call_arg_string(h, 2)
                        const aptr = exp.vm_io_buf_ptr(h)
                        const attrType = alen > 0 ? dec.decode(new Uint8Array(exp.memory.buffer, aptr, alen)) : ''
                        let payload = ''
                        try {
                            const targetAbs = path.resolve(path.dirname(testAbsPath), spec)
                            const linked = spec === '\0root'
                                ? linkedModules
                                : linkAndValidateModuleGraph(targetAbs, undefined, modRegistry, attrType ? { type: attrType } : undefined)
                            const instErr = spec === '\0root' ? null : instantiateVmModules(linked)
                            payload = instErr ? `ERR:${instErr.error}` : `MOD:${linked.root.vmModId}`
                        } catch (e) {
                            payload = `${e instanceof TypeError ? 'ERRT' : 'ERR'}:${e && e.message ? e.message : String(e)}`
                        }
                        const pBytes = enc.encode(payload)
                        const pPtr = exp.vm_io_buf_alloc(h, pBytes.length)
                        new Uint8Array(exp.memory.buffer, pPtr, pBytes.length).set(pBytes)
                        exp.vm_host_return_string(h, pBytes.length)
                        continue
                    } else if (hostId === 4 && typeof exp.vm_host_return_new_realm_global === 'function') {
                        exp.vm_host_return_new_realm_global(h)
                        continue
                    }
                    exp.vm_host_return_bits(h, 0xfff8_0000_0000_0000n)
                    continue
                }
                if (st === 4) {
                    if (++compileCount > 200_000) return { ok: false, phase: 'runtime', error: 'CompileLoopLimit' }
                    const len = exp.vm_compile_source(h)
                    const ptr = exp.vm_io_buf_ptr(h)
                    const evalSrc = decodeSource(new Uint8Array(exp.memory.buffer, ptr, len))
                    const cflags = typeof exp.vm_compile_flags === 'function' ? exp.vm_compile_flags(h) : 0
                    try {
                        const [evalWords] = compile(evalSrc, {
                            evalMode: true,
                            runtimeEval: (cflags & 1) !== 0,
                            withStrict: (cflags & 2) !== 0,
                            allowDirectEvalNewTarget: (cflags & 4) !== 0,
                            allowDirectEvalSuperProperty: (cflags & 8) !== 0,
                            allowDirectEvalSuperCall: (cflags & 32) !== 0,
                            inClassInitializer: (cflags & 16) !== 0, dynamicBodyStart: exp.vm_compile_body_start(h),
                            hasPrivateName: (name) => {
                                if (typeof exp.vm_has_private_name !== 'function') return false
                                const b = enc.encode(name)
                                new Uint8Array(exp.memory.buffer, exp.vm_io_buf_ptr(h), b.length).set(b)
                                return exp.vm_has_private_name(h, b.length) !== 0
                            },
                        })
                        writeWords(exp, Program.Eval, evalWords, h)
                        if (exp.vm_compile_finish(h, evalWords.length) !== 0) {
                            return { ok: false, phase: 'runtime', error: 'vm_compile_finish failed' }
                        }
                        attachProgramSource(h, evalWords)
                    } catch (e) {
                        if (compiler && !(e instanceof SyntaxError)) return { ok: false, phase: 'compiler', error: String(e) }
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
                    return { ok: false, phase: 'runtime', error: decodeSource(new Uint8Array(exp.memory.buffer, ptr, len)) }
                }
                const elen = exp.vm_format_vm_error(h)
                const eptr = exp.vm_io_buf_ptr(h)
                return { ok: false, phase: 'runtime', error: dec.decode(new Uint8Array(exp.memory.buffer, eptr, elen)) }
            }
        } finally {
            // Never kill a worker while its parent's cleanup can still need an arena lock.
            try { exp.vm_free(h) } finally { cluster?.dispose() }
        }
    }

    if (workerData?.agent) {
        parallel.runAgent(workerData, test => {
            const result = runChecked(test)
            return mismatch ? { ok: false, error: mismatch } : result
        })
    } else parentPort.on('message', async (test) => {
        const closing = []
        mismatch = undefined
        if (workerData.compare) {
            // The runtime uses eval mode and appends harness code. Compare the unmodified
            // test sources as well, with both stripped and portable debug output.
            const module = test.attrs.flags.module
            const source = !module && test.scenario === 'strict mode' ? '"use strict";\n' + test.contents : test.contents
            for (const options of [{}, { range: true, preserveRuntimeBindingNames: true }]) {
                try {
                    if (module) compileModule(source, options)
                    else compile(source, options)
                } catch (e) {
                    if (e.name !== 'SyntaxError') mismatch ??= String(e)
                }
            }
        }
        const res = runChecked(test, closing)
        if (closing.length) await Promise.all(closing)
        if (mismatch) {
            parentPort.postMessage({ ok: false, phase: 'compiler', error: mismatch })
            return
        }
        let ok = false
        if (test.attrs.negative) {
            if (!res.ok) {
                const { type, phase } = test.attrs.negative
                ok = (!type || res.error.includes(type)) && (!phase || phase === res.phase)
                if (phase && phase !== res.phase) res.error = `Expected ${phase}, got ${res.phase}. ${res.error}`
            }
        } else {
            ok = res.ok
        }
        parentPort.postMessage({ ok, phase: res.phase, error: ok ? null : (res.error || 'ExpectedErrorButPassed') })
    })
} else {
    main().catch((e) => {
        console.error(e)
        process.exitCode = 1
    })
}

async function main() {
    const TestStream = require('test262-stream')
    const parallel = process.argv.includes('--parallel')
    const compare = process.argv.includes('--compare-compiler')
    const native = compare || process.argv.includes('--native-compiler')
    const report = process.env.TEST262_REPORT
    const retry = process.argv.find(arg => arg.startsWith('--retry='))
    const paths = process.argv.slice(2).filter(arg => arg !== '--parallel' && arg !== '--native-compiler' && arg !== '--compare-compiler' && arg !== retry)
    if (retry) {
        const results = fs.readFileSync(retry.slice(8), 'utf8').trim().split('\n').filter(Boolean).map(line => JSON.parse(line))
        paths.push(...new Set(results.filter(entry => !entry[2]).map(entry => entry[0])))
        if (!paths.length) return
    }
    if (report) fs.writeFileSync(report, '')
    const options = { workerData: {
        module: parallel && new WebAssembly.Module(fs.readFileSync(path.join(path.dirname(WASM_PATH), 'core-rust-parallel.wasm'))),
        compare,
        compiler: native && new WebAssembly.Module(fs.readFileSync(path.join(path.dirname(WASM_PATH), 'flat-js-compiler.wasm'))),
    } }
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
                if (!worker) worker = new Worker(__filename, options)
                const result = await new Promise((resolve) => {
                    const timer = setTimeout(() => resolve({ ok: false, error: 'WorkerTimeout', timedOut: true }), parallel ? 30_000 : 120_000)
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
                if (report) fs.appendFileSync(report, JSON.stringify([test.file, test.scenario, result.ok, result.phase, result.error]) + '\n')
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
    console.log(`\nFULL TEST262 (${parallel ? 'parallel' : 'cooperative'}) [${retry ? 'retry' : paths.join(', ')}] in ${dt}s: ${passed}/${total} passed (${((passed / Math.max(1, total)) * 100).toFixed(2)}%), ${failed} failed`)
    const top = [...reasons.entries()].sort((a, b) => b[1] - a[1]).slice(0, 25)
    if (top.length > 0) {
        console.log('Top 25 failure reasons:')
        for (const [k, v] of top) {
            console.log(`  ${String(v).padStart(6)}  ${k}  [${reasonExample.get(k)}]`)
        }
    }
    if (failed > 0) process.exitCode = 1
}
