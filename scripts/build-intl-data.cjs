// Writes `crates/flat-js-vm/src/intl_data.bin`: how locales write numbers, dates and names, for `intl.js`.
// The data is the CLDR data of the ICU library in Node.js. `Intl` can't show it directly, so this formats examples
// and turns the results into patterns:
//     node scripts/build-intl-data.cjs
//
// The file is the text `name:offset:length ...`, a zero byte, and then the sections. Each is JSON, compressed on its
// own so that a program only unpacks what it uses. The English section of the same kind is the dictionary of the others.
const fs = require('node:fs')
const path = require('node:path')
const { deflateRawSync } = require('node:zlib')
const { Worker, isMainThread, parentPort, workerData } = require('node:worker_threads')
const { dates, zones, ZONES } = require('./intl-date-data.cjs')
const { words } = require('./intl-word-data.cjs')
const { collation, collators, boundaries } = require('./intl-text-data.cjs')

const output = path.resolve(__dirname, '../crates/flat-js-vm/src/intl_data.bin')
const LOCALES = ('en en-GB en-IN es es-419 fr de it pt pt-PT nl sv da nb fi pl cs sk hu ro bg hr sr uk ru lt lv et sl el tr az he ar fa '
    + 'ur hi bn ta te kn th vi id ms ca ko ja zh zh-Hant').split(' ')

// Placeholders in patterns: the number, the currency, the text of a unit (before and after it), and the sign
const [NUMBER, CURRENCY, UNIT, SIGN] = ['\uE000', '\uE001', '\uE002', '\uE003']
const NUMBER_PARTS = new Set([
    'integer', 'group', 'decimal', 'fraction', 'exponentSeparator', 'exponentInteger', 'exponentMinusSign', 'nan', 'infinity',
])
const PLURAL_EXAMPLES = [0, 1, 2, 3, 5, 6, 11, 20, 21, 100, 1000000, 0.5, 1.5]
const UNITS = Intl.supportedValuesOf('unit')

function pattern(parts) {
    let text = ''
    for (const { type, value } of parts) {
        if (NUMBER_PARTS.has(type)) {
            if (!text.endsWith(NUMBER)) text += NUMBER
        } else if (type === 'currency') text += CURRENCY
        else if (type === 'minusSign' || type === 'plusSign') text += SIGN
        else if (type === 'percentSign') text += '%'
        else if (type === 'unit' || type === 'compact') text += UNIT + value + UNIT
        else text += value
    }
    return text
}

/** The symbols of numbers with some digits */
function symbolsOf(locale, numberingSystem) {
    const format = options => new Intl.NumberFormat(locale, options)
    const parts = (value, options) => format(options).formatToParts(value)
    const find = (list, type) => list.find(p => p.type === type)?.value
    const o = { numberingSystem }
    const plain = parts(-1234567.5, o)
    const range = format(o).formatRangeToParts(3, 5)
    return [
        find(plain, 'decimal'), find(plain, 'group'), find(plain, 'minusSign'),
        find(parts(1, { ...o, signDisplay: 'always' }), 'plusSign'),
        find(parts(1, { ...o, style: 'percent' }), 'percentSign'),
        find(parts(1e-7, { ...o, notation: 'scientific' }), 'exponentSeparator'),
        find(parts(NaN, o), 'nan'), find(parts(Infinity, o), 'infinity'),
        range.filter(p => p.source === 'shared').map(p => p.value).join(''),
        find(format(o).formatRangeToParts(1, 1), 'approximatelySign'),
    ]
}

