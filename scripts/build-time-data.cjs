// Writes `crates/flat-js-vm/src/time_data.rs`: the time zones, and the calendars that no formula describes.
// The data comes from a Chromium-based browser, whose Temporal has the IANA and Unicode datasets built in:
//     node scripts/build-time-data.cjs "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe"
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { execFileSync } = require('node:child_process')

const root = path.resolve(__dirname, '..')
const tests = path.join(root, 'node_modules/test262/test/intl402')
const output = path.join(root, 'crates/flat-js-vm/src/time_data.rs')
const LAST_YEAR = 2110

/** Runs in the browser */
function collect(names, lastYear) {
    const all = [...new Set([...names, ...Intl.supportedValuesOf('timeZone')])].sort()
    const zones = []
    const first = -8640000000000000000n
    for (const name of all) {
        const start = new Temporal.ZonedDateTime(first, name)
        let zone = zones.find(z => z.start.equals(start))
        if (!zone) {
            zone = { start, offset: start.offsetNanoseconds / 1e9, names: [], transitions: [] }
            zones.push(zone)
            let at = start
            while ((at = at.getTimeZoneTransition('next')) !== null && at.year < lastYear) {
                zone.transitions.push([at.epochMilliseconds / 1000, at.offsetNanoseconds / 1e9])
            }
        }
        zone.names.push(name)
    }
    const epoch = new Temporal.PlainDate(1970, 1, 1)
    const newYear = (calendar, year) => Temporal.PlainDate.from({ calendar, year, month: 1, day: 1 })
    const days = date => date.withCalendar('iso8601').since(epoch).days
    const years = (calendar, from, to) => {
        const list = []
        for (let year = from; year <= to; year++) {
            const date = newYear(calendar, year)
            const lengths = []
            let leap = 0
            for (let month = 1; month <= date.monthsInYear; month++) {
                const { monthCode, daysInMonth } = date.with({ month })
                lengths.push(daysInMonth)
                if (monthCode.endsWith('L')) leap = month
            }
            list.push({ start: days(date), lengths, leap })
        }
        return list
    }
    const persian = []
    for (let year = 1; year <= 5000; year++) persian.push(days(newYear('persian', year)))
    return {
        source: navigator.userAgent.match(/Chrome\/\d+/)[0],
        zones: zones.map(({ offset, names, transitions }) => ({ offset, names, transitions })),
        primary: Intl.supportedValuesOf('timeZone'),
        chinese: years('chinese', 1900, 2100),
        dangi: years('dangi', 1900, 2100),
        umalqura: years('islamic-umalqura', 1300, 1600),
        persian,
    }
}

function runInBrowser(browser, source) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'time-data-'))
    try {
        const page = path.join(dir, 'page.html')
        fs.writeFileSync(page, `<!doctype html><meta charset=utf-8><pre id=out></pre><script>out.textContent = JSON.stringify(${source})</script>`)
        const html = execFileSync(browser, [
            '--headless', '--disable-gpu', '--no-first-run', '--disable-background-networking', '--disable-extensions',
            `--user-data-dir=${path.join(dir, 'profile')}`, '--timeout=100000', '--dump-dom', `file:///${page.replace(/\\/g, '/')}`,
        ], { encoding: 'utf8', maxBuffer: 1 << 28, stdio: ['ignore', 'pipe', 'ignore'] })
        const text = html.slice(html.indexOf('<pre id="out">') + 14, html.indexOf('</pre>'))
        return JSON.parse(text.replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&'))
    } finally {
        fs.rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 })
    }
}

// --- Time zones ---

const DAY = 86400
/**
 * `[month, week, weekday, seconds]` as in a POSIX TZ string: week 5 is the last one, and the time is local. `shift` is
 * for rules such as 24:00 on the last Thursday.
 */
