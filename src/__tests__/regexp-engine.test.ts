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
