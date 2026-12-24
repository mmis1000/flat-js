// Writes `crates/flat-js-vm/src/locale_data.rs`: the aliases and likely subtags of locales, for `locale.rs`.
// The data is the CLDR data of the ICU library in Node.js, read through `Intl`:
//     node scripts/build-locale-data.cjs
const fs = require('node:fs')
const path = require('node:path')

const output = path.resolve(__dirname, '../crates/flat-js-vm/src/locale_data.rs')
const letters = [...'abcdefghijklmnopqrstuvwxyz']
const pairs = letters.flatMap(a => letters.map(b => a + b))
const alphanumeric = [...letters, ...'0123456789']
const title = s => s[0].toUpperCase() + s.slice(1)

/** The canonical form of a tag, or undefined if ICU rejects it */
function canonical(tag) {
    try {
        return Intl.getCanonicalLocales(tag)[0]
    } catch {
        return undefined
    }
}
function maximize(tag) {
    const { language, script = '', region = '' } = new Intl.Locale(tag).maximize()
    return [language, script, region].join('-')
}
const names = type => {
    const display = new Intl.DisplayNames('en', { type, fallback: 'none' })
    return code => display.of(code) !== undefined
}

const languages = [...pairs, ...pairs.flatMap(a => letters.map(b => a + b))]
// V8 returns a tag that is only two letters unchanged
const languageAliases = languages.map(l => [l, canonical(`${l}-x-a`)?.replace('-x-a', '')]).filter(([l, c]) => c && c !== l)
const aliased = new Set(languageAliases.map(([l]) => l))
// ICU knows the likely subtags of thousands of languages. Most of those without an English name are left out;
// Test262 uses `aae` and `hyw`.
const targets = new Set(languageAliases.map(([, c]) => c))
const isNamedLanguage = names('language')
const named = languages.filter(l => !aliased.has(l) && canonical(l) && (l.length === 2 || l === 'aae' || l === 'hyw' || targets.has(l) || isNamedLanguage(l)))
    .filter(l => maximize(l) !== `${l}--`)

const regions = [...pairs.map(p => p.toUpperCase()), ...Array.from({ length: 1000 }, (_, i) => String(i).padStart(3, '0'))]
const regionAliases = regions.map(r => [r, canonical(`und-${r}`)?.slice(4)]).filter(([r, c]) => c && c !== r)
// Some old regions became several. The likely region of the language chooses, or else the first one.
const splitRegions = regionAliases.map(([region, first]) => {
    const all = new Set([first])
    for (const l of named) {
        all.add(new Intl.Locale(`${l}-${region}`).region)
    }
    return [region, [...all].join(',')]
})
const isNamedRegion = names('region')
const currentRegions = regions.filter(r => r !== 'ZZ' && canonical(`und-${r}`) === `und-${r}` && isNamedRegion(r))

const likely = new Map(named.map(l => [l, maximize(l)]))
// `locale.rs` handles the unknown region ZZ and the unknown script Zzzz
const scripts = new Set([...likely.values()].map(m => m.split('-')[1]))
for (const script of pairs.flatMap(a => pairs.map(b => title(a + b)))) {
    const m = maximize(`und-${script}`)
    if (script === 'Zzzz' || m.startsWith('und') || m === `en-${script}-US` || canonical(`und-${script}`) !== `und-${script}`) continue
    likely.set(`und-${script}`, m)
    scripts.add(script)
}
for (const script of scripts) {
    const usual = likely.get(`und-${script}`)?.split('-') ?? ['en', script]
    for (const region of currentRegions) {
        const m = maximize(`und-${script}-${region}`)
        if (m !== `${usual[0]}-${script}-${region}` && !m.startsWith('und')) likely.set(`und-${script}-${region}`, m)
    }
}
for (const region of currentRegions) {
    const m = maximize(`und-${region}`)
    if (m !== `en-Latn-${region}`) likely.set(`und-${region}`, m)
}
for (const l of named) {
    const [, script, region] = likely.get(l).split('-')
    for (const r of currentRegions) {
        const m = maximize(`${l}-${r}`)
        if (m !== `${l}-${script}-${r}`) likely.set(`${l}-${r}`, m)
    }
    for (const s of scripts) {
        const m = maximize(`${l}-${s}`)
        if (m !== `${l}-${s}-${region}`) likely.set(`${l}-${s}`, m)
    }
}

// Tags with a variant or region that name another language
const special = [
    'aa-saaho', 'art-lojban', 'cel-gaulish', 'hy-arevmda', 'no-bokmal', 'no-nynorsk', 'zh-guoyu', 'zh-hakka', 'zh-xiang',
    ...currentRegions.map(r => `sgn-${r}`), ...regionAliases.map(([r]) => `sgn-${r}`),
].map(t => [t, canonical(t)]).filter(([t, c]) => c && !c.startsWith(t.split('-')[0] + '-'))

