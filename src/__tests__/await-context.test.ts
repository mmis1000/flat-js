import { compile, compileModule } from '../index'

test.each([
    'await 1', 'await x', '() => await 1', 'function f() { await 1 }', 'for await (const a of b);', 'function f() { for await (const a of b); }',
    'async () => () => await 1', 'async () => { class A { x = await 1 } }', 'class A { async [await 1]() {} }', '(async () => {})(await 1)',
    'class A extends (await x) {}',
])('a script cannot use await here: %s', source => {
    expect(() => compile(source)).toThrow(SyntaxError)
})

test('the error has the position', () => {
    expect(() => compile('let a\n  await a')).toThrow('at 2, 3 await is only valid in async functions and modules')
})

test.each([
    'await\n1', 'await (1)', 'await [1]', 'await - 1', 'var await; await', 'await: 1', 'await => await', 'function await() {}',
])('await is a name in scripts: %s', source => {
    expect(() => compile(source)).not.toThrow()
})

test.each([
    'async () => await 1', 'async () => { for await (const a of b); }', 'async function* f() { await 1 }', 'class A { async m() { await 1 } }',
    'async () => { class A extends (await x) { [await 1] = 2; [await 2]() {} } }', 'async () => ({ get [await 1]() { return 1 } })',
])('async functions can use await: %s', source => {
    expect(() => compile(source)).not.toThrow()
    expect(() => compileModule(source)).not.toThrow()
})
