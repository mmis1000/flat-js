// The part of `build-intl-data.cjs` for `Intl.DateTimeFormat`. It formats examples for all combinations of components, and
// turns them into patterns: text with a placeholder and a variant for each field.
const FIELDS = [
    'era', 'year', 'month', 'day', 'weekday', 'dayPeriod', 'hour', 'minute', 'second', 'fractionalSecond', 'timeZoneName', 'relatedYear', 'yearName',
]
const CODE = Object.fromEntries(FIELDS.map((f, i) => [f, String.fromCharCode(0xE010 + i)]))
// Before the text of a range that is from its start, from its end, or shared
const SOURCE = { startRange: '\uE020', endRange: '\uE021', shared: '\uE022' }
const DAY = 86400000

const CALENDARS = [
    'gregory', 'buddhist', 'japanese', 'roc', 'iso8601', 'chinese', 'dangi', 'coptic', 'ethiopic', 'ethioaa', 'hebrew', 'indian', 'persian',
    'islamic-civil', 'islamic-tbla', 'islamic-umalqura',
]
// The months in the order of the names here. Leap months of the lunisolar calendars are not in it.
const MONTHS = {
    coptic: 13, ethiopic: 13, ethioaa: 13, hebrew: ['Tishri', 'Heshvan', 'Kislev', 'Tevet', 'Shevat', 'Adar I', 'Adar', 'Nisan', 'Iyar', 'Sivan', 'Tamuz', 'Av', 'Elul', 'Adar II'],
}
const ERAS = {
    gregory: [-7e13, 1.6e12], buddhist: [1.6e12], roc: [-3e12, 1.6e12], iso8601: [-7e13, 1.6e12], japanese: [-3e12, -1.7e12, -1e12, 1e12, 1.6e12],
    coptic: [-6e13, 1.6e12], ethiopic: [-7e13, 1.6e12], ethioaa: [1.6e12], hebrew: [1.6e12], indian: [1.6e12], persian: [1.6e12], chinese: [], dangi: [],
    'islamic-civil': [-5e13, 1.6e12], 'islamic-tbla': [-5e13, 1.6e12], 'islamic-umalqura': [-5e13, 1.6e12],
}
const STYLES = ['full', 'long', 'medium', 'short']
const WEEKDAYS = [undefined, 'short', 'long', 'narrow']
const MONTH_WIDTHS = [undefined, 'numeric', 'short', 'long', 'narrow']
const TIMES = [['hour'], ['hour', 'minute'], ['hour', 'minute', 'second'], ['minute'], ['minute', 'second'], ['second']]

const isNumeric = text => /^\d+$/.test(text)

/** Lists of names without repetitions */
class Names {
    lists = []
    index(values) {
        const text = JSON.stringify(values)
        const found = this.lists.findIndex(l => JSON.stringify(l) === text)
        return found >= 0 ? found : this.lists.push(values) - 1
    }
}
/** Strings without repetitions, and the numbers of the used ones */
function pool(patterns) {
    const strings = [...new Set(patterns)]
    return [strings, patterns.map(p => strings.indexOf(p))]
}
const pick = (parts, type) => parts.find(p => p.type === type)?.value

const monthDates = {}
// One date with a small day number for each month, and two years without a leap month before the present
function datesOf(calendar) {
    if (monthDates[calendar]) return monthDates[calendar]
    const names = MONTHS[calendar]
    const month = new Intl.DateTimeFormat('en', { calendar, month: names instanceof Array ? 'long' : 'numeric', day: 'numeric', timeZone: 'UTC', numberingSystem: 'latn' })
    const count = names instanceof Array ? names.length : names ?? 12
    const months = Array(count)
    const days = []
    for (let i = 0; i < 1500; i++) {
        const t = Date.UTC(2021, 0, 1, 14, 5, 6, 789) + i * DAY
        const parts = month.formatToParts(t)
        const [m, d] = [pick(parts, 'month'), +pick(parts, 'day')]
        const at = names instanceof Array ? names.indexOf(m) : +m - 1
        if (at >= 0 && d === 3) months[at] ??= t
        if (days.length < 31 && d === days.length + 1) days.push(t)
    }
    if (Object.keys(months).length !== count) throw new Error(`${calendar}: ${Object.keys(months)}`)
    return monthDates[calendar] = { months, days, eras: ERAS[calendar] }
}

