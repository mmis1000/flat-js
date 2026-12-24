// The part of `build-intl-data.cjs` for lists, relative times, durations and the names of languages and regions
const NUMBER = '\uE000'
const STYLES = ['long', 'short', 'narrow']
const RELATIVE_UNITS = ['second', 'minute', 'hour', 'day', 'week', 'month', 'quarter', 'year']
const PLURAL_EXAMPLES = [0, 1, 2, 3, 5, 6, 11, 20, 21, 100, 1000000, 0.5, 1.5]
const LETTERS = [...'ABCDEFGHIJKLMNOPQRSTUVWXYZ']
const GROUPS = '001 002 003 005 009 011 013 014 015 017 018 019 021 029 030 034 035 039 053 054 057 061 142 143 145 150 151 154 155 202 419'
// Languages with three letters and scripts that are in use
const LONG_LANGUAGES = 'ast bho brx ceb chr ckb doi dsb fil fur gsw haw hsb kab kok lij mai mni mul nds nso sah sat scn szl vec yrl yue zgh zxx'
const DIALECTS = 'ar-001 de-AT de-CH en-AU en-CA en-GB en-US es-419 es-ES es-MX fa-AF fr-CA fr-CH nds-NL nl-BE pt-BR pt-PT ro-MD sw-CD zh-Hans zh-Hant'
const SCRIPTS = 'Adlm Arab Aran Armn Beng Bopo Brai Cakm Cans Cher Cyrl Deva Ethi Geor Grek Gujr Guru Hanb Hang Hani Hans Hant Hebr Hira Hrkt Jamo Jpan '
    + 'Kana Khmr Knda Kore Laoo Latn Mlym Mong Mtei Mymr Nkoo Olck Orya Rohg Sinh Sund Syrc Taml Telu Tfng Thaa Thai Tibt Vaii Yiii Zmth Zsye Zsym '
    + 'Zxxx Zyyy Zzzz'
const DATE_FIELDS = ['era', 'year', 'quarter', 'month', 'weekOfYear', 'weekday', 'day', 'dayPeriod', 'hour', 'minute', 'second', 'timeZoneName']

/** For two elements, and before the second, the ones in the middle, and the last */
function lists(locale) {
    // Hebrew has another word before letters of other scripts, which `intl.js` adds
    const letters = locale === 'he' ? [...'אבגד'] : [...'ABCD']
    const between = (type, style, count) => {
        const parts = new Intl.ListFormat(locale, { type, style }).formatToParts(letters.slice(0, count))
        const texts = []
        for (const { type, value } of parts) {
            if (type === 'element') texts.push('')
            else texts[texts.length - 1] = value
        }
        if (parts[0].type !== 'element' || texts.pop() !== '') throw new Error(`${locale}: ${JSON.stringify(parts)}`)
        return texts
    }
    return ['conjunction', 'disjunction', 'unit'].map(type => STYLES.map(style => [...between(type, style, 2), ...between(type, style, 4)]))
}

function relative(locale) {
    const rules = new Intl.PluralRules(locale)
    const categories = {}
    for (const n of PLURAL_EXAMPLES) categories[rules.select(n)] ??= n
    return RELATIVE_UNITS.map(unit => STYLES.map(style => {
        const always = new Intl.RelativeTimeFormat(locale, { style })
        const auto = new Intl.RelativeTimeFormat(locale, { style, numeric: 'auto' })
        const pattern = n => {
            let text = ''
            for (const p of always.formatToParts(n, unit)) {
                if (!p.unit) text += p.value
                else if (!text.endsWith(NUMBER)) text += NUMBER
            }
            return text
        }
        const all = sign => {
            const list = Object.entries(categories).map(([c, n]) => [c, pattern(n * sign || sign * 0)])
            return list.every(e => e[1] === list[0][1]) ? list[0][1] : Object.fromEntries(list)
        }
        const words = {}
        for (let n = -3; n <= 3; n++) {
            const parts = auto.formatToParts(n, unit)
            if (parts.every(p => !p.unit)) words[n] = parts.map(p => p.value).join('')
        }
        return [all(-1), all(1), words]
    }))
}

function names(locale) {
    const of = (type, options) => {
        const names = new Intl.DisplayNames(locale, { type, fallback: 'none', ...options })
        return code => {
            try {
                return names.of(code)
            } catch {
                return undefined
            }
        }
    }
    const read = (show, codes) => Object.fromEntries(codes.map(c => [c, show(c)]).filter(e => e[1] !== undefined))
    // Only what the short style has different
    const short = (type, codes, options) => {
        const [long, other] = [of(type, options), of(type, { ...options, style: 'short' })]
        return read(c => long(c) === other(c) ? undefined : other(c), codes)
    }
    const pairs = LETTERS.flatMap(a => LETTERS.map(b => a + b))
    const languages = [...pairs.map(p => p.toLowerCase()), ...LONG_LANGUAGES.split(' ')]
    const dialects = DIALECTS.split(' ')
    const regions = [...pairs, ...GROUPS.split(' ')]
    const language = of('language', { languageDisplay: 'standard' })
    const dialect = of('language')
    const region = of('region')
    // What is around and between the other subtags of a language
    const [be, ch, hans] = [region('BE'), region('CH'), language('yue-Hans')]
    const whole = language('en-Latn-CH')
    const latin = of('script')('Latn')
    const start = whole.indexOf(latin)
    const end = whole.indexOf(ch, start + latin.length)
    const base = language('en')
    if (!be || start < 0 || end < 0 || !whole.startsWith(base)) throw new Error(`${locale}: ${whole}`)
    const wrap = [whole.slice(base.length, start), whole.slice(start + latin.length, end), whole.slice(end + ch.length)]
    const inside = tag => language(tag).slice(language('yue').length + wrap[0].length, language(tag).length - wrap[2].length)
    if (!hans.startsWith(language('yue') + wrap[0])) throw new Error(`${locale}: ${hans}`)
    return {
        language: read(language, languages),
        languageShort: short('language', [...languages, ...dialects]),
        dialect: read(c => dialect(c) === language(c) ? undefined : dialect(c), dialects),
        region: read(region, regions),
        regionShort: short('region', regions),
        script: read(of('script'), SCRIPTS.split(' ')),
        // Chinese scripts have shorter names inside a language
        scriptInside: { Hans: inside('yue-Hans'), Hant: inside('yue-Hant') },
        wrap,
        calendar: read(of('calendar'), Intl.supportedValuesOf('calendar')),
        field: STYLES.map(style => read(of('dateTimeField', { style }), DATE_FIELDS)),
    }
}

function words(locale) {
    const digital = new Intl.DurationFormat(locale, { style: 'digital', numberingSystem: 'latn' }).format({ hours: 4, minutes: 5, seconds: 6 })
    return { list: lists(locale), relative: relative(locale), names: names(locale), separator: /(\P{Nd}+)/u.exec(digital)[1] }
}

module.exports = { words }
