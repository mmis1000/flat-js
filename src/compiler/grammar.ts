import * as acorn from 'acorn'
import importPhases from 'acorn-import-phases'

/**
 * Acorn decides which programs are valid. TypeScript, whose tree the code generator uses, accepts many that are not and
 * reports some that are.
 */
export type GrammarOptions = {
    module?: boolean
    /** The source is inside of strict code */
    strict?: boolean
    /** What a direct eval may use of the function around it */
    newTarget?: boolean
    superProperty?: boolean
    superCall?: boolean
    /** `arguments` is an error in a class field or static block, also in an eval there */
    inClassInitializer?: boolean
    /** Whether a class around an eval declares a name, given with its `#` */
    hasPrivateName?: (name: string) => boolean
}

type Node = acorn.Node & Record<string, any>

/** The parts of Acorn's parser that its types leave out */
interface ParserInternals {
    readonly options: acorn.Options
    readonly input: string
    type: acorn.TokenType
    value: unknown
    start: number
    pos: number
    lastTokStart: number
    lastTokEnd: number
    strict: boolean
    readonly allowNewDotTarget: boolean
    readonly allowSuper: boolean
    readonly allowDirectSuper: boolean
    privateNameStack: { declared: Record<string, string>, used: { name: string, start: number }[] }[]
    next(ignoreEscape?: boolean): void
    eat(type: acorn.TokenType): boolean
    eatContextual(name: string): boolean
    expect(type: acorn.TokenType): void
    unexpected(pos?: number): never
    raise(pos: number, message: string): never
    canInsertSemicolon(): boolean
    isClassElementNameStart(): boolean
    finishOp(type: acorn.TokenType, size: number): void
    currentThisScope(): { flags: number }
    readonly treatFunctionsAsVar: boolean
    treatFunctionsAsVarInScope(scope: { flags: number }): boolean
    parseLabeledStatement(node: Node, name: string, label: Node, context: string | null): Node
    parseTopLevel(node: Node): Node
    parseIdent(liberal?: boolean): Node
    parsePrivateIdent(): Node
    parseExpression(): Node
    parseExprList(close: acorn.TokenType, allowTrailingComma?: boolean): Node[]
    parseExprAtom(errors?: unknown, forInit?: unknown, forNew?: boolean): Node
    parseStatement(context: string | null, topLevel?: boolean, exports?: unknown): Node
    parseExportDefaultDeclaration(): Node
    parseClassElement(constructorAllowsSuper: boolean): Node | null
    parseClassElementName(element: Node): void
    parseWithClause(): Node[]
    shouldParseExportStatement(): boolean
    getTokenFromCode(code: number): void
    checkUnreserved(ref: { name: string, start: number, end: number }): void
    checkLValSimple(expr: Node, bindingType?: number, checkClashes?: unknown): void
    toAssignable(node: Node, isBinding?: boolean, errors?: unknown): Node
}

const SCOPE_TOP = 1
const SCOPE_CLASS_STATIC_BLOCK = 256
const BIND_VAR = 1
const BIND_LEXICAL = 2
const BIND_FUNCTION = 3
const tt = acorn.tokTypes
const at = new (tt.name.constructor as new (label: string, conf: object) => acorn.TokenType)('@', { startsExpr: true })

const PhaseParser = acorn.Parser.extend(importPhases({ source: true, defer: true })) as unknown as
    new (options: acorn.Options, input: string, start?: number) => ParserInternals & { parse(): acorn.Program }

class Parser extends PhaseParser {
    #goal: GrammarOptions = {}
    #patternDepth = 0
    #decorators: Node[] = []

    static read(source: string, options: acorn.Options, goal: GrammarOptions): acorn.Program {
        const parser = new Parser(options, source)
        parser.#goal = goal
        // As if a class around the source had used all names that no class in it declares
        parser.privateNameStack.push({ declared: Object.create(null), used: [] })
        return parser.parse()
    }

