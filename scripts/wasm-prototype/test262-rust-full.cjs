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
    const { getProgramFunctionSpans, getProgramSource } = require('../../lib/compiler/shared')
    const { compileModule } = require('../../lib/modules')
    const wasmBytes = fs.readFileSync(WASM_PATH)
    const mod = new WebAssembly.Module(wasmBytes)
    const exp = new WebAssembly.Instance(mod).exports
    const dec = new TextDecoder()
    const enc = new TextEncoder()

    function attachProgramSource(h, words) {
        if (typeof exp.vm_set_current_program_source !== 'function') return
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
        exp.vm_set_current_program_source(h, srcBytes.length, (spans.length / 3) | 0)
    }

    const harnessCache = new Map()
    function loadHarness(name) {
        if (!harnessCache.has(name)) {
            harnessCache.set(name, fs.readFileSync(path.join(TEST262_DIR, 'harness', name), 'utf8'))
        }
        return harnessCache.get(name)
    }

    const $262Prelude = `var $262 = { global: globalThis, evalScript: function(s) { __t262_mark_script(); return (0, eval)(s); }, createRealm: function() { var g = typeof __t262_create_realm === 'function' ? __t262_create_realm() : globalThis; return { global: g, evalScript: function(s) { __t262_mark_script(); return g.eval(s); }, createRealm: $262.createRealm, gc: $262.gc, detachArrayBuffer: $262.detachArrayBuffer }; }, gc: function() {}, detachArrayBuffer: function(ab) { if (ab && typeof ab.transfer === 'function') ab.transfer(); } };
var __t262_mod_cache = Object.create(null);
function __t262_import(spec, kind, attrType) {
    var payload = __t262_load_mod(String(spec), String(kind || 'eval'), attrType === undefined ? '' : String(attrType));
    if (typeof payload !== 'string') throw new SyntaxError('Cannot load module: ' + spec);
    if (payload.indexOf('ERR:') === 0) throw new SyntaxError(payload.slice(4));
    if (payload.indexOf('MOD:') === 0) return { __vmModId: Number(payload.slice(4)) };
    var sep = payload.indexOf('\\n');
    var key = payload.slice(0, sep);
    var code = payload.slice(sep + 1);
    if (key in __t262_mod_cache) return __t262_mod_cache[key];
    var ns = (0, eval)(code);
    __t262_mod_cache[key] = ns;
    return ns;
}
`
    const baseHarness = `${loadHarness('sta.js')}\n${loadHarness('assert.js')}\n${$262Prelude}`

    const AMBIGUOUS = Symbol('ambiguous')
    function linkAndValidateModuleGraph(entryAbsPath, entrySource, existingRecords, entryAttr) {
        const records = existingRecords ? new Map(existingRecords) : new Map()
        const order = []
        function loadRec(absPath, srcOverride, reqAttr) {
            const attrType = (reqAttr && reqAttr.type) || 'js'
            const recKey = attrType !== 'js' ? absPath + '\0' + attrType : absPath
            if (records.has(recKey)) return records.get(recKey)
            let src = srcOverride
            if (src === undefined) {
                if (!fs.existsSync(absPath)) {
                    throw new SyntaxError('Cannot find module: ' + absPath)
                }
                src = attrType === 'bytes' ? fs.readFileSync(absPath) : fs.readFileSync(absPath, 'utf8')
            }
            let compiled
            if (attrType === 'json') {
                JSON.parse(src) // validate JSON syntax per ES2025 JSON modules
                compiled = compileModule(`export default JSON.parse(${JSON.stringify(src)});`)
            } else if (attrType === 'text') {
                compiled = compileModule(`export default ${JSON.stringify(String(src))};`)
            } else if (attrType === 'bytes') {
                const bytes = Buffer.isBuffer(src) ? Array.from(src) : Array.from(Buffer.from(String(src), 'utf8'))
                compiled = compileModule(`export default new Uint8Array([${bytes.join(',')}]);`)
            } else {
                compiled = compileModule(src)
            }
            const rec = { id: absPath, src, compiled, deps: new Map() }
            records.set(recKey, rec)
            for (const req of compiled.requests) {
                if (req.phase === 'source') {
                    throw new SyntaxError('JavaScript modules have no source phase representation')
                }
                const depAbs = path.resolve(path.dirname(absPath), req.specifier)
                const depRec = loadRec(depAbs, undefined, req.attributes)
                rec.deps.set(req, depRec)
            }
            order.push(rec)
            return rec
        }
        const root = loadRec(entryAbsPath, entrySource, entryAttr)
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

    function transformSimpleModuleToIIFE(rec, linked) {
        // Transform a fixture module into an executable strict IIFE returning a live Module namespace object
        const exportMap = []
        const reexportSpecs = [] // [expName, depIdx, depExportName]
        const importDecls = []
        if (linked && rec.compiled) {
            for (const [localName, ref] of rec.compiled.imports.entries()) {
                const dep = rec.deps.get(ref.request)
                if (!dep || dep._idx === undefined) continue
                if (dep === rec) {
                    if (ref.name === null) {
                        importDecls.push(`const ${localName} = __ns;`)
                    }
                    continue
                }
                if (ref.name === null) {
                    importDecls.push(`const ${localName} = __t262_mods[${dep._idx}];`)
                } else {
                    const res = linked.resolveExport(dep, ref.name)
                    const targetRec = res && res.rec ? res.rec : dep
                    const targetName = res && res.name ? res.name : ref.name
                    if (targetRec._idx !== undefined && targetRec !== rec) {
                        importDecls.push(`var ${localName} = __t262_mods[${targetRec._idx}][${JSON.stringify(targetName)}];`)
                    }
                }
            }
        }
        let body = rec.src
            // Strip import statements (bindings are wired below)
            .replace(/^\s*import\s+(?:type\s+)?(?:[\s\S]*?\s+from\s+)?['"][^'"]+['"]\s*;?/gm, '')
            // Strip export ... from '...' (re-exports are wired via linked.resolveExport)
            .replace(/^\s*export\s+\*\s+as\s+(?:[A-Za-z_$][\w$]*|"[^"]*"|'[^']*')\s+from\s+['"][^'"]+['"]\s*;?/gm, '')
            .replace(/^\s*export\s+\*\s+from\s+['"][^'"]+['"]\s*;?/gm, '')
            .replace(/^\s*export\s*\{[^}]*\}\s*from\s*['"][^'"]+['"]\s*;?/gm, '')
            .replace(/^\s*export\s+default\s+async\s+function\s*\*\s*([A-Za-z_$][\w$]*)/gm, (_, n) => { exportMap.push(['default', n]); return `async function* ${n}` })
            .replace(/^\s*export\s+default\s+async\s+function\s+([A-Za-z_$][\w$]*)/gm, (_, n) => { exportMap.push(['default', n]); return `async function ${n}` })
            .replace(/^\s*export\s+default\s+function\s*\*\s*([A-Za-z_$][\w$]*)/gm, (_, n) => { exportMap.push(['default', n]); return `function* ${n}` })
            .replace(/^\s*export\s+default\s+function\s+([A-Za-z_$][\w$]*)/gm, (_, n) => { exportMap.push(['default', n]); return `function ${n}` })
            .replace(/^\s*export\s+default\s+class\s+([A-Za-z_$][\w$]*)/gm, (_, n) => { exportMap.push(['default', n]); return `class ${n}` })
            .replace(/^\s*export\s+default\s+/gm, () => { exportMap.push(['default', '__t262_default__']); return `var __t262_default__ = ` })
            .replace(/^\s*export\s+(var|let|const|async\s+function\s*\*?|function\s*\*?|class)\s+([A-Za-z_$][\w$]*)/gm, (_, kw, n) => { exportMap.push([n, n]); return `${kw} ${n}` })
            .replace(/^\s*export\s*\{([^}]*)\}\s*;?/gm, (_, list) => {
                for (const part of list.split(',')) {
                    const m = part.trim().match(/^([A-Za-z_$][\w$]*)(?:\s+as\s+([A-Za-z_$][\w$]*|"[^"]*"|'[^']*'))?$/)
                    if (m) {
                        const local = m[1]
                        const expName = m[2] ? m[2].replace(/^["']|["']$/g, '') : local
                        exportMap.push([expName, local])
                    }
                }
                return ''
            })
        // Collect all exported names (direct + re-exported + star re-exported)
        const uniq = new Map()
        for (const [k, v] of exportMap) uniq.set(k, { kind: 'local', expr: v })
        if (linked && rec.compiled) {
            for (const [expName, val] of rec.compiled.exports.entries()) {
                if (uniq.has(expName)) continue
                if (typeof val === 'string') {
                    const imp = rec.compiled.imports.get(val)
                    if (imp) {
                        const dep = rec.deps.get(imp.request)
                        if (imp.name === null && dep && dep._idx !== undefined) {
                            uniq.set(expName, { kind: 'ns', depIdx: dep._idx })
                        } else if (dep) {
                            const res = linked.resolveExport(dep, imp.name)
                            if (res && res.rec && res.rec._idx !== undefined) {
                                uniq.set(expName, { kind: 'reexport', depIdx: res.rec._idx, depName: res.name })
                            }
                        }
                    } else {
                        uniq.set(expName, { kind: 'local', expr: val })
                    }
                } else {
                    const dep = rec.deps.get(val.request)
                    if (val.name === null && dep && dep._idx !== undefined) {
                        uniq.set(expName, { kind: 'ns', depIdx: dep._idx })
                    } else if (dep) {
                        const res = linked.resolveExport(dep, val.name)
                        if (res && res.rec && res.rec._idx !== undefined) {
                            uniq.set(expName, { kind: 'reexport', depIdx: res.rec._idx, depName: res.name })
                        }
                    }
                }
            }
            // Star re-exports (`export * from ...`)
            const collectStars = (r, visited = new Set()) => {
                if (visited.has(r)) return
                visited.add(r)
                for (const req of r.compiled.stars) {
                    const dep = r.deps.get(req)
                    if (!dep) continue
                    for (const k of dep.compiled.exports.keys()) {
                        if (k === 'default' || uniq.has(k)) continue
                        const res = linked.resolveExport(rec, k)
                        if (res && res !== AMBIGUOUS && res.rec && res.rec._idx !== undefined) {
                            uniq.set(k, { kind: 'reexport', depIdx: res.rec._idx, depName: res.name })
                        }
                    }
                    collectStars(dep, visited)
                }
            }
            collectStars(rec)
        }
        const keys = [...uniq.keys()].sort()
        const getters = keys.map(k => {
            const info = uniq.get(k)
            if (info.kind === 'ns') {
                return `Object.defineProperty(__ns, ${JSON.stringify(k)}, { enumerable: true, configurable: false, get: function() { return __t262_mods[${info.depIdx}]; } });`
            }
            if (info.kind === 'reexport') {
                return `Object.defineProperty(__ns, ${JSON.stringify(k)}, { enumerable: true, configurable: false, get: function() { return __t262_mods[${info.depIdx}][${JSON.stringify(info.depName)}]; } });`
            }
            if (info.expr === '__t262_default__') {
                return `Object.defineProperty(__ns, "default", { enumerable: true, configurable: false, get: function() { if (typeof __t262_default__ === "function" && __t262_default__.name === "__t262_default__") { try { Object.defineProperty(__t262_default__, "name", { value: "default", configurable: true }); } catch (_) {} } return __t262_default__; } });`
            }
            return `Object.defineProperty(__ns, ${JSON.stringify(k)}, { enumerable: true, configurable: false, get: function() { return ${info.expr}; } });`
        }).join('\n')
        const fnPrefix = (rec.compiled && rec.compiled.hasAwait) ? 'async function()' : 'function()'
        return `(${fnPrefix} { "use strict";\nvar __ns = Object.create(null);\n${getters}\nObject.defineProperty(__ns, Symbol.toStringTag, { value: "Module", writable: false, enumerable: false, configurable: false });\nObject.preventExtensions(__ns);\n${importDecls.join('\n')}\n${body}\nreturn __ns;\n})()`
    }

    function hasSelfImport(linked) {
        if (!linked || !linked.root || !linked.root.compiled) return false
        const root = linked.root
        for (const ref of root.compiled.imports.values()) {
            const dep = root.deps.get(ref.request)
            if (dep === root) return true
            if (dep && ref.name !== null) {
                const res = linked.resolveExport(dep, ref.name)
                if (res && res.rec === root) return true
            }
        }
        return false
    }

    function transformRootSelfImportModule(linked) {
        const root = linked.root
        for (let i = 0; i < linked.order.length; i++) linked.order[i]._idx = i
        // Rewrite self-imports of named bindings into live globalThis getters pointing at __ns
        const selfBindings = []
        for (const [localName, ref] of root.compiled.imports.entries()) {
            const dep = root.deps.get(ref.request)
            if (dep === root && ref.name !== null) {
                selfBindings.push(`Object.defineProperty(globalThis, ${JSON.stringify(localName)}, { get: function() { return __ns[${JSON.stringify(ref.name)}]; }, set: function() { throw new TypeError("Assignment to constant variable."); }, enumerable: false, configurable: true });`)
            }
        }
        let iife = transformSimpleModuleToIIFE(root, linked)
        if (selfBindings.length > 0) {
            iife = iife.replace('Object.preventExtensions(__ns);\n', 'Object.preventExtensions(__ns);\n' + selfBindings.join('\n') + '\n')
        }
        return `var __t262_mods = globalThis.__t262_mods || (globalThis.__t262_mods = []);\n` + iife + ';'
    }

    function buildStaticModulePrelude(linked) {
        if (!linked || linked.order.length <= 1) return ''
        for (let i = 0; i < linked.order.length; i++) linked.order[i]._idx = i
        const lines = ['var __t262_mods = globalThis.__t262_mods = [];']
        for (let i = 0; i < linked.order.length; i++) {
            const rec = linked.order[i]
            if (rec === linked.root) continue
            const iife = transformSimpleModuleToIIFE(rec, linked)
            lines.push(`__t262_mods[${i}] = ${iife};`)
        }
        // Bind root module's static imports onto globalThis as live read-only getters
        const root = linked.root
        for (const [localName, ref] of root.compiled.imports.entries()) {
            const dep = root.deps.get(ref.request)
            if (!dep || dep === root || dep._idx === undefined) continue
            if (ref.name === null) {
                lines.push(`Object.defineProperty(globalThis, ${JSON.stringify(localName)}, { get: function() { return __t262_mods[${dep._idx}]; }, set: function() { throw new TypeError("Assignment to constant variable."); }, enumerable: false, configurable: true });`)
            } else {
                const res = linked.resolveExport(dep, ref.name)
                const targetRec = res && res.rec && res.rec !== root ? res.rec : dep
                const targetName = res && res.name ? res.name : ref.name
                if (targetRec._idx !== undefined) {
                    lines.push(`Object.defineProperty(globalThis, ${JSON.stringify(localName)}, { get: function() { return __t262_mods[${targetRec._idx}][${JSON.stringify(targetName)}]; }, set: function() { throw new TypeError("Assignment to constant variable."); }, enumerable: false, configurable: true });`)
                }
            }
        }
        return lines.join('\n') + '\n'
    }

    function runOne(test) {
        const { attrs, contents, scenario, file } = test
        const testAbsPath = file ? path.resolve(TEST262_DIR, file) : path.join(TEST262_DIR, 'test', 'unknown.js')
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
        let linkedModules = null
        try {
            if (isModule) {
                linkedModules = linkAndValidateModuleGraph(testAbsPath, contents)
                const mod = linkedModules.root.compiled
                words = mod.program
                hasAwait = !!mod.hasAwait
                if (preludeSrc) {
                    preludeSrc += `\nglobalThis.assert = assert; globalThis.Test262Error = Test262Error; if (typeof $DONOTEVALUATE !== 'undefined') globalThis.$DONOTEVALUATE = $DONOTEVALUATE; globalThis.$262 = $262; globalThis.__t262_import = __t262_import;\n`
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
                    const lBytes = enc.encode('__t262_load_mod')
                    const lPtr = exp.vm_io_buf_alloc(h, lBytes.length)
                    new Uint8Array(exp.memory.buffer, lPtr, lBytes.length).set(lBytes)
                    exp.vm_define_host_global(h, lBytes.length, 3)
                    const rBytes = enc.encode('__t262_create_realm')
                    const rPtr = exp.vm_io_buf_alloc(h, rBytes.length)
                    new Uint8Array(exp.memory.buffer, rPtr, rBytes.length).set(rBytes)
                    exp.vm_define_host_global(h, rBytes.length, 4)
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
                    for (let i = 0; i < prog.length; i++) exp.vm_put_extra_word(h, i, prog[i])
                    const lrc = exp.vm_module_load_bytecode(h, rec.vmModId, rec.compiled.bodyOffset, prog.length)
                    if (lrc === 3) {
                        const len = exp.vm_format_error(h)
                        const ptr = exp.vm_io_buf_ptr(h)
                        return { ok: false, phase: 'runtime', error: dec.decode(new Uint8Array(exp.memory.buffer, ptr, len)) }
                    }
                    if (lrc !== 0) {
                        return { ok: false, phase: 'runtime', error: 'vm_module_load_bytecode failed' }
                    }
                    attachProgramSource(h, prog)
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
                for (const rec of newRecs) {
                    const names = [...collectExportedNames(rec)].sort()
                    const nsEntries = []
                    let totalBytes = 0
                    for (const ename of names) {
                        const res = linked.resolveExport(rec, ename)
                        if (!res || res === AMBIGUOUS || !res.rec) continue
                        const eBytes = enc.encode(ename)
                        const tBytes = enc.encode(res.name === null ? '' : res.name)
                        nsEntries.push({ eBytes, tModId: res.rec.vmModId, tBytes })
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
                }
                for (const rec of newRecs) {
                    const eagerDeps = []
                    for (const req of rec.compiled.requests) {
                        if (req.phase === 'defer') continue
                        const dep = rec.deps.get(req)
                        if (dep && dep.vmModId !== undefined) eagerDeps.push(dep.vmModId)
                    }
                    if (typeof exp.vm_module_set_deps === 'function') {
                        const dPtr = exp.vm_io_buf_alloc(h, eagerDeps.length * 4)
                        const dv = new DataView(exp.memory.buffer, dPtr, eagerDeps.length * 4)
                        for (let di = 0; di < eagerDeps.length; di++) dv.setUint32(di * 4, eagerDeps[di], true)
                        exp.vm_module_set_deps(h, rec.vmModId, rec.compiled.hasAwait ? 1 : 0, eagerDeps.length)
                    }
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
                for (let i = 0; i < preludeWords.length; i++) exp.vm_put_word(h, i, preludeWords[i])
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
                        const evalSrc = dec.decode(new Uint8Array(exp.memory.buffer, ptr, len))
                        const cflags = typeof exp.vm_compile_flags === 'function' ? exp.vm_compile_flags(h) : 0
                        try {
                            const [evalWords] = compile(evalSrc, {
                                evalMode: true,
                                runtimeEval: (cflags & 1) !== 0,
                                withStrict: (cflags & 2) !== 0,
                                allowDirectEvalNewTarget: (cflags & 4) !== 0,
                                allowDirectEvalSuperProperty: (cflags & 8) !== 0,
                                inClassInitializer: (cflags & 16) !== 0,
                                hasPrivateName: (name) => {
                                    if (typeof exp.vm_has_private_name !== 'function') return false
                                    const b = enc.encode(name)
                                    new Uint8Array(exp.memory.buffer, exp.vm_io_buf_ptr(h), b.length).set(b)
                                    return exp.vm_has_private_name(h, b.length) !== 0
                                },
                            })
                            for (let i = 0; i < evalWords.length; i++) exp.vm_compile_put_word(h, i, evalWords[i])
                            if (exp.vm_compile_finish(h, evalWords.length) !== 0) {
                                return { ok: false, phase: 'runtime', error: 'prelude vm_compile_finish failed' }
                            }
                        } catch (e) {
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
                        return { ok: false, phase: 'runtime', error: dec.decode(new Uint8Array(exp.memory.buffer, ptr, len)) }
                    }
                    return { ok: false, phase: 'runtime', error: 'prelude failed' }
                }
                if (linkedModules && typeof exp.vm_module_alloc === 'function') {
                    const instErr = instantiateVmModules(linkedModules)
                    if (instErr) return instErr
                    // Compute modules reachable from root via non-deferred edges (eager evaluation set)
                    const eagerSet = new Set()
                    const markEager = (rec) => {
                        if (!rec || eagerSet.has(rec)) return
                        eagerSet.add(rec)
                        for (const req of rec.compiled.requests) {
                            if (req.phase === 'defer') continue
                            markEager(rec.deps.get(req))
                        }
                    }
                    markEager(linkedModules.root)
                    // Evaluate eager dependency modules in post-order before root module.
                    // Per ES262 InnerModuleEvaluation, an async (TLA) module suspends at its first `await`
                    // without blocking sibling dependencies; only drain pending async microtasks before
                    // evaluating a parent module that depends on a pending async module.
                    const pendingAsyncMods = new Set()
                    const runDepLoop = (drainingOnly, curDepRec) => {
                        let dfuel = 0
                        let dCompiles = 0
                        while (true) {
                            const dst = drainingOnly
                                ? exp.vm_drain_microtasks(h, 500_000)
                                : exp.vm_step(h, 500_000)
                            dfuel += 500_000
                            if (dst === 0) return null
                            if (dst === 6) {
                                exp.vm_host_return_f64(h, Date.now())
                                continue
                            }
                            if (dst === 1 && dfuel < 4_000_000) continue
                            if (dst === 2) {
                                const hostId = exp.vm_host_call_id(h)
                                if (hostId === 2 && typeof exp.vm_set_next_eval_script === 'function') {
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
                                        const baseDir = curDepRec && curDepRec.id ? path.dirname(curDepRec.id) : path.dirname(testAbsPath)
                                        const targetAbs = path.resolve(baseDir, spec)
                                        const linked = linkAndValidateModuleGraph(targetAbs, undefined, modRegistry, attrType ? { type: attrType } : undefined)
                                        if (typeof exp.vm_module_alloc === 'function') {
                                            const instErr = instantiateVmModules(linked)
                                            if (instErr) payload = `ERR:${instErr.error}`
                                            else payload = `MOD:${linked.root.vmModId}`
                                        } else {
                                            const code = transformSimpleModuleToIIFE(linked.root)
                                            payload = `${targetAbs}\n${code}`
                                        }
                                    } catch (e) {
                                        payload = `ERR:${e && e.message ? e.message : String(e)}`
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
                            if (dst === 4 && ++dCompiles <= 50) {
                                const len = exp.vm_compile_source(h)
                                const ptr = exp.vm_io_buf_ptr(h)
                                const evalSrc = dec.decode(new Uint8Array(exp.memory.buffer, ptr, len))
                                const cflags = typeof exp.vm_compile_flags === 'function' ? exp.vm_compile_flags(h) : 0
                                try {
                                    const [evalWords] = compile(evalSrc, {
                                        evalMode: true,
                                        runtimeEval: (cflags & 1) !== 0,
                                        withStrict: (cflags & 2) !== 0,
                                        allowDirectEvalNewTarget: (cflags & 4) !== 0,
                                        allowDirectEvalSuperProperty: (cflags & 8) !== 0,
                                        inClassInitializer: (cflags & 16) !== 0,
                                        hasPrivateName: (name) => {
                                            if (typeof exp.vm_has_private_name !== 'function') return false
                                            const b = enc.encode(name)
                                            new Uint8Array(exp.memory.buffer, exp.vm_io_buf_ptr(h), b.length).set(b)
                                            return exp.vm_has_private_name(h, b.length) !== 0
                                        },
                                    })
                                    for (let i = 0; i < evalWords.length; i++) exp.vm_compile_put_word(h, i, evalWords[i])
                                    if (exp.vm_compile_finish(h, evalWords.length) !== 0) {
                                        return { ok: false, phase: 'runtime', error: 'dep vm_compile_finish failed' }
                                    }
                                    attachProgramSource(h, evalWords)
                                } catch (e) {
                                    const msgBytes = enc.encode(String(e?.message || e))
                                    const msgPtr = exp.vm_io_buf_alloc(h, msgBytes.length)
                                    new Uint8Array(exp.memory.buffer, msgPtr, msgBytes.length).set(msgBytes)
                                    exp.vm_compile_fail(h, msgBytes.length)
                                }
                                continue
                            }
                            if (dst === 3) {
                                if (curDepRec && typeof exp.vm_module_mark_finished === 'function') exp.vm_module_mark_finished(h, curDepRec.vmModId, 1)
                                const len = exp.vm_format_error(h)
                                const ptr = exp.vm_io_buf_ptr(h)
                                return { ok: false, phase: 'runtime', error: dec.decode(new Uint8Array(exp.memory.buffer, ptr, len)) }
                            }
                            return { ok: false, phase: 'runtime', error: 'module dep evaluation failed' }
                        }
                    }
                    const drainPendingAsync = () => {
                        if (pendingAsyncMods.size === 0 || typeof exp.vm_drain_microtasks !== 'function') return null
                        const err = runDepLoop(true, null)
                        if (err) return err
                        if (typeof exp.vm_module_mark_finished === 'function') {
                            for (const m of pendingAsyncMods) exp.vm_module_mark_finished(h, m.vmModId, 0)
                        }
                        pendingAsyncMods.clear()
                        return null
                    }
                    const dependsOnPendingAsync = (rec, seen = new Set()) => {
                        if (!rec || seen.has(rec)) return false
                        seen.add(rec)
                        for (const req of rec.compiled.requests) {
                            if (req.phase === 'defer') continue
                            const dep = rec.deps.get(req)
                            if (!dep) continue
                            if (pendingAsyncMods.has(dep) || dependsOnPendingAsync(dep, seen)) return true
                        }
                        return false
                    }
                    for (let mi = 0; mi < linkedModules.order.length - 1; mi++) {
                        const depRec = linkedModules.order[mi]
                        if (!eagerSet.has(depRec)) continue
                        if (pendingAsyncMods.size > 0 && dependsOnPendingAsync(depRec)) {
                            const err = drainPendingAsync()
                            if (err) return err
                        }
                        if (exp.vm_module_start_evaluate(h, depRec.vmModId) !== 0) {
                            return { ok: false, phase: 'runtime', error: 'vm_module_start_evaluate dep failed' }
                        }
                        const err = runDepLoop(false, depRec)
                        if (err) return err
                        const depHasAwait = !!(depRec.compiled && depRec.compiled.hasAwait)
                        if (depHasAwait) {
                            pendingAsyncMods.add(depRec)
                        } else if (typeof exp.vm_module_mark_finished === 'function') {
                            exp.vm_module_mark_finished(h, depRec.vmModId, 0)
                        }
                    }
                    if (pendingAsyncMods.size > 0) {
                        const err = drainPendingAsync()
                        if (err) return err
                    }
                    // Prepare root module for main execution loop below
                    const rootRec = linkedModules.root
                    if (exp.vm_module_start_evaluate(h, rootRec.vmModId) !== 0) {
                        return { ok: false, phase: 'runtime', error: 'vm_module_start_evaluate root failed' }
                    }
                } else {
                    for (let i = 0; i < words.length; i++) exp.vm_put_extra_word(h, i, words[i])
                    if (exp.vm_prepare_extra(h, words.length) !== 0) {
                        return { ok: false, phase: 'runtime', error: 'vm_prepare_extra failed' }
                    }
                    attachProgramSource(h, words)
                }
            } else {
                for (let i = 0; i < words.length; i++) exp.vm_put_word(h, i, words[i])
                if (exp.vm_prepare(h, words.length) !== 0) {
                    return { ok: false, phase: 'runtime', error: 'vm_prepare failed' }
                }
                attachProgramSource(h, words)
            }
            let compileCount = 0
            let totalFuel = 0
            const maxFuel = 20_000_000
            let asyncDoneCalled = false
            let asyncFailed = false
            let asyncErrorMsg = 'AsyncTestFailure'
            let draining = false
            while (true) {
                const st = draining
                    ? exp.vm_drain_microtasks(h, 500_000)
                    : exp.vm_step(h, 500_000)
                totalFuel += 500_000
                if (st === 6) {
                    exp.vm_host_return_f64(h, Date.now())
                    continue
                }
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
                            const linked = linkAndValidateModuleGraph(targetAbs, undefined, modRegistry, attrType ? { type: attrType } : undefined)
                            if (typeof exp.vm_module_alloc === 'function') {
                                const instErr = instantiateVmModules(linked)
                                if (instErr) payload = `ERR:${instErr.error}`
                                else payload = `MOD:${linked.root.vmModId}`
                            } else {
                                const code = transformSimpleModuleToIIFE(linked.root)
                                payload = `${targetAbs}\n${code}`
                            }
                        } catch (e) {
                            payload = `ERR:${e && e.message ? e.message : String(e)}`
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
                    if (++compileCount > 500) return { ok: false, phase: 'runtime', error: 'CompileLoopLimit' }
                    const len = exp.vm_compile_source(h)
                    const ptr = exp.vm_io_buf_ptr(h)
                    const evalSrc = dec.decode(new Uint8Array(exp.memory.buffer, ptr, len))
                    const cflags = typeof exp.vm_compile_flags === 'function' ? exp.vm_compile_flags(h) : 0
                    try {
                        const [evalWords] = compile(evalSrc, {
                            evalMode: true,
                            runtimeEval: (cflags & 1) !== 0,
                            withStrict: (cflags & 2) !== 0,
                            allowDirectEvalNewTarget: (cflags & 4) !== 0,
                            allowDirectEvalSuperProperty: (cflags & 8) !== 0,
                            inClassInitializer: (cflags & 16) !== 0,
                            hasPrivateName: (name) => {
                                if (typeof exp.vm_has_private_name !== 'function') return false
                                const b = enc.encode(name)
                                new Uint8Array(exp.memory.buffer, exp.vm_io_buf_ptr(h), b.length).set(b)
                                return exp.vm_has_private_name(h, b.length) !== 0
                            },
                        })
                        for (let i = 0; i < evalWords.length; i++) exp.vm_compile_put_word(h, i, evalWords[i])
                        if (exp.vm_compile_finish(h, evalWords.length) !== 0) {
                            return { ok: false, phase: 'runtime', error: 'vm_compile_finish failed' }
                        }
                        attachProgramSource(h, evalWords)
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
