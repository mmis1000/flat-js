import { evalRustVm } from '../rust-vm'

const lockedIndex = 'Object.defineProperty(Array.prototype, "0", { value: 9, writable: false, configurable: true });'

const cases: [source: string, result: unknown][] = [
    // Own properties of functions and other objects that are not plain
    ['class A { static x = 1; static #y = 2; static z() {} } Object.keys(A).join()', 'x'],
    ['class A { constructor() {} static x = 1 } Object.keys(A).join()', 'x'],
    ['Object.keys(Object.assign(new Map(), { a: 1 }, { b: 2 })).join()', 'a,b'],

    // Index properties of Array.prototype
    [`${lockedIndex} var a = [1], k = "0"; a[k] = 2; a[0]`, 2],
    [`${lockedIndex} var a = []; a[0] = 1; Object.hasOwn(a, "0")`, false],
    [`${lockedIndex} var a = [], r; try { a.push(1) } catch (e) { r = e.name } r + a.length`, 'TypeError0'],
    ['Object.defineProperty(Array.prototype, "0", { set(v) { this.seen = v }, configurable: true }); var a = []; a.push(7); a.seen', 7],

    // `caller`
    ['function f() { return f.caller } f()', undefined],
    ['function f() { "use strict" } try { f.caller } catch (e) { e.name }', 'TypeError'],
    ['var f = () => 1; try { f.caller } catch (e) { e.name }', 'TypeError'],

    // Function source
    ['eval("(function (a,\\r\\nb) {})").toString()', 'function (a,\r\nb) {}'],
    ['class C { #m /* c */ () {} text() { return "" + this.#m } } new C().text()', '#m /* c */ () {}'],
    ['"" + Object.getOwnPropertyDescriptor(RegExp, "$&").get', 'function () { [native code] }'],

    ['try { Atomics.wait(new Int32Array(1), { valueOf() { throw 1 } }, 0, 0) } catch (e) { e.name }', 'TypeError'],
    ['class S extends DisposableStack {} new S() instanceof S', true],
    ['Object.getPrototypeOf(new AsyncDisposableStack()) === AsyncDisposableStack.prototype && !("dispose" in AsyncDisposableStack.prototype)', true],
]

test.each(cases)('%s', (source, result) => {
    expect(evalRustVm(source)).toBe(result)
})
