'use strict'

// Regenerates the Unicode tables of `crates/regress` from the ICU data that Node.js includes.
// Usage: node scripts/build-regexp-tables.cjs

const fs = require('node:fs')
const path = require('node:path')

const file = path.join(__dirname, '../crates/regress/src/unicodetables.rs')
const old = fs.readFileSync(file, 'utf8').replace(/\r\n/g, '\n')
const MAX = 0x10FFFF

// `"Alias" | "Name" => Some(Variant)` in one of the lookup functions
function names(fn) {
    const start = old.indexOf(`fn ${fn}(`)
    const body = old.slice(start, old.indexOf('\n}\n', start))
    return [...body.matchAll(/((?:"\w+"(?: \| )?)+) => Some\((\w+)\)/g)]
        .map(([, aliases, variant]) => ({ aliases: [...aliases.matchAll(/"(\w+)"/g)].map(m => m[1]), variant }))
}

const binary = names('unicode_property_binary_from_str')
const categories = names('unicode_property_value_general_category_from_str')
const scripts = names('unicode_property_value_script_from_str').filter(s => !s.aliases.includes('Hrkt'))
const strings = names('unicode_string_property_from_str')

// Scripts since Unicode 15.1, and the value for characters without a script
for (const aliases of [
    ['Unknown', 'Zzzz'], ['Garay', 'Gara'], ['Gurung_Khema', 'Gukh'], ['Kirat_Rai', 'Krai'], ['Ol_Onal', 'Onao'], ['Sunuwar', 'Sunu'],
    ['Todhri', 'Todr'], ['Tulu_Tigalari', 'Tutg'],
    ['Beria_Erfe', 'Berf'], ['Sidetic', 'Sidt'], ['Tai_Yo', 'Tayo'], ['Tolong_Siki', 'Tols'],
]) {
    if (!scripts.some(s => s.aliases.includes(aliases[0]))) scripts.push({ aliases, variant: aliases[0].replace(/_/g, '') })
}
for (const { aliases } of scripts) new RegExp(`\\p{sc=${aliases[0]}}`, 'u')
// Unicode lists this one, but no character has it and ICU refuses it.
const NO_SCRIPT = { aliases: ['Katakana_Or_Hiragana', 'Hrkt'], variant: 'KatakanaOrHiragana' }

function ranges(property) {
    const regexp = new RegExp(`\\p{${property}}`, 'u')
    const out = []
    let start = -1
    for (let c = 0; c <= MAX + 1; c++) {
        const matches = c <= MAX && regexp.test(String.fromCodePoint(c))
        if (matches && start < 0) start = c
        if (!matches && start >= 0) {
            out.push([start, c - 1])
            start = -1
        }
    }
    return out
}

// Equal tables share one constant.
const constants = new Map()
const texts = new Map()
function table(name, list) {
    const items = list.map(([a, b]) => `r(${a}, ${b})`)
    const lines = []
    let line = ''
    for (const item of items) {
        if (line.length + item.length > 104) {
            lines.push(line.trimEnd())
            line = ''
        }
        line += item + ', '
    }
    lines.push(line.trimEnd())
    const text = `[Interval; ${list.length}] = [\n    ${lines.join('\n    ')}\n];\n`
    if (!texts.has(text)) {
        texts.set(text, name)
        constants.set(name, text)
    }
    return texts.get(text)
}
const constant = variant => variant.replace(/([a-z])([A-Z])/g, '$1_$2').toUpperCase()

function enumeration(name, values) {
    return `#[derive(Debug, Clone, Copy)]\npub enum ${name} {\n${values.map(v => `    ${v.variant},\n`).join('')}}\n`
}
function lookup(visibility, fn, type, values) {
    return `${visibility} fn ${fn}(s: &str) -> Option<${type}> {\n    use ${type}::*;\n    match s {\n${
        values.map(v => `        ${v.aliases.map(a => `"${a}"`).join(' | ')} => Some(${v.variant}),\n`).join('')
    }        _ => None,\n    }\n}\n`
}
function selector(fn, type, result, arms) {
    return `pub(crate) fn ${fn}(value: &${type}) -> ${result} {\n    use ${type}::*;\n    match value {\n${
        arms.map(([variant, value]) => `        ${variant} => &${value},\n`).join('')}    }\n}\n`
}

// Mappings of code points, packed into runs with the same distance and step
function foldTable(name, mapping) {
    const pairs = [...mapping].sort((a, b) => a[0] - b[0])
    const out = []
    for (let i = 0; i < pairs.length;) {
        const [first, target] = pairs[i]
        const delta = target - first
        const step = pairs[i + 1] && pairs[i + 1][1] - pairs[i + 1][0] === delta && pairs[i + 1][0] - first === 2 ? 2 : 1
        let n = 1
        while (pairs[i + n] && pairs[i + n][0] === first + n * step && pairs[i + n][1] - pairs[i + n][0] === delta) n++
        out.push(`    FoldRange::from(0x${first.toString(16).toUpperCase()}, ${(n - 1) * step + 1}, ${delta}, ${step}),\n`)
        i += n
    }
    return `pub(crate) const ${name}: [FoldRange; ${out.length}] = [\n${out.join('')}];\n`
}

