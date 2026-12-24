// Finds code in the JS built-ins that user code could interfere with. The built-ins share their realm with
// the program, so after boot they must not read globals (`Math.min`) or call methods through a prototype
// (`str.indexOf(x)`): both can be replaced. Capture the function at boot and use `rApply` instead.
// Where the spec itself does the lookup (`Invoke`, `GetMethod`), end the line with `// observable`.
const ts = require('typescript')

const CONSTANTS = new Set(['undefined', 'NaN', 'Infinity', 'arguments', '__vm__'])

function checkBuiltins(fileName, source) {
    const file = ts.createSourceFile(fileName, source, ts.ScriptTarget.ESNext, true)
    const lines = source.split(/\r?\n/)
    const problems = []

    const declared = new Set()
    // Declarations of null-prototype tables, whose members can't be replaced
    const tables = new Map()
    const isNullProtoLiteral = (n) => n && ts.isObjectLiteralExpression(n) && n.properties.some((p) =>
        ts.isPropertyAssignment(p) && p.name.getText() === '__proto__' && p.initializer.kind === ts.SyntaxKind.NullKeyword)
    const declare = (name) => {
        if (ts.isIdentifier(name)) declared.add(name.text)
        else for (const el of name.elements) if (el.name) declare(el.name)
    }
    const scopeOf = (n) => {
        let p = n.parent
        while (!ts.isBlock(p) && !ts.isFunctionLike(p) && !ts.isSourceFile(p) && !ts.isIterationStatement(p, false)) p = p.parent
        return p
    }
    const declOf = (id) => {
        const decls = tables.get(id.text) || []
        for (let p = id.parent; p; p = p.parent) {
            const d = decls.find((d) => d.scope === p)
            if (d) return d
        }
    }
    const isTable = (id) => id.text === '__vm__' || !!declOf(id)?.safe
    // An array whose elements don't exist yet: writing one runs a setter of Array.prototype or Object.prototype
    const isUnfilledArray = (n) => n && (ts.isArrayLiteralExpression(n) && n.elements.length === 0 ||
        (ts.isNewExpression(n) || ts.isCallExpression(n)) && /^(ArrayCtor|arrayCreate)$/.test(n.expression.getText()))
    const collect = (n) => {
        if ((ts.isVariableDeclaration(n) || ts.isParameter(n)) && n.name) {
            declare(n.name)
            const name = n.name.getText()
            if (!tables.has(name)) tables.set(name, [])
            tables.get(name).push({ scope: scopeOf(n), init: n.initializer, safe: isNullProtoLiteral(n.initializer) || !!n.initializer && /^__vm__\b/.test(n.initializer.getText()) })
        } else if ((ts.isFunctionLike(n) || ts.isClassLike(n)) && n.name && ts.isIdentifier(n.name)) {
            if (!ts.isMethodDeclaration(n) && !ts.isAccessor(n)) declared.add(n.name.text)
        }
        ts.forEachChild(n, collect)
    }
    collect(file)

    const report = (node, kind) => {
        const { line } = file.getLineAndCharacterOfPosition(node.getStart())
        const end = file.getLineAndCharacterOfPosition(node.getEnd()).line
        if ([line, end].some((l) => /\/\/ observable\b/.test(lines[l]))) return
        problems.push({ line: line + 1, pos: `${node.getStart()}:${node.getEnd()}`, kind, text: node.getText().split('\n')[0].slice(0, 90) })
    }
    const isReference = (n) => {
        const p = n.parent
        if (ts.isPropertyAccessExpression(p)) return p.expression === n
        if (ts.isPropertyAssignment(p) || ts.isMethodDeclaration(p) || ts.isAccessor(p)) return p.initializer === n
        // `new.target` parses as an identifier
        if (ts.isMetaProperty(p)) return false
        return !(ts.isTypeOfExpression(p) || ts.isLabeledStatement(p) || ts.isBreakOrContinueStatement(p) || ts.isBindingElement(p) && p.propertyName === n)
    }
    // A property descriptor inherits `get` or `value` from Object.prototype
    const isDescriptor = (n) => {
        const keys = n.properties.map((p) => p.name && p.name.getText())
        return ['writable', 'enumerable', 'configurable'].some((k) => keys.includes(k))
    }
    // Only functions run after boot; an IIFE runs during it
    const isIife = (n) => {
        let p = n.parent
        while (ts.isParenthesizedExpression(p)) p = p.parent
        return ts.isCallExpression(p) && !p.arguments.includes(n)
    }
    const visit = (n, late) => {
        if (ts.isFunctionLike(n) && !(isIife(n) && !late)) late = true
        if (late) {
            if (ts.isIdentifier(n) && isReference(n) && !declared.has(n.text) && !CONSTANTS.has(n.text)) report(n.parent, 'global')
            if (ts.isCallExpression(n) && (ts.isPropertyAccessExpression(n.expression) || ts.isElementAccessExpression(n.expression))) {
                const obj = n.expression.expression
                if (!(ts.isIdentifier(obj) && (isTable(obj) || !declared.has(obj.text) && !CONSTANTS.has(obj.text)))) report(n, 'method')
            }
            if (ts.isObjectLiteralExpression(n) && !isNullProtoLiteral(n) && isDescriptor(n)) report(n, 'descriptor')
            if (ts.isBinaryExpression(n) && n.operatorToken.kind === ts.SyntaxKind.EqualsToken && ts.isElementAccessExpression(n.left)
                && ts.isIdentifier(n.left.expression) && isUnfilledArray(declOf(n.left.expression)?.init)) report(n, 'array write')
            if (ts.isForOfStatement(n) || ts.isSpreadElement(n) || ts.isArrayBindingPattern(n)) report(n, 'iterator')
        }
        ts.forEachChild(n, (c) => visit(c, late))
    }
    visit(file, false)
    return problems
}

module.exports = { checkBuiltins }
