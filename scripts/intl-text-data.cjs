// The part of `build-intl-data.cjs` for `Intl.Collator` and `Intl.Segmenter`: the order of characters, and which kinds
// of boundaries they have. `text.rs` reads both. All numbers are written with seven bits per byte.
const chars = (from, to) => Array.from({ length: to - from + 1 }, (_, i) => String.fromCodePoint(from + i))

function encode(numbers) {
    const bytes = []
    for (let n of numbers) {
        while (n > 127) {
            bytes.push(n % 128 + 128)
            n = Math.floor(n / 128)
        }
        bytes.push(n)
    }
    return Buffer.from(bytes)
}
const signed = n => n < 0 ? -2 * n - 1 : 2 * n
const text = s => [[...s].length, ...[...s].map(c => c.codePointAt(0))]

// How an entry differs from the one before it
const [IGNORED, ACCENT, PRIMARY, SECONDARY, TERTIARY, SAME, END] = [0, 1, 2, 3, 4, 5, 6]

class Order {
    constructor(locale, options) {
        const make = sensitivity => new Intl.Collator(locale, { ...options, sensitivity }).compare
        this.base = make('base')
        this.accent = make('accent')
        this.full = make('variant')
    }
    relation(a, b) {
        return this.base(a, b) ? PRIMARY : this.accent(a, b) ? SECONDARY : this.full(a, b) ? TERTIARY : SAME
    }
}
const root = new Order('en')
const nfd = s => s.normalize('NFD')

// Letters that sort like several others. The rest of them have a compatibility decomposition.
const pairs = chars(97, 122).flatMap(a => chars(97, 122).map(b => a + b))
// Unless the pair itself is one letter of a language, like the Danish `aa`
const expansionOf = (order, c) => pairs.find(p => order.base(p, c) === 0 && order.base(p, p[0] + 'zzz') < 0)
const LATIN = [...chars(0xc0, 0x24f), ...chars(0x1e00, 0x1eff)].filter(c => /\p{L}/u.test(c))

// Whether a letter with a mark has a place of its own, like й
function isOwnLetter(c) {
    const [first, ...marks] = nfd(c)
    return marks.length > 0 && marks.every(m => root.base(m, '') === 0) && root.base(c, first) !== 0
}

/** The order of all characters but ideographs, which have the order of their code points */
function rootOrder() {
    const all = []
    const out = []
    for (const c of LATIN) {
        if (nfd(c) !== c || c.normalize('NFKD') !== c) continue
        const pair = expansionOf(root, c)
        if (pair) out.push(c.codePointAt(0), ...text(pair))
    }
    const expanded = new Set(out.length ? LATIN.filter(c => nfd(c) === c && c.normalize('NFKD') === c && expansionOf(root, c)) : [])
    const head = [expanded.size, ...out]
    const punctuation = new Intl.Collator('en', { ignorePunctuation: true, sensitivity: 'base' }).compare
    for (let i = 0; i < 0x20000; i++) {
        if (i >= 0xd800 && i < 0xe000) continue
        const c = String.fromCodePoint(i)
        if (/[\p{Cn}\p{Co}\p{Ideographic}]/u.test(c) || expanded.has(c) || (nfd(c) !== c && !isOwnLetter(c))) continue
        const compatible = c.normalize('NFKD')
        if (compatible.length > 1 && [...compatible].length > 1 && root.base(c, compatible) === 0) continue
        all.push(c)
    }
    all.sort(root.full)
    // How many primary weights are spaces and punctuation
    let primaries = 0
    let variable = 0
    let before = 0
    const entries = all.flatMap((c, i) => {
        const relation = root.full(c, '') === 0 ? IGNORED : root.base(c, '') === 0 ? ACCENT : i === 0 ? PRIMARY : root.relation(all[i - 1], c)
        if (relation === PRIMARY) {
            primaries++
            if (punctuation(c, '') === 0) variable = primaries
        }
        const delta = signed(c.codePointAt(0) - before)
        before = c.codePointAt(0)
        return [delta * 8 + relation]
    })
    sorted = all
    return encode([variable, ...head, all.length, ...entries])
}

