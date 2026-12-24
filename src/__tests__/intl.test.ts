import { evalRustVm } from '../rust-vm'

// Test262 covers the API. These are examples of the data, which are what other engines show.
describe('Intl', () => {
    const cases: [source: string, result: unknown][] = [
        ['new Intl.NumberFormat("de", { style: "currency", currency: "EUR" }).format(-1234567.891)', "-1.234.567,89\u00a0€"],
        ['new Intl.NumberFormat("en-IN").format(12345678.9)', "1,23,45,678.9"],
        ['new Intl.NumberFormat("ja", { notation: "compact" }).format(123456789)', "1.2億"],
        ['new Intl.NumberFormat("fr", { style: "unit", unit: "kilometer-per-hour", unitDisplay: "long" }).format(2)', "2\u00a0kilomètres par heure"],
        ['new Intl.NumberFormat("en").format(12345678901234567890n)', "12,345,678,901,234,567,890"],
        ['new Intl.NumberFormat("en", { maximumFractionDigits: 20 }).format("0.1234567890123456789")', "0.1234567890123456789"],
        ['["one", 1, 2, 5, 21].map((n) => new Intl.PluralRules("ru").select(n)).join()', "other,one,few,many,one"],
        ['[1, 2, 3, 11, 22].map((n) => new Intl.PluralRules("en", { type: "ordinal" }).select(n)).join()', "one,two,few,other,two"],
        ['new Intl.DateTimeFormat("de", { dateStyle: "full", timeStyle: "long", timeZone: "Europe/Berlin" }).format(1e12)', "Sonntag, 9. September 2001 um 03:46:40 MESZ"],
        ['new Intl.DateTimeFormat("en", { hour: "numeric", minute: "numeric", timeZone: "UTC" }).format(0)', "12:00 AM"],
        ['new Intl.DateTimeFormat("ja-u-ca-japanese", { dateStyle: "long", timeZone: "UTC" }).format(1e12)', "平成13年9月9日"],
        ['new Intl.DateTimeFormat("ar-EG", { dateStyle: "medium", timeZone: "UTC" }).format(1e12)', "٠٩\u200f/٠٩\u200f/٢٠٠١"],
        ['new Intl.DateTimeFormat("en", { month: "short", day: "numeric", timeZone: "UTC" }).formatRange(0, 3e9).replace(/\\s/g, " ")', "Jan 1 – Feb 4"],
        ['new Intl.ListFormat("es").format(["uvas", "higos", "iglesias"])', "uvas, higos e iglesias"],
        ['new Intl.ListFormat("en", { type: "disjunction" }).format(["a", "b", "c"])', "a, b, or c"],
        ['new Intl.RelativeTimeFormat("en", { numeric: "auto" }).format(-1, "day")', "yesterday"],
        ['new Intl.RelativeTimeFormat("pl").format(3, "months")', "za 3 miesiące"],
        ['new Intl.DurationFormat("en", { style: "digital" }).format({ hours: 1, minutes: 2, seconds: 3, milliseconds: 450 })', "1:02:03.45"],
        ['new Intl.DurationFormat("fr", { style: "long" }).format({ days: 1, hours: 5 })', "1\u00a0jour et 5\u00a0heures"],
        ['new Intl.DisplayNames("fr", { type: "region" }).of("DE")', "Allemagne"],
        ['new Intl.DisplayNames("en", { type: "language" }).of("zh-Hant-TW")', "Chinese (Traditional, Taiwan)"],
        ['["z", "ö", "a", "Å", "ä"].sort(new Intl.Collator("sv").compare).join("")', "azÅäö"],
        ['["z", "ö", "a", "Å", "ä"].sort(new Intl.Collator("de").compare).join("")', "aÅäöz"],
        ['["a10", "a9", "A9"].sort(new Intl.Collator("en", { numeric: true, caseFirst: "upper" }).compare).join()', "A9,a9,a10"],
        ['["chat", "cz", "dom", "hrad"].sort(new Intl.Collator("cs").compare).join()', "cz,dom,hrad,chat"],
        ['["中", "阿", "国"].sort(new Intl.Collator("zh").compare).join("")', "阿国中"],
        ['["é", "f", "e", "E"].sort((a, b) => a.localeCompare(b)).join("")', "eEéf"],
        ['"résumé".localeCompare("Resume", "en", { sensitivity: "base" })', 0],
        ['"Iiİı".toLocaleLowerCase("tr") + "iı".toLocaleUpperCase("tr")', "ıiiıİI"],
        ['[...new Intl.Segmenter("en").segment("e\\u0301👨‍👩‍👧🇫🇷क्ष")].map((s) => s.index).join()', "0,2,10,14"],
        [`[...new Intl.Segmenter("en", { granularity: "word" }).segment("It's 3.5, ok?")].map((s) => s.segment + (s.isWordLike ? "+" : "")).join("|")`, "It's+| |3.5+|,| |ok+|?"],
        ['[...new Intl.Segmenter("en", { granularity: "sentence" }).segment("Hi there. Is it 3.5? Yes!")].map((s) => s.segment).join("|")', "Hi there. |Is it 3.5? |Yes!"],
        ['[1234.5, new Date(0)].toLocaleString("de", { timeZone: "UTC" })', "1.234,5,1.1.1970, 00:00:00"],
    ]
    test.each(cases)('%s', (source, result) => expect(evalRustVm(source)).toBe(result))

    test('programs cannot change what it uses', () => {
        expect(evalRustVm(`Array.prototype.push = Array.prototype.join = String.prototype.split = Object.keys = RegExp.prototype.exec = null;
            Object.defineProperty(Object.prototype, "1", { set() { throw new Error("used") }, configurable: true });
            new Intl.NumberFormat("de").format(1234.5) + new Intl.DateTimeFormat("fr", { timeZone: "UTC" }).format(0)`)).toBe('1.234,501/01/1970')
    })

    test('it does not touch what the last match left', () => {
        expect(evalRustVm('/(b)/.exec("abc"); new Intl.DateTimeFormat("sv-SE").format(0); RegExp.$1')).toBe('b')
    })
})