function dates(locale) {
    const format = options => new Intl.DateTimeFormat(locale, { timeZone: 'UTC', numberingSystem: 'latn', ...options })
    const sections = {}
    let gregory
    let generic
    for (const calendar of CALENDARS) {
        const { months, days, eras } = datesOf(calendar)
        const base = months[0]
        const names = Object.fromEntries(['era', 'month', 'day', 'weekday'].map(f => [f, new Names()]))
        const variant = (field, values) => {
            const shared = gregory?.names[field].lists.findIndex(l => JSON.stringify(l) === JSON.stringify(values)) ?? -1
            return shared >= 0 ? String.fromCharCode(65 + shared) : String.fromCharCode(97 + names[field].index(values))
        }
        const patternOf = f => {
            const parts = f.formatToParts(base)
            const values = (type, list) => list.map(t => pick(f.formatToParts(t), type))
            return parts.map(({ type, value }) => {
                if (type === 'literal') return value
                if (type === 'relatedYear' || type === 'yearName') return `${CODE[type]}1`
                if (type === 'year') return CODE.year + (isNumeric(value) ? value.length === 2 ? '2' : '1' : 'h')
                if (type === 'day') return CODE.day + (isNumeric(value) ? value.length : variant('day', values('day', days)))
                if (type === 'month') return CODE.month + (isNumeric(value) ? value.length : variant('month', values('month', months)))
                if (type === 'weekday') return CODE.weekday + variant('weekday', values('weekday', [3, 4, 5, 6, 7, 8, 9].map(d => d * DAY + DAY / 2)))
                if (type === 'era') return CODE.era + variant('era', values('era', eras))
                throw new Error(type)
            }).join('')
        }
        const patterns = []
        for (const weekday of WEEKDAYS) for (const era of [undefined, 'short']) for (const year of [undefined, 'numeric']) {
            for (const month of MONTH_WIDTHS) for (const day of [undefined, 'numeric']) {
                if (locale === 'te' && calendar !== 'gregory' && year && month === 'long' && !day) {
                    // Node.js crashes on this one
                    patterns.push(`${patternOf(format({ calendar, month }))} ${CODE.year}1`)
                    continue
                }
                patterns.push(weekday || era || year || month || day ? patternOf(format({ calendar, weekday, era, year, month, day })) : '')
            }
        }
        const styles = STYLES.map(dateStyle => patternOf(format({ calendar, dateStyle })))
        const section = { patterns, styles }
        // The names of eras for each width
        section.eras = eras.length === 0 ? '' : ['short', 'long', 'narrow'].map(era => {
            const f = format({ calendar, era, year: 'numeric', month: 'long', day: 'numeric' })
            return variant('era', eras.map(t => pick(f.formatToParts(t), 'era')))
        }).join('')
        if (calendar === 'chinese' || calendar === 'dangi') {
            // How a leap month looks: the second month of 2023, as a number and in words
            const f = month => pick(format({ calendar, month, day: 'numeric' }).formatToParts(Date.UTC(2023, 2, 25)), 'month')
            const g = month => pick(format({ calendar, month, day: 'numeric' }).formatToParts(Date.UTC(2023, 1, 25)), 'month')
            section.leap = ['numeric', 'long'].map(m => f(m).replace(g(m), '\uE000'))
            const cycle = format({ calendar, year: 'numeric' })
            section.cycle = Array.from({ length: 60 }, (_, i) => pick(cycle.formatToParts(Date.UTC(1984 + i, 6, 1)), 'yearName'))
            if (section.cycle.includes(undefined)) delete section.cycle
        }
        section.names = Object.fromEntries(Object.entries(names).map(([k, v]) => [k, v.lists]))
        if (calendar === 'gregory') gregory = { names, patterns, section }
        if (calendar === 'buddhist') generic = section
        sections[calendar] = section
    }
    // Most calendars have the patterns of the general one
    for (const calendar of CALENDARS) {
        const s = sections[calendar]
        if (calendar === 'gregory' || calendar === 'buddhist') continue
        s.changes = s.patterns.flatMap((p, i) => p === generic.patterns[i] ? [] : [i, p])
    }
    for (const calendar of CALENDARS) {
        const s = sections[calendar]
        const all = pool(s.patterns)
        const changes = s.changes && pool(s.changes.filter((_, i) => i % 2))
        if (changes && changes[0].length < all[0].length) {
            s.patterns = changes
            s.changes = s.changes.filter((_, i) => i % 2 === 0)
        } else {
            s.patterns = all
            delete s.changes
        }
    }
    // Node.js crashes on some of these for Telugu, which has the same patterns in both calendars
    const ranges = Object.fromEntries(['gregory', 'buddhist'].map(c => [c, dateRanges(format, locale === 'te' ? 'gregory' : c)]))
    return { sections, time: times(format), ranges }
}