let sorted
/** The scripts that a language puts before the others, as their first and last letters */
function leading(locale) {
    const order = new Order(locale)
    const letters = 'aαаאعकকதతಕก가あ一'
    const scripts = [...letters].sort(order.base)
    // Those after them have their usual order
    const usual = [...letters].sort(root.base)
    let count = 0
    while (!isSuffix(usual, scripts, count)) count++
    return [count, ...scripts.slice(0, count).flatMap(c => {
        if (c === '一') return [0x4e00, 0x4e00]
        const name = { あ: '[\\p{sc=Hira}\\p{sc=Kana}]', 가: '[\\p{sc=Hang}&&[\\u1100-\\u11FF\\uA960-\\uA97C\\uD7B0-\\uD7FB]]' }[c]
            ?? `\\p{sc=${SCRIPT_NAMES[letters.indexOf(c)]}}`
        const own = new RegExp(`^${name}$`, 'v')
        const found = sorted.filter(s => own.test(s) && /[\p{L}\p{M}]/u.test(s) && root.base(s, 'a') >= 0 && s.normalize('NFKD') === s)
        return [found[0], found.at(-1)].map(s => s.codePointAt(0))
    })]
}
const SCRIPT_NAMES = 'Latn Grek Cyrl Hebr Arab Deva Beng Taml Telu Knda Thai'.split(' ')
/** Whether the scripts from an index on are in the usual order, whatever comes before them */
function isSuffix(usual, scripts, from) {
    const rest = scripts.slice(from)
    return usual.filter(c => rest.includes(c)).join() === rest.join()
}

const DIGRAPHS = 'ch dz dž dzs cs gy ly lj nj ny sz ty zs rr ll aa th ng gi kh nh ph tr rh sh xh zh sch cz dź dż rz ks'.split(' ')
const SCRIPTS = [
    chars(97, 122), [...chars(0x430, 0x45f), ...chars(0x490, 0x4ff)], chars(0x3b1, 0x3c9), chars(0x5d0, 0x5ea),
    [...chars(0x621, 0x64a), ...chars(0x671, 0x6d3)], chars(0x905, 0x963), chars(0x985, 0x9e3), chars(0xb85, 0xbd7), chars(0xc05, 0xc63),
    chars(0xc85, 0xce3), chars(0xe01, 0xe4e),
].map(list => list.filter(c => /[\p{L}\p{M}]/u.test(c) && nfd(c) === c && root.base(c, '') !== 0))

