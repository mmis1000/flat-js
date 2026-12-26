import { compile } from '../compiler'
import { createSession } from '../embed/node'
import { run } from '../runtime'

const U = 'class U { constructor(...args) { this.args = args; this.target = new.target } }'

/** Code of a function, and what it returns, or the name of the error */
const CASES: [string, string, unknown][] = [
    ['text made at run time', `class A extends U { constructor() { eval('su' + 'per()') } } return new A() instanceof A`, true],
    ['the value is this', `let v; class A extends U { constructor() { v = eval('super()') } } return new A() === v`, true],
    ['this after it', `class A extends U { constructor() { eval('super()'); this.x = 3 } } return new A().x`, 3],
    ['arguments', `class A extends U { constructor(a) { eval('super(a, 2)') } } return new A(1).args.join()`, '1,2'],
    ['spread arguments', `class A extends U { constructor(...a) { eval('super(...a)') } } return new A(1, 2).args.join()`, '1,2'],
    ['new.target', `class A extends U { constructor() { eval('super()') } } class B extends A {} return new B().target === B`, true],
    ['new.target in an arrow function', `class A extends U { constructor() { super(); this.t = (() => eval('new.target'))() } } return new A().t === A`, true],
    ['class fields', `class A extends U { #p = 1; y = this.args[0] + this.#p; constructor() { eval('super(4)') } } return new A().y`, 5],
    ['a built-in as the parent', `class A extends Array { constructor() { eval('super(3)') } } const a = new A(); return a.length + (a instanceof A ? ' A' : '')`, '3 A'],
    ['an arrow function around it', `class A extends U { constructor() { (() => eval('super()'))() } } return new A() instanceof A`, true],
    ['an arrow function in it', `class A extends U { constructor() { eval('() => super()')() } } return new A() instanceof A`, true],
    ['eval in eval', `class A extends U { constructor() { eval("eval('super()')") } } return new A().target === A`, true],
    ['a default parameter', `class A extends U { constructor(a = eval('super()')) { this.same = a === this } } return new A().same`, true],
    ['another parent', `class V { v = 1 } class A extends U { constructor() { eval('super()') } } Object.setPrototypeOf(A, V); return new A().v`, 1],
    ['an arrow function called by another constructor', `
        class V {} class C extends V { constructor(f) { super(); f() } }
        class A extends U { constructor() { new C(() => super(7)) } } return new A().args[0]`, 7],
    ['a class in it', `class A extends U { constructor() { super(); this.b = eval('new (class extends U { constructor() { super(5) } })') } } return new A().b.args[0]`, 5],
    ['twice', `class A extends U { constructor() { super(); eval('super()') } } new A()`, 'ReferenceError'],
    ['twice in eval', `class A extends U { constructor() { eval('super(); super()') } } new A()`, 'ReferenceError'],
    ['not reached', `class A extends U { constructor() { eval('if (0) super()') } } new A()`, 'ReferenceError'],
    ['a constructor without a parent', `class A { constructor() { eval('super()') } } new A()`, 'SyntaxError'],
    ['a method', `class A extends U { m() { eval('super()') } } new A().m()`, 'SyntaxError'],
    ['a method in the constructor', `class A extends U { constructor() { super(); ({ m() { eval('super()') } }).m() } } new A()`, 'SyntaxError'],
    ['a function in the constructor', `class A extends U { constructor() { super(); (function () { eval('super()') })() } } new A()`, 'SyntaxError'],
    ['a function in eval', `class A extends U { constructor() { super(); eval('(function () { super() })') } } new A()`, 'SyntaxError'],
    ['a function in eval with super.x', `class A extends U { constructor() { super(); eval('(function () { super.x })') } } new A()`, 'SyntaxError'],
    ['a class field', `class A extends U { x = eval('super()') } new A()`, 'SyntaxError'],
    ['a class field in the constructor', `class A extends U { constructor() { super(); new (class { x = eval('super()') }) } } new A()`, 'SyntaxError'],
    ['a static block', `class A extends U { constructor() { super(); class B { static { eval('super()') } } } } new A()`, 'SyntaxError'],
    ['a function', `eval('super()')`, 'SyntaxError'],
    ['indirect eval', `class A extends U { constructor() { (0, eval)('super()') } } new A()`, 'SyntaxError'],
    ['new Function', `class A extends U { constructor() { new Function('super()') } } new A()`, 'SyntaxError'],
]

const wrap = (code: string) => `(function () { try { ${U} ${code} } catch (e) { return e.name } })()`

test.each(CASES)('super() in eval: %s', (_, code, expected) => {
    const session = createSession()
    expect(session.evaluateSync(wrap(code))).toBe(expected)
    session.close()
})

test.each(CASES)('super() in eval, TypeScript VM: %s', (_, code, expected) => {
    expect(run(compile(wrap(code), { evalMode: true })[0], 0, globalThis, [], undefined, [], compile)).toBe(expected)
})