const subdivisions = []
const countries = currentRegions.filter(r => r.length === 2).map(r => r.toLowerCase())
const two = alphanumeric.flatMap(a => alphanumeric.map(b => a + b))
// Only these countries have aliases with three characters
const long = new Set(['cz', 'fr', 'mr', 'om', 'sh', 'tt', 'tw', 'us'])
for (const c of countries) {
    const codes = [...alphanumeric, ...two, ...(long.has(c) ? alphanumeric.flatMap(a => two.map(t => a + t)) : [])]
    for (const code of codes) {
        const value = canonical(`und-u-sd-${c}${code}`).slice(9)
        if (value && value !== c + code) subdivisions.push([c + code, value])
    }
}
const zones = [
    'aqams', 'caffs', 'camtr', 'canpg', 'cathu', 'cayzf', 'cnckg', 'cnhrb', 'cnkhg', 'cst6cdt', 'cuba', 'egypt', 'eire', 'est',
    'est5edt', 'gmt0', 'hst', 'mst', 'mst7mdt', 'mxstis', 'prc', 'pst8pdt', 'rok', 'uaozh', 'uauzh', 'uct', 'umjon', 'usnavajo',
    'zulu',
].map(z => [z, canonical(`und-u-tz-${z}`).slice(9)]).filter(([z, c]) => z !== c)

// What a region prefers. A key `001` has the most common answer.
const regional = read => {
    const answers = countries.map(c => [c.toUpperCase(), read(new Intl.Locale(`und-${c}`))])
    const counts = new Map()
    for (const [, value] of answers) counts.set(value, (counts.get(value) ?? 0) + 1)
    const [common] = [...counts].sort((a, b) => b[1] - a[1])[0]
    return [['001', common], ...answers.filter(([, value]) => value !== common)]
}
const week = regional(l => {
    const { firstDay, weekend } = l.getWeekInfo()
    return [firstDay, ...weekend].join('')
})
const hours = regional(l => l.getHourCycles().join())
// Languages that differ from their region
for (const l of named) {
    for (const r of l.length === 2 ? currentRegions.filter(r => r.length === 2) : []) {
        const cycle = new Intl.Locale(`${l}-${r}`).getHourCycles().join()
        const usual = (hours.find(([key]) => key === r) ?? hours[0])[1]
        if (cycle !== usual) hours.push([`${l}-${r}`, cycle])
    }
}
const calendars = regional(l => l.getCalendars().filter(c => c !== 'islamic' && c !== 'islamic-rgsa').join())
const zonesOfRegions = countries.map(c => [c.toUpperCase(), new Intl.Locale(`und-${c}`).getTimeZones().join()]).filter(([, z]) => z)
const rightToLeft = [...scripts].filter(s => new Intl.Locale(`und-${s}`).getTextInfo().direction === 'rtl').map(s => [s, 'rtl'])
const digits = []
for (const tag of new Set([...named, ...[...likely.keys()].filter(k => !k.startsWith('und-')), ...likely.values()])) {
    if (!canonical(tag)) continue
    const [system] = new Intl.Locale(tag).getNumberingSystems()
    if (system !== 'latn') digits.push([tag, system])
}
const collations = []
for (const l of named) {
    const list = new Intl.Locale(l).getCollations().join()
    if (list !== 'emoji,eor' && Intl.Collator.supportedLocalesOf(l).length) collations.push([l, list])
}
const values = ['calendar', 'collation', 'currency', 'numberingSystem', 'unit'].map(key => [
    // The collations are those that `intl-text-data.cjs` has
    key, key === 'collation' ? 'eor,phonebk,trad' : Intl.supportedValuesOf(key).filter(v => v !== 'islamic' && v !== 'islamic-rgsa').join(),
])

const table = (name, comment, entries) => {
    const text = entries.map(([k, v]) => `${k}=${v}`).sort().join(' ')
    const lines = text.match(/.{1,110}(?: |$)|\S+(?: |$)/g)
    return `/// ${comment}\npub static ${name}: &str = "\\\n    \\x20${lines.join('\\\n    \\x20').replace(/ (?=\\\n)/g, '')} ";\n`
}
fs.writeFileSync(output, `//! Generated by \`scripts/build-locale-data.cjs\` from CLDR ${process.versions.cldr}.
//! Each table is text of the form \` key=value key=value \`.

${[
    table('LANGUAGE_ALIASES', 'Languages that got another code', languageAliases),
    table('SPECIAL_ALIASES', 'Languages whose old name has a variant or region', special),
    table('REGION_ALIASES', 'Regions that got another code. The first is the default if there are several.', splitRegions),
    table('SUBDIVISION_ALIASES', 'Values of the Unicode extension keys `rg` and `sd`', subdivisions),
    table('ZONE_ALIASES', 'Values of the Unicode extension key `tz`', zones),
    table('LIKELY_SUBTAGS', 'The likely language, script and region', [...likely]),
    table('WEEK', 'The first day of the week, then the days of the weekend. Monday is 1.', week),
    table('HOUR_CYCLES', 'The hour cycles in use', hours),
    table('CALENDARS', 'The calendars in use', calendars),
    table('REGION_ZONES', 'The time zones of a region', zonesOfRegions),
    table('SCRIPT_DIRECTION', 'The scripts that go from right to left', rightToLeft),
    table('NUMBERING_SYSTEMS', 'The default numbering system unless it is latn', digits),
    table('COLLATIONS', 'The collations of a language unless they are emoji and eor', collations),
    table('SUPPORTED_VALUES', 'The results of Intl.supportedValuesOf', values),
].join('\n')}`)
console.log(`${likely.size} likely subtags, ${subdivisions.length} subdivisions, ${special.length} special, ${fs.statSync(output).size} bytes`)
