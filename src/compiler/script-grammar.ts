import * as acorn from 'acorn'
import * as ts from 'typescript'

export function parseScriptGrammar(source: string, strict: boolean) {
    const prefix = strict ? '"use strict";\n' : ''
    let tree: acorn.Program
    try {
        tree = acorn.parse(prefix + source, { ecmaVersion: 'latest' })
    } catch {
        return
    }
    return { prefix, tree }
}

/** Turns the HTML-like comments of Annex B.1.1 into line comments without moving any code. */
export function replaceHtmlComments(source: string): string {
    if (!/<!--|-->/.test(source)) return source
    const starts = new Set<number>()
    try {
        acorn.parse(source, {
            ecmaVersion: 'latest',
            allowReturnOutsideFunction: true,
            allowSuperOutsideMethod: true,
            checkPrivateFields: false,
            onComment: (block, _text, start) => {
                if (!block && source[start] !== '/' && source[start] !== '#') starts.add(start)
            },
        })
    } catch {
        // The compiler reports the error. Comments before it still count.
    }
    if (!starts.size) return source
    return source.replace(/<!--|-->/g, (text, start) => starts.has(start) ? '//'.padEnd(text.length) : text)
}

// Only retry a rejected script after the JS parser has validated the entire
// input. Keep TypeScript's tree shape for codegen and restore source positions.
export function recoverScriptGrammar(source: string, strict: boolean): ts.SourceFile | undefined {
    const parsed = parseScriptGrammar(source, strict)
    if (!parsed) return
    const { prefix, tree } = parsed
    const names = new Map<number, string>()
    const groups = new Map<number, string>()
    const input = source.split('')
    function visit(node: acorn.Node, loopHead = false) {
        const start = node.start - prefix.length
        const end = node.end - prefix.length
        if (node.type === 'Identifier' || node.type === 'PrivateIdentifier') {
            const { name } = node as acorn.Identifier
            const ambiguous = name === 'let' || name === 'await' || (name === 'async' && source[start] === '\\')
            if (ambiguous || [...name].some((char, i) => !(i ? ts.isIdentifierPart : ts.isIdentifierStart)(
                char.codePointAt(0)!, ts.ScriptTarget.ESNext))) {
                const priv = node.type === 'PrivateIdentifier'
                names.set(start, priv ? '#' + name : name)
                input.fill('$', priv ? start + 1 : start, end)
            }
        }
        if (loopHead && node.type === 'BinaryExpression' && (node as acorn.BinaryExpression).operator === 'in') {
            groups.set(start, '(' + (groups.get(start) ?? ''))
            groups.set(end, (groups.get(end) ?? '') + ')')
        }
        for (const [key, value] of Object.entries(node)) {
            const head = loopHead || ((node.type === 'ForOfStatement' || node.type === 'ForInStatement') && key === 'left')
            if (Array.isArray(value)) {
                for (const item of value) if (item?.type) visit(item, head)
            } else if (value?.type) visit(value, head)
        }
    }
    visit(tree)
    if (!names.size && !groups.size) return

    const offsets: number[] = []
    let text = ''
    for (let i = 0; i <= input.length; i++) {
        for (const char of groups.get(i) ?? '') {
            offsets.push(i)
            text += char
        }
        offsets.push(i)
        text += input[i] ?? ''
    }
    const file = ts.createSourceFile('output.ts', text, ts.ScriptTarget.ESNext, true, ts.ScriptKind.TS)
    if ((file as ts.SourceFile & { parseDiagnostics: ts.Diagnostic[] }).parseDiagnostics.length) return
    function restore(node: ts.Node) {
        if (ts.isIdentifier(node) || ts.isPrivateIdentifier(node)) {
            const name = names.get(offsets[node.getStart(file)])
            if (name) Object.assign(node, { escapedText: ts.escapeLeadingUnderscores(name) })
        }
        node.forEachChild(restore, nodes => {
            nodes.forEach(restore)
            ts.setTextRange(nodes, { pos: offsets[nodes.pos], end: offsets[nodes.end] })
        })
        ts.setTextRange(node, { pos: offsets[node.pos], end: offsets[node.end] })
    }
    restore(file)
    file.text = source
    return file
}