/** The patterns of ranges with a source in front of each part, without variants of the fields */
const rangePattern = parts => {
    let source
    let text = ''
    for (const p of parts) {
        if (p.source !== source) text += SOURCE[source = p.source]
        text += p.type === 'literal' ? p.value : CODE[p.type] + (isNumeric(p.value) ? p.value.length === 2 ? 2 : 1 : 'x')
    }
    return text
}
function dateRanges(format, calendar) {
    const start = Date.UTC(2021, 0, 3, 12)
    const ends = [Date.UTC(2022, 1, 5, 12), Date.UTC(2021, 1, 5, 12), Date.UTC(2021, 0, 5, 12)]
    const result = []
    for (const weekday of WEEKDAYS.slice(0, 3)) for (const era of [undefined, 'short']) for (const year of [undefined, 'numeric']) {
        for (const month of MONTH_WIDTHS.slice(0, 4)) for (const day of [undefined, 'numeric']) {
            const f = weekday || era || year || month || day ? format({ calendar, weekday, era, year, month, day }) : undefined
            for (const end of ends) result.push(f ? rangePattern(f.formatRangeToParts(start, end)) : '')
        }
    }
    for (const dateStyle of STYLES) {
        const f = format({ calendar, dateStyle })
        for (const end of ends) result.push(rangePattern(f.formatRangeToParts(start, end)))
    }
    return pool(result)
}

function times(format) {
    const names = new Names()
    const hours = Array.from({ length: 24 }, (_, h) => Date.UTC(2023, 0, 3, h, 5, 6, 789))
    // Names of the hours of a day, and with a zero minute if that is different
    const periods = f => {
        const read = add => hours.map(t => pick(f.formatToParts(t + add), 'dayPeriod'))
        const [plain, exact] = [read(0), read(-306789)]
        if (plain.every((v, i) => v === plain[i < 12 ? 0 : 12])) return [plain[0], plain[12]]
        return JSON.stringify(plain) === JSON.stringify(exact) ? plain : [...plain, ...exact]
    }
    const base = Date.UTC(2023, 0, 3, 5, 5, 6, 789)
    const patternOf = options => {
        const f = format(options)
        return f.formatToParts(base).map(({ type, value }) => {
            if (type === 'literal') return value
            if (type === 'dayPeriod') return CODE.dayPeriod + String.fromCharCode(97 + names.index(periods(f)))
            if (type === 'timeZoneName' || type === 'fractionalSecond') return `${CODE[type]}1`
            return CODE[type] + (isNumeric(value) ? value.length : 'x')
        }).join('')
    }
    // Asking for the usual kind of hours changes some patterns, so the option is only used for the other kind
    const usual = format({ hour: 'numeric' }).resolvedOptions().hour12
    const cycles = [true, false].map(hour12 => hour12 === usual ? undefined : hour12)
    const pickOptions = keys => Object.fromEntries(keys.map(k => [k, 'numeric']))
    const zones = [undefined, 'short', 'long']
    // For both kinds of hours: each combination without a zone, with a short one and with a long one
    const patterns = cycles.map(hour12 => zones.map(timeZoneName => TIMES.map(t => patternOf({ ...pickOptions(t), hour12, timeZoneName }))))
    const dayPeriods = ['short', 'long', 'narrow'].map(dayPeriod => [
        ...TIMES.slice(0, 3).map(t => patternOf({ ...pickOptions(t), hour12: true, dayPeriod })), patternOf({ dayPeriod }),
    ])
    const styles = cycles.map(hour12 => STYLES.map(timeStyle => patternOf({ timeStyle, hour12 })))
    // How a date (U+E000) and a time (U+E001) are put together
    const joinOf = (date, time) => {
        const text = options => format(options).format(base)
        const whole = text({ ...date, ...time })
        const result = whole.replace(text(date), '\uE000').replace(text(time), '\uE001')
        return result.includes('\uE000') && result.includes('\uE001') ? result : undefined
    }
    const known = (join, name) => {
        if (join === undefined) throw new Error(`Unknown pattern for a date with a time: ${JSON.stringify(name)}`)
        return join
    }
    const time = { hour: 'numeric', minute: 'numeric' }
    const dates = [...['numeric', 'short', 'long'].map(month => ({ year: 'numeric', month, day: 'numeric' }))]
    dates.push({ ...dates[2], weekday: 'long' })
    const join = dates.map(date => known(joinOf(date, time), date))
    const styleJoin = STYLES.map(dateStyle => known(joinOf({ dateStyle }, { timeStyle: 'short' }), dateStyle))
    // A weekday with a time has its own patterns
    const weekdays = cycles.map(hour12 => ['short', 'long'].map(weekday =>
        TIMES.slice(0, 3).map(t => joinOf({ weekday }, { ...pickOptions(t), hour12 }) ?? null)))
    const start = Date.UTC(2023, 0, 3, 2, 5, 6)
    const ends = [Date.UTC(2023, 0, 3, 15, 7, 6), Date.UTC(2023, 0, 3, 3, 7, 6), Date.UTC(2023, 0, 3, 2, 7, 6), Date.UTC(2023, 0, 3, 2, 5, 8)]
    // Ranges put a date and a time together in another way
    const rangeJoin = dates.map(date => {
        const text = options => format(options).formatRange(start, ends[1])
        const result = text({ ...date, ...time }).replace(format(date).format(start), '\uE000').replace(text(time), '\uE001')
        return result.length < 12 && /\uE000.*\uE001|\uE001.*\uE000/.test(result) ? result : 0
    })
    const ranges = cycles.map(hour12 => zones.slice(0, 2).map(timeZoneName => TIMES.slice(0, 3).map(t => {
        const f = format({ ...pickOptions(t), hour12, timeZoneName })
        return ends.map(end => rangePattern(f.formatRangeToParts(start, end)))
    })))
    const fallback = [{ year: 'numeric' }, { ...dates[0], ...time }].map(o =>
        format(o).formatRangeToParts(0, 1e12).filter(p => p.source === 'shared').map(p => p.value).join(''))
    return {
        patterns, dayPeriods, styles, join, styleJoin, weekdays, ranges, rangeJoin, fallback, names: names.lists,
        fraction: patternOf({ second: 'numeric', fractionalSecondDigits: 3 }),
    }
}