/** The strings that a language sorts differently: what they come after, or what they are equal to */
function tailoring(locale, options) {
    const order = new Order(locale, options)
    const items = []
    for (const script of SCRIPTS) {
        // Letters with a place of their own, in the usual order
        const anchors = script.filter(c => c.toLowerCase() === c).sort(root.full).filter((c, i, all) => i === 0 || root.base(all[i - 1], c) !== 0)
        // The longest part of them that is still in order did not move
        const best = anchors.map(() => 1)
        const from = anchors.map(() => -1)
        for (let i = 0; i < anchors.length; i++) {
            for (let j = 0; j < i; j++) {
                if (order.base(anchors[j], anchors[i]) < 0 && best[j] + 1 > best[i]) {
                    best[i] = best[j] + 1
                    from[i] = j
                }
            }
        }
        const kept = []
        for (let i = best.indexOf(Math.max(...best)); i >= 0; i = from[i]) kept.unshift(anchors[i])
        const isLatin = script[0] === 'a'
        const words = isLatin ? DIGRAPHS.flatMap(d => [d, d[0].toUpperCase() + d.slice(1), d.toUpperCase()]) : []
        const lower = [...script, ...isLatin ? LATIN : [], ...script[0] === 'а' ? chars(0x400, 0x4ff).filter(c => /\p{L}/u.test(c)) : [], ...words]
        const candidates = [...new Set([...lower, ...lower.map(c => c.toUpperCase()).filter(c => [...c].length === 1 || words.includes(c))])]
        const describe = (o, x) => {
            const at = kept.findLastIndex(k => o.base(k, x) <= 0)
            return [at, at < 0 ? 0 : o.relation(kept[at], x)]
        }
        const moved = candidates.filter(x => {
            if (kept.includes(x)) return false
            const [[a, r], [b, q]] = [describe(order, x), describe(root, x)]
            if (a !== b || (r === PRIMARY) !== (q === PRIMARY)) return true
            // A digraph can sort after everything that starts with its first letter
            return words.includes(x) && order.base(x, x[0] + 'zz') > 0 && root.base(x, x[0] + 'zz') < 0
        }).sort(order.full)
        let last
        let lastAnchor = -1
        for (const x of moved) {
            const [at] = describe(order, x)
            const pair = isLatin && [...x].length === 1 ? expansionOf(order, x) : undefined
            if (pair) {
                items.push([END, ...text(pair), ...text(nfd(x)), x.toLowerCase() === x ? 0 : 1])
                continue
            }
            if (at < 0) continue
            const previous = at === lastAnchor ? last : kept[at]
            items.push([order.relation(previous, x), at === lastAnchor ? 0 : kept[at].codePointAt(0), ...text(nfd(x))])
            last = x
            lastAnchor = at
        }
    }
    return [items.length, ...items.flat()]
}

/** The order of the ideographs that an old encoding has */
function ideographs(locale, encoding) {
    const decoder = new TextDecoder(encoding)
    const found = new Set()
    for (let a = encoding === 'shift_jis' ? 0x88 : 0xa1; a < 0xfe; a++) {
        // Without the less common second half of Big5
        if (encoding === 'big5' && a > 0xc6) break
        for (let b = 0x40; b < 0xff; b++) {
            if (encoding === 'gbk' && b < 0xa1) continue
            const c = decoder.decode(Uint8Array.of(a, b))
            if (/^[\u4e00-\u9fff]$/.test(c)) found.add(c)
        }
    }
    const list = [...found].sort(new Intl.Collator(locale).compare)
    let before = 0x4e00
    return [list.length, ...list.map(c => {
        const delta = signed(c.codePointAt(0) - before)
        before = c.codePointAt(0)
        return delta
    })]
}

const HAN = { zh: 'gbk', 'zh-Hant': 'big5', ja: 'shift_jis' }

let sections
function collation(locales) {
    sections = [['collation/root', rootOrder()]]
    const extra = [['eor', 'en-u-co-eor'], ['de-phonebk', 'de-u-co-phonebk'], ['es-trad', 'es-u-co-trad']]
    for (const [name, tag] of [...locales.map(l => [l, l]), ...extra]) {
        const han = HAN[name]
        const items = tailoring(tag)
        const scripts = leading(tag)
        if (items[0] === 0 && !han && scripts[0] === 0) continue
        sections.push([`collation/${name}`, encode([...items, ...han ? ideographs(name, han) : [0], ...scripts])])
    }
    return sections
}

/** The options of languages that differ from the usual ones, and which collations they have */
function collators(locales) {
    const result = { collations: { de: ['phonebk'], es: ['trad'] }, caseFirst: {}, ignorePunctuation: {}, own: [] }
    for (const locale of locales) {
        const { caseFirst, ignorePunctuation } = new Intl.Collator(locale).resolvedOptions()
        if (caseFirst !== 'false') result.caseFirst[locale] = caseFirst
        if (ignorePunctuation) result.ignorePunctuation[locale] = true
    }
    result.own = sections.map(([name]) => name.slice('collation/'.length))
    return result
}

// --- Boundaries, after the tables of UAX #29 ---

const set = source => new RegExp(`^[${source}]$`, 'v')
const PREPEND = set('\\u0600-\\u0605\\u06DD\\u070F\\u0890\\u0891\\u08E2\\u0D4E\\u{110BD}\\u{110CD}\\u{111C2}\\u{111C3}\\u{113D1}\\u{1193F}\\u{11941}\\u{11A3A}'
    + '\\u{11A84}-\\u{11A89}\\u{11D46}\\u{11F02}')