// Simple case folding: any member can stand for the characters that match each other, so take the first lower case one.
function folds() {
    const candidates = []
    for (let c = 0; c <= MAX; c++) {
        const s = String.fromCodePoint(c)
        if (c >= 0xD800 && c <= 0xDFFF) continue
        if (s.toLowerCase() !== s || s.toUpperCase() !== s || /\p{CWCF}/u.test(s)) candidates.push(s)
    }
    const text = candidates.join('')
    const mapping = new Map()
    const done = new Set()
    for (const s of candidates) {
        if (done.has(s)) continue
        const members = text.match(new RegExp(s, 'giu'))
        members.forEach(m => done.add(m))
        const to = members.find(m => m.toLowerCase() === m) ?? members[0]
        for (const m of members) if (m !== to) mapping.set(m.codePointAt(0), to.codePointAt(0))
    }
    return mapping
}

// Canonicalize without a Unicode flag
function uppercase() {
    const mapping = new Map()
    for (let c = 0; c <= 0xFFFF; c++) {
        const upper = String.fromCharCode(c).toUpperCase()
        const to = upper.charCodeAt(0)
        if (upper.length === 1 && to !== c && !(c >= 128 && to < 128)) mapping.set(c, to)
    }
    return mapping
}

// JavaScript cannot list the strings of a property, so take the list from Test262 and check it with ICU.
function emojiStrings(property) {
    const test = path.join(__dirname, '../node_modules/test262/test/built-ins/RegExp/property-escapes/generated/strings', property + '.js')
    const list = [...fs.readFileSync(test, 'utf8').match(/\n  matchStrings: \[\n([^\]]*)\]/)[1].matchAll(/"([^"]+)"/g)]
        .map(([, text]) => text.replace(/\\(?:u\{(\w+)\}|u(\w{4})|x(\w\w))/g, (_, a, b, c) => String.fromCodePoint(parseInt(a ?? b ?? c, 16))))
    const matcher = new RegExp(`^\\p{${property}}$`, 'v')
    if (!list.length || !list.every(s => matcher.test(s))) throw new Error('Test262 and ICU disagree on ' + property)
    return list
}

function stringTable(name, list) {
    const lines = list.map(s => `    &[${[...s].map(c => c.codePointAt(0)).join(', ')}],\n`)
    return `static ${name}: [&[u32]; ${list.length}] = [\n${lines.join('')}];\n`
}

const binaryArms = binary.map(p => [p.variant, table(constant(p.variant), ranges(p.aliases[0]))])
const categoryArms = categories.map(p => [p.variant, table(constant(p.variant), ranges(`gc=${p.aliases.at(-1)}`))])
const scriptArms = scripts.map(p => [p.variant, table(`SCRIPT_${constant(p.variant)}`, ranges(`sc=${p.aliases[0]}`))])
const extensionArms = scripts.map(p => [p.variant, table(`SCX_${constant(p.variant)}`, ranges(`scx=${p.aliases[0]}`))])
for (const arms of [scriptArms, extensionArms]) arms.push([NO_SCRIPT.variant, table('SCRIPT_KATAKANA_OR_HIRAGANA', [])])
scripts.push(NO_SCRIPT)
const intervals = "&'static [Interval]"

fs.writeFileSync(file, [
    `// DO NOT EDIT! Generated by scripts/build-regexp-tables.cjs from Unicode ${process.versions.unicode}.
use crate::codepointset::Interval;
use crate::unicode::FoldRange;

const fn r(first: u32, last: u32) -> Interval {
    Interval { first, last }
}
`,
    ...[...constants].map(([name, text]) => `static ${name}: ${text}`),
    enumeration('UnicodePropertyBinary', binary),
    lookup('pub', 'unicode_property_binary_from_str', 'UnicodePropertyBinary', binary),
    selector('binary_property_ranges', 'UnicodePropertyBinary', intervals, binaryArms),
    enumeration('UnicodePropertyValueGeneralCategory', categories),
    lookup('pub', 'unicode_property_value_general_category_from_str', 'UnicodePropertyValueGeneralCategory', categories),
    selector('general_category_property_value_ranges', 'UnicodePropertyValueGeneralCategory', intervals, categoryArms),
    enumeration('UnicodePropertyValueScript', scripts),
    lookup('pub(crate)', 'unicode_property_value_script_from_str', 'UnicodePropertyValueScript', scripts),
    selector('script_value_ranges', 'UnicodePropertyValueScript', intervals, scriptArms),
    selector('script_extensions_value_ranges', 'UnicodePropertyValueScript', intervals, extensionArms),
    `pub(crate) fn id_start_ranges() -> ${intervals} {\n    &${binaryArms.find(a => a[0] === 'IDStart')[1]}\n}\n`,
    `pub(crate) fn id_continue_ranges() -> ${intervals} {\n    &${binaryArms.find(a => a[0] === 'IDContinue')[1]}\n}\n`,
    foldTable('FOLDS', folds()),
    foldTable('TO_UPPERCASE', uppercase()),
    ...strings.map(p => stringTable(constant(p.variant), emojiStrings(p.aliases[0]))),
    enumeration('UnicodeStringProperty', strings),
    lookup('pub', 'unicode_string_property_from_str', 'UnicodeStringProperty', strings),
    selector('string_property_sets', 'UnicodeStringProperty', "&'static [&'static [u32]]", strings.map(p => [p.variant, constant(p.variant)])),
].join('\n'))
console.log(`Generated ${file}: ${constants.size} tables from Unicode ${process.versions.unicode}`)