function describe(epoch, offsetBefore, shift) {
    const local = epoch + offsetBefore
    const start = (Math.floor(local / DAY) + shift) * DAY
    const date = new Date(start * 1000)
    const [day, last] = [date.getUTCDate(), new Date(Date.UTC(date.getUTCFullYear(), date.getUTCMonth() + 1, 0)).getUTCDate()]
    const weeks = [Math.ceil(day / 7)]
    if (day + 7 > last) weeks.push(5)
    return { month: date.getUTCMonth() + 1, weeks, weekday: date.getUTCDay(), seconds: local - start }
}
function ruleTime(year, [month, week, weekday, seconds]) {
    const first = new Date(Date.UTC(year, month - 1, 1))
    let day = 1 + (weekday - first.getUTCDay() + 7) % 7 + (week - 1) * 7
    const last = new Date(Date.UTC(year, month, 0)).getUTCDate()
    while (day > last) day -= 7
    return Date.UTC(year, month - 1, day) / 1000 + seconds
}
/** The rule that zones with daylight saving time follow for ever, and the transitions before it */
function splitRule(zone) {
    const { transitions } = zone
    const before = i => (i ? transitions[i - 1][1] : zone.offset)
    if (!transitions.length || new Date(transitions.at(-1)[0] * 1000).getUTCFullYear() < LAST_YEAR - 2) return { explicit: transitions, rule: null }
    const rule = []
    for (const at of [transitions.length - 2, transitions.length - 1]) {
        for (const shift of [0, -1, 1]) {
            const same = []
            for (let i = at; i > at - 40; i -= 2) same.push(describe(transitions[i][0], before(i), shift))
            const [{ month, weekday, seconds }] = same
            const week = [1, 2, 3, 4, 5].find(w => same.every(s => s.weeks.includes(w)))
            if (!week || same.some(s => s.month !== month || s.weekday !== weekday || s.seconds !== seconds)) continue
            rule.push({ when: [month, week, weekday, seconds], offset: transitions[at][1] })
            break
        }
        if (rule.length === 0 || at === transitions.length - 1 && rule.length === 1) throw new Error(`No rule for ${zone.names}`)
    }
    // In the order of the year
    rule.sort((a, b) => a.when[0] - b.when[0])
    let start = transitions.length
    while (start > 0) {
        const [epoch, offset] = transitions[start - 1]
        const year = new Date(epoch * 1000).getUTCFullYear()
        if (!rule.some(r => r.offset === offset && [year - 1, year, year + 1].some(y => ruleTime(y, r.when) - before(start - 1) === epoch))) break
        start--
    }
    // The rule starts with the last explicit transition
    return { explicit: transitions.slice(0, start + 1), rule }
}