    override parseTopLevel(node: Node) {
        const tree = super.parseTopLevel(node)
        for (const { name, start } of this.privateNameStack[0]!.used) {
            if (!this.#goal.hasPrivateName?.('#' + name)) this.raise(start, `Undeclared private name '#${name}'`)
        }
        // Their place in the tree does not matter, but their names do
        tree.decorators = this.#decorators
        return tree
    }

    get #atTop() { return (this.currentThisScope().flags & SCOPE_TOP) > 0 }

    override get allowNewDotTarget() { return super.allowNewDotTarget || this.#goal.newTarget === true }
    override get allowSuper() { return super.allowSuper || (this.#goal.superProperty === true && this.#atTop) }
    override get allowDirectSuper() { return super.allowDirectSuper || (this.#goal.superCall === true && this.#atTop) }

    override checkUnreserved(ref: { name: string, start: number, end: number }) {
        if (this.#goal.inClassInitializer && ref.name === 'arguments' && this.#atTop) {
            this.raise(ref.start, 'arguments is not allowed in a class initializer')
        }
        super.checkUnreserved(ref)
    }

    // Annex B lets sloppy code assign to a call, which throws a ReferenceError once it runs.
    // This excludes logical assignment and the targets in a pattern.
    #isCallTarget(node: Node) {
        return !this.strict && node.type === 'CallExpression' && node.callee.type !== 'Super'
            && !['&&=', '||=', '??='].includes(this.value as string)
    }

    override toAssignable(node: Node, isBinding?: boolean, errors?: unknown) {
        if (node && !isBinding && this.#patternDepth === 0 && this.#isCallTarget(node)) return node
        this.#patternDepth++
        try {
            return super.toAssignable(node, isBinding, errors)
        } finally {
            this.#patternDepth--
        }
    }

    override checkLValSimple(expr: Node, bindingType = 0, checkClashes?: unknown) {
        if (bindingType === 0 && this.#isCallTarget(expr)) return
        super.checkLValSimple(expr, bindingType, checkClashes)
    }

    override treatFunctionsAsVarInScope(scope: { flags: number }) {
        return (scope.flags & SCOPE_CLASS_STATIC_BLOCK) > 0 || super.treatFunctionsAsVarInScope(scope)
    }

    // Acorn does not declare a function that has a label
    override parseLabeledStatement(node: Node, name: string, label: Node, context: string | null) {
        const statement = super.parseLabeledStatement(node, name, label, context)
        if (statement.body.type === 'FunctionDeclaration') {
            this.checkLValSimple(statement.body.id, !this.strict ? BIND_FUNCTION : this.treatFunctionsAsVar ? BIND_VAR : BIND_LEXICAL)
        }
        return statement
    }

    override unexpected(pos?: number): never {
        if (pos === undefined && this.input.slice(this.lastTokStart, this.lastTokEnd) === 'await') {
            this.raise(this.lastTokStart, 'await is only valid in async functions and modules')
        }
        return super.unexpected(pos)
    }

    override parseWithClause() {
        const attributes = super.parseWithClause()
        const names = new Set<string>()
        for (const { key } of attributes) {
            const name = key.type === 'Literal' ? key.value : key.name
            if (names.has(name)) this.raise(key.start, `Duplicate attribute key '${name}'`)
            names.add(name)
        }
        return attributes
    }

    // Decorators and auto-accessors, which Acorn does not know

    override getTokenFromCode(code: number) {
        if (code === 64) return this.finishOp(at, 1)
        super.getTokenFromCode(code)
    }

    #parseDecorators() {
        while (this.eat(at)) {
            if (this.eat(tt.parenL)) {
                this.#decorators.push(this.parseExpression())
                this.expect(tt.parenR)
                continue
            }
            this.#decorators.push(this.parseIdent())
            while (this.eat(tt.dot)) {
                if (this.type === tt.privateId) this.parsePrivateIdent()
                else this.parseIdent(true)
            }
            if (this.eat(tt.parenL)) this.#decorators.push(...this.parseExprList(tt.parenR, true))
        }
    }

    override parseExprAtom(errors?: unknown, forInit?: unknown, forNew?: boolean) {
        if (this.type === at) {
            this.#parseDecorators()
            if (this.type !== tt._class) this.unexpected()
        }
        return super.parseExprAtom(errors, forInit, forNew)
    }

    override parseStatement(context: string | null, topLevel?: boolean, exports?: unknown) {
        if (this.type === at) {
            this.#parseDecorators()
            if (this.type !== tt._class && !(topLevel && this.type === tt._export)) this.unexpected()
            if (this.type === tt._export && !/^export\s+(default\s+)?class\b/.test(this.input.slice(this.start))) this.unexpected()
        }
        return super.parseStatement(context, topLevel, exports)
    }

    override shouldParseExportStatement() {
        return this.type === at || super.shouldParseExportStatement()
    }

    override parseExportDefaultDeclaration() {
        if (this.type === at) {
            this.#parseDecorators()
            if (this.type !== tt._class) this.unexpected()
        }
        return super.parseExportDefaultDeclaration()
    }

    #isAccessor = false

    override parseClassElement(constructorAllowsSuper: boolean) {
        const isDecorated = this.type === at
        this.#parseDecorators()
        if (isDecorated && this.type === tt.semi) this.unexpected()
        this.#isAccessor = false
        const element = super.parseClassElement(constructorAllowsSuper)
        if (isDecorated && (element!.type === 'StaticBlock' || element!.kind === 'constructor')) {
            this.raise(element!.start, 'This class element cannot have decorators')
        }
        if (element && this.#isAccessor && element.type !== 'PropertyDefinition') {
            this.raise(element.start, 'Only a field can be an accessor')
        }
        this.#isAccessor = false
        return element
    }

    override parseClassElementName(element: Node) {
        const isPlain = this.input.startsWith('accessor', this.start) && (this.lastTokStart < element.start
            || !['async', 'get', 'set', '*'].includes(this.input.slice(this.lastTokStart, this.lastTokEnd)))
        super.parseClassElementName(element)
        // `accessor` starts an auto-accessor if a name follows on its line
        if (isPlain && element.key.type === 'Identifier' && element.key.name === 'accessor' && !element.computed
            && this.isClassElementNameStart() && !this.canInsertSemicolon()) {
            this.#isAccessor = true
            super.parseClassElementName(element)
        }
    }
}

/** Throws a SyntaxError if the source is not valid. */
export function parseGoal(source: string, goal: GrammarOptions = {}, options: Partial<acorn.Options> = {}): acorn.Program {
    return Parser.read(source, {
        ecmaVersion: 'latest',
        sourceType: goal.module ? 'module' : 'script',
        ...{ strict: goal.strict === true },
        ...options,
    }, goal)
}
