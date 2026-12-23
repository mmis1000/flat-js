import * as ts from 'typescript'
import * as acorn from 'acorn'
import importPhases from 'acorn-import-phases'
import { compile, type DebugInfo } from './compile'
import { getProgramFunctionSpans, setProgramFunctionSpans, setProgramSource } from './shared'

const parser = acorn.Parser.extend(importPhases({ source: true, defer: true }))

// Acorn handles imports and exports. Preserve offsets while leaving decorator
// expressions and auto-accessor names to the class compiler.
function parseGoal(source: string, options: acorn.Options) {
    try {
        return parser.parse(source, options)
    } catch (error) {
        if (!source.includes('@') && !source.includes('accessor')) throw error
        const file = ts.createSourceFile('goal.ts', source, ts.ScriptTarget.ESNext, true)
        const input = source.split('')
        let changed = false
        const visit = (node: ts.Node) => {
            if (ts.isDecorator(node) || node.kind === ts.SyntaxKind.AccessorKeyword) {
                for (let i = node.getStart(file); i < node.end; i++) {
                    if (input[i] !== '\n' && input[i] !== '\r') input[i] = ' '
                }
                changed = true
            } else node.forEachChild(visit)
        }
        visit(file)
        if (!changed) throw error
        return parser.parse(input.join(''), options)
    }
}

export function validateScript(source: string) {
    parseGoal(source, { ecmaVersion: 'latest', sourceType: 'script' })
}
export type ModuleRequest = {
    specifier: string
    attributes: Readonly<Record<string, string>>
    phase: 'evaluation' | 'source' | 'defer'
}
export type ModuleReference = {
    request: ModuleRequest
    /** null denotes the namespace, distinct from an export named '*'. */
    name: string | null
}
export type CompiledModule = {
    source: string
    program: number[]
    debugInfo?: DebugInfo
    bodyOffset: number
    requests: ModuleRequest[]
    imports: Map<string, ModuleReference>
    exports: Map<string, string | ModuleReference>
    stars: ModuleRequest[]
    hasAwait: boolean
}

function nameOf(node: acorn.Identifier | acorn.Literal) {
    return node.type === 'Identifier' ? node.name : String(node.value)
}

function boundNames(pattern: acorn.Pattern): string[] {
    switch (pattern.type) {
        case 'Identifier': return [pattern.name]
        case 'ArrayPattern': return pattern.elements.flatMap(item => item ? boundNames(item) : [])
        case 'ObjectPattern': return pattern.properties.flatMap(item =>
            boundNames(item.type === 'RestElement' ? item.argument : item.value as acorn.Pattern))
        case 'RestElement': return boundNames(pattern.argument)
        case 'AssignmentPattern': return boundNames(pattern.left)
        default: throw new SyntaxError('Invalid module binding')
    }
}

