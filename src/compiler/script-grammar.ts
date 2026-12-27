import * as acorn from 'acorn'
import * as ts from 'typescript'
import { parseGoal, type GrammarOptions } from './grammar'

/** What TypeScript reports about valid programs even though it parses them correctly */
const harmlessDiagnostics = new Set([
    1121, 1487, 1488, 1489, // Octal and similar literals and escapes, which sloppy code has
    18030, // `a?.#b`
])

function checkTree(file: ts.SourceFile): ts.SourceFile {
    const { parseDiagnostics } = file as ts.SourceFile & { parseDiagnostics: ts.DiagnosticWithLocation[] }
    const problem = parseDiagnostics.find(diagnostic => !harmlessDiagnostics.has(diagnostic.code))
    if (problem) {
        const { line, character } = file.getLineAndCharacterOfPosition(problem.start)
        throw new SyntaxError(`at ${line + 1}, ${character + 1} TS${problem.code} ${ts.flattenDiagnosticMessageText(problem.messageText, ' ')}`)
    }
    return file
}

/** Validates a script and turns its HTML-like comments (Annex B.1.1) into line comments without moving any code. */
export function parseScript(source: string, goal: GrammarOptions): { source: string, tree: acorn.Program } {
    const starts = new Set<number>()
    const tree = parseGoal(source, goal, {
        onComment: (block, _text, start) => {
            if (!block && source[start] !== '/' && source[start] !== '#') starts.add(start)
        },
    })
    if (!starts.size) return { source, tree }
    return { source: source.replace(/<!--|-->/g, (text, start) => starts.has(start) ? '//'.padEnd(text.length) : text), tree }
}

/**
 * CreateDynamicFunction: the parameters and the body of `(function anonymous(…\n) {\n…\n})` both have to be valid
 * without the other.
 */
export function checkDynamicFunction(source: string, bodyStart: number) {
    const [middle, end] = ['\n) {\n', '\n})']
    const start = source.slice(0, source.indexOf('(', 1) + 1)
    const parameters = source.slice(start.length, bodyStart - middle.length)
    const body = source.slice(bodyStart, -end.length)
    for (const text of [start + parameters + middle + end, start + middle + body + end]) {
        const [statement, ...rest] = parseGoal(text).body
        const value = statement?.type === 'ExpressionStatement' ? statement.expression : undefined
        if (rest.length || value?.type !== 'FunctionExpression' || value.start !== 1 || value.end !== text.length - 1) {
            throw new SyntaxError('Unexpected end of the parameters or body of a function')
        }
    }
}

/**
 * Creates the TypeScript tree of a valid script. TypeScript misreads some names in sloppy code, such as `let` at the
 * end of a line, and an `in` in the head of a loop. It gets other names and parentheses there, which this then undoes.
 */
export function createScriptTree(source: string, tree: acorn.Program): ts.SourceFile {
    const names = new Map<number, string>()
    const groups = new Map<number, string>()
    const input = source.split('')
    function visit(node: acorn.Node, loopHead = false) {
        const start = node.start
        const end = node.end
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
    if (!names.size && !groups.size) {
        return checkTree(ts.createSourceFile('output.ts', source, ts.ScriptTarget.ESNext, true, ts.ScriptKind.TS))
    }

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
    checkTree(file)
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
