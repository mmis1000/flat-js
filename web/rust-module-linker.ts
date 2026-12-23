import { compileModule, type CompiledModule } from '../src/modules'
import { entryName, resolveFile, type SourceFile } from './module-project'

interface LinkedMod {
    id: string
    code: string
    compiled: CompiledModule
    idx: number
    deps: Map<string, LinkedMod>
}

interface ExportTarget {
    mod: LinkedMod
    name: string | null
}

const AMBIGUOUS = Symbol('AMBIGUOUS')

/**
 * Resolve & link a multi-file ES module project into a single executable strict script
 * with live namespace bindings on `globalThis.__rustMods`, so multi-file snippets
 * (such as `arenaExample()`) run identically inside the Rust WASM VM.
 */
export interface BundledLineOrigin {
    file: string
    line: number
}

export interface BundledModuleResult {
    code: string
    lineMap: Array<BundledLineOrigin | null>
    moduleImports: Record<string, Record<string, string>>
}

export function bundleModulesForRustVm(files: SourceFile[], entryId = entryName): string {
    return bundleModulesForRustVmWithMap(files, entryId).code
}

export function bundleModulesForRustVmWithMap(files: SourceFile[], entryId = entryName): BundledModuleResult {
    const byName = new Map<string, SourceFile>()
    for (const f of files) byName.set(f.name, f)

    const loaded = new Map<string, LinkedMod>()
    const order: LinkedMod[] = []

    const loadMod = (id: string): LinkedMod => {
        const existing = loaded.get(id)
        if (existing) return existing
        const file = byName.get(id)
        if (!file) throw new Error(`Missing file ${id}`)
        const compiled = compileModule(file.code, { range: true })
        if (compiled.hasAwait) {
            throw new Error(`${id} — Use an async function for await in the step debugger`)
        }
        if (compiled.requests.some(r => r.phase !== 'evaluation')) {
            throw new Error(`${id} — Use static evaluation imports in the step debugger`)
        }
        const mod: LinkedMod = { id, code: file.code, compiled, idx: -1, deps: new Map() }
        loaded.set(id, mod)
        for (const req of compiled.requests) {
            const depId = resolveFile(req.specifier, id)
            if (!byName.has(depId)) throw new Error(`${id} cannot import ${req.specifier}`)
            mod.deps.set(req.specifier, loadMod(depId))
        }
        mod.idx = order.length
        order.push(mod)
        return mod
    }

    const entry = loadMod(entryId)

    const resolveExport = (mod: LinkedMod, name: string, seen = new Map<LinkedMod, Set<string>>()): ExportTarget | typeof AMBIGUOUS | undefined => {
        let names = seen.get(mod)
        if (!names) {
            names = new Set()
            seen.set(mod, names)
        }
        if (names.has(name)) return undefined
        names.add(name)

        const direct = mod.compiled.exports.get(name)
        if (direct !== undefined) {
            if (typeof direct === 'string') {
                const ref = mod.compiled.imports.get(direct)
                if (!ref) return { mod, name: direct }
                const dep = mod.deps.get(ref.request.specifier)!
                return ref.name === null ? { mod: dep, name: null } : resolveExport(dep, ref.name, seen)
            }
            const dep = mod.deps.get(direct.request.specifier)!
            return direct.name === null ? { mod: dep, name: null } : resolveExport(dep, direct.name, seen)
        }
        if (name === 'default') return undefined

        let found: ExportTarget | undefined
        for (const req of mod.compiled.stars) {
            const dep = mod.deps.get(req.specifier)!
            const res = resolveExport(dep, name, seen)
            if (res === AMBIGUOUS) return AMBIGUOUS
            if (!res) continue
            if (found && (res.mod !== found.mod || res.name !== found.name)) return AMBIGUOUS
            found = res
        }
        return found
    }

    // Validate all imports and re-exports up front
    for (const mod of order) {
        for (const val of mod.compiled.exports.values()) {
            if (typeof val !== 'string' && val.name !== null) {
                const dep = mod.deps.get(val.request.specifier)!
                const res = resolveExport(dep, val.name)
                if (!res || res === AMBIGUOUS) {
                    throw new SyntaxError(`${mod.id} — Unresolved or ambiguous export: ${val.name}`)
                }
            }
        }
        for (const ref of mod.compiled.imports.values()) {
            if (ref.name !== null) {
                const dep = mod.deps.get(ref.request.specifier)!
                const res = resolveExport(dep, ref.name)
                if (!res || res === AMBIGUOUS) {
                    throw new SyntaxError(`${mod.id} — Unresolved or ambiguous import: ${ref.name}`)
                }
            }
        }
    }

    const lines: string[] = [
        `const __rustMods = globalThis.__rustMods = new Array(${order.length});`,
        ...order.map(m => `__rustMods[${m.idx}] = Object.create(null);`),
    ]
    const lineMap: Array<BundledLineOrigin | null> = lines.map(() => null)
    const moduleImports: Record<string, Record<string, string>> = {}

    for (const mod of order) {
        const replacements = new Map<string, string>()
        for (const [localName, ref] of mod.compiled.imports.entries()) {
            const dep = mod.deps.get(ref.request.specifier)!
            if (ref.name === null) {
                replacements.set(localName, `__rustMods[${dep.idx}]`)
            } else {
                const target = resolveExport(dep, ref.name)
                if (target && target !== AMBIGUOUS && target.name !== null) {
                    replacements.set(localName, `__rustMods[${target.mod.idx}][${JSON.stringify(target.name)}]`)
                }
            }
        }

        if (replacements.size > 0) {
            const importMap: Record<string, string> = {}
            for (const [k, v] of replacements.entries()) importMap[k] = v
            moduleImports[mod.id] = importMap
        }
        const stripped = stripModuleSyntax(mod.code)
        const rewritten = rewriteImportedIdentifiers(stripped, replacements)
        const getters: string[] = []
        for (const [exportName, val] of mod.compiled.exports.entries()) {
            if (typeof val === 'string') {
                const localExpr = replacements.get(val) ?? val
                getters.push(
                    `Object.defineProperty(__rustMods[${mod.idx}], ${JSON.stringify(exportName)}, { enumerable: true, get: () => ${localExpr} });`
                )
            } else if (val.name === null) {
                const dep = mod.deps.get(val.request.specifier)!
                getters.push(
                    `Object.defineProperty(__rustMods[${mod.idx}], ${JSON.stringify(exportName)}, { enumerable: true, get: () => __rustMods[${dep.idx}] });`
                )
            } else {
                const dep = mod.deps.get(val.request.specifier)!
                const target = resolveExport(dep, val.name)
                if (target && target !== AMBIGUOUS && target.name !== null) {
                    getters.push(
                        `Object.defineProperty(__rustMods[${mod.idx}], ${JSON.stringify(exportName)}, { enumerable: true, get: () => __rustMods[${target.mod.idx}][${JSON.stringify(target.name)}] });`
                    )
                }
            }
        }

        const headerLines = [
            `// --- ${mod.id} ---`,
            '(() => {',
            '"use strict";',
            ...getters,
        ]
        for (const hl of headerLines) {
            lines.push(hl)
            lineMap.push(null)
        }
        const bodyLines = rewritten.split('\n')
        for (let li = 0; li < bodyLines.length; li++) {
            lines.push(bodyLines[li])
            lineMap.push({ file: mod.id, line: li })
        }
        lines.push('})();')
        lineMap.push(null)
    }

    // Ensure entry runs last (order is already post-order topological with entry last)
    void entry
    return { code: lines.join('\n'), lineMap, moduleImports }
}