const EXTEND = set('\\p{Grapheme_Extend}\\p{Emoji_Modifier}')
const NOT_SPACING = set('\\u102B\\u102C\\u1038\\u1062-\\u1064\\u1067-\\u106D\\u1083\\u1087-\\u108C\\u108F\\u109A-\\u109C\\u1A61\\u1A63\\u1A64\\uAA7B\\uAA7D'
    + '\\u{11720}\\u{11721}')
// Scripts without spaces between words, which would need a dictionary
const COMPLEX = set('[[\\p{sc=Thai}\\p{sc=Laoo}\\p{sc=Khmr}\\p{sc=Mymr}\\p{sc=Tale}\\p{sc=Talu}\\p{sc=Lana}\\p{sc=Tavt}\\p{sc=Ahom}]&&[\\p{L}\\p{M}]]')
const GRAPHEME = [
    ['cr', set('\\r')], ['lf', set('\\n')], ['zwj', set('\\u200D')], ['prepend', PREPEND], ['extend', EXTEND],
    ['control', set('\\p{Zl}\\p{Zp}\\p{Cc}\\p{Cf}[\\p{Cn}&&\\p{Default_Ignorable_Code_Point}]')], ['regional', set('\\p{Regional_Indicator}')],
    ['spacing', { test: c => /^[\p{Mc}\u0E33\u0EB3]$/u.test(c) && !NOT_SPACING.test(c) }], ['pictographic', set('\\p{Extended_Pictographic}')],
    ['l', set('\\u1100-\\u115F\\uA960-\\uA97C')], ['v', set('\\u1160-\\u11A7\\uD7B0-\\uD7C6\\u{16D63}\\u{16D67}-\\u{16D6A}')],
    ['t', set('\\u11A8-\\u11FF\\uD7CB-\\uD7FB')], ['lv', { test: c => c >= '가' && c <= '힣' && (c.charCodeAt(0) - 0xac00) % 28 === 0 }],
    ['lvt', set('가-힣')],
]
const WORD = [
    ['cr', set('\\r')], ['lf', set('\\n')], ['newline', set('\\v\\f\\u0085\\u2028\\u2029')], ['zwj', set('\\u200D')],
    ['numeric', set('\\p{Nd}\\u0600-\\u0605\\u06DD\\u08E2\\u{110BD}\\u{110CD}')], ['complex', COMPLEX], ['extend', set('\\p{Grapheme_Extend}\\p{Mc}\\p{Emoji_Modifier}')],
    ['format', set('[\\p{Cf}--[\\u070F\\u0890\\u0891\\u200B]]')],
    ['katakana', set('\\p{sc=Kana}\\u3031-\\u3035\\u309B\\u309C\\u30A0\\u30FC\\uFF70')], ['hebrew', set('[\\p{sc=Hebr}&&\\p{Lo}]')],
    ['regional', set('\\p{Regional_Indicator}')], ['ideographic', set('\\p{Ideographic}\\p{sc=Hira}')],
    ['letter', set('[\\p{Alphabetic}--[가-힣]]\\u02C2-\\u02C5\\u02D2-\\u02D7\\u02DE\\u02DF\\u02E5-\\u02EB\\u02ED\\u02EF-\\u02FF\\u055A-\\u055C\\u055E\\u058A\\u05F3\\u070F'
        + '\\uA708-\\uA716\\uA720\\uA721\\uA789\\uA78A\\uAB5B')],
    ['midLetter', set('\\u00B7\\u0387\\u055F\\u05F4\\u2027\\uFE13\\uFE55\\uFF1A\\u003A')],
    ['midNumber', set('\\u002C\\u003B\\u037E\\u0589\\u060C\\u060D\\u066C\\u07F8\\u2044\\uFE10\\uFE14\\uFE50\\uFE54\\uFF0C\\uFF1B')],
    ['midBoth', set('\\u002E\\u2018\\u2019\\u2024\\uFE52\\uFF07\\uFF0E')], ['single', set("'")], ['double', set('"')],
    ['connector', set('\\p{Pc}\\u202F')], ['space', set('[\\p{Zs}--[\\u00A0\\u2007\\u202F]]')], ['pictographic', set('\\p{Extended_Pictographic}')],
    // The syllables are apart from other letters
    ['hangul', set('가-힣')],
]
const SENTENCE = [
    ['cr', set('\\r')], ['lf', set('\\n')], ['separator', set('\\u0085\\u2028\\u2029')], ['extend', set('\\p{Grapheme_Extend}\\p{Mc}\\p{Emoji_Modifier}\\u200D')],
    ['numeric', set('\\p{Nd}\\u0600-\\u0605\\u06DD\\u08E2\\u{110BD}\\u{110CD}')], ['format', set('\\p{Cf}')], ['space', set('[\\p{White_Space}--\\u00A0]')],
    ['lower', set('[\\p{Lowercase}--[\\u10D0-\\u10FA\\u10FD-\\u10FF]]')], ['upper', set('\\p{Uppercase}\\p{Lt}')], ['letter', set('\\p{Alphabetic}\\u00A0\\u05F3')],
    ['aterm', set('\\u002E\\u2024\\uFE52\\uFF0E')], ['continue', set('\\u002C\\u002D\\u003A\\u003B\\u037E\\u055D\\u060C\\u060D\\u07F8\\u1802\\u1808\\u2013\\u2014\\u3001'
        + '\\uFE10\\uFE11\\uFE13\\uFE14\\uFE31\\uFE32\\uFE50\\uFE51\\uFE54\\uFE55\\uFE58\\uFE63\\uFF0C\\uFF0D\\uFF1A\\uFF1B\\uFF64')],
    ['sterm', set('\\p{Sentence_Terminal}')], ['close', set('\\p{Ps}\\p{Pe}\\p{Pi}\\p{Pf}"\'\\u275B-\\u2760\\u{1F676}-\\u{1F678}')],
]
// The consonants and viramas that form clusters in Indian scripts
const CONJUNCT = [
    ['linker', set('\\u094D\\u09CD\\u0ACD\\u0B4D\\u0C4D\\u0D4D')],
    ['consonant', set('\\u0915-\\u0939\\u0958-\\u095F\\u0978-\\u097F\\u0995-\\u09A8\\u09AA-\\u09B0\\u09B2\\u09B6-\\u09B9\\u09DC\\u09DD\\u09DF\\u09F0\\u09F1\\u0A95-\\u0AA8'
        + '\\u0AAA-\\u0AB0\\u0AB2\\u0AB3\\u0AB5-\\u0AB9\\u0AF9\\u0B15-\\u0B28\\u0B2A-\\u0B30\\u0B32\\u0B33\\u0B35-\\u0B39\\u0B5C\\u0B5D\\u0B5F\\u0B71\\u0C15-\\u0C28'
        + '\\u0C2A-\\u0C39\\u0C58-\\u0C5A\\u0D15-\\u0D3A')],
]

/** For each kind of boundary, where a class begins: the distance from the last one, and the number of the class */
function boundaries() {
    const all = Array.from({ length: 0xe1000 }, (_, i) => i >= 0xd800 && i < 0xe000 ? undefined : String.fromCodePoint(i))
    return [['segment/breaks', encode([GRAPHEME, WORD, SENTENCE, CONJUNCT].flatMap(classes => {
        const runs = []
        let [last, at] = [0, 0]
        all.forEach((c, i) => {
            const found = c === undefined ? 0 : classes.findIndex(k => k[1].test(c)) + 1
            if (found === last) return
            runs.push(i - at, found)
            last = found
            at = i
        })
        return [runs.length / 2, ...runs]
    }))]]
}

module.exports = { collation, collators, boundaries }