// Zones with a newer name than the one in ICU
const NEW_ZONES = ('Africa/Asmara America/Argentina/Buenos_Aires America/Argentina/Catamarca America/Argentina/Cordoba America/Argentina/Jujuy '
    + 'America/Argentina/Mendoza America/Atikokan America/Indiana/Indianapolis America/Kentucky/Louisville America/Nuuk Asia/Ho_Chi_Minh '
    + 'Asia/Kathmandu Asia/Kolkata Asia/Yangon Atlantic/Faroe Europe/Kyiv Pacific/Chuuk Pacific/Kanton Pacific/Pohnpei UTC').split(' ')
const ZONES = [...new Set([...Intl.supportedValuesOf('timeZone'), ...NEW_ZONES])]

/** The names of each zone, and how offsets look */
function zones(locale) {
    const show = (timeZone, timeZoneName, date) => pick(new Intl.DateTimeFormat(locale, { timeZone, timeZoneName, numberingSystem: 'latn' })
        .formatToParts(date), 'timeZoneName')
    const [winter, summer] = [Date.UTC(2024, 0, 1), Date.UTC(2024, 6, 1)]
    const names = ZONES.map(zone => {
        const offset = date => +new Date(new Date(date).toLocaleString('en-US', { timeZone: zone }) + ' UTC')  - date
        const dates = offset(winter) <= offset(summer) ? [winter, summer] : [summer, winter]
        // Names that are only an offset are left out
        const name = (width, offsets) => dates.map(d => {
            const text = show(zone, width, d)
            return text === show(zone, offsets, d) ? 0 : text
        })
        const generic = show(zone, 'longGeneric', winter)
        const short = show(zone, 'shortGeneric', winter)
        return [...name('long', 'longOffset'), ...name('short', 'shortOffset'), generic, /^[\p{Lu}.]{1,8}$/u.test(short) ? short : 0]
    })
    const gmt = ['shortOffset', 'longOffset'].flatMap(width => ['+05:30', '-05:30'].map(zone =>
        show(zone, width, 0).replace(/0?5/, CODE.hour).replace('30', CODE.minute)))
    // Nothing, for zones with a name and for those that are an offset
    const zero = [['Africa/Abidjan', 'shortOffset'], ['Africa/Abidjan', 'longOffset'], ['+00:00', 'short'], ['+00:00', 'long']]
    return { names, gmt: [...gmt, ...zero.map(z => show(...z, 0))] }
}

module.exports = { dates, zones, ZONES }