function numbers(locale) {
    const format = options => new Intl.NumberFormat(locale, options)
    const parts = (value, options) => format(options).formatToParts(value)
    const { numberingSystem: digits } = format().resolvedOptions()
    const symbols = {}
    for (const numberingSystem of new Set(['latn', digits, ...locale === 'ar' ? ['arab'] : []])) symbols[numberingSystem] = symbolsOf(locale, numberingSystem)
    const groupsOf = options => {
        const integers = n => parts(n, { ...options, numberingSystem: 'latn' }).filter(p => p.type === 'integer').map(p => p.value.length)
        const sizes = integers(123456789012)
        return [sizes.at(-1), sizes.at(-2), integers(options.style === 'percent' ? 12.34 : 1234).length > 1 ? 1 : 2]
    }
    const signed = o => options => [
        pattern(parts(1, { ...o, ...options })), pattern(parts(-1, { ...o, ...options })),
        pattern(parts(1, { ...o, ...options, signDisplay: 'always' })),
    ]
    const rules = new Intl.PluralRules(locale)
    const categories = {}
    for (const n of PLURAL_EXAMPLES) categories[rules.select(n)] ??= n
    // One value for each plural category, or a single one if they are the same
    const plural = (read, known = Object.entries(categories)) => {
        const result = Object.fromEntries(known.map(([category, n]) => [category, read(n)]))
        const values = Object.values(result)
        return values.every(v => v === values[0]) ? values[0] : result
    }
    const units = ['long', 'short', 'narrow'].map(unitDisplay => {
        const text = (value, unit) => format({ style: 'unit', unit, unitDisplay, numberingSystem: 'latn' }).format(value)
        const single = Object.fromEntries(UNITS.map(unit => [
            unit, plural(n => pattern(parts(n, { style: 'unit', unit, unitDisplay }))),
        ]))
        // `a-per-b` puts the text of `a` into a pattern of `b`, with some exceptions
        const per = {}
        const special = {}
        for (const b of UNITS) {
            const wrapped = UNITS.filter(a => a !== b).map(a => {
                const [whole, part] = [text(5, `${a}-per-${b}`), text(5, a)]
                return [a, whole.includes(part) ? whole.replace(part, NUMBER) : undefined]
            })
            const counts = new Map()
            for (const [, p] of wrapped) counts.set(p, (counts.get(p) ?? 0) + 1)
            per[b] = [...counts].filter(([p]) => p).sort((x, y) => y[1] - x[1])[0][0]
            for (const [a, p] of wrapped) {
                // `intl.js` leaves out the space of percent
                if (p === per[b] || a === 'percent') continue
                const unit = `${a}-per-${b}`
                special[unit] = plural(n => pattern(parts(n, { style: 'unit', unit, unitDisplay })))
            }
        }
        return [single, per, special]
    })
    // How numbers with one to three digits can look, for each category
    const compactExamples = [[1, 2, 3, 5, 6, 1.5], [10, 11, 12, 15, 20, 21, 22, 25], [100, 101, 102, 103, 105, 111, 120, 121, 122, 125]]
        .map(list => list.map(n => [rules.select(n), n]).filter(([c], i, all) => all.findIndex(([d]) => d === c) === i))
    const compact = ['short', 'long'].map(compactDisplay => {
        const options = { notation: 'compact', compactDisplay }
        return Array.from({ length: 12 }, (_, i) => {
            const power = 10 ** (i + 3)
            const integer = parts(power, options).filter(p => p.type === 'integer').map(p => p.value).join('')
            const { length } = [...integer]
            const show = n => pattern(parts(Math.round(n * power / 10 ** (length - 1)), { ...options, maximumSignificantDigits: 3 }))
            const texts = plural(show, compactExamples[Math.min(length, 3) - 1])
            // A category that no example has looks like the last one
            if (typeof texts === 'object') texts.other ??= Object.values(texts).at(-1)
            return [length, texts]
        })
    })
    // The category of a range is mostly that of its end
    const ranges = {}
    for (const [a, from] of Object.entries(categories)) {
        for (const [b, to] of Object.entries(categories)) {
            const category = rules.selectRange(from, to)
            if (category !== b) ranges[`${a}-${b}`] = category
        }
    }
    return {
        digits, symbols, units, compact, ranges,
        // For plain numbers, percent, and both kinds of currencies
        groups: [{}, { style: 'percent' }, ...['standard', 'accounting'].map(currencySign => ({ style: 'currency', currency: 'EUR', currencySign }))].map(groupsOf),
        patterns: Object.fromEntries(Object.keys(symbols).map(numberingSystem => {
            const show = signed({ numberingSystem })
            return [numberingSystem, {
                decimal: show({}),
                percent: show({ style: 'percent' }),
                // With a symbol, and with letters, which can need a space
                currency: ['standard', 'accounting'].map(currencySign => [
                    show({ style: 'currency', currency: 'EUR', currencyDisplay: 'narrowSymbol', currencySign }),
                    show({ style: 'currency', currency: 'CHF', currencyDisplay: 'code', currencySign }),
                ]),
            }]
        })),
        currencyName: plural(n => pattern(parts(n, { style: 'currency', currency: 'EUR', currencyDisplay: 'name', minimumFractionDigits: 0 }))),
    }
}

/** `[symbol, narrow symbol, names]` of each currency */
function currencies(locale) {
    const rules = new Intl.PluralRules(locale)
    const categories = {}
    for (const n of PLURAL_EXAMPLES) categories[rules.select(n)] ??= n
    const show = (currency, currencyDisplay, n) => new Intl.NumberFormat(locale, { style: 'currency', currency, currencyDisplay, minimumFractionDigits: 0 })
        .formatToParts(n).find(p => p.type === 'currency').value
    const result = {}
    const display = new Intl.DisplayNames(locale, { type: 'currency' })
    for (const currency of Intl.supportedValuesOf('currency')) {
        const symbols = ['symbol', 'narrowSymbol'].map(d => show(currency, d, 1)).map(s => s === currency ? 0 : s)
        const names = Object.fromEntries(Object.entries(categories).map(([c, n]) => [c, show(currency, 'name', n)]))
        // Most have the name of `other` in several categories
        for (const c in names) if (c !== 'other' && names[c] === names.other) delete names[c]
        result[currency] = [...symbols, Object.keys(names).length === 1 ? names.other : names]
        // The name on its own can differ from the one after a number
        const name = display.of(currency)
        if (name !== (names.one ?? names.other)) result[currency].push(name)
    }
    return result
}

