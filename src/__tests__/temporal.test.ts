import { createSession } from '../embed/node'
import { evalRustVm } from '../rust-vm'

// The Rust VM only. Test262 covers the API; these are the parts that the VM brings itself.
describe('Temporal', () => {
    const evaluate = (source: string) => evalRustVm(source)

    test('zones keep the offsets from before their current rule', () => {
        // Troll had no daylight saving time before 2005, and Egypt none from 2015 to 2022
        expect(evaluate(`["1950-07-01[Antarctica/Troll]", "2010-07-01[Antarctica/Troll]", "2021-07-05[Africa/Cairo]", "2090-07-05[Africa/Cairo]"]
            .map((s) => Temporal.ZonedDateTime.from(s).offset).join()`)).toBe('+00:00,+02:00,+02:00,+03:00')
    })

    test('transitions follow the rule of the zone for ever', () => {
        expect(evaluate(`const z = Temporal.ZonedDateTime.from("2100-01-01[Europe/Paris]");
            [z.getTimeZoneTransition("next"), z.getTimeZoneTransition("previous")].join()`))
            .toBe('2100-03-28T03:00:00+02:00[Europe/Paris],2099-10-25T02:00:00+01:00[Europe/Paris]')
    })

    test('a repeated local time and a skipped one', () => {
        expect(evaluate(`["earlier", "later"].flatMap((disambiguation) => ["2024-11-03T01:30", "2024-03-10T02:30"].map((s) =>
            Temporal.PlainDateTime.from(s).toZonedDateTime("America/New_York", { disambiguation }).toString({ timeZoneName: "never" }))).join()`))
            .toBe('2024-11-03T01:30:00-04:00,2024-03-10T01:30:00-05:00,2024-11-03T01:30:00-05:00,2024-03-10T03:30:00-04:00')
    })

    test('calendars', () => {
        expect(evaluate(`["chinese", "hebrew", "islamic-umalqura", "persian", "japanese", "ethiopic"].map((c) => {
            const d = Temporal.PlainDate.from("2025-08-01").withCalendar(c);
            return [d.era, d.year, d.monthCode, d.day].join(" ");
        }).join()`)).toBe(' 2025 M06L 8,am 5785 M11 7,ah 1447 M02 7,ap 1404 M05 10,reiwa 2025 M08 1,am 2017 M11 25')
    })

    test('rounds weeks from the end of the months', () => {
        expect(evaluate(`Temporal.PlainDate.from("2020-01-01").until("2021-03-03", { largestUnit: "year", smallestUnit: "week", roundingMode: "halfTrunc" }).toString()`))
            .toBe('P1Y2M')
    })

    test('the clock of the host drives Temporal.Now', async () => {
        const own = await createSession({ now: () => 1e12 })
        expect(await own.evaluate('Temporal.Now.instant().toString()')).toBe('2001-09-09T01:46:40Z')
    })
})

describe('conversions of arguments', () => {
    test('constructors of primitives convert objects when they are callbacks', () => {
        expect(evalRustVm(`class S extends String {}
            const o = { toString: () => "x", valueOf: () => 4 };
            [[o].map(String)[0], [o].map(Number)[0], Array.from([o], BigInt)[0], String.call(null, o), new S(o).length].join()`)).toBe('x,4,4,x,1')
    })

    test('large integers print the shortest digits', () => {
        expect(evalRustVm('[94619700096011088, 9007199254740991, 2 ** 60, 20516400000028.0625].join()'))
            .toBe('94619700096011090,9007199254740991,1152921504606847000,20516400000028.062')
    })
})

// `Temporal` is made when a program first uses it. A program must not be able to tell.
describe('the global Temporal', () => {
    const cases: [source: string, result: unknown][] = [
        ['const d = Object.getOwnPropertyDescriptor(globalThis, "Temporal"); [d.get, typeof d.value, d.writable, d.enumerable, d.configurable].join()', ',object,true,false,true'],
        ['Temporal = 5; Temporal + Object.getOwnPropertyDescriptor(globalThis, "Temporal").value', 10],
        ['delete globalThis.Temporal; Object.freeze(globalThis); typeof Temporal', 'undefined'],
        ['function Temporal() { return 1 } Object.getOwnPropertyDescriptors(globalThis).Temporal.value()', 1],
        ['var Temporal; typeof Temporal.Now', 'object'],
        ['Object.freeze(globalThis); typeof Temporal.Now', 'object'],
        ['var o = Object.create(globalThis); o.Temporal = 4; o.Temporal + typeof Temporal', '4object'],
        ['Math.floor = () => 9; Object.defineProperty = null; Temporal.PlainDate.from("2020-02-03").dayOfYear', 34],
    ]
    test.each(cases)('%s', (source, result) => expect(evalRustVm(source)).toBe(result))
})

test('var finds an accessor of the global object', () => {
    expect(evalRustVm('Object.defineProperty(globalThis, "x", { get() { return 7 }, configurable: true }); (0, eval)("var x; x")')).toBe(7)
})