function stripModuleSyntax(code: string): string {
    const blankLines = (m: string) => m.replace(/[^\n]/g, '')
    return code
        .replace(/^\s*import\s+[\s\S]*?\s+from\s+['"][^'"]+['"]\s*;?/gm, blankLines)
        .replace(/^\s*import\s+['"][^'"]+['"]\s*;?/gm, blankLines)
        .replace(/^\s*export\s+(?=(?:async\s+)?function\b|class\b|const\b|let\b|var\b)/gm, '')
        .replace(/^\s*export\s*\{[^}]*\}\s*(?:from\s+['"][^'"]+['"])?\s*;?/gm, blankLines)
}

/**
 * Rewrite bare identifier references for imported bindings into live namespace reads,
 * skipping comments, strings, template literals (outside `${}`), and `.prop` accesses.
 * Shorthand object properties `{ x }` become `{ x: <expr> }`.
 */
export function rewriteImportedIdentifiers(code: string, replacements: Map<string, string>): string {
    if (replacements.size === 0) return code
    let out = ''
    let i = 0
    const len = code.length

    while (i < len) {
        const ch = code[i]
        const next = code[i + 1]

        // Line comment
        if (ch === '/' && next === '/') {
            const end = code.indexOf('\n', i)
            if (end === -1) { out += code.slice(i); break }
            out += code.slice(i, end + 1)
            i = end + 1
            continue
        }
        // Block comment
        if (ch === '/' && next === '*') {
            const end = code.indexOf('*/', i + 2)
            if (end === -1) { out += code.slice(i); break }
            out += code.slice(i, end + 2)
            i = end + 2
            continue
        }
        // Single/double string
        if (ch === "'" || ch === '"') {
            const quote = ch
            let j = i + 1
            while (j < len) {
                if (code[j] === '\\') { j += 2; continue }
                if (code[j] === quote) { j++; break }
                j++
            }
            out += code.slice(i, j)
            i = j
            continue
        }
        // Template literal (simple skip without nested expr rewriting)
        if (ch === '`') {
            let j = i + 1
            while (j < len) {
                if (code[j] === '\\') { j += 2; continue }
                if (code[j] === '`') { j++; break }
                j++
            }
            out += code.slice(i, j)
            i = j
            continue
        }
        // Identifier
        if (/[A-Za-z_$]/.test(ch)) {
            let j = i + 1
            while (j < len && /[A-Za-z0-9_$]/.test(code[j])) j++
            const word = code.slice(i, j)
            const rep = replacements.get(word)
            if (rep !== undefined) {
                // Skip member access `.word` or `?.word`
                let k = i - 1
                while (k >= 0 && /\s/.test(code[k])) k--
                const isProp = k >= 0 && code[k] === '.'
                if (!isProp) {
                    // Check for shorthand object literal property `{ turns }` / `{ a, turns }`
                    let m = j
                    while (m < len && /\s/.test(code[m])) m++
                    const prev = k >= 0 ? code[k] : ''
                    const after = m < len ? code[m] : ''
                    const looksShorthand = (prev === '{' || prev === ',') && (after === '}' || after === ',')
                    if (looksShorthand) {
                        out += `${word}: ${rep}`
                    } else {
                        out += rep
                    }
                    i = j
                    continue
                }
            }
            out += word
            i = j
            continue
        }
        out += ch
        i++
    }
    return out
}
