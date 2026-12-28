import { evalRustVm } from '../rust-vm'

// The Rust VM has its own regular expression engine. These follow the specification where V8 differs.
const cases: [source: string, result: unknown][] = [
    // Unicode 17
    ['/^\\p{Script=Sidetic}$/u.test("\\u{10940}")', true],
    ['/^\\p{Script=Garay}$/u.test("\\u{10D40}")', true],
    ['/^\\p{sc=Zzzz}$/u.test("\\uE000")', true],

    // Classes with the `v` flag
    ['/^[^[^a]]$/v.test("a")', true],
    ['/^[\\b]$/v.test("\\b")', true],
    ['/^[\\w--[a-y]]$/v.test("z")', true],
    ['/^[\\p{L}&&\\p{ASCII}]+$/v.exec("abZ")[0]', 'abZ'],
    ['/[\\q{ab|abc|a|}]/v.exec("abcd")[0]', 'abc'],
    ['/[\\q{ab|}]/v.exec("x")[0]', ''],
    ['/(?<=^[\\q{ab|cab|b}])$/v.test("cab")', true],
    ['/^[\\q{AB}--\\q{ab}]$/iv.test("ab")', false],
    ['/^[^\\P{Ll}]$/iv.test("A")', true],
    ['/^\\p{RGI_Emoji}$/v.test("\\u{1F468}\\u200D\\u{1F469}\\u200D\\u{1F467}")', true],
    ['try { new RegExp("[^\\\\q{ab}]", "v") } catch (e) { e.name }', 'SyntaxError'],
    ['try { new RegExp("[a&&&b]", "v") } catch (e) { e.name }', 'SyntaxError'],

    // Case
    ['/^\\w$/iu.test("\\u017F")', true],
    ['/\\b/iu.test("\\u212A")', true],
    ['/^(a)(?i:\\1)$/.test("aA")', true],
    ['/^(a)(?-i:\\1)$/i.test("aA")', false],
    ['/^(?-i:\\w)$/iu.test("\\u017F")', false],
    ['/^[\\u0130]$/i.test("i")', false],

    // Backreferences
    ['/(?:a)\\2/.exec("a\\x02")[0]', 'a\x02'],
    ['/(?=a)\\1/.test("a")', false],
    ['try { new RegExp("(?:a)\\\\1", "u") } catch (e) { e.name }', 'SyntaxError'],
    ['/^(?:(?<x>a)|(?<x>b)){2}\\k<x>$/.test("abb")', true],

    // The result of a built-in test is private, but its captures and lastIndex are observable.
    [`const r = /(?<x>a)(b)/dg
      r.lastIndex = { valueOf() { return 1 } }
      ;[r.test("aab"), r.lastIndex, RegExp.$1, RegExp.$2, r.test("aab"), r.lastIndex].join()`, 'true,3,a,b,false,0'],
    [`const r = /./uy
      r.lastIndex = 1
      ;[r.test("😀"), r.lastIndex].join()`, 'true,2'],
    [`const r = /a/g
      Object.defineProperty(r, "lastIndex", { writable: false })
      try { r.test("a") } catch (e) { e.name }`, 'TypeError'],
    [`const r = /a/
      r.lastIndex = { valueOf() { throw "index" } }
      try { r.test("a") } catch (e) { e }`, 'index'],
    [`const r = /a/
      let log = ""
      Object.defineProperty(r, "exec", { get() { log += "E"; return s => { log += s; return null } } })
      r.test({ toString() { log += "S"; return "a" } }) + log`, 'falseSEa'],
    [`try { RegExp.prototype.test.call({ exec() { return false } }, "a") } catch (e) { e.name }`, 'TypeError'],
    [`const r = /a/gi
      const first = r.flags
      Object.defineProperty(RegExp.prototype, "global", { get() {
          Object.defineProperty(this, "ignoreCase", { value: false })
          return true
      } })
      first + ":" + r.flags`, 'gi:g'],
    [`function make() { return /x/gy }
      const a = make(), b = make(), c = new RegExp("x", "gy")
      a.test("xx")
      b.compile("a", "i")
      a.extra = 42
      ;[a.lastIndex, b.source, c.source, c.lastIndex, c.extra, make().lastIndex].join()`, '1,a,x,0,,0'],

    // Long patterns
    ['new RegExp(Array(50000).fill("ab").join("|")).exec("zab")[0]', 'ab'],

    // A lone surrogate reaches the compiler
    ['eval("/\\ud800/").source.charCodeAt(0)', 0xD800],
    ['Function("return \'\\udc00\'")().charCodeAt(0)', 0xDC00],
    ['eval("\'\\ufeff\\ufffd\\ud83d\\ude00\\ud83d\'") === "\\ufeff\\ufffd\\ud83d\\ude00\\ud83d"', true],
]

test.each(cases)('%s', (source, result) => {
    expect(evalRustVm(source)).toBe(result)
})