// Parse the Module goal before separating linking declarations from executable JS.
// The VM still compiles all initializers, functions and statements itself.
export function compileModule(source: string, debug: { range?: boolean } = {}): CompiledModule {
    const options = { ecmaVersion: 'latest', sourceType: 'module' } as const
    // In "import source from from 'x'", the first from is the local binding.
    // Disambiguate it from a default import named source before phase parsing.
    const phaseStarts = new Set<number>()
    let input = source
    if (source.includes('source') && source.includes('from')) {
        const tokens = [...acorn.tokenizer(source, options)].map(token => ({ ...token, value: source.slice(token.start, token.end) }))
        for (const [i, token] of tokens.entries()) {
            if (token.type.label !== 'import' || tokens[i + 1]?.value !== 'source'
                || tokens[i + 2]?.value !== 'from' || tokens[i + 3]?.value !== 'from'
                || tokens[i + 4]?.type.label !== 'string') continue
            phaseStarts.add(token.start)
            input = input.slice(0, tokens[i + 1].start) + '      ' + input.slice(tokens[i + 1].end)
        }
    }
    const ast = parseGoal(input, options)
    const requests: ModuleRequest[] = []
    const imports = new Map<string, ModuleReference>()
    const exports = new Map<string, string | ModuleReference>()
    const stars: ModuleRequest[] = []
    const requestFor = (node: acorn.ImportDeclaration | acorn.ExportAllDeclaration | acorn.ExportNamedDeclaration) => {
        const attributes = Object.create(null)
        for (const entry of node.attributes ?? []) attributes[nameOf(entry.key)] = entry.value.value
        const phase = phaseStarts.has(node.start) ? 'source' : (node as { phase?: ModuleRequest['phase'] }).phase ?? 'evaluation'
        const request: ModuleRequest = { specifier: String(node.source!.value), attributes, phase }
        requests.push(request)
        return request
    }
    let anonymousDefault: string | undefined
    const edits: { start: number, end: number, text: string }[] = []
    const replace = (start: number, end: number, text: string) => {
        edits.push({ start, end, text })
    }
    const replaceExport = (node: acorn.ExportNamedDeclaration | acorn.ExportDefaultDeclaration, decl: acorn.Node) => {
        if (decl.type !== 'ClassDeclaration') return replace(node.start, decl.start, ';')
        const tokens = acorn.tokenizer(source.slice(node.start), { ecmaVersion: 'latest' })
        let token = tokens.getToken()
        if (node.type === 'ExportDefaultDeclaration') token = tokens.getToken()
        replace(node.start, node.start + token.end, '')
    }
    for (const node of ast.body) {
        switch (node.type) {
            case 'ImportDeclaration': {
                const request = requestFor(node)
                for (const item of node.specifiers) {
                    const name = item.type === 'ImportSpecifier' ? nameOf(item.imported)
                        : item.type === 'ImportDefaultSpecifier' ? 'default' : null
                    imports.set(item.local.name, { request, name })
                }
                replace(node.start, node.end, ';')
                break
            }
            case 'ExportAllDeclaration': {
                const request = requestFor(node)
                if (node.exported) exports.set(nameOf(node.exported), { request, name: null })
                else stars.push(request)
                replace(node.start, node.end, ';')
                break
            }
            case 'ExportNamedDeclaration': {
                const decl = node.declaration
                if (decl) {
                    const names = decl.type === 'VariableDeclaration'
                        ? decl.declarations.flatMap(item => boundNames(item.id))
                        : [decl.id.name]
                    for (const name of names) exports.set(name, name)
                    replaceExport(node, decl)
                } else {
                    const request = node.source ? requestFor(node) : null
                    for (const spec of node.specifiers) {
                        const name = nameOf(spec.local)
                        exports.set(nameOf(spec.exported), request ? { request, name } : name)
                    }
                    replace(node.start, node.end, ';')
                }
                break
            }
            case 'ExportDefaultDeclaration': {
                const decl = node.declaration
                if ((decl.type === 'FunctionDeclaration' || decl.type === 'ClassDeclaration') && decl.id) {
                    exports.set('default', decl.id.name)
                    replaceExport(node, decl)
                    break
                }
                let local = '__flatDefault'
                while (source.includes(local)) local += '_'
                exports.set('default', local)
                if (decl.type === 'FunctionDeclaration') {
                    // Anonymous default functions are initialized during linking.
                    anonymousDefault = local
                    const tokens = acorn.tokenizer(source.slice(decl.start), { ecmaVersion: 'latest' })
                    let token = tokens.getToken()
                    while (token.type.label !== '(') token = tokens.getToken()
                    replaceExport(node, decl)
                    const offset = decl.start + token.start
                    replace(offset, offset, ' ' + local)
                } else {
                    const tokens = acorn.tokenizer(source.slice(node.start), { ecmaVersion: 'latest' })
                    tokens.getToken()
                    replace(node.start, node.start + tokens.getToken().end, ';const ' + local + ' =')
                    if (decl.type === 'ClassDeclaration') replace(decl.end, decl.end, ';')
                    if (decl.type === 'ClassDeclaration' || decl.type === 'ArrowFunctionExpression'
                        || ((decl.type === 'FunctionExpression' || decl.type === 'ClassExpression') && !decl.id)) {
                        anonymousDefault = local
                    }
                }
                break
            }
        }
    }
    // Disambiguate valid Module expressions for TypeScript's initial Script pass.
    const group = (node: acorn.Node) => {
        replace(node.start, node.start, '(')
        replace(node.end, node.end, ')')
    }
    let hasAwait = false
    const visit = (node: acorn.Node, topLevel: boolean) => {
        if (node.type === 'FunctionExpression' || node.type === 'FunctionDeclaration' || node.type === 'ArrowFunctionExpression') topLevel = false
        if (topLevel && node.type === 'VariableDeclaration' && (node as acorn.VariableDeclaration).kind === 'await using') hasAwait = true
        if (topLevel && (node.type === 'AwaitExpression' || (node.type === 'ForOfStatement' && (node as acorn.ForOfStatement).await))) hasAwait = true
        if (node.type === 'AwaitExpression') {
            const arg = (node as acorn.AwaitExpression).argument
            if (arg.type === 'ObjectExpression') group(arg)
        }
        if (node.type === 'NewExpression') {
            const callee = (node as acorn.NewExpression).callee
            if (callee.type === 'MetaProperty' && callee.meta.name === 'import') group(callee)
        }
        for (const value of Object.values(node)) {
            if (Array.isArray(value)) {
                for (const child of value) if (child?.type) visit(child, topLevel)
            } else if (value?.type) visit(value, topLevel)
        }
    }
    visit(ast, true)
    // Linking syntax is blanked out below. Keep the inserted characters
    // separate so debugger columns can be mapped back to the original file.
    const inserted: { at: number, size: number }[] = []
    let body = ''
    let cursor = 0
    for (const { start, end, text } of edits.sort((a, b) => a.start - b.start || a.end - b.end)) {
        if (text) inserted.push({ at: body.length + start - cursor, size: text.length })
        body += source.slice(cursor, start) + text + source.slice(start, end).replace(/[^\r\n]/g, ' ')
        cursor = end
    }
    body += source.slice(cursor)
    const [program, info] = compile(body, { moduleBody: true, anonymousDefault, range: debug.range })
    if (inserted.length) {
        if (debug.range) {
            const starts = [0]
            for (let i = 0; i < body.length; i++) if (body[i] === '\n') starts.push(i + 1)
            const column = (row: number, col: number) => {
                const start = starts[row]
                let result = col
                for (const { at, size } of inserted) {
                    if (at >= start + col) break
                    if (at >= start) result -= Math.min(size, start + col - at)
                }
                return result
            }
            info.sourceMap = info.sourceMap.map(([r, c, endRow, endCol]) =>
                [r, column(r, c), endRow, column(endRow, endCol)])
        }
        const rawSpans = getProgramFunctionSpans(program)
        if (rawSpans && rawSpans.length > 0) {
            const mapOffset = (pos: number) => {
                let result = pos
                for (const { at, size } of inserted) {
                    if (at >= pos) break
                    result -= Math.min(size, pos - at)
                }
                return result
            }
            const mapped = new Int32Array(rawSpans.length)
            for (let i = 0; i < rawSpans.length; i += 3) {
                mapped[i] = rawSpans[i]
                mapped[i + 1] = mapOffset(rawSpans[i + 1])
                mapped[i + 2] = mapOffset(rawSpans[i + 2])
            }
            setProgramFunctionSpans(program, mapped)
        }
    }
    setProgramSource(program, source)
    return { source, program, ...(debug.range ? { debugInfo: info } : {}), bodyOffset: info.moduleBodyOffset!, requests, imports, exports, stars, hasAwait }
}