function writeZones({ zones, primary }) {
    const old = new Set([...fs.readFileSync(path.join(tests, 'Temporal/ZonedDateTime/links-backward.js'), 'utf8').matchAll(/^ {2}"([^"]+)",/gm)].map(m => m[1]))
    const primaryName = ({ names }) => {
        if (names.includes('UTC')) return 'UTC'
        // Browsers keep old spellings, but ECMA-402 wants the current name of the IANA database
        const known = names.filter(name => primary.includes(name))
        return known.find(name => !old.has(name)) ?? names.find(name => !old.has(name)) ?? known[0] ?? names[0]
    }
    const data = []
    const varint = n => {
        for (; n >= 128; n = Math.floor(n / 128)) data.push(n % 128 + 128)
        data.push(n)
    }
    const signed = n => varint(n < 0 ? -2 * n - 1 : 2 * n)
    const places = new Map()
    const names = []
    for (const zone of zones) {
        const key = JSON.stringify([zone.offset, zone.transitions])
        if (!places.has(key)) {
            places.set(key, data.length)
            const { explicit, rule } = splitRule(zone)
            const offsets = [...new Set([zone.offset, ...explicit.map(t => t[1]), ...(rule ?? []).map(r => r.offset)])]
            varint(offsets.length)
            offsets.forEach(signed)
            varint(rule ? 1 : 0)
            for (const { when: [month, week, weekday, seconds], offset } of rule ?? []) {
                data.push(month, week, weekday)
                signed(seconds)
                varint(offsets.indexOf(offset))
            }
            varint(explicit.length)
            let last = 0
            explicit.forEach(([epoch, offset], i) => {
                const delta = epoch - last
                last = epoch
                const tail = offsets.indexOf(offset)
                if (i === 0) {
                    signed(delta)
                    varint(tail)
                } else {
                    // Nearly all are full quarters of an hour after the previous one
                    const quarters = delta % 900 === 0
                    varint(((quarters ? delta / 900 : delta) * offsets.length + tail) * 2 + (quarters ? 0 : 1))
                }
            })
        }
        const main = primaryName(zone)
        for (const name of zone.names) names.push({ name, main, place: places.get(key) })
    }
    const order = (a, b) => (a < b ? -1 : a > b ? 1 : 0)
    names.sort((a, b) => order(a.name.toLowerCase(), b.name.toLowerCase()))
    const index = new Map(names.map(({ name }, i) => [name, i]))
    return { data, names: names.map(({ name, main, place }) => `(${JSON.stringify(name)}, ${index.get(main)}, ${place})`) }
}

// --- Calendars ---

const daysOf = (year, month, day) => Date.UTC(year, month - 1, day) / 86400000
/** Bits 0..13: which months have 30 days. Bits 13..17: the leap month. From bit 17: the new year, in days after January 19th. */
const lunisolar = years => years.map(({ start, lengths, leap }, i) => {
    let bits = 0
    lengths.forEach((n, m) => { if (n === 30) bits |= 1 << m })
    const late = start - daysOf(1900 + i, 1, 19)
    if (late < 0 || late > 35 || lengths.some(n => n !== 29 && n !== 30)) throw new Error('Unexpected lunisolar year')
    return bits | leap << 13 | late << 17
})
const lunar = years => years.map(({ lengths }) => lengths.reduce((bits, n, m) => bits | (n === 30 ? 1 << m : 0), 0))

function main() {
    const browser = process.argv[2]
    if (!browser) throw new Error('Pass the path of a Chromium-based browser')
    const listed = fs.readFileSync(path.join(tests, 'DateTimeFormat/timezone-case-insensitive.js'), 'utf8')
    const names = [...listed.slice(listed.indexOf('['), listed.indexOf('];')).matchAll(/"([^"]+)"/g)].map(m => m[1])
    const data = runInBrowser(browser, `(${collect})(${JSON.stringify(names)}, ${LAST_YEAR})`)
    const zones = writeZones(data)
    // The 33-year cycle is right except in these years, which start one day earlier
    const cycle = year => 365 * (year - 1) + Math.floor((8 * year + 21) / 33)
    const persianEpoch = data.persian[0] - cycle(1)
    const exceptions = []
    data.persian.forEach((start, i) => {
        const late = start - persianEpoch - cycle(i + 1)
        if (late === -1) exceptions.push(i + 1)
        else if (late !== 0) throw new Error(`Unexpected Persian year ${i + 1}`)
    })
    const lines = (list, size) => {
        const out = []
        for (let i = 0; i < list.length; i += size) out.push('    ' + list.slice(i, i + size).join(', ') + ',')
        return out.join('\n')
    }
    fs.writeFileSync(output, `//! Generated by \`scripts/build-time-data.cjs\` from the IANA and Unicode data of ${data.source}.

/// Time zone names in lower-case order: \`(name, index of the primary name, offset in ZONE_DATA)\`
#[rustfmt::skip]
pub static ZONE_NAMES: &[(&str, u16, u32)] = &[
${lines(zones.names, 4)}
];

/// Offsets, rule and transitions of each zone, see \`Zone::read\`
#[rustfmt::skip]
pub static ZONE_DATA: &[u8] = &[
${lines(zones.data, 32)}
];

/// Chinese years from 1900. Bits 0..13: which months have 30 days. Bits 13..17: the leap month, or 0.
/// From bit 17: the days from January 19th to the new year.
#[rustfmt::skip]
pub static CHINESE: &[u32] = &[
${lines(lunisolar(data.chinese), 16)}
];

/// Korean years, like \`CHINESE\`
#[rustfmt::skip]
pub static DANGI: &[u32] = &[
${lines(lunisolar(data.dangi), 16)}
];

/// Which months of the years from 1300 AH have 30 days
#[rustfmt::skip]
pub static UMALQURA: &[u16] = &[
${lines(lunar(data.umalqura), 16)}
];
/// The first day of 1300 AH, in days since 1970
pub const UMALQURA_START: i64 = ${data.umalqura[0].start};

/// Persian years that start one day before the 33-year cycle says
#[rustfmt::skip]
pub static PERSIAN_EXCEPTIONS: &[u16] = &[
${lines(exceptions, 16)}
];
pub const PERSIAN_EPOCH: i64 = ${persianEpoch};
`)
    console.log(`Generated ${output}: ${zones.names.length} zone names, ${zones.data.length} bytes of transitions`)
}
main()