/** What is the same everywhere */
function common() {
    const digits = {}
    for (const system of Intl.supportedValuesOf('numberingSystem')) {
        digits[system] = new Intl.NumberFormat('en', { numberingSystem: system, useGrouping: false }).format(9876543210)
    }
    const currencyDigits = {}
    for (const currency of Intl.supportedValuesOf('currency')) {
        const { maximumFractionDigits } = new Intl.NumberFormat('en', { style: 'currency', currency }).resolvedOptions()
        if (maximumFractionDigits !== 2) currencyDigits[currency] = maximumFractionDigits
    }
    // The tags with their own data in ICU. They are supported here through their parent.
    const regions = [...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'].flatMap(a => [...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'].map(b => a + b))
    const tags = LOCALES.flatMap(l => l.includes('-') && !l.includes('Hant') ? [] : [l, ...regions.map(r => `${l}-${r}`)])
    const available = tags.filter(t => new Intl.NumberFormat(t).resolvedOptions().locale === t && Intl.getCanonicalLocales(t)[0] === t)
    // Every language can use these digits, which have symbols of their own
    const symbols = {}
    for (const numberingSystem of ['arab', 'arabext']) {
        const all = symbolsOf('en', numberingSystem)
        symbols[numberingSystem] = all
    }
    return { symbols, locales: LOCALES, available: [...new Set([...LOCALES, ...available, 'zh-Hans', 'zh-Hans-CN', 'zh-Hant-TW', 'zh-TW', 'zh-HK'])], digits, currencyDigits }
}

/** The compressed sections of a language */
function sectionsOf(locale) {
    const { sections: { gregory, ...others }, time, ranges } = dates(locale)
    return Object.entries({
        number: numbers(locale), currency: currencies(locale), date: { sections: { gregory }, time, ranges: ranges.gregory },
        calendars: { sections: others, ranges: ranges.buddhist }, zones: zones(locale), words: words(locale),
    }).map(([kind, value]) => [`${locale}/${kind}`, value])
}

if (isMainThread) main()
else parentPort.postMessage(workerData.flatMap(sectionsOf))

async function main() {
    const count = 6
    const lists = Array.from({ length: count }, (_, i) => LOCALES.filter((_, at) => at % count === i))
    const results = await Promise.all(lists.map(workerData => new Promise((resolve, reject) => {
        new Worker(__filename, { workerData }).on('message', resolve).on('error', reject)
    })))
    const all = new Map(results.flat())
    // Zones with the same names in every language are one class
    const zoneNames = LOCALES.map(locale => all.get(`${locale}/zones`).names)
    const keys = ZONES.map((_, i) => JSON.stringify(zoneNames.map(names => names[i])))
    const classes = [...new Set(keys)]
    for (const locale of LOCALES) {
        const section = all.get(`${locale}/zones`)
        section.names = classes.map(key => section.names[keys.indexOf(key)])
    }
    const zoneClasses = Object.fromEntries(ZONES.map((zone, i) => [zone, classes.indexOf(keys[i])]))
    const orders = collation(LOCALES)
    write([['common', { ...common(), zones: zoneClasses, collators: collators(LOCALES) }], ...orders, ...boundaries(), ...LOCALES.flatMap(locale => ['number', 'currency', 'date', 'calendars', 'zones', 'words']
        .map(kind => [`${locale}/${kind}`, all.get(`${locale}/${kind}`)]))])
}

function write(sections) {
    let index = ''
    let offset = 0
    const blobs = []
    const totals = {}
    const english = {}
    for (const [name, value] of sections) {
        // The other languages have much in common with English
        const [locale, type] = name.split('/')
        // Programs expect an ordinary space before AM, which other engines put there too
        const json = Buffer.isBuffer(value) ? '' : type === 'date' || type === 'calendars' ? JSON.stringify(value).replaceAll('\u202f', ' ') : JSON.stringify(value)
        const text = Buffer.isBuffer(value) ? value : Buffer.from(json)
        if (locale === 'en') english[type] = text.subarray(-32768)
        const blob = deflateRawSync(text, { level: 9, dictionary: locale === 'en' || Buffer.isBuffer(value) ? undefined : english[type] })
        index += ` ${name}:${offset}:${blob.length}`
        offset += blob.length
        blobs.push(blob)
        const kind = Buffer.isBuffer(value) ? 'text' : type ?? name
        totals[kind] = (totals[kind] ?? 0) + blob.length
    }
    fs.writeFileSync(output, Buffer.concat([Buffer.from(`${index} \0`), ...blobs]))
    console.log(`${fs.statSync(output).size} bytes for CLDR ${process.versions.cldr}`, totals)
}
