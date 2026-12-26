// Temporal, after the operations of its specification. `temporal.rs` has the time zones, the arithmetic of the
// calendars and the parser of strings.
//
// Values inside: a date is `{ y, m, d }` in the ISO calendar, a time is `{ h, mi, s, ms, us, ns }`, a date and time is
// `{ date, time }`, and a span of time is a BigInt of nanoseconds.
(function temporalJs() {
    "use strict";
    // Captured before user code can replace them; see scripts/check-vm-builtins.cjs
    const { isObj, toStr, toPrim, createData } = __vm__.lib;
    const vmCall = __vm__.call;
    const vmDefineBuiltin = __vm__.defineBuiltin;
    const defineAccessor = __vm__.defineAccessor;
    const setMeta = __vm__.setMeta;
    const makeRecord = __vm__.makeRecord;
    const recordOf = __vm__.recordOf;
    const findZone = __vm__.findZone;
    const zoneOffset = __vm__.zoneOffset;
    const timeZone = __vm__.timeZone;
    const zoneTransition = __vm__.zoneTransition;
    const calendarDate = __vm__.calendarDate;
    const calendarYear = __vm__.calendarYear;
    const parseDate = __vm__.parseDate;
    const parseDuration = __vm__.parseDuration;
    const parseOffset = __vm__.parseOffset;
    const slotOf = __vm__.slotOf;
    const defineProperty = Object.defineProperty;
    const objectCreate = Object.create;
    const objectKeys = Object.keys;
    const mathAbs = Math.abs;
    const mathFloor = Math.floor;
    const mathMax = Math.max;
    const mathMin = Math.min;
    const mathTrunc = Math.trunc;
    const NumberCtor = Number;
    const BigIntCtor = BigInt;
    const StringCtor = String;
    const TypeErrorCtor = TypeError;
    const RangeErrorCtor = RangeError;
    const isInteger = Number.isInteger;
    const numberToString = Number.prototype.toString;
    const strCharCodeAt = String.prototype.charCodeAt;
    const strSlice = String.prototype.slice;
    const strToLowerCase = String.prototype.toLowerCase;
    const arrSort = Array.prototype.sort;
    const dateNow = Date.now;
    const dateGetTime = Date.prototype.getTime;
    const symToStringTag = Symbol.toStringTag;
    const SyntaxErrorCtor = SyntaxError;
    const objectProto = Object.prototype;

    const protos = { __proto__: null };
    const protoFor = __vm__.lib.lazyPrototypes("[temporalPrototype]", (kind) => {
        getTemporal();
        return protos[kind];
    });

    // Everything below runs when a program first uses Temporal
    function load() {
        const DAY_NS = 86400000000000n;
        const DAY_NS_NUMBER = 86400000000000;
        const MAX_INSTANT = 8640000000000000000000n;
        const MAX_TIME = 9007199254740992000000000n - 1n;

        function typeError(message) {
            return new TypeErrorCtor(message);
        }
        function rangeError(message) {
            return new RangeErrorCtor(message);
        }

        // --- Units and rounding modes ---

        const UNITS = {
            __proto__: null, year: 0, month: 1, week: 2, day: 3, hour: 4, minute: 5, second: 6, millisecond: 7,
            microsecond: 8, nanosecond: 9,
        };
        const YEAR = 0, MONTH = 1, WEEK = 2, DAY = 3, HOUR = 4, MINUTE = 5, SECOND = 6, NANOSECOND = 9;
        // The option values, with -1 for "auto"
        const UNIT_NAMES = { __proto__: null, auto: -1 };
        const UNIT_KEYS = objectKeys(UNITS);
        const FIELDS = [];
        for (let i = 0; i < UNIT_KEYS.length; i++) {
            UNIT_NAMES[UNIT_KEYS[i]] = i;
            UNIT_NAMES[UNIT_KEYS[i] + "s"] = i;
            createData(FIELDS, i, UNIT_KEYS[i] + "s");
        }
        // Nanoseconds of the units from day on
        const UNIT_NS = [0n, 0n, 0n, DAY_NS, 3600000000000n, 60000000000n, 1000000000n, 1000000n, 1000n, 1n];
        // How many of a unit make the next one
        const UNIT_MAX = [undefined, undefined, undefined, undefined, 24, 60, 60, 1000, 1000, 1000];
        const DATE_UNITS = 1, TIME_UNITS = 2, ALL_UNITS = 3;

        // The modes for the absolute value, and what they become for negative numbers
        const MODES = {
            __proto__: null, ceil: 1, floor: 2, expand: 3, trunc: 4, halfCeil: 5, halfFloor: 6, halfExpand: 7, halfTrunc: 8,
            halfEven: 9,
        };
        const CEIL = 1, FLOOR = 2, EXPAND = 3, TRUNC = 4, HALF_CEIL = 5, HALF_FLOOR = 6, HALF_EXPAND = 7, HALF_TRUNC = 8;
        function negatedMode(mode) {
            if (mode === CEIL) return FLOOR;
            if (mode === FLOOR) return CEIL;
            if (mode === HALF_CEIL) return HALF_FLOOR;
            if (mode === HALF_FLOOR) return HALF_CEIL;
            return mode;
        }
        // Whether an absolute value between two multiples goes to the upper one. `twice` compares the doubled distance from
        // the lower multiple with the step, and `odd` tells if the lower multiple is odd.
        function roundsUp(mode, negative, twice, odd) {
            if (negative) mode = negatedMode(mode);
            if (mode === CEIL || mode === EXPAND) return true;
            if (mode === FLOOR || mode === TRUNC) return false;
            if (twice !== 0) return twice > 0;
            if (mode === HALF_CEIL || mode === HALF_EXPAND) return true;
            if (mode === HALF_FLOOR || mode === HALF_TRUNC) return false;
            return odd;
        }
        function compareBig(a, b) {
            return a < b ? -1 : a > b ? 1 : 0;
        }
        function roundBig(value, step, mode) {
            const negative = value < 0n;
            const abs = negative ? -value : value;
            const rest = abs % step;
            if (rest === 0n) return value;
            const lower = abs / step;
            const result = (roundsUp(mode, negative, compareBig(rest * 2n, step), lower % 2n === 1n) ? lower + 1n : lower) * step;
            return negative ? -result : result;
        }
        // Like for positive numbers also before 1970
        function roundInstant(ns, step, mode) {
            const rest = ((ns % step) + step) % step;
            if (rest === 0n) return ns;
            const lower = (ns - rest) / step;
            const up = roundsUp(mode, false, compareBig(rest * 2n, step), lower % 2n !== 0n);
            return (up ? lower + 1n : lower) * step;
        }
        function signOf(n) {
            return n < 0 ? -1 : n > 0 ? 1 : 0;
        }
        // The quotient of two BigInts as a correctly rounded number
        function divide(a, b) {
            if (b < 0n) {
                a = -a;
                b = -b;
            }
            const negative = a < 0n;
            if (negative) a = -a;
            const whole = a / b;
            let rest = a % b;
            let result;
            if (rest === 0n) {
                result = NumberCtor(whole);
            } else {
                // More bits than a number has, and one that tells if something is left
                let scaled = (a << 128n) / b;
                if ((a << 128n) % b !== 0n) scaled |= 1n;
                result = NumberCtor(scaled) / 340282366920938463463374607431768211456;
            }
            return negative ? -result : result;
        }

        // --- Options ---

        function getOptionsObject(options) {
            if (options === undefined) return objectCreate(null);
            if (isObj(options)) return options;
            throw typeError("The options must be an object");
        }
        // `values` maps the allowed strings to what this file uses
        function getOption(options, name, values, fallback) {
            const value = options[name];
            if (value === undefined) {
                if (fallback === undefined) throw rangeError("The option '" + name + "' is required");
                return fallback;
            }
            const text = toStr(value);
            const found = values[text];
            if (found === undefined) throw rangeError("Invalid value for the option '" + name + "': " + text);
            return found;
        }
        const OVERFLOW = { __proto__: null, constrain: "constrain", reject: "reject" };
        const DISAMBIGUATION = { __proto__: null, compatible: "compatible", earlier: "earlier", later: "later", reject: "reject" };
        const OFFSET = { __proto__: null, prefer: "prefer", use: "use", ignore: "ignore", reject: "reject" };
        const SHOW_CALENDAR = { __proto__: null, auto: "auto", always: "always", never: "never", critical: "critical" };
        const SHOW_ZONE = { __proto__: null, auto: "auto", never: "never", critical: "critical" };
        const SHOW_OFFSET = { __proto__: null, auto: "auto", never: "never" };
        const DIRECTION = { __proto__: null, next: "next", previous: "previous" };
        // `null` stands for an option that was not given
        const NONE = null;
        function getOverflow(options) {
            return getOption(options, "overflow", OVERFLOW, "constrain");
        }
        function getDisambiguation(options) {
            return getOption(options, "disambiguation", DISAMBIGUATION, "compatible");
        }
        function getRoundingMode(options, fallback) {
            return getOption(options, "roundingMode", MODES, fallback);
        }
        function getIncrement(options) {
            const value = options.roundingIncrement;
            if (value === undefined) return 1;
            const n = toIntegerWithTruncation(value);
            if (n < 1 || n > 1000000000) throw rangeError("The rounding increment is out of range");
            return n;
        }
        function checkIncrement(increment, dividend, inclusive) {
            const max = inclusive ? dividend : dividend > 1 ? dividend - 1 : 1;
            if (increment > max || dividend % increment !== 0) throw rangeError("Invalid rounding increment: " + increment);
        }
        function getUnit(options, name) {
            return getOption(options, name, UNIT_NAMES, NONE);
        }
        function checkUnit(unit, group, auto) {
            if (unit === NONE || unit === -1 && auto) return;
            if (unit === -1 || !(group & (unit <= DAY ? DATE_UNITS : TIME_UNITS))) throw rangeError("This unit is not allowed here");
        }
        // A string instead of the options is the smallest unit
        function roundingOptions(options, name) {
            if (options === undefined) throw typeError("The options are required");
            if (typeof options !== "string") return getOptionsObject(options);
            const result = objectCreate(null);
            result[name] = options;
            return result;
        }
        // -1 for "auto"
        function getFractionalDigits(options) {
            const value = options.fractionalSecondDigits;
            if (value === undefined) return -1;
            if (typeof value !== "number") {
                if (toStr(value) !== "auto") throw rangeError("Invalid value for the option 'fractionalSecondDigits'");
                return -1;
            }
            const n = mathFloor(value);
            if (!(n >= 0 && n <= 9)) throw rangeError("Invalid value for the option 'fractionalSecondDigits'");
            return n;
        }
        // How to print seconds: `digits` is -1 for as many as needed and -2 for no seconds at all
        function secondsPrecision(unit, digits) {
            if (unit === MINUTE) return { digits: -2, step: UNIT_NS[MINUTE] };
            if (unit !== NONE) return { digits: (unit - SECOND) * 3, step: UNIT_NS[unit] };
            if (digits === -1) return { digits, step: 1n };
            let step = 1000000000n;
            for (let i = 0; i < digits; i++) step /= 10n;
            return { digits, step };
        }
        const STEP_UNITS = ["day", "hour", "minute", "second", "millisecond", "microsecond", "nanosecond"];

        // --- Conversions ---

        function toIntegerWithTruncation(value) {
            const n = +value;
            if (n !== n || n === Infinity || n === -Infinity) throw rangeError("Expected a finite number");
            return mathTrunc(n) + 0;
        }
        function toPositiveInteger(value) {
            const n = toIntegerWithTruncation(value);
            if (n <= 0) throw rangeError("Expected a positive number");
            return n;
        }
        function toIntegerIfIntegral(value) {
            const n = +value;
            if (!isInteger(n)) throw rangeError("Expected an integer");
            return n + 0;
        }
        function requireString(value, what) {
            if (typeof value !== "string") throw typeError(what + " must be a string");
            return value;
        }
        function pad(n, length) {
            let text = vmCall(numberToString, n);
            while (text.length < length) text = "0" + text;
            return text;
        }

        // --- Dates in the ISO calendar ---

        function daysInISOMonth(y, m) {
            if (m === 2) return y % 4 === 0 && (y % 100 !== 0 || y % 400 === 0) ? 29 : 28;
            return m === 4 || m === 6 || m === 9 || m === 11 ? 30 : 31;
        }
        function epochDays(date) {
            const m = date.m;
            const y = m <= 2 ? date.y - 1 : date.y;
            const era = mathFloor(y / 400);
            const yoe = y - era * 400;
            const doy = mathFloor((153 * (m + (m > 2 ? -3 : 9)) + 2) / 5) + date.d - 1;
            return era * 146097 + yoe * 365 + mathFloor(yoe / 4) - mathFloor(yoe / 100) + doy - 719468;
        }
        function dateFromDays(days) {
            const z = days + 719468;
            const era = mathFloor(z / 146097);
            const doe = z - era * 146097;
            const yoe = mathFloor((doe - mathFloor(doe / 1460) + mathFloor(doe / 36524) - mathFloor(doe / 146096)) / 365);
            const doy = doe - (365 * yoe + mathFloor(yoe / 4) - mathFloor(yoe / 100));
            const mp = mathFloor((5 * doy + 2) / 153);
            const m = mp < 10 ? mp + 3 : mp - 9;
            return { y: yoe + era * 400 + (m <= 2 ? 1 : 0), m, d: doy - mathFloor((153 * mp + 2) / 5) + 1 };
        }
        function addDays(date, days) {
            if (days === 0) return date;
            const sum = epochDays(date) + days;
            if (!(mathAbs(sum) <= 200000000)) throw rangeError("The date is out of range");
            return dateFromDays(sum);
        }
        function compareDates(a, b) {
            return signOf(a.y - b.y || a.m - b.m || a.d - b.d);
        }
        function isValidDate(y, m, d) {
            return m >= 1 && m <= 12 && d >= 1 && d <= daysInISOMonth(y, m);
        }
        function checkDate(date) {
            if (mathAbs(date.y) <= 271821 || date.y <= 275760 && date.y > 0) {
                const days = epochDays(date);
                if (days >= -100000001 && days <= 100000000) return date;
            }
            throw rangeError("The date is out of range");
        }
        function checkYearMonth(date) {
            const { y, m } = date;
            if (y < -271821 || y > 275760 || y === -271821 && m < 4 || y === 275760 && m > 9) throw rangeError("The month is out of range");
            return date;
        }
        function regulateDate(y, m, d, overflow) {
            if (overflow === "reject") {
                if (!isValidDate(y, m, d)) throw rangeError("Invalid date");
            } else {
                m = mathMin(mathMax(m, 1), 12);
                d = mathMin(mathMax(d, 1), daysInISOMonth(y, m));
            }
            return { y, m, d };
        }
        function dayOfWeek(date) {
            return ((epochDays(date) + 3) % 7 + 7) % 7 + 1;
        }

        // --- Times ---

        const MIDNIGHT = { h: 0, mi: 0, s: 0, ms: 0, us: 0, ns: 0 };
        const NOON = { h: 12, mi: 0, s: 0, ms: 0, us: 0, ns: 0 };
        function timeToNs(t) {
            return ((t.h * 60 + t.mi) * 60 + t.s) * 1e9 + t.ms * 1e6 + t.us * 1000 + t.ns;
        }
        // `ns` is within a day
        function timeFromNs(ns) {
            const s = mathFloor(ns / 1e9);
            const rest = ns - s * 1e9;
            return {
                h: mathFloor(s / 3600), mi: mathFloor(s / 60) % 60, s: s % 60,
                ms: mathFloor(rest / 1e6), us: mathFloor(rest / 1000) % 1000, ns: rest % 1000,
            };
        }
        function isValidTime(h, mi, s, ms, us, ns) {
            return h >= 0 && h <= 23 && mi >= 0 && mi <= 59 && s >= 0 && s <= 59 && ms >= 0 && ms <= 999 && us >= 0 && us <= 999
                && ns >= 0 && ns <= 999;
        }
        function regulateTime(f, overflow) {
            const { hour: h, minute: mi, second: s, millisecond: ms, microsecond: us, nanosecond: ns } = f;
            if (overflow === "reject") {
                if (!isValidTime(h, mi, s, ms, us, ns)) throw rangeError("Invalid time");
                return { h, mi, s, ms, us, ns };
            }
            const clamp = (n, max) => mathMin(mathMax(n, 0), max);
            return { h: clamp(h, 23), mi: clamp(mi, 59), s: clamp(s, 59), ms: clamp(ms, 999), us: clamp(us, 999), ns: clamp(ns, 999) };
        }
        // Splits nanoseconds (a BigInt) into days and a time
        function balanceTime(ns) {
            let days = ns / DAY_NS;
            let rest = ns % DAY_NS;
            if (rest < 0n) {
                rest += DAY_NS;
                days -= 1n;
            }
            return { days: NumberCtor(days), time: timeFromNs(NumberCtor(rest)) };
        }
        function compareTimes(a, b) {
            return signOf(timeToNs(a) - timeToNs(b));
        }
        function compareDateTimes(a, b) {
            return compareDates(a.date, b.date) || compareTimes(a.time, b.time);
        }
        function checkDateTime(dt) {
            checkDate(dt.date);
            if (epochDays(dt.date) === -100000001 && timeToNs(dt.time) === 0) throw rangeError("The date is out of range");
            return dt;
        }
        function utcNs(dt) {
            return BigIntCtor(epochDays(dt.date)) * DAY_NS + BigIntCtor(timeToNs(dt.time));
        }
        function dateTimeFromNs(ns) {
            const { days, time } = balanceTime(ns);
            return { date: dateFromDays(days), time };
        }
        function checkInstant(ns) {
            if (ns < -MAX_INSTANT || ns > MAX_INSTANT) throw rangeError("The instant is out of range");
            return ns;
        }

        // --- Calendars ---

        // `native` is the index in `Calendar` of temporal.rs. Years are `offset` more than there.
        // An era is [name, first year, first day in the ISO calendar or undefined, direction]
        const gregorianEras = [["ce", 1, undefined, 1], ["bce", 0, undefined, -1]];
        const islamicEras = [["ah", 1, undefined, 1], ["bh", 0, undefined, -1]];
        function calendar(id, native, offset, eras) {
            return { id, native, offset, eras };
        }
        const single = (name) => [[name, 1, undefined, 1]];
        const CALENDARS = {
            __proto__: null,
            iso8601: calendar("iso8601", 0, 0, undefined),
            gregory: calendar("gregory", 0, 0, gregorianEras),
            buddhist: calendar("buddhist", 0, 543, single("be")),
            roc: calendar("roc", 0, -1911, [["roc", 1, undefined, 1], ["broc", 0, undefined, -1]]),
            japanese: calendar("japanese", 0, 0, [
                ["reiwa", 2019, { y: 2019, m: 5, d: 1 }, 1],
                ["heisei", 1989, { y: 1989, m: 1, d: 8 }, 1],
                ["showa", 1926, { y: 1926, m: 12, d: 25 }, 1],
                ["taisho", 1912, { y: 1912, m: 7, d: 30 }, 1],
                // Japan used a lunisolar calendar until the year Meiji 6
                ["meiji", 1868, { y: 1873, m: 1, d: 1 }, 1],
                ["ce", 1, undefined, 1],
                ["bce", 0, undefined, -1],
            ]),
            coptic: calendar("coptic", 1, 0, single("am")),
            ethiopic: calendar("ethiopic", 2, 0, [["am", 1, undefined, 1], ["aa", -5499, undefined, 1]]),
            ethioaa: calendar("ethioaa", 2, 5500, single("aa")),
            indian: calendar("indian", 3, 0, single("shaka")),
            "islamic-civil": calendar("islamic-civil", 4, 0, islamicEras),
            "islamic-tbla": calendar("islamic-tbla", 5, 0, islamicEras),
            "islamic-umalqura": calendar("islamic-umalqura", 6, 0, islamicEras),
            persian: calendar("persian", 7, 0, single("ap")),
            hebrew: calendar("hebrew", 8, 0, single("am")),
            chinese: calendar("chinese", 9, 0, undefined),
            dangi: calendar("dangi", 10, 0, undefined),
        };
        const ISO = CALENDARS.iso8601;
        const HEBREW = 8, CHINESE = 9;
        const CALENDAR_ALIASES = { __proto__: null, islamicc: "islamic-civil", "ethiopic-amete-alem": "ethioaa" };
        const ERA_ALIASES = { __proto__: null, ad: "ce", bc: "bce" };

        function canonicalCalendar(id) {
            const lower = vmCall(strToLowerCase, id);
            const found = CALENDARS[CALENDAR_ALIASES[lower] || lower];
            if (found === undefined) throw rangeError("Unknown calendar: " + id);
            return found;
        }
        function monthsPerYear(cal) {
            return cal.native === 1 || cal.native === 2 ? 13 : 12;
        }
        const isLunisolar = (cal) => cal.native >= HEBREW;
        // [new year in days since 1970, leap month or 0, days, months, ...lengths of the months]
        function yearInfo(cal, year) {
            return calendarYear(cal.native, year - cal.offset);
        }
        function monthCodeOf(month, leap) {
            if (leap !== 0 && month >= leap) return "M" + pad(month - 1, 2) + (month === leap ? "L" : "");
            return "M" + pad(month, 2);
        }
        // For comparing: the number of the month, and a half more for a leap month
        function monthCodeNumber(code) {
            return (vmCall(strCharCodeAt, code, 1) - 48) * 10 + vmCall(strCharCodeAt, code, 2) - 48 + (code.length === 4 ? 0.5 : 0);
        }
        function parseMonthCode(code) {
            const digit = (i) => {
                const c = vmCall(strCharCodeAt, code, i);
                return c >= 48 && c <= 57;
            };
            const leap = code.length === 4 && vmCall(strCharCodeAt, code, 3) === 76;
            if (!(leap || code.length === 3) || vmCall(strCharCodeAt, code, 0) !== 77 || !digit(1) || !digit(2) || code === "M00") {
                throw rangeError("Invalid month code: " + code);
            }
            return code;
        }
        function isKnownMonthCode(cal, code) {
            const n = monthCodeNumber(code);
            if (n > monthsPerYear(cal) + 0.5 || n < 1) return false;
            return n % 1 === 0 || cal.native >= CHINESE || cal.native === HEBREW && n === 5.5;
        }
        // The position of a month in a year. Undefined if the year does not have this leap month.
        function monthOfCode(info, code) {
            const n = monthCodeNumber(code);
            const leap = info[1];
            if (n % 1 !== 0) return leap === n + 0.5 ? leap : undefined;
            return leap !== 0 && n >= leap ? n + 1 : n;
        }
        function monthOrConstrain(cal, info, code, overflow) {
            const month = monthOfCode(info, code);
            if (month !== undefined) return month;
            if (overflow === "reject") throw rangeError("The year does not have the month " + code);
            // Adar I becomes Adar, and other leap months the month before them
            const n = monthCodeNumber(code) - 0.5 + (cal.native === HEBREW ? 1 : 0);
            return info[1] !== 0 && n >= info[1] ? n + 1 : n;
        }
        function eraOf(cal, year, date) {
            const { eras } = cal;
            if (eras === undefined) return { era: undefined, eraYear: undefined };
            for (let i = 0; i < eras.length; i++) {
                const e = eras[i];
                const inside = e[2] !== undefined ? compareDates(date, e[2]) >= 0 : e[3] === 1 ? year >= e[1] : true;
                if (inside || i === eras.length - 1) return { era: e[0], eraYear: e[3] === 1 ? year - e[1] + 1 : e[1] - year + 1 };
            }
        }
        function yearOfEra(cal, era, eraYear) {
            const name = cal.eras.length === 1 || ERA_ALIASES[era] === undefined ? era : ERA_ALIASES[era];
            for (let i = 0; i < cal.eras.length; i++) {
                const e = cal.eras[i];
                if (e[0] === name) return e[3] === 1 ? e[1] + eraYear - 1 : e[1] - eraYear + 1;
            }
            throw rangeError("Unknown era: " + era);
        }
        // The fields of a date in its calendar that arithmetic needs
        function toCalendar(cal, date) {
            if (cal.native === 0) {
                return { __proto__: null, year: date.y + cal.offset, month: date.m, monthCode: "M" + pad(date.m, 2), day: date.d };
            }
            const f = calendarDate(cal.native, epochDays(date));
            return { __proto__: null, year: f[0] + cal.offset, month: f[1], monthCode: monthCodeOf(f[1], f[6]), day: f[2] };
        }
        function calendarField(cal, date, name) {
            const f = calendarDate(cal.native, epochDays(date));
            const year = f[0] + cal.offset;
            switch (name) {
                case "era": return eraOf(cal, year, date).era;
                case "eraYear": return eraOf(cal, year, date).eraYear;
                case "year": return year;
                case "month": return f[1];
                case "monthCode": return monthCodeOf(f[1], f[6]);
                case "day": return f[2];
                case "dayOfWeek": return dayOfWeek(date);
                case "dayOfYear": return f[4];
                case "weekOfYear": return cal === ISO ? weekOfYear(date).week : undefined;
                case "yearOfWeek": return cal === ISO ? weekOfYear(date).year : undefined;
                case "daysInWeek": return 7;
                case "daysInMonth": return f[3];
                case "daysInYear": return f[7];
                case "monthsInYear": return f[8];
                case "inLeapYear": return isLunisolar(cal) ? f[8] === 13 : f[7] === 366 || f[7] === 355;
            }
        }
        function weekOfYear(date) {
            // The week belongs to the year of its Thursday
            const days = epochDays(date);
            const thursday = days - dayOfWeek(date) + 4;
            const { y } = dateFromDays(thursday);
            return { year: y, week: mathFloor((thursday - epochDays({ y, m: 1, d: 1 })) / 7) + 1 };
        }
        function checkCalendarYear(year) {
            if (!(mathAbs(year) <= 400000)) throw rangeError("The year is out of range");
        }
        function calendarToISO(cal, year, month, day, overflow) {
            checkCalendarYear(year);
            if (cal.native === 0) return regulateDate(year - cal.offset, month, day, overflow);
            const info = yearInfo(cal, year);
            if (overflow === "reject") {
                if (month < 1 || month > info[3] || day < 1 || day > info[3 + month]) throw rangeError("Invalid date");
            } else {
                month = mathMin(mathMax(month, 1), info[3]);
                day = mathMin(mathMax(day, 1), info[3 + month]);
            }
            let days = info[0] + day - 1;
            for (let m = 1; m < month; m++) days += info[3 + m];
            return dateFromDays(days);
        }
        // Moves a month by a number of months
        function balanceMonth(cal, year, month, months) {
            if (!(mathAbs(months) <= 8000000)) throw rangeError("The date is out of range");
            if (!isLunisolar(cal)) {
                const per = monthsPerYear(cal);
                const sum = month - 1 + months;
                const years = mathFloor(sum / per);
                return { year: year + years, month: sum - years * per + 1 };
            }
            month += months;
            if (cal.native === HEBREW) {
                // The leap years repeat after 19 years
                const cycles = mathTrunc(months / 235);
                year += cycles * 19;
                month -= cycles * 235;
            }
            checkCalendarYear(year);
            while (month < 1) month += yearInfo(cal, --year)[3];
            for (;;) {
                const n = yearInfo(cal, year)[3];
                if (month <= n) return { year, month };
                month -= n;
                checkCalendarYear(++year);
            }
        }

        const NO_DATE_DURATION = { years: 0, months: 0, weeks: 0, days: 0 };
        function calendarDateAdd(cal, date, duration, overflow) {
            const { years, months, weeks, days } = duration;
            if (years !== 0 || months !== 0) {
                const f = toCalendar(cal, date);
                const year = f.year + years;
                checkCalendarYear(year);
                const month = isLunisolar(cal) ? monthOrConstrain(cal, yearInfo(cal, year), f.monthCode, overflow) : f.month;
                const moved = balanceMonth(cal, year, month, months);
                date = calendarToISO(cal, moved.year, moved.month, f.day, overflow);
            }
            return checkDate(addDays(date, days + weeks * 7));
        }
        // Whether `year`, `month`, `day` are past `end` in the direction of `sign`
        function surpasses(sign, year, month, day, end, endMonth) {
            return sign * (year - end.year || month - endMonth || day - end.day) > 0;
        }
        function calendarDateUntil(cal, one, two, largestUnit) {
            const sign = -compareDates(one, two);
            if (sign === 0) return NO_DATE_DURATION;
            let years = 0;
            let months = 0;
            if (largestUnit <= MONTH) {
                const start = toCalendar(cal, one);
                const end = toCalendar(cal, two);
                const startCode = monthCodeNumber(start.monthCode);
                const endCode = monthCodeNumber(end.monthCode);
                if (largestUnit === YEAR) {
                    years = end.year - start.year;
                    if (years !== 0) {
                        const month = monthOrConstrain(cal, yearInfo(cal, end.year), start.monthCode, "constrain");
                        if (surpasses(sign, end.year, startCode, start.day, end, endCode) || surpasses(sign, end.year, month, start.day, end, end.month)) years -= sign;
                    }
                }
                const year = start.year + years;
                const month = isLunisolar(cal) ? monthOrConstrain(cal, yearInfo(cal, year), start.monthCode, "constrain") : start.month;
                const exact = (end.year - year) * monthsPerYear(cal) + end.month - month;
                if (!isLunisolar(cal)) {
                    months = exact;
                } else {
                    // Seven leap months in 19 years, except that some tables are irregular
                    const estimate = exact + mathTrunc((end.year - year) * 7 / 19) - 3 * sign;
                    months = estimate * sign < 0 ? 0 : estimate;
                }
                const fits = (n) => {
                    const moved = balanceMonth(cal, year, month, n);
                    return !surpasses(sign, moved.year, moved.month, start.day, end, end.month);
                };
                while (months !== 0 && !fits(months)) months -= sign;
                if (isLunisolar(cal)) while (fits(months + sign)) months += sign;
                const moved = balanceMonth(cal, year, month, months);
                one = calendarToISO(cal, moved.year, moved.month, start.day, "constrain");
            }
            let days = epochDays(two) - epochDays(one);
            let weeks = 0;
            if (largestUnit === WEEK) {
                weeks = mathTrunc(days / 7) + 0;
                days -= weeks * 7;
            }
            return { years: years + 0, months: months + 0, weeks, days: days + 0 };
        }

        // --- Fields of property bags ---

        const DATE_FIELDS = ["day", "month", "monthCode", "year"];
        const YEAR_MONTH_FIELDS = ["month", "monthCode", "year"];
        const TIME_FIELDS = ["hour", "microsecond", "millisecond", "minute", "nanosecond", "second"];
        const NO_FIELDS = [];
        const TIME_DEFAULTS = { __proto__: null, hour: 0, minute: 0, second: 0, millisecond: 0, microsecond: 0, nanosecond: 0 };
        const PARTIAL = "partial";
        // Reads the fields in alphabetical order. `required` is a list of names, or PARTIAL.
        function prepareFields(cal, bag, calendarNames, otherNames, required) {
            const names = [];
            let count = 0;
            let hasYear = false;
            for (let i = 0; i < calendarNames.length; i++) {
                if (calendarNames[i] === "year") hasYear = true;
                createData(names, count++, calendarNames[i]);
            }
            for (let i = 0; i < otherNames.length; i++) createData(names, count++, otherNames[i]);
            if (hasYear && cal.eras !== undefined) {
                createData(names, count++, "era");
                createData(names, count++, "eraYear");
            }
            vmCall(arrSort, names);
            const result = objectCreate(null);
            let any = false;
            for (let i = 0; i < count; i++) {
                const name = names[i];
                let value = bag[name];
                if (value !== undefined) {
                    any = true;
                    if (name === "month" || name === "day") value = toPositiveInteger(value);
                    else if (name === "monthCode") value = parseMonthCode(requireString(toPrim(value, "string"), "monthCode"));
                    else if (name === "era") value = toStr(value);
                    else if (name === "timeZone") value = toTimeZone(value);
                    else if (name === "offset") {
                        value = requireString(toPrim(value, "string"), "offset");
                        if (parseOffset(value) === undefined) throw rangeError("Invalid offset: " + value);
                    } else value = toIntegerWithTruncation(value);
                    result[name] = value;
                } else if (required !== PARTIAL) {
                    for (let j = 0; j < required.length; j++) {
                        if (required[j] === name) throw typeError("The property '" + name + "' is required");
                    }
                    result[name] = TIME_DEFAULTS[name];
                }
            }
            if (required === PARTIAL && !any) throw typeError("The object has none of the expected properties");
            return result;
        }
        // Overwrites fields, and drops those that the new ones replace
        function mergeFields(cal, fields, more) {
            const has = (name) => more[name] !== undefined;
            const month = has("month") || has("monthCode");
            const year = has("year") || cal.eras !== undefined && (has("era") || has("eraYear"));
            const names = objectKeys(fields);
            const result = objectCreate(null);
            for (let i = 0; i < names.length; i++) {
                const name = names[i];
                if (month && (name === "month" || name === "monthCode")) continue;
                if (year && (name === "year" || name === "era" || name === "eraYear")) continue;
                result[name] = fields[name];
            }
            const added = objectKeys(more);
            for (let i = 0; i < added.length; i++) result[added[i]] = more[added[i]];
            return result;
        }
        const AS_DATE = 0, AS_YEAR_MONTH = 1, AS_MONTH_DAY = 2;
        // Completes `year`, and checks that the fields belong together. Missing ones are a TypeError before any RangeError.
        function resolveFields(cal, f, kind) {
            const eras = cal.eras !== undefined;
            if (eras && (f.era === undefined) !== (f.eraYear === undefined)) throw typeError("era and eraYear need each other");
            const noYear = f.year === undefined && (!eras || f.eraYear === undefined);
            if (noYear && kind !== AS_MONTH_DAY) throw typeError("The property 'year' is required");
            if (f.day === undefined && kind !== AS_YEAR_MONTH) throw typeError("The property 'day' is required");
            if (f.monthCode === undefined && f.month === undefined) throw typeError("The property 'month' or 'monthCode' is required");
            if (noYear && cal !== ISO && f.month !== undefined) throw typeError("The property 'year' is required");
            if (eras && f.era !== undefined) {
                const year = yearOfEra(cal, f.era, f.eraYear);
                if (f.year !== undefined && f.year !== year) throw rangeError("year and eraYear are different");
                f.year = year;
            }
            if (f.monthCode !== undefined && !isKnownMonthCode(cal, f.monthCode)) throw rangeError("Unknown month code: " + f.monthCode);
        }
        // The position of the month of resolved fields
        function resolveMonth(cal, f, overflow) {
            if (f.monthCode === undefined) return f.month;
            let month;
            if (isLunisolar(cal)) {
                checkCalendarYear(f.year);
                month = monthOrConstrain(cal, yearInfo(cal, f.year), f.monthCode, overflow);
            } else {
                month = monthCodeNumber(f.monthCode);
            }
            if (f.month !== undefined && f.month !== month) throw rangeError("month and monthCode are different");
            return month;
        }
        function dateFromFields(cal, f, overflow) {
            resolveFields(cal, f, AS_DATE);
            const month = resolveMonth(cal, f, overflow);
            return checkDate(calendarToISO(cal, f.year, month, f.day, overflow));
        }
        function yearMonthFromFields(cal, f, overflow) {
            f.day = 1;
            resolveFields(cal, f, AS_YEAR_MONTH);
            const month = resolveMonth(cal, f, overflow);
            return checkYearMonth(calendarToISO(cal, f.year, month, 1, overflow));
        }
        // The last date before 1973 with this month and day, or else the first one after
        function referenceDate(cal, code, day) {
            const last = { y: 1972, m: 12, d: 31 };
            const { year } = toCalendar(cal, last);
            const inYear = (y) => {
                const info = yearInfo(cal, y);
                const month = monthOfCode(info, code);
                return month === undefined || day > info[3 + month] ? undefined : calendarToISO(cal, y, month, day, "reject");
            };
            // The tables of the lunisolar calendars start in 1900
            for (let y = year; y > year - 72; y--) {
                const date = inYear(y);
                if (date !== undefined && compareDates(date, last) <= 0) return date;
            }
            // A leap month with 30 days that did not happen until then counts as one that does not exist
            if (code.length === 4 && day === 30) return undefined;
            for (let y = year; y < year + 128; y++) {
                const date = inYear(y);
                if (date !== undefined) return date;
            }
        }
        function monthDayFromFields(cal, f, overflow) {
            resolveFields(cal, f, AS_MONTH_DAY);
            if (cal === ISO) {
                const month = resolveMonth(cal, f, overflow);
                const { m, d } = regulateDate(f.year === undefined ? 1972 : f.year, month, f.day, overflow);
                return { y: 1972, m, d };
            }
            let code = f.monthCode;
            let { day } = f;
            if (f.year !== undefined) {
                const month = resolveMonth(cal, f, overflow);
                const found = toCalendar(cal, checkDate(calendarToISO(cal, f.year, month, day, overflow)));
                code = found.monthCode;
                day = found.day;
            }
            let date = referenceDate(cal, code, day);
            if (date !== undefined) return date;
            if (overflow === "reject") throw rangeError("Invalid month and day");
            // Every month has less than 32 days
            day = mathMin(day, 31);
            const leap = code.length === 4;
            if (leap && day >= 30) {
                date = referenceDate(cal, code, 30);
                if (date !== undefined) return date;
            }
            if (leap) code = vmCall(strSlice, code, 0, 3);
            while ((date = referenceDate(cal, code, day)) === undefined) day--;
            return date;
        }

        // --- Time zones ---

        // Zones are `{ id, primary, index, offset }`: `offset` is in nanoseconds for zones like "+01:00", or undefined
        function offsetZone(ns) {
            const id = formatOffsetMinutes(ns);
            return { id, primary: id, index: -1, offset: ns };
        }
        const UTC_ZONE = findZone("UTC");
        const UTC = { id: "UTC", primary: "UTC", index: UTC_ZONE[0], offset: undefined };
        // The zone of the session
        let ownZone;
        function systemZone() {
            const id = timeZone();
            if (ownZone === undefined || ownZone.id !== id) ownZone = zoneOfIdentifier(id);
            return ownZone;
        }
        // The zone of an identifier, or undefined if it is not even written like one
        function zoneOfIdentifier(id) {
            const offset = parseOffset(id);
            if (offset !== undefined) return offset[1] ? undefined : offsetZone(offset[0]);
            const found = findZone(id);
            return found === undefined ? undefined : { id: found[1], primary: found[2], index: found[0], offset: undefined };
        }
        function knownZone(id) {
            const zone = zoneOfIdentifier(id);
            if (zone === undefined) throw rangeError("Unknown time zone: " + id);
            return zone;
        }
        function toTimeZone(value) {
            if (isObj(value)) {
                const r = recordOf(value);
                if (r !== undefined && r.kind === ZONED) return r.zone;
            }
            requireString(value, "The time zone");
            const zone = zoneOfIdentifier(value);
            if (zone !== undefined) return zone;
            const parsed = parseDate(value, 63);
            if (parsed !== undefined) {
                if (parsed[6] !== undefined) return knownZone(parsed[6]);
                if (parsed[4]) return UTC;
                if (parsed[5] !== undefined) return knownZone(parsed[5]);
            }
            throw rangeError("Unknown time zone: " + value);
        }
        function sameZone(a, b) {
            return a.primary === b.primary;
        }
        function floorSeconds(ns) {
            const s = ns / 1000000000n;
            return NumberCtor(ns < 0n && s * 1000000000n !== ns ? s - 1n : s);
        }
        function offsetAt(zone, ns) {
            if (zone.offset !== undefined) return zone.offset;
            return zoneOffset(zone.index, floorSeconds(ns)) * 1e9;
        }
        function dateTimeAt(zone, ns) {
            return dateTimeFromNs(ns + BigIntCtor(offsetAt(zone, ns)));
        }
        // The instants with this local time: none in a gap, and two when it repeats
        function possibleInstants(zone, dt) {
            const utc = utcNs(dt);
            if (zone.offset !== undefined) return [checkInstant(utc - BigIntCtor(zone.offset))];
            const before = zoneOffset(zone.index, floorSeconds(utc - DAY_NS));
            const after = zoneOffset(zone.index, floorSeconds(utc + DAY_NS));
            const result = [];
            for (let i = 0; i < (before === after ? 1 : 2); i++) {
                const offset = i === 0 ? before : after;
                const ns = utc - BigIntCtor(offset) * 1000000000n;
                if (zoneOffset(zone.index, floorSeconds(ns)) === offset) createData(result, result.length, checkInstant(ns));
            }
            return result;
        }
        function instantFor(zone, dt, disambiguation) {
            const possible = possibleInstants(zone, dt);
            return disambiguate(possible, zone, dt, disambiguation);
        }
        function disambiguate(possible, zone, dt, disambiguation) {
            const n = possible.length;
            if (n === 1) return possible[0];
            if (disambiguation === "reject") throw rangeError("The local time is ambiguous or skipped");
            if (n > 1) return possible[disambiguation === "later" ? 1 : 0];
            // The local time is skipped: use the offset before the gap or the one after it
            const utc = utcNs(dt);
            const at = disambiguation === "earlier" ? utc + DAY_NS : utc - DAY_NS;
            return checkInstant(utc - BigIntCtor(offsetAt(zone, at)));
        }
        function startOfDay(zone, date) {
            const dt = { date, time: MIDNIGHT };
            const possible = possibleInstants(zone, dt);
            if (possible.length > 0) return possible[0];
            // Midnight is skipped: the day starts with the transition
            return checkInstant(BigIntCtor(zoneTransition(zone.index, floorSeconds(utcNs(dt) - DAY_NS), true)) * 1000000000n);
        }
        // With `zone` undefined, the local time is in UTC and has no limits
        function epochOf(zone, dt) {
            return zone === undefined ? utcNs(dt) : instantFor(zone, dt, "compatible");
        }
        function formatOffset(ns, precise) {
            const abs = mathAbs(ns);
            const time = timeFromNs(abs);
            let text = (ns < 0 ? "-" : "+") + pad(time.h, 2) + ":" + pad(time.mi, 2);
            if (precise && abs % 60e9 !== 0) text += ":" + pad(time.s, 2) + formatFraction(abs % 1e9, -1);
            return text;
        }
        function formatOffsetMinutes(ns) {
            return formatOffset(ns, false);
        }
        // The offset rounded to minutes, as strings have it
        function formatOffsetRounded(ns) {
            const minutes = mathFloor(mathAbs(ns) / 60e9 + 0.5) * 60e9;
            return formatOffset(ns < 0 ? -minutes : minutes, false);
        }

        // --- Durations ---

        // Durations are `{ kind, years ... nanoseconds }`. Inside of calculations they are `{ date, time }` with the first
        // four fields and nanoseconds.
        function durationSign(d) {
            for (let i = 0; i < 10; i++) {
                const n = d[FIELDS[i]];
                if (n !== 0) return n < 0 ? -1 : 1;
            }
            return 0;
        }
        function durationTime(d) {
            return ((BigIntCtor(d.hours) * 60n + BigIntCtor(d.minutes)) * 60n + BigIntCtor(d.seconds)) * 1000000000n
                + BigIntCtor(d.milliseconds) * 1000000n + BigIntCtor(d.microseconds) * 1000n + BigIntCtor(d.nanoseconds);
        }
        function makeDurationFields(years, months, weeks, days, hours, minutes, seconds, milliseconds, microseconds, nanoseconds) {
            const d = {
                __proto__: null,
                kind: DURATION, years: years + 0, months: months + 0, weeks: weeks + 0, days: days + 0, hours: hours + 0,
                minutes: minutes + 0, seconds: seconds + 0, milliseconds: milliseconds + 0, microseconds: microseconds + 0,
                nanoseconds: nanoseconds + 0,
            };
            const sign = durationSign(d);
            for (let i = 0; i < 10; i++) {
                const n = d[FIELDS[i]];
                if (!(mathAbs(n) < Infinity) || n * sign < 0) throw rangeError("The fields of a duration must be finite, with one sign");
            }
            if (mathAbs(years) >= 4294967296 || mathAbs(months) >= 4294967296 || mathAbs(weeks) >= 4294967296) throw rangeError("The duration is out of range");
            checkTime(BigIntCtor(days) * DAY_NS + durationTime(d));
            return d;
        }
        function checkTime(ns) {
            if (ns > MAX_TIME || ns < -MAX_TIME) throw rangeError("The duration is out of range");
            return ns;
        }
        const ZERO_DURATION = () => makeDurationFields(0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
        function negated(d) {
            return makeDurationFields(
                -d.years, -d.months, -d.weeks, -d.days, -d.hours, -d.minutes, -d.seconds, -d.milliseconds, -d.microseconds, -d.nanoseconds);
        }
        function dateDuration(years, months, weeks, days) {
            if (mathAbs(years) >= 4294967296 || mathAbs(months) >= 4294967296 || mathAbs(weeks) >= 4294967296) throw rangeError("The duration is out of range");
            return { years, months, weeks, days };
        }
        function toInternal(d) {
            return { date: { years: d.years, months: d.months, weeks: d.weeks, days: d.days }, time: durationTime(d) };
        }
        // Days count as 24 hours
        function toInternal24(d) {
            return {
                date: { years: d.years, months: d.months, weeks: d.weeks, days: 0 },
                time: checkTime(durationTime(d) + BigIntCtor(d.days) * DAY_NS),
            };
        }
        function toDateDuration(d) {
            const { date, time } = toInternal24(d);
            return { years: date.years, months: date.months, weeks: date.weeks, days: NumberCtor(time / DAY_NS) };
        }
        function dateDurationSign(d) {
            return signOf(d.years || d.months || d.weeks || d.days);
        }
        function internalSign(d) {
            return dateDurationSign(d.date) || signOf(d.time);
        }
        function fromInternal(d, largestUnit) {
            const { date } = d;
            let rest = d.time;
            const values = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            for (let unit = mathMax(largestUnit, DAY); unit <= NANOSECOND; unit++) {
                values[unit] = NumberCtor(rest / UNIT_NS[unit]);
                rest %= UNIT_NS[unit];
            }
            return makeDurationFields(
                date.years, date.months, date.weeks, date.days + values[3], values[4], values[5], values[6], values[7], values[8], values[9]);
        }
        function largestUnitOf(d) {
            for (let i = 0; i < 9; i++) if (d[FIELDS[i]] !== 0) return i;
            return NANOSECOND;
        }

        // --- Rounding relative to a date ---

        // `origin` is the start as `{ date, time }`, in `zone` or, if that is undefined, in UTC
        function calendarWindow(sign, date, startNs, origin, zone, cal, increment, unit, shifted) {
            const step = increment * sign;
            const value = (n) => mathTrunc(n / increment) * increment;
            let r1, start, end;
            const at = (n) => {
                switch (unit) {
                    case YEAR: return dateDuration(n, 0, 0, 0);
                    case MONTH: return dateDuration(date.years, n, 0, 0);
                    case WEEK: return dateDuration(date.years, date.months, n, 0);
                    default: return dateDuration(date.years, date.months, date.weeks, n);
                }
            };
            if (unit === YEAR) r1 = value(date.years);
            else if (unit === MONTH) r1 = value(date.months);
            else if (unit === WEEK) {
                const from = calendarDateAdd(cal, origin.date, dateDuration(date.years, date.months, 0, 0), "constrain");
                r1 = value(date.weeks + calendarDateUntil(cal, from, addDays(from, date.days), WEEK).weeks);
            } else r1 = value(date.days);
            if (shifted) r1 += step;
            const r2 = r1 + step;
            start = at(r1);
            end = at(r2);
            const instant = (duration) => epochOf(zone, checkDateTime({ date: calendarDateAdd(cal, origin.date, duration, "constrain"), time: origin.time }));
            return { r1, r2, start, end, startNs: dateDurationSign(start) === 0 ? startNs : instant(start), endNs: instant(end) };
        }
        function nudgeToCalendarUnit(sign, duration, originNs, destNs, origin, zone, cal, increment, unit, mode) {
            const inside = (w) => sign * compareBig(w.startNs, destNs) <= 0 && sign * compareBig(destNs, w.endNs) <= 0;
            let window = calendarWindow(sign, duration.date, originNs, origin, zone, cal, increment, unit, false);
            let expanded = false;
            if (!inside(window)) {
                window = calendarWindow(sign, duration.date, originNs, origin, zone, cal, increment, unit, true);
                if (!inside(window)) throw rangeError("The duration cannot be rounded");
                expanded = true;
            }
            const { r1, r2, start, end, startNs, endNs } = window;
            const done = destNs - startNs;
            const all = endNs - startNs;
            if (all === 0n) throw rangeError("The duration cannot be rounded");
            const total = divide(BigIntCtor(r1) * all + done * BigIntCtor(increment * sign), all);
            const twice = sign * compareBig(done * 2n, all);
            const odd = mathAbs(r1 / increment) % 2 === 1;
            const up = done === all || done !== 0n && roundsUp(mode, sign < 0, twice, odd);
            return {
                duration: { date: up ? end : start, time: 0n },
                total,
                nudgedNs: up ? endNs : startNs,
                expanded: expanded || up,
                r2,
            };
        }
        function nudgeToZonedTime(sign, duration, origin, zone, cal, increment, unit, mode) {
            const start = calendarDateAdd(cal, origin.date, duration.date, "constrain");
            const startNs = instantFor(zone, checkDateTime({ date: start, time: origin.time }), "compatible");
            const endNs = instantFor(zone, checkDateTime({ date: addDays(start, sign), time: origin.time }), "compatible");
            const daySpan = endNs - startNs;
            if (signOf(daySpan) !== sign) throw rangeError("The time zone has an invalid day");
            const step = UNIT_NS[unit] * BigIntCtor(increment);
            let time = roundBig(duration.time, step, mode);
            const beyond = time - daySpan;
            const expanded = signOf(beyond) !== -sign;
            let nudgedNs = startNs + time;
            if (expanded) {
                time = roundBig(beyond, step, mode);
                nudgedNs = endNs + time;
            }
            const { years, months, weeks, days } = duration.date;
            return { duration: { date: dateDuration(years, months, weeks, days + (expanded ? sign : 0)), time }, nudgedNs, expanded };
        }
        function nudgeToDayOrTime(duration, destNs, largestUnit, increment, unit, mode) {
            const { years, months, weeks, days } = duration.date;
            const time = checkTime(duration.time + BigIntCtor(days) * DAY_NS);
            const rounded = checkTime(roundBig(time, UNIT_NS[unit] * BigIntCtor(increment), mode));
            const wholeDays = rounded / DAY_NS;
            const expanded = signOf(wholeDays - time / DAY_NS) === (signOf(time) || 1);
            const asDays = largestUnit <= DAY;
            return {
                duration: {
                    date: dateDuration(years, months, weeks, asDays ? NumberCtor(wholeDays) : 0),
                    time: asDays ? rounded - wholeDays * DAY_NS : rounded,
                },
                nudgedNs: destNs + rounded - time,
                expanded,
            };
        }
        // Rounding up can complete a larger unit
        function bubble(sign, duration, nudgedNs, origin, zone, cal, largestUnit, smallestUnit) {
            for (let unit = smallestUnit - 1; unit >= largestUnit; unit--) {
                if (unit === WEEK && largestUnit !== WEEK) continue;
                const { years, months, weeks } = duration.date;
                const end = unit === YEAR ? dateDuration(years + sign, 0, 0, 0)
                    : unit === MONTH ? dateDuration(years, months + sign, 0, 0)
                    : dateDuration(years, months, weeks + sign, 0);
                const endNs = epochOf(zone, checkDateTime({ date: calendarDateAdd(cal, origin.date, end, "constrain"), time: origin.time }));
                if (signOf(nudgedNs - endNs) === -sign) break;
                duration = { date: end, time: 0n };
            }
            return duration;
        }
        function roundRelative(duration, originNs, destNs, origin, zone, cal, largestUnit, increment, smallestUnit, mode) {
            const sign = internalSign(duration) < 0 ? -1 : 1;
            let nudged;
            if (smallestUnit < DAY || zone !== undefined && smallestUnit === DAY) {
                nudged = nudgeToCalendarUnit(sign, duration, originNs, destNs, origin, zone, cal, increment, smallestUnit, mode);
            } else if (zone !== undefined) {
                nudged = nudgeToZonedTime(sign, duration, origin, zone, cal, increment, smallestUnit, mode);
            } else {
                nudged = nudgeToDayOrTime(duration, destNs, largestUnit, increment, smallestUnit, mode);
            }
            if (!nudged.expanded || smallestUnit === WEEK) return nudged.duration;
            return bubble(sign, nudged.duration, nudged.nudgedNs, origin, zone, cal, largestUnit, mathMin(smallestUnit, DAY));
        }
        function totalRelative(duration, originNs, destNs, origin, zone, cal, unit) {
            if (unit < DAY || zone !== undefined && unit === DAY) {
                const sign = internalSign(duration) < 0 ? -1 : 1;
                return nudgeToCalendarUnit(sign, duration, originNs, destNs, origin, zone, cal, 1, unit, TRUNC).total;
            }
            return divide(checkTime(duration.time + BigIntCtor(duration.date.days) * DAY_NS), UNIT_NS[unit]);
        }

        // --- Differences ---

        function differenceDateTime(one, two, cal, largestUnit) {
            let time = BigIntCtor(timeToNs(two.time) - timeToNs(one.time));
            const timeSign = signOf(time);
            let end = two.date;
            if (timeSign !== 0 && timeSign === compareDates(one.date, two.date)) {
                end = addDays(end, timeSign);
                time -= BigIntCtor(timeSign) * DAY_NS;
            }
            let date = calendarDateUntil(cal, one.date, end, mathMin(largestUnit, DAY));
            if (largestUnit > DAY) {
                time = checkTime(time + BigIntCtor(date.days) * DAY_NS);
                date = { years: date.years, months: date.months, weeks: date.weeks, days: 0 };
            }
            return { date, time };
        }
        function differenceDateTimeRounded(one, two, cal, largestUnit, increment, smallestUnit, mode) {
            if (compareDateTimes(one, two) === 0) return { date: NO_DATE_DURATION, time: 0n };
            checkDateTime(one);
            checkDateTime(two);
            const diff = differenceDateTime(one, two, cal, largestUnit);
            if (smallestUnit === NANOSECOND && increment === 1) return diff;
            return roundRelative(diff, utcNs(one), utcNs(two), one, undefined, cal, largestUnit, increment, smallestUnit, mode);
        }
        function differenceDateTimeTotal(one, two, cal, unit) {
            if (compareDateTimes(one, two) === 0) return 0;
            checkDateTime(one);
            checkDateTime(two);
            const diff = differenceDateTime(one, two, cal, unit);
            if (unit === NANOSECOND) return NumberCtor(diff.time);
            return totalRelative(diff, utcNs(one), utcNs(two), one, undefined, cal, unit);
        }
        function differenceZoned(ns1, ns2, zone, cal, largestUnit) {
            if (ns1 === ns2) return { date: NO_DATE_DURATION, time: 0n };
            const start = dateTimeAt(zone, ns1);
            const end = dateTimeAt(zone, ns2);
            if (compareDates(start.date, end.date) === 0) return { date: NO_DATE_DURATION, time: ns2 - ns1 };
            const sign = ns2 < ns1 ? -1 : 1;
            let correction = signOf(timeToNs(end.time) - timeToNs(start.time)) === -sign ? 1 : 0;
            let date;
            let time;
            for (;; correction++) {
                date = addDays(end.date, -correction * sign);
                time = ns2 - instantFor(zone, checkDateTime({ date, time: start.time }), "compatible");
                if (signOf(time) !== -sign || correction >= 2) break;
            }
            return { date: calendarDateUntil(cal, start.date, date, mathMin(largestUnit, DAY)), time };
        }
        function roundTime(ns, increment, unit, mode) {
            return checkTime(roundBig(ns, UNIT_NS[unit] * BigIntCtor(increment), mode));
        }
        function differenceZonedRounded(ns1, ns2, zone, cal, largestUnit, increment, smallestUnit, mode) {
            if (largestUnit > DAY) return { date: NO_DATE_DURATION, time: roundTime(ns2 - ns1, increment, smallestUnit, mode) };
            const diff = differenceZoned(ns1, ns2, zone, cal, largestUnit);
            if (smallestUnit === NANOSECOND && increment === 1) return diff;
            return roundRelative(diff, ns1, ns2, dateTimeAt(zone, ns1), zone, cal, largestUnit, increment, smallestUnit, mode);
        }
        // The options of `until` and `since`. `banned` is a set of units as bits.
        function differenceSettings(since, options, group, banned, fallbackSmallest, defaultLargest) {
            options = getOptionsObject(options);
            let largest = getUnit(options, "largestUnit");
            const increment = getIncrement(options);
            let mode = getRoundingMode(options, TRUNC);
            let smallest = getUnit(options, "smallestUnit");
            checkUnit(largest, group, true);
            if (largest === NONE) largest = -1;
            if (largest >= 0 && banned & 1 << largest) throw rangeError("This largestUnit is not allowed here");
            if (since) mode = negatedMode(mode);
            checkUnit(smallest, group, false);
            if (smallest === NONE) smallest = fallbackSmallest;
            if (banned & 1 << smallest) throw rangeError("This smallestUnit is not allowed here");
            if (largest === -1) largest = mathMin(defaultLargest, smallest);
            if (largest > smallest) throw rangeError("The largestUnit must not be smaller than the smallestUnit");
            if (smallest > DAY) checkIncrement(increment, UNIT_MAX[smallest], false);
            return { largest, smallest, increment, mode };
        }
        function finishDifference(since, internal, largestUnit) {
            const result = fromInternal(internal, largestUnit);
            return make(DURATION, since ? negated(result) : result);
        }

        // --- Objects ---

        const DATE = 1, TIME = 2, DATE_TIME = 3, YEAR_MONTH = 4, MONTH_DAY = 5, INSTANT = 6, ZONED = 7, DURATION = 8;
        const KIND_NAMES = ["", "PlainDate", "PlainTime", "PlainDateTime", "PlainYearMonth", "PlainMonthDay", "Instant", "ZonedDateTime", "Duration"];
        function make(kind, record) {
            return makeRecord(protos[kind], record);
        }
        function construct(newTarget, kind, record) {
            return makeRecord(protoFor(newTarget, kind), record);
        }
        // The slots of `this`
        function slots(value, kind) {
            const r = recordOf(value);
            if (r === undefined || r.kind !== kind) throw typeError("The receiver is not a Temporal." + KIND_NAMES[kind]);
            return r;
        }
        function kindOf(value) {
            const r = recordOf(value);
            return r === undefined || r.kind === undefined ? 0 : r.kind;
        }
        const makeDate = (date, cal) => make(DATE, { __proto__: null, kind: DATE, date: checkDate(date), cal });
        const makeTime = (time) => make(TIME, { __proto__: null, kind: TIME, time });
        const makeDateTime = (date, time, cal) => make(DATE_TIME, { __proto__: null, kind: DATE_TIME, dt: checkDateTime({ date, time }), cal });
        const makeYearMonth = (date, cal) => make(YEAR_MONTH, { __proto__: null, kind: YEAR_MONTH, date: checkYearMonth(date), cal });
        const makeMonthDay = (date, cal) => make(MONTH_DAY, { __proto__: null, kind: MONTH_DAY, date, cal });
        const makeInstant = (ns) => make(INSTANT, { __proto__: null, kind: INSTANT, ns: checkInstant(ns) });
        const makeZoned = (ns, zone, cal) => make(ZONED, { __proto__: null, kind: ZONED, ns: checkInstant(ns), zone, cal });

        // Objects with a calendar, or a string with one
        function toCalendarId(value) {
            if (isObj(value)) {
                const r = recordOf(value);
                if (r !== undefined && r.cal !== undefined) return r.cal;
            }
            requireString(value, "The calendar");
            const parsed = parseDate(value, 63);
            return canonicalCalendar(parsed === undefined ? value : parsed[7] === undefined ? "iso8601" : parsed[7]);
        }
        function calendarOfBag(bag) {
            const r = recordOf(bag);
            if (r !== undefined && r.cal !== undefined) return r.cal;
            const value = bag.calendar;
            return value === undefined ? ISO : toCalendarId(value);
        }
        function constructorCalendar(value) {
            return value === undefined ? ISO : canonicalCalendar(requireString(value, "The calendar"));
        }
        function sameCalendar(a, b) {
            if (a !== b && a.id !== b.id) throw rangeError("The calendars are different");
        }
        // Other Temporal objects and objects with a calendar or time zone can not be fields to change
        function rejectNonFields(value) {
            if (!isObj(value)) throw typeError("Expected an object");
            const kind = kindOf(value);
            if (kind !== 0 && kind !== DURATION && kind !== INSTANT) throw typeError("Expected a plain object");
            if (value.calendar !== undefined) throw typeError("The property 'calendar' is not allowed here");
            if (value.timeZone !== undefined) throw typeError("The property 'timeZone' is not allowed here");
        }

        const F_DATE_TIME = 1, F_ZONED = 2, F_INSTANT = 4, F_TIME = 8, F_MONTH_DAY = 16, F_YEAR_MONTH = 32;
        function parse(value, formats, what) {
            if (typeof value !== "string") throw typeError("Expected a Temporal object, a property bag or a string");
            const parsed = parseDate(value, formats);
            if (parsed === undefined) throw rangeError("Invalid " + what + ": " + value);
            return parsed;
        }
        const parsedDate = (p) => ({ y: p[0], m: p[1], d: p[2] });
        function parsedTime(p) {
            const t = p[3];
            return t === undefined ? MIDNIGHT : { h: t[0], mi: t[1], s: t[2], ms: t[3], us: t[4], ns: t[5] };
        }
        const parsedCalendar = (p) => p[7] === undefined ? ISO : canonicalCalendar(p[7]);

        // The conversions return the slots of a new object
        function toDate(item, options) {
            if (isObj(item)) {
                const r = recordOf(item);
                if (r !== undefined) {
                    const from = r.kind === DATE ? r.date : r.kind === DATE_TIME ? r.dt.date : r.kind === ZONED ? dateTimeAt(r.zone, r.ns).date : undefined;
                    if (from !== undefined) {
                        getOverflow(getOptionsObject(options));
                        return { __proto__: null, kind: DATE, date: checkDate(from), cal: r.cal };
                    }
                }
                const cal = calendarOfBag(item);
                const fields = prepareFields(cal, item, DATE_FIELDS, NO_FIELDS, NO_FIELDS);
                const overflow = getOverflow(getOptionsObject(options));
                return { __proto__: null, kind: DATE, date: dateFromFields(cal, fields, overflow), cal };
            }
            const p = parse(item, F_DATE_TIME, "date");
            const cal = parsedCalendar(p);
            getOverflow(getOptionsObject(options));
            return { __proto__: null, kind: DATE, date: checkDate(parsedDate(p)), cal };
        }
        function toTime(item, options) {
            if (isObj(item)) {
                const r = recordOf(item);
                if (r !== undefined) {
                    const from = r.kind === TIME ? r.time : r.kind === DATE_TIME ? r.dt.time : r.kind === ZONED ? dateTimeAt(r.zone, r.ns).time : undefined;
                    if (from !== undefined) {
                        getOverflow(getOptionsObject(options));
                        return { __proto__: null, kind: TIME, time: from };
                    }
                }
                const fields = timeFields(item, TIME_DEFAULTS);
                const overflow = getOverflow(getOptionsObject(options));
                return { __proto__: null, kind: TIME, time: regulateTime(fields, overflow) };
            }
            const p = parse(item, F_TIME, "time");
            getOverflow(getOptionsObject(options));
            return { __proto__: null, kind: TIME, time: parsedTime(p) };
        }
        // Reads the fields of a time, and takes those that are missing from `defaults`
        function timeFields(bag, defaults) {
            const result = objectCreate(null);
            let any = false;
            for (let i = 0; i < TIME_FIELDS.length; i++) {
                const name = TIME_FIELDS[i];
                const value = bag[name];
                if (value !== undefined) any = true;
                result[name] = value === undefined ? defaults[name] : toIntegerWithTruncation(value);
            }
            if (!any) throw typeError("The object has none of the fields of a time");
            return result;
        }
        // A missing time is midnight
        const toOptionalTime = (value) => value === undefined ? MIDNIGHT : toTime(value).time;
        const ZONED_FIELDS = ["hour", "microsecond", "millisecond", "minute", "nanosecond", "offset", "second", "timeZone"];
        const OFFSET_TIME_FIELDS = ["hour", "microsecond", "millisecond", "minute", "nanosecond", "offset", "second"];
        const ZONE_REQUIRED = ["timeZone"];
        function toDateTime(item, options) {
            if (isObj(item)) {
                const r = recordOf(item);
                if (r !== undefined) {
                    const from = r.kind === DATE_TIME ? r.dt : r.kind === DATE ? { date: r.date, time: MIDNIGHT } : r.kind === ZONED ? dateTimeAt(r.zone, r.ns) : undefined;
                    if (from !== undefined) {
                        getOverflow(getOptionsObject(options));
                        return { __proto__: null, kind: DATE_TIME, dt: checkDateTime(from), cal: r.cal };
                    }
                }
                const cal = calendarOfBag(item);
                const fields = prepareFields(cal, item, DATE_FIELDS, TIME_FIELDS, NO_FIELDS);
                const overflow = getOverflow(getOptionsObject(options));
                const date = dateFromFields(cal, fields, overflow);
                return { __proto__: null, kind: DATE_TIME, dt: checkDateTime({ date, time: regulateTime(fields, overflow) }), cal };
            }
            const p = parse(item, F_DATE_TIME, "date and time");
            const cal = parsedCalendar(p);
            getOverflow(getOptionsObject(options));
            return { __proto__: null, kind: DATE_TIME, dt: checkDateTime({ date: parsedDate(p), time: parsedTime(p) }), cal };
        }
        function toYearMonth(item, options) {
            if (isObj(item)) {
                const r = recordOf(item);
                if (r !== undefined && r.kind === YEAR_MONTH) {
                    getOverflow(getOptionsObject(options));
                    return r;
                }
                const cal = calendarOfBag(item);
                const fields = prepareFields(cal, item, YEAR_MONTH_FIELDS, NO_FIELDS, NO_FIELDS);
                const overflow = getOverflow(getOptionsObject(options));
                return { __proto__: null, kind: YEAR_MONTH, date: yearMonthFromFields(cal, fields, overflow), cal };
            }
            const p = parse(item, F_YEAR_MONTH, "year and month");
            const cal = parsedCalendar(p);
            getOverflow(getOptionsObject(options));
            const date = checkYearMonth(parsedDate(p));
            return { __proto__: null, kind: YEAR_MONTH, date: yearMonthFromFields(cal, toCalendar(cal, date), "constrain"), cal };
        }
        function toMonthDay(item, options) {
            if (isObj(item)) {
                const r = recordOf(item);
                if (r !== undefined && r.kind === MONTH_DAY) {
                    getOverflow(getOptionsObject(options));
                    return r;
                }
                const cal = calendarOfBag(item);
                const fields = prepareFields(cal, item, DATE_FIELDS, NO_FIELDS, NO_FIELDS);
                const overflow = getOverflow(getOptionsObject(options));
                return { __proto__: null, kind: MONTH_DAY, date: monthDayFromFields(cal, fields, overflow), cal };
            }
            const p = parse(item, F_MONTH_DAY, "month and day");
            const cal = parsedCalendar(p);
            getOverflow(getOptionsObject(options));
            if (cal === ISO) return { __proto__: null, kind: MONTH_DAY, date: { y: 1972, m: p[1], d: p[2] }, cal };
            const f = toCalendar(cal, checkDate(parsedDate(p)));
            return { __proto__: null, kind: MONTH_DAY, date: monthDayFromFields(cal, { __proto__: null, monthCode: f.monthCode, day: f.day }, "constrain"), cal };
        }
        function toInstant(item) {
            if (isObj(item)) {
                const r = recordOf(item);
                if (r !== undefined && (r.kind === INSTANT || r.kind === ZONED)) return r.ns;
                item = toPrim(item, "string");
            }
            const p = parse(item, F_INSTANT, "instant");
            const offset = p[4] ? 0 : parseOffset(p[5])[0];
            return checkInstant(utcNs({ date: parsedDate(p), time: parsedTime(p) }) - BigIntCtor(offset));
        }
        // `offset` is in nanoseconds, or undefined if there was none. `time` is undefined for the start of the day.
        function instantOfLocal(date, time, offset, exact, zone, disambiguation, offsetOption, minutesMatch) {
            if (time === undefined) return startOfDay(zone, date);
            const dt = { date, time };
            if (offset === undefined || !exact && offsetOption === "ignore") return instantFor(zone, checkDateTime(dt), disambiguation);
            checkDate(date);
            if (exact || offsetOption === "use") return checkInstant(utcNs(dt) - BigIntCtor(offset));
            if (epochDays(date) < -100000000) throw rangeError("The date is out of range");
            const utc = utcNs(checkDateTime(dt));
            const possible = possibleInstants(zone, dt);
            for (let i = 0; i < possible.length; i++) {
                const actual = NumberCtor(utc - possible[i]);
                if (actual === offset || minutesMatch && signOf(actual) * mathFloor(mathAbs(actual) / 60e9 + 0.5) * 60e9 === offset) return possible[i];
            }
            if (offsetOption === "reject") throw rangeError("The offset is wrong for this time zone");
            return disambiguate(possible, zone, dt, disambiguation);
        }
        function toZoned(item, options) {
            let zone, cal, date, time, offset, exact = false, minutesMatch = false, disambiguation, offsetOption;
            if (isObj(item)) {
                const r = recordOf(item);
                if (r !== undefined && r.kind === ZONED) {
                    options = getOptionsObject(options);
                    getDisambiguation(options);
                    getOption(options, "offset", OFFSET, "reject");
                    getOverflow(options);
                    return r;
                }
                cal = calendarOfBag(item);
                const fields = prepareFields(cal, item, DATE_FIELDS, ZONED_FIELDS, ZONE_REQUIRED);
                zone = fields.timeZone;
                options = getOptionsObject(options);
                disambiguation = getDisambiguation(options);
                offsetOption = getOption(options, "offset", OFFSET, "reject");
                const overflow = getOverflow(options);
                date = dateFromFields(cal, fields, overflow);
                time = regulateTime(fields, overflow);
                if (fields.offset !== undefined) offset = parseOffset(fields.offset)[0];
            } else {
                const p = parse(item, F_ZONED, "date and time with a time zone");
                zone = knownZone(p[6]);
                exact = p[4];
                cal = parsedCalendar(p);
                options = getOptionsObject(options);
                disambiguation = getDisambiguation(options);
                offsetOption = getOption(options, "offset", OFFSET, "reject");
                getOverflow(options);
                date = parsedDate(p);
                time = p[3] === undefined ? undefined : parsedTime(p);
                if (exact) offset = 0;
                else if (p[5] !== undefined) {
                    const parsed = parseOffset(p[5]);
                    offset = parsed[0];
                    minutesMatch = !parsed[1];
                }
            }
            return { __proto__: null, kind: ZONED, ns: instantOfLocal(date, time, offset, exact, zone, disambiguation, offsetOption, minutesMatch), zone, cal };
        }
        const DURATION_FIELDS = ["days", "hours", "microseconds", "milliseconds", "minutes", "months", "nanoseconds", "seconds", "weeks", "years"];
        // Reads the fields of a duration. Those that are missing come from `defaults`.
        function durationFields(bag, defaults) {
            const f = objectCreate(null);
            let any = false;
            for (let i = 0; i < DURATION_FIELDS.length; i++) {
                const name = DURATION_FIELDS[i];
                const value = bag[name];
                if (value !== undefined) any = true;
                f[name] = value === undefined ? defaults === undefined ? 0 : defaults[name] : toIntegerIfIntegral(value);
            }
            if (!any) throw typeError("The object has none of the fields of a duration");
            return makeDurationFields(f.years, f.months, f.weeks, f.days, f.hours, f.minutes, f.seconds, f.milliseconds, f.microseconds, f.nanoseconds);
        }
        function toDuration(item) {
            if (isObj(item)) {
                const r = recordOf(item);
                if (r !== undefined && r.kind === DURATION) return r;
                return durationFields(item, undefined);
            }
            requireString(item, "The duration");
            const p = parseDuration(item);
            if (p === undefined) throw rangeError("Invalid duration: " + item);
            return makeDurationFields(p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7], p[8], p[9]);
        }
        // The option `relativeTo` as the slots of a date or of a date in a time zone, or undefined
        function getRelativeTo(options) {
            const value = options.relativeTo;
            if (value === undefined) return undefined;
            let zone, cal, date, time, offset, exact = false, minutesMatch = false;
            if (isObj(value)) {
                const r = recordOf(value);
                if (r !== undefined) {
                    if (r.kind === ZONED || r.kind === DATE) return r;
                    if (r.kind === DATE_TIME) return { __proto__: null, kind: DATE, date: checkDate(r.dt.date), cal: r.cal };
                }
                cal = calendarOfBag(value);
                const fields = prepareFields(cal, value, DATE_FIELDS, ZONED_FIELDS, NO_FIELDS);
                date = dateFromFields(cal, fields, "constrain");
                time = regulateTime(fields, "constrain");
                zone = fields.timeZone;
                if (fields.offset !== undefined) offset = parseOffset(fields.offset)[0];
            } else {
                const p = parse(value, F_DATE_TIME | F_ZONED, "relativeTo");
                if (p[6] !== undefined) {
                    zone = knownZone(p[6]);
                    exact = p[4];
                    if (exact) offset = 0;
                    else if (p[5] !== undefined) {
                        const parsed = parseOffset(p[5]);
                        offset = parsed[0];
                        minutesMatch = !parsed[1];
                    }
                }
                cal = parsedCalendar(p);
                date = parsedDate(p);
                time = p[3] === undefined ? undefined : parsedTime(p);
            }
            if (zone === undefined) return { __proto__: null, kind: DATE, date: checkDate(date), cal };
            return { __proto__: null, kind: ZONED, ns: instantOfLocal(date, time, offset, exact, zone, "compatible", "reject", minutesMatch), zone, cal };
        }

        // --- Strings ---

        function formatFraction(ns, digits) {
            if (digits === 0 || digits === -1 && ns === 0) return "";
            let text = pad(ns, 9);
            if (digits === -1) {
                let end = 9;
                while (vmCall(strCharCodeAt, text, end - 1) === 48) end--;
                text = vmCall(strSlice, text, 0, end);
            } else {
                text = vmCall(strSlice, text, 0, digits);
            }
            return "." + text;
        }
        function formatTime(t, digits) {
            const text = pad(t.h, 2) + ":" + pad(t.mi, 2);
            if (digits === -2) return text;
            return text + ":" + pad(t.s, 2) + formatFraction(t.ms * 1e6 + t.us * 1000 + t.ns, digits);
        }
        function formatYear(y) {
            if (y >= 0 && y <= 9999) return pad(y, 4);
            return (y < 0 ? "-" : "+") + pad(mathAbs(y), 6);
        }
        function formatDate(date) {
            return formatYear(date.y) + "-" + pad(date.m, 2) + "-" + pad(date.d, 2);
        }
        function formatCalendar(cal, show) {
            if (show === "never" || show === "auto" && cal === ISO) return "";
            return "[" + (show === "critical" ? "!" : "") + "u-ca=" + cal.id + "]";
        }
        const formatDateTime = (dt, digits) => formatDate(dt.date) + "T" + formatTime(dt.time, digits);
        function formatYearMonth(r, show) {
            const text = show === "always" || show === "critical" || r.cal !== ISO ? formatDate(r.date) : formatYear(r.date.y) + "-" + pad(r.date.m, 2);
            return text + formatCalendar(r.cal, show);
        }
        function formatMonthDay(r, show) {
            const text = show === "always" || show === "critical" || r.cal !== ISO ? formatDate(r.date) : pad(r.date.m, 2) + "-" + pad(r.date.d, 2);
            return text + formatCalendar(r.cal, show);
        }
        function formatInstant(ns, zone, digits) {
            const text = formatDateTime(dateTimeAt(zone === undefined ? UTC : zone, ns), digits);
            return text + (zone === undefined ? "Z" : formatOffsetRounded(offsetAt(zone, ns)));
        }
        function formatZoned(r, digits, showCalendar, showZone, showOffset, step, mode) {
            const ns = checkInstant(roundInstant(r.ns, step, mode));
            const offset = offsetAt(r.zone, ns);
            let text = formatDateTime(dateTimeFromNs(ns + BigIntCtor(offset)), digits);
            if (showOffset !== "never") text += formatOffsetRounded(offset);
            if (showZone !== "never") text += "[" + (showZone === "critical" ? "!" : "") + r.zone.id + "]";
            return text + formatCalendar(r.cal, showCalendar);
        }
        function formatDuration(d, digits) {
            const sign = durationSign(d);
            const part = (n, unit) => n === 0 ? "" : integerText(mathAbs(n)) + unit;
            const date = part(d.years, "Y") + part(d.months, "M") + part(d.weeks, "W") + part(d.days, "D");
            let time = part(d.hours, "H") + part(d.minutes, "M");
            const subseconds = durationTime(makeDurationFields(0, 0, 0, 0, 0, 0, d.seconds, d.milliseconds, d.microseconds, d.nanoseconds));
            const abs = subseconds < 0n ? -subseconds : subseconds;
            const units = largestUnitOf(d);
            if (abs !== 0n || units >= SECOND || digits !== -1) {
                time += bigText(abs / 1000000000n) + formatFraction(NumberCtor(abs % 1000000000n), digits) + "S";
            }
            return (sign < 0 ? "-" : "") + "P" + date + (time === "" ? "" : "T" + time);
        }
        const bigText = (n) => StringCtor(n);
        const integerText = (n) => bigText(BigIntCtor(n));

        // --- Definitions ---

        function defineType(kind, length, ctor, statics, methods, getters) {
            const name = KIND_NAMES[kind];
            const proto = ctor.prototype;
            protos[kind] = proto;
            setMeta(ctor, name, length, true);
            defineProperty(ctor, "prototype", { __proto__: null, value: proto, writable: false, enumerable: false, configurable: false });
            defineProperty(proto, "constructor", { __proto__: null, value: ctor, writable: true, enumerable: false, configurable: true });
            defineProperty(proto, symToStringTag, { __proto__: null, value: "Temporal." + name, writable: false, enumerable: false, configurable: true });
            defineMethods(ctor, statics);
            const getterNames = objectKeys(getters);
            for (let i = 0; i < getterNames.length; i++) {
                const get = getters[getterNames[i]];
                defineAccessor(proto, getterNames[i], { get() { return get(slots(this, kind)); } }.get, undefined);
            }
            defineMethods(proto, methods);
            defineMethods(proto, {
                valueOf() {
                    throw typeError("Compare Temporal objects with `compare` or `equals`, and not with operators");
                },
            });
            defineProperty(Temporal, name, { __proto__: null, value: ctor, writable: true, enumerable: false, configurable: true });
        }
        function defineMethods(target, methods) {
            const names = objectKeys(methods);
            for (let i = 0; i < names.length; i++) vmDefineBuiltin(target, names[i], methods[names[i]], undefined, false);
        }
        function requireNew(newTarget, kind) {
            if (newTarget === undefined) throw typeError("Constructor Temporal." + KIND_NAMES[kind] + " requires 'new'");
        }
        // Getters for the fields that a calendar gives a date
        function calendarGetters(names, dateOf) {
            const result = { __proto__: null };
            for (let i = 0; i < names.length; i++) {
                const name = names[i];
                result[name] = (r) => calendarField(r.cal, dateOf(r), name);
            }
            return result;
        }
        const DATE_GETTERS = [
            "era", "eraYear", "year", "month", "monthCode", "day", "dayOfWeek", "dayOfYear", "weekOfYear", "yearOfWeek",
            "daysInWeek", "daysInMonth", "daysInYear", "monthsInYear", "inLeapYear",
        ];
        function addTimeGetters(getters, timeOf) {
            getters.hour = (r) => timeOf(r).h;
            getters.minute = (r) => timeOf(r).mi;
            getters.second = (r) => timeOf(r).s;
            getters.millisecond = (r) => timeOf(r).ms;
            getters.microsecond = (r) => timeOf(r).us;
            getters.nanosecond = (r) => timeOf(r).ns;
            return getters;
        }
        function toLocaleStringOf(value, kind, locales, options) {
            slots(value, kind);
            const { formatTemporal } = __vm__.lib;
            return formatTemporal === undefined ? `${value}` : formatTemporal(value, kind, locales, options);
        }

        const Temporal = objectCreate(objectProto);
        defineProperty(Temporal, symToStringTag, { __proto__: null, value: "Temporal", writable: false, enumerable: false, configurable: true });

        // --- Temporal.Instant ---

        function toBigIntArgument(value) {
            value = toPrim(value, "number");
            if (typeof value === "bigint") return value;
            if (typeof value === "string" || typeof value === "boolean") {
                try {
                    return BigIntCtor(value);
                } catch (e) {
                    throw new SyntaxErrorCtor("Cannot convert the string to a BigInt");
                }
            }
            throw typeError("Expected a BigInt");
        }
        function untilInstant(since, ns, other, options) {
            other = toInstant(other);
            const s = differenceSettings(since, options, TIME_UNITS, 0, NANOSECOND, SECOND);
            return finishDifference(since, { date: NO_DATE_DURATION, time: roundTime(other - ns, s.increment, s.smallest, s.mode) }, s.largest);
        }
        function addToInstant(ns, duration, sign) {
            const d = toDuration(duration);
            if (d.years !== 0 || d.months !== 0 || d.weeks !== 0 || d.days !== 0) throw rangeError("An instant has no days, weeks, months or years");
            return makeInstant(ns + BigIntCtor(sign) * durationTime(d));
        }
        // The options of `round` for units of a day
        function roundSettings(options, group, inclusiveDay) {
            options = roundingOptions(options, "smallestUnit");
            const increment = getIncrement(options);
            const mode = getRoundingMode(options, HALF_EXPAND);
            const unit = getOption(options, "smallestUnit", UNIT_NAMES, undefined);
            if (!(unit === DAY && group === "day")) checkUnit(unit, TIME_UNITS, false);
            if (inclusiveDay) checkIncrement(increment, NumberCtor(DAY_NS / UNIT_NS[unit]), true);
            else if (unit === DAY) checkIncrement(increment, 1, true);
            else checkIncrement(increment, UNIT_MAX[unit], false);
            return { unit, step: UNIT_NS[unit] * BigIntCtor(increment), mode };
        }
        defineType(INSTANT, 1, function Instant(epochNanoseconds) {
            requireNew(new.target, INSTANT);
            return construct(new.target, INSTANT, { __proto__: null, kind: INSTANT, ns: checkInstant(toBigIntArgument(epochNanoseconds)) });
        }, {
            from(item) {
                return makeInstant(toInstant(item));
            },
            fromEpochMilliseconds(epochMilliseconds) {
                const n = +epochMilliseconds;
                if (!isInteger(n)) throw rangeError("Expected an integer");
                return makeInstant(BigIntCtor(n) * 1000000n);
            },
            fromEpochNanoseconds(epochNanoseconds) {
                return makeInstant(toBigIntArgument(epochNanoseconds));
            },
            compare(one, two) {
                one = toInstant(one);
                return compareBig(one, toInstant(two));
            },
        }, {
            add(temporalDurationLike) {
                return addToInstant(slots(this, INSTANT).ns, temporalDurationLike, 1);
            },
            subtract(temporalDurationLike) {
                return addToInstant(slots(this, INSTANT).ns, temporalDurationLike, -1);
            },
            until(other, options = undefined) {
                return untilInstant(false, slots(this, INSTANT).ns, other, options);
            },
            since(other, options = undefined) {
                return untilInstant(true, slots(this, INSTANT).ns, other, options);
            },
            round(roundTo) {
                const { ns } = slots(this, INSTANT);
                const { step, mode } = roundSettings(roundTo, "time", true);
                return makeInstant(roundInstant(ns, step, mode));
            },
            equals(other) {
                const { ns } = slots(this, INSTANT);
                return ns === toInstant(other);
            },
            toString(options = undefined) {
                const { ns } = slots(this, INSTANT);
                options = getOptionsObject(options);
                const digits = getFractionalDigits(options);
                const mode = getRoundingMode(options, TRUNC);
                const unit = getUnit(options, "smallestUnit");
                const zone = options.timeZone;
                checkTimeUnit(unit);
                const known = zone === undefined ? undefined : toTimeZone(zone);
                const precision = secondsPrecision(unit, digits);
                return formatInstant(checkInstant(roundInstant(ns, precision.step, mode)), known, precision.digits);
            },
            toLocaleString(locales = undefined, options = undefined) {
                return toLocaleStringOf(this, INSTANT, locales, options);
            },
            toJSON() {
                return formatInstant(slots(this, INSTANT).ns, undefined, -1);
            },
            toZonedDateTimeISO(timeZone) {
                const { ns } = slots(this, INSTANT);
                return makeZoned(ns, toTimeZone(timeZone), ISO);
            },
        }, {
            __proto__: null,
            epochMilliseconds: (r) => epochMilliseconds(r.ns),
            epochNanoseconds: (r) => r.ns,
        });
        function epochMilliseconds(ns) {
            const ms = ns / 1000000n;
            return NumberCtor(ns < 0n && ms * 1000000n !== ns ? ms - 1n : ms);
        }
        // The smallest unit of a string: from minutes on
        function checkTimeUnit(unit) {
            checkUnit(unit, TIME_UNITS, false);
            if (unit === HOUR) throw rangeError("The smallestUnit must not be an hour");
        }

        // --- Temporal.Duration ---

        const toDurationArgument = (value) => value === undefined ? 0 : toIntegerIfIntegral(value);
        function addDurations(one, other, sign) {
            const two = toDuration(other);
            const largest = mathMin(largestUnitOf(one), largestUnitOf(two));
            if (largest < DAY) throw rangeError("Years, months and weeks need a date to start from");
            const time = checkTime(toInternal24(one).time + BigIntCtor(sign) * toInternal24(two).time);
            return make(DURATION, fromInternal({ date: NO_DATE_DURATION, time }, largest));
        }
        // The end of a duration from a date in a time zone
        function addZoned(ns, zone, cal, duration, overflow) {
            if (dateDurationSign(duration.date) === 0) return checkInstant(ns + duration.time);
            const dt = dateTimeAt(zone, ns);
            const date = calendarDateAdd(cal, dt.date, duration.date, overflow);
            return checkInstant(instantFor(zone, checkDateTime({ date, time: dt.time }), "compatible") + duration.time);
        }
        function daysOfDuration(d, relativeTo) {
            if (d.years === 0 && d.months === 0 && d.weeks === 0) return d.days;
            if (relativeTo === undefined) throw rangeError("Years, months and weeks need the option relativeTo");
            const end = calendarDateAdd(relativeTo.cal, relativeTo.date, { years: d.years, months: d.months, weeks: d.weeks, days: d.days }, "constrain");
            return epochDays(end) - epochDays(relativeTo.date);
        }
        function endOfPlain(relativeTo, d) {
            // Rounded days of the time, and the rest of it
            const { date, time } = toInternal24(d);
            const { days, time: rest } = balanceTime(time);
            const end = calendarDateAdd(relativeTo.cal, relativeTo.date, { years: date.years, months: date.months, weeks: date.weeks, days }, "constrain");
            return { date: end, time: rest };
        }
        defineType(DURATION, 0, function Duration(years, months, weeks, days, hours, minutes, seconds, milliseconds, microseconds, nanoseconds) {
            requireNew(new.target, DURATION);
            const y = toDurationArgument(years), mo = toDurationArgument(months), w = toDurationArgument(weeks);
            const d = toDurationArgument(days), h = toDurationArgument(hours), mi = toDurationArgument(minutes);
            const s = toDurationArgument(seconds), ms = toDurationArgument(milliseconds), us = toDurationArgument(microseconds);
            return construct(new.target, DURATION, makeDurationFields(y, mo, w, d, h, mi, s, ms, us, toDurationArgument(nanoseconds)));
        }, {
            from(item) {
                return make(DURATION, toDuration(item));
            },
            compare(one, two, options = undefined) {
                one = toDuration(one);
                two = toDuration(two);
                const relativeTo = getRelativeTo(getOptionsObject(options));
                let same = true;
                for (let i = 0; i < 10; i++) if (one[FIELDS[i]] !== two[FIELDS[i]]) same = false;
                if (same) return 0;
                const calendarUnits = mathMin(largestUnitOf(one), largestUnitOf(two)) <= DAY;
                if (relativeTo !== undefined && relativeTo.kind === ZONED && calendarUnits) {
                    const { ns, zone, cal } = relativeTo;
                    return compareBig(addZoned(ns, zone, cal, toInternal(one), "constrain"), addZoned(ns, zone, cal, toInternal(two), "constrain"));
                }
                const plain = relativeTo !== undefined && relativeTo.kind === DATE ? relativeTo : undefined;
                const days1 = daysOfDuration(one, plain);
                const days2 = daysOfDuration(two, plain);
                return compareBig(checkTime(durationTime(one) + BigIntCtor(days1) * DAY_NS), checkTime(durationTime(two) + BigIntCtor(days2) * DAY_NS));
            },
        }, {
            with(temporalDurationLike) {
                const d = slots(this, DURATION);
                if (!isObj(temporalDurationLike)) throw typeError("Expected an object");
                return make(DURATION, durationFields(temporalDurationLike, d));
            },
            negated() {
                return make(DURATION, negated(slots(this, DURATION)));
            },
            abs() {
                const d = slots(this, DURATION);
                return make(DURATION, durationSign(d) < 0 ? negated(d) : d);
            },
            add(other) {
                return addDurations(slots(this, DURATION), other, 1);
            },
            subtract(other) {
                return addDurations(slots(this, DURATION), other, -1);
            },
            round(roundTo) {
                const d = slots(this, DURATION);
                const options = roundingOptions(roundTo, "smallestUnit");
                let largest = getUnit(options, "largestUnit");
                const relativeTo = getRelativeTo(options);
                const increment = getIncrement(options);
                const mode = getRoundingMode(options, HALF_EXPAND);
                let smallest = getUnit(options, "smallestUnit");
                checkUnit(smallest, ALL_UNITS, false);
                const noSmallest = smallest === NONE;
                if (noSmallest) smallest = NANOSECOND;
                const existing = largestUnitOf(d);
                const defaultLargest = mathMin(existing, smallest);
                const noLargest = largest === NONE;
                if (noLargest || largest === -1) largest = defaultLargest;
                if (noSmallest && noLargest) throw rangeError("The option smallestUnit or largestUnit is required");
                if (largest > smallest) throw rangeError("The largestUnit must not be smaller than the smallestUnit");
                if (smallest > DAY) checkIncrement(increment, UNIT_MAX[smallest], false);
                if (increment > 1 && largest !== smallest && smallest <= DAY) throw rangeError("This rounding increment needs equal units");
                if (relativeTo !== undefined && relativeTo.kind === ZONED) {
                    const { ns, zone, cal } = relativeTo;
                    const target = addZoned(ns, zone, cal, toInternal(d), "constrain");
                    const result = differenceZonedRounded(ns, target, zone, cal, largest, increment, smallest, mode);
                    return make(DURATION, fromInternal(result, largest <= DAY ? HOUR : largest));
                }
                if (relativeTo !== undefined) {
                    const start = { date: relativeTo.date, time: MIDNIGHT };
                    const result = differenceDateTimeRounded(start, endOfPlain(relativeTo, d), relativeTo.cal, largest, increment, smallest, mode);
                    return make(DURATION, fromInternal(result, largest));
                }
                if (existing < DAY || largest < DAY) throw rangeError("Years, months and weeks need the option relativeTo");
                const { time } = toInternal24(d);
                if (smallest === DAY) {
                    const days = roundBig(time, DAY_NS * BigIntCtor(increment), mode) / DAY_NS;
                    return make(DURATION, fromInternal({ date: dateDuration(0, 0, 0, NumberCtor(days)), time: 0n }, largest));
                }
                return make(DURATION, fromInternal({ date: NO_DATE_DURATION, time: roundTime(time, increment, smallest, mode) }, largest));
            },
            total(totalOf) {
                const d = slots(this, DURATION);
                const options = roundingOptions(totalOf, "unit");
                const relativeTo = getRelativeTo(options);
                const unit = getOption(options, "unit", UNIT_NAMES, undefined);
                checkUnit(unit, ALL_UNITS, false);
                if (relativeTo !== undefined && relativeTo.kind === ZONED) {
                    const { ns, zone, cal } = relativeTo;
                    const target = addZoned(ns, zone, cal, toInternal(d), "constrain");
                    if (unit > DAY) return divide(target - ns, UNIT_NS[unit]);
                    return totalRelative(differenceZoned(ns, target, zone, cal, unit), ns, target, dateTimeAt(zone, ns), zone, cal, unit);
                }
                if (relativeTo !== undefined) {
                    return differenceDateTimeTotal({ date: relativeTo.date, time: MIDNIGHT }, endOfPlain(relativeTo, d), relativeTo.cal, unit);
                }
                if (largestUnitOf(d) < DAY || unit < DAY) throw rangeError("Years, months and weeks need the option relativeTo");
                return divide(toInternal24(d).time, UNIT_NS[unit]);
            },
            toString(options = undefined) {
                const d = slots(this, DURATION);
                options = getOptionsObject(options);
                const digits = getFractionalDigits(options);
                const mode = getRoundingMode(options, TRUNC);
                const unit = getUnit(options, "smallestUnit");
                checkTimeUnit(unit);
                if (unit === MINUTE) throw rangeError("The smallestUnit must not be a minute");
                const precision = secondsPrecision(unit, digits);
                if (precision.step === 1n) return formatDuration(d, precision.digits);
                const internal = toInternal(d);
                internal.time = checkTime(roundBig(internal.time, precision.step, mode));
                return formatDuration(fromInternal(internal, mathMin(largestUnitOf(d), SECOND)), precision.digits);
            },
            toJSON() {
                return formatDuration(slots(this, DURATION), -1);
            },
            toLocaleString(locales = undefined, options = undefined) {
                return toLocaleStringOf(this, DURATION, locales, options);
            },
        }, durationGetters());
        function durationGetters() {
            const result = { __proto__: null };
            for (let i = 0; i < 10; i++) {
                const name = FIELDS[i];
                result[name] = (r) => r[name];
            }
            result.sign = durationSign;
            result.blank = (r) => durationSign(r) === 0;
            return result;
        }

        // --- Temporal.PlainDate ---

        // Adds a duration to a date, without its time
        function addToDate(r, duration, sign, options) {
            let d = toDuration(duration);
            if (sign < 0) d = negated(d);
            const overflow = getOverflow(getOptionsObject(options));
            return makeDate(calendarDateAdd(r.cal, r.date, toDateDuration(d), overflow), r.cal);
        }
        function untilDate(since, r, other, options) {
            other = toDate(other);
            sameCalendar(r.cal, other.cal);
            const s = differenceSettings(since, options, DATE_UNITS, 0, DAY, DAY);
            if (compareDates(r.date, other.date) === 0) return make(DURATION, ZERO_DURATION());
            let result = { date: calendarDateUntil(r.cal, r.date, other.date, s.largest), time: 0n };
            if (s.smallest !== DAY || s.increment !== 1) {
                const start = { date: r.date, time: MIDNIGHT };
                const origin = utcNs(start);
                const dest = utcNs({ date: other.date, time: MIDNIGHT });
                result = roundRelative(result, origin, dest, start, undefined, r.cal, s.largest, s.increment, s.smallest, s.mode);
            }
            return finishDifference(since, result, DAY);
        }
        // `with` for the types that have a date
        function changedFields(r, date, bag, names, timeNames, own) {
            rejectNonFields(bag);
            const fields = toCalendar(r.cal, date);
            delete fields.month;
            if (own !== undefined) {
                const added = objectKeys(own);
                for (let i = 0; i < added.length; i++) fields[added[i]] = own[added[i]];
            }
            return mergeFields(r.cal, fields, prepareFields(r.cal, bag, names, timeNames, PARTIAL));
        }
        const timeAsFields = (t) => ({ __proto__: null, hour: t.h, minute: t.mi, second: t.s, millisecond: t.ms, microsecond: t.us, nanosecond: t.ns });
        const monthDayOf = (r, date) => {
            const f = toCalendar(r.cal, date);
            return makeMonthDay(monthDayFromFields(r.cal, { __proto__: null, monthCode: f.monthCode, day: f.day }, "constrain"), r.cal);
        };
        const yearMonthOf = (r, date) => {
            const f = toCalendar(r.cal, date);
            return makeYearMonth(yearMonthFromFields(r.cal, { __proto__: null, year: f.year, monthCode: f.monthCode }, "constrain"), r.cal);
        };
        const showCalendarOf = (options) => getOption(options, "calendarName", SHOW_CALENDAR, "auto");
        const dateGetters = calendarGetters(DATE_GETTERS, (r) => r.date);
        dateGetters.calendarId = (r) => r.cal.id;
        defineType(DATE, 3, function PlainDate(isoYear, isoMonth, isoDay, calendar = undefined) {
            requireNew(new.target, DATE);
            const y = toIntegerWithTruncation(isoYear), m = toIntegerWithTruncation(isoMonth), d = toIntegerWithTruncation(isoDay);
            const cal = constructorCalendar(calendar);
            if (!isValidDate(y, m, d)) throw rangeError("Invalid date");
            return construct(new.target, DATE, { __proto__: null, kind: DATE, date: checkDate({ y, m, d }), cal });
        }, {
            from(item, options = undefined) {
                return make(DATE, toDate(item, options));
            },
            compare(one, two) {
                one = toDate(one);
                return compareDates(one.date, toDate(two).date);
            },
        }, {
            toPlainYearMonth() {
                const r = slots(this, DATE);
                return yearMonthOf(r, r.date);
            },
            toPlainMonthDay() {
                const r = slots(this, DATE);
                return monthDayOf(r, r.date);
            },
            add(temporalDurationLike, options = undefined) {
                return addToDate(slots(this, DATE), temporalDurationLike, 1, options);
            },
            subtract(temporalDurationLike, options = undefined) {
                return addToDate(slots(this, DATE), temporalDurationLike, -1, options);
            },
            with(temporalDateLike, options = undefined) {
                const r = slots(this, DATE);
                const fields = changedFields(r, r.date, temporalDateLike, DATE_FIELDS, NO_FIELDS);
                return makeDate(dateFromFields(r.cal, fields, getOverflow(getOptionsObject(options))), r.cal);
            },
            withCalendar(calendarLike) {
                const { date } = slots(this, DATE);
                return makeDate(date, toCalendarId(calendarLike));
            },
            until(other, options = undefined) {
                return untilDate(false, slots(this, DATE), other, options);
            },
            since(other, options = undefined) {
                return untilDate(true, slots(this, DATE), other, options);
            },
            equals(other) {
                const r = slots(this, DATE);
                other = toDate(other);
                return compareDates(r.date, other.date) === 0 && r.cal.id === other.cal.id;
            },
            toPlainDateTime(temporalTime = undefined) {
                const r = slots(this, DATE);
                return makeDateTime(r.date, toOptionalTime(temporalTime), r.cal);
            },
            toZonedDateTime(item) {
                const r = slots(this, DATE);
                let zone;
                let time;
                if (isObj(item)) {
                    const value = item.timeZone;
                    if (value === undefined) {
                        zone = toTimeZone(item);
                    } else {
                        zone = toTimeZone(value);
                        time = item.plainTime;
                    }
                } else {
                    zone = toTimeZone(item);
                }
                if (time === undefined) return makeZoned(startOfDay(zone, r.date), zone, r.cal);
                const dt = checkDateTime({ date: r.date, time: toTime(time).time });
                return makeZoned(instantFor(zone, dt, "compatible"), zone, r.cal);
            },
            toString(options = undefined) {
                const r = slots(this, DATE);
                return formatDate(r.date) + formatCalendar(r.cal, showCalendarOf(getOptionsObject(options)));
            },
            toLocaleString(locales = undefined, options = undefined) {
                return toLocaleStringOf(this, DATE, locales, options);
            },
            toJSON() {
                const r = slots(this, DATE);
                return formatDate(r.date) + formatCalendar(r.cal, "auto");
            },
        }, dateGetters);

        // --- Temporal.PlainTime ---

        const toTimeArgument = (value) => value === undefined ? 0 : toIntegerWithTruncation(value);
        function addToTime(time, duration, sign) {
            const d = toDuration(duration);
            return makeTime(balanceTime(BigIntCtor(timeToNs(time)) + BigIntCtor(sign) * durationTime(d)).time);
        }
        function untilTime(since, time, other, options) {
            other = toTime(other).time;
            const s = differenceSettings(since, options, TIME_UNITS, 0, NANOSECOND, HOUR);
            const diff = roundTime(BigIntCtor(timeToNs(other) - timeToNs(time)), s.increment, s.smallest, s.mode);
            return finishDifference(since, { date: NO_DATE_DURATION, time: diff }, s.largest);
        }
        defineType(TIME, 0, function PlainTime(hour = 0, minute = 0, second = 0, millisecond = 0, microsecond = 0, nanosecond = 0) {
            requireNew(new.target, TIME);
            const h = toTimeArgument(hour), mi = toTimeArgument(minute), s = toTimeArgument(second);
            const ms = toTimeArgument(millisecond), us = toTimeArgument(microsecond), ns = toTimeArgument(nanosecond);
            if (!isValidTime(h, mi, s, ms, us, ns)) throw rangeError("Invalid time");
            return construct(new.target, TIME, { __proto__: null, kind: TIME, time: { h, mi, s, ms, us, ns } });
        }, {
            from(item, options = undefined) {
                return make(TIME, toTime(item, options));
            },
            compare(one, two) {
                one = toTime(one);
                return compareTimes(one.time, toTime(two).time);
            },
        }, {
            add(temporalDurationLike) {
                return addToTime(slots(this, TIME).time, temporalDurationLike, 1);
            },
            subtract(temporalDurationLike) {
                return addToTime(slots(this, TIME).time, temporalDurationLike, -1);
            },
            with(temporalTimeLike, options = undefined) {
                const { time } = slots(this, TIME);
                rejectNonFields(temporalTimeLike);
                const fields = timeFields(temporalTimeLike, timeAsFields(time));
                return makeTime(regulateTime(fields, getOverflow(getOptionsObject(options))));
            },
            until(other, options = undefined) {
                return untilTime(false, slots(this, TIME).time, other, options);
            },
            since(other, options = undefined) {
                return untilTime(true, slots(this, TIME).time, other, options);
            },
            round(roundTo) {
                const { time } = slots(this, TIME);
                const { step, mode } = roundSettings(roundTo, "time", false);
                return makeTime(balanceTime(roundBig(BigIntCtor(timeToNs(time)), step, mode)).time);
            },
            equals(other) {
                const { time } = slots(this, TIME);
                return compareTimes(time, toTime(other).time) === 0;
            },
            toString(options = undefined) {
                const { time } = slots(this, TIME);
                const { digits, step, mode } = timeStringSettings(options);
                return formatTime(balanceTime(roundBig(BigIntCtor(timeToNs(time)), step, mode)).time, digits);
            },
            toLocaleString(locales = undefined, options = undefined) {
                return toLocaleStringOf(this, TIME, locales, options);
            },
            toJSON() {
                return formatTime(slots(this, TIME).time, -1);
            },
        }, addTimeGetters({ __proto__: null }, (r) => r.time));
        function timeStringSettings(options) {
            options = getOptionsObject(options);
            const fraction = getFractionalDigits(options);
            const mode = getRoundingMode(options, TRUNC);
            const unit = getUnit(options, "smallestUnit");
            checkTimeUnit(unit);
            const { digits, step } = secondsPrecision(unit, fraction);
            return { digits, step, mode };
        }

        // --- Temporal.PlainDateTime ---

        // Rounding can end on another day
        function roundDateTime(dt, step, mode) {
            const { days, time } = balanceTime(roundBig(BigIntCtor(timeToNs(dt.time)), step, mode));
            return { date: addDays(dt.date, days), time };
        }
        function addToDateTime(r, duration, sign, options) {
            let d = toDuration(duration);
            if (sign < 0) d = negated(d);
            const overflow = getOverflow(getOptionsObject(options));
            const internal = toInternal24(d);
            const { days, time } = balanceTime(BigIntCtor(timeToNs(r.dt.time)) + internal.time);
            const { years, months, weeks } = internal.date;
            return makeDateTime(calendarDateAdd(r.cal, r.dt.date, { years, months, weeks, days }, overflow), time, r.cal);
        }
        function untilDateTime(since, r, other, options) {
            other = toDateTime(other);
            sameCalendar(r.cal, other.cal);
            const s = differenceSettings(since, options, ALL_UNITS, 0, NANOSECOND, DAY);
            if (compareDateTimes(r.dt, other.dt) === 0) return make(DURATION, ZERO_DURATION());
            return finishDifference(since, differenceDateTimeRounded(r.dt, other.dt, r.cal, s.largest, s.increment, s.smallest, s.mode), s.largest);
        }
        const dateTimeGetters = addTimeGetters(calendarGetters(DATE_GETTERS, (r) => r.dt.date), (r) => r.dt.time);
        dateTimeGetters.calendarId = (r) => r.cal.id;
        defineType(DATE_TIME, 3, function PlainDateTime(isoYear, isoMonth, isoDay, hour = 0, minute = 0, second = 0, millisecond = 0, microsecond = 0, nanosecond = 0, calendar = undefined) {
            requireNew(new.target, DATE_TIME);
            const y = toIntegerWithTruncation(isoYear), m = toIntegerWithTruncation(isoMonth), d = toIntegerWithTruncation(isoDay);
            const h = toTimeArgument(hour), mi = toTimeArgument(minute), s = toTimeArgument(second);
            const ms = toTimeArgument(millisecond), us = toTimeArgument(microsecond), ns = toTimeArgument(nanosecond);
            const cal = constructorCalendar(calendar);
            if (!isValidDate(y, m, d)) throw rangeError("Invalid date");
            if (!isValidTime(h, mi, s, ms, us, ns)) throw rangeError("Invalid time");
            const dt = checkDateTime({ date: { y, m, d }, time: { h, mi, s, ms, us, ns } });
            return construct(new.target, DATE_TIME, { __proto__: null, kind: DATE_TIME, dt, cal });
        }, {
            from(item, options = undefined) {
                return make(DATE_TIME, toDateTime(item, options));
            },
            compare(one, two) {
                one = toDateTime(one);
                return compareDateTimes(one.dt, toDateTime(two).dt);
            },
        }, {
            with(temporalDateTimeLike, options = undefined) {
                const r = slots(this, DATE_TIME);
                const fields = changedFields(r, r.dt.date, temporalDateTimeLike, DATE_FIELDS, TIME_FIELDS, timeAsFields(r.dt.time));
                const overflow = getOverflow(getOptionsObject(options));
                const date = dateFromFields(r.cal, fields, overflow);
                return makeDateTime(date, regulateTime(fields, overflow), r.cal);
            },
            withPlainTime(plainTimeLike = undefined) {
                const r = slots(this, DATE_TIME);
                return makeDateTime(r.dt.date, toOptionalTime(plainTimeLike), r.cal);
            },
            withCalendar(calendar) {
                const { dt } = slots(this, DATE_TIME);
                return makeDateTime(dt.date, dt.time, toCalendarId(calendar));
            },
            add(temporalDurationLike, options = undefined) {
                return addToDateTime(slots(this, DATE_TIME), temporalDurationLike, 1, options);
            },
            subtract(temporalDurationLike, options = undefined) {
                return addToDateTime(slots(this, DATE_TIME), temporalDurationLike, -1, options);
            },
            until(other, options = undefined) {
                return untilDateTime(false, slots(this, DATE_TIME), other, options);
            },
            since(other, options = undefined) {
                return untilDateTime(true, slots(this, DATE_TIME), other, options);
            },
            round(roundTo) {
                const r = slots(this, DATE_TIME);
                const { step, mode } = roundSettings(roundTo, "day", false);
                const dt = roundDateTime(r.dt, step, mode);
                return makeDateTime(dt.date, dt.time, r.cal);
            },
            equals(other) {
                const r = slots(this, DATE_TIME);
                other = toDateTime(other);
                return compareDateTimes(r.dt, other.dt) === 0 && r.cal.id === other.cal.id;
            },
            toString(options = undefined) {
                const r = slots(this, DATE_TIME);
                options = getOptionsObject(options);
                const show = showCalendarOf(options);
                const { digits, step, mode } = timeStringSettings(options);
                return formatDateTime(checkDateTime(roundDateTime(r.dt, step, mode)), digits) + formatCalendar(r.cal, show);
            },
            toLocaleString(locales = undefined, options = undefined) {
                return toLocaleStringOf(this, DATE_TIME, locales, options);
            },
            toJSON() {
                const r = slots(this, DATE_TIME);
                return formatDateTime(r.dt, -1) + formatCalendar(r.cal, "auto");
            },
            toZonedDateTime(temporalTimeZoneLike, options = undefined) {
                const r = slots(this, DATE_TIME);
                const zone = toTimeZone(temporalTimeZoneLike);
                const disambiguation = getDisambiguation(getOptionsObject(options));
                return makeZoned(instantFor(zone, r.dt, disambiguation), zone, r.cal);
            },
            toPlainDate() {
                const r = slots(this, DATE_TIME);
                return makeDate(r.dt.date, r.cal);
            },
            toPlainTime() {
                return makeTime(slots(this, DATE_TIME).dt.time);
            },
        }, dateTimeGetters);

        // --- Temporal.PlainYearMonth ---

        function addToYearMonth(r, duration, sign, options) {
            let d = toDuration(duration);
            if (sign < 0) d = negated(d);
            const overflow = getOverflow(getOptionsObject(options));
            const { date, time } = toInternal(d);
            if (date.weeks !== 0 || date.days !== 0 || time !== 0n) throw rangeError("Only years and months can be added to a month");
            const start = checkDate(firstOfMonth(r));
            const f = toCalendar(r.cal, calendarDateAdd(r.cal, start, date, overflow));
            return makeYearMonth(yearMonthFromFields(r.cal, { __proto__: null, year: f.year, monthCode: f.monthCode }, overflow), r.cal);
        }
        function firstOfMonth(r) {
            const f = toCalendar(r.cal, r.date);
            return calendarToISO(r.cal, f.year, f.month, 1, "constrain");
        }
        function untilYearMonth(since, r, other, options) {
            other = toYearMonth(other);
            sameCalendar(r.cal, other.cal);
            const s = differenceSettings(since, options, DATE_UNITS, 1 << WEEK | 1 << DAY, MONTH, YEAR);
            if (compareDates(r.date, other.date) === 0) return make(DURATION, ZERO_DURATION());
            const start = { date: checkDate(firstOfMonth(r)), time: MIDNIGHT };
            const end = checkDate(firstOfMonth(other));
            const diff = calendarDateUntil(r.cal, start.date, end, s.largest);
            let result = { date: dateDuration(diff.years, diff.months, 0, 0), time: 0n };
            if (s.smallest !== MONTH || s.increment !== 1) {
                result = roundRelative(result, utcNs(start), utcNs({ date: end, time: MIDNIGHT }), start, undefined, r.cal, s.largest, s.increment, s.smallest, s.mode);
            }
            return finishDifference(since, result, DAY);
        }
        const yearMonthGetters = calendarGetters(
            ["era", "eraYear", "year", "month", "monthCode", "daysInYear", "daysInMonth", "monthsInYear", "inLeapYear"], (r) => r.date);
        yearMonthGetters.calendarId = (r) => r.cal.id;
        defineType(YEAR_MONTH, 2, function PlainYearMonth(isoYear, isoMonth, calendar = undefined, referenceISODay = 1) {
            requireNew(new.target, YEAR_MONTH);
            const y = toIntegerWithTruncation(isoYear), m = toIntegerWithTruncation(isoMonth);
            const cal = constructorCalendar(calendar);
            const d = referenceISODay === undefined ? 1 : toIntegerWithTruncation(referenceISODay);
            if (!isValidDate(y, m, d)) throw rangeError("Invalid date");
            return construct(new.target, YEAR_MONTH, { __proto__: null, kind: YEAR_MONTH, date: checkYearMonth({ y, m, d }), cal });
        }, {
            from(item, options = undefined) {
                return make(YEAR_MONTH, toYearMonth(item, options));
            },
            compare(one, two) {
                one = toYearMonth(one);
                return compareDates(one.date, toYearMonth(two).date);
            },
        }, {
            with(temporalYearMonthLike, options = undefined) {
                const r = slots(this, YEAR_MONTH);
                const fields = changedFields(r, r.date, temporalYearMonthLike, YEAR_MONTH_FIELDS, NO_FIELDS);
                return makeYearMonth(yearMonthFromFields(r.cal, fields, getOverflow(getOptionsObject(options))), r.cal);
            },
            add(temporalDurationLike, options = undefined) {
                return addToYearMonth(slots(this, YEAR_MONTH), temporalDurationLike, 1, options);
            },
            subtract(temporalDurationLike, options = undefined) {
                return addToYearMonth(slots(this, YEAR_MONTH), temporalDurationLike, -1, options);
            },
            until(other, options = undefined) {
                return untilYearMonth(false, slots(this, YEAR_MONTH), other, options);
            },
            since(other, options = undefined) {
                return untilYearMonth(true, slots(this, YEAR_MONTH), other, options);
            },
            equals(other) {
                const r = slots(this, YEAR_MONTH);
                other = toYearMonth(other);
                return compareDates(r.date, other.date) === 0 && r.cal.id === other.cal.id;
            },
            toString(options = undefined) {
                const r = slots(this, YEAR_MONTH);
                return formatYearMonth(r, showCalendarOf(getOptionsObject(options)));
            },
            toLocaleString(locales = undefined, options = undefined) {
                return toLocaleStringOf(this, YEAR_MONTH, locales, options);
            },
            toJSON() {
                return formatYearMonth(slots(this, YEAR_MONTH), "auto");
            },
            toPlainDate(item) {
                const r = slots(this, YEAR_MONTH);
                if (!isObj(item)) throw typeError("Expected an object with a day");
                const f = toCalendar(r.cal, r.date);
                const { day } = prepareFields(r.cal, item, ["day"], NO_FIELDS, ["day"]);
                return makeDate(dateFromFields(r.cal, { __proto__: null, year: f.year, monthCode: f.monthCode, day }, "constrain"), r.cal);
            },
        }, yearMonthGetters);

        // --- Temporal.PlainMonthDay ---

        const monthDayGetters = calendarGetters(["monthCode", "day"], (r) => r.date);
        monthDayGetters.calendarId = (r) => r.cal.id;
        defineType(MONTH_DAY, 2, function PlainMonthDay(isoMonth, isoDay, calendar = undefined, referenceISOYear = 1972) {
            requireNew(new.target, MONTH_DAY);
            const m = toIntegerWithTruncation(isoMonth), d = toIntegerWithTruncation(isoDay);
            const cal = constructorCalendar(calendar);
            const y = referenceISOYear === undefined ? 1972 : toIntegerWithTruncation(referenceISOYear);
            if (!isValidDate(y, m, d)) throw rangeError("Invalid date");
            return construct(new.target, MONTH_DAY, { __proto__: null, kind: MONTH_DAY, date: checkDate({ y, m, d }), cal });
        }, {
            from(item, options = undefined) {
                return make(MONTH_DAY, toMonthDay(item, options));
            },
        }, {
            with(temporalMonthDayLike, options = undefined) {
                const r = slots(this, MONTH_DAY);
                rejectNonFields(temporalMonthDayLike);
                const f = toCalendar(r.cal, r.date);
                const fields = mergeFields(r.cal, { monthCode: f.monthCode, day: f.day }, prepareFields(r.cal, temporalMonthDayLike, DATE_FIELDS, NO_FIELDS, PARTIAL));
                return makeMonthDay(monthDayFromFields(r.cal, fields, getOverflow(getOptionsObject(options))), r.cal);
            },
            equals(other) {
                const r = slots(this, MONTH_DAY);
                other = toMonthDay(other);
                return compareDates(r.date, other.date) === 0 && r.cal.id === other.cal.id;
            },
            toString(options = undefined) {
                const r = slots(this, MONTH_DAY);
                return formatMonthDay(r, showCalendarOf(getOptionsObject(options)));
            },
            toLocaleString(locales = undefined, options = undefined) {
                return toLocaleStringOf(this, MONTH_DAY, locales, options);
            },
            toJSON() {
                return formatMonthDay(slots(this, MONTH_DAY), "auto");
            },
            toPlainDate(item) {
                const r = slots(this, MONTH_DAY);
                if (!isObj(item)) throw typeError("Expected an object with a year");
                const f = toCalendar(r.cal, r.date);
                const more = prepareFields(r.cal, item, ["year"], NO_FIELDS, NO_FIELDS);
                more.monthCode = f.monthCode;
                more.day = f.day;
                return makeDate(dateFromFields(r.cal, more, "constrain"), r.cal);
            },
        }, monthDayGetters);

        // --- Temporal.ZonedDateTime ---

        function addToZoned(r, duration, sign, options) {
            let d = toDuration(duration);
            if (sign < 0) d = negated(d);
            const overflow = getOverflow(getOptionsObject(options));
            return makeZoned(addZoned(r.ns, r.zone, r.cal, toInternal(d), overflow), r.zone, r.cal);
        }
        function untilZoned(since, r, other, options) {
            other = toZoned(other);
            sameCalendar(r.cal, other.cal);
            const s = differenceSettings(since, options, ALL_UNITS, 0, NANOSECOND, HOUR);
            if (s.largest > DAY) {
                return finishDifference(since, { date: NO_DATE_DURATION, time: roundTime(other.ns - r.ns, s.increment, s.smallest, s.mode) }, s.largest);
            }
            if (!sameZone(r.zone, other.zone)) throw rangeError("Days and larger units need equal time zones");
            if (r.ns === other.ns) return make(DURATION, ZERO_DURATION());
            return finishDifference(since, differenceZonedRounded(r.ns, other.ns, r.zone, r.cal, s.largest, s.increment, s.smallest, s.mode), HOUR);
        }
        const localOf = (r) => dateTimeAt(r.zone, r.ns);
        const zonedGetters = addTimeGetters(calendarGetters(DATE_GETTERS, (r) => localOf(r).date), (r) => localOf(r).time);
        zonedGetters.calendarId = (r) => r.cal.id;
        zonedGetters.timeZoneId = (r) => r.zone.id;
        zonedGetters.epochMilliseconds = (r) => epochMilliseconds(r.ns);
        zonedGetters.epochNanoseconds = (r) => r.ns;
        zonedGetters.offsetNanoseconds = (r) => offsetAt(r.zone, r.ns);
        zonedGetters.offset = (r) => formatOffset(offsetAt(r.zone, r.ns), true);
        zonedGetters.hoursInDay = (r) => {
            const { date } = localOf(r);
            const start = startOfDay(r.zone, date);
            return divide(startOfDay(r.zone, addDays(date, 1)) - start, UNIT_NS[HOUR]);
        };
        defineType(ZONED, 2, function ZonedDateTime(epochNanoseconds, timeZone, calendar = undefined) {
            requireNew(new.target, ZONED);
            const ns = checkInstant(toBigIntArgument(epochNanoseconds));
            requireString(timeZone, "The time zone");
            const zone = knownZone(timeZone);
            return construct(new.target, ZONED, { __proto__: null, kind: ZONED, ns, zone, cal: constructorCalendar(calendar) });
        }, {
            from(item, options = undefined) {
                return make(ZONED, toZoned(item, options));
            },
            compare(one, two) {
                one = toZoned(one);
                return compareBig(one.ns, toZoned(two).ns);
            },
        }, {
            with(temporalZonedDateTimeLike, options = undefined) {
                const r = slots(this, ZONED);
                const dt = localOf(r);
                const own = timeAsFields(dt.time);
                const current = offsetAt(r.zone, r.ns);
                own.offset = formatOffset(current, true);
                const fields = changedFields(r, dt.date, temporalZonedDateTimeLike, DATE_FIELDS, OFFSET_TIME_FIELDS, own);
                options = getOptionsObject(options);
                const disambiguation = getDisambiguation(options);
                const offsetOption = getOption(options, "offset", OFFSET, "prefer");
                const overflow = getOverflow(options);
                const date = dateFromFields(r.cal, fields, overflow);
                const time = regulateTime(fields, overflow);
                const ns = instantOfLocal(date, time, parseOffset(fields.offset)[0], false, r.zone, disambiguation, offsetOption, false);
                return makeZoned(ns, r.zone, r.cal);
            },
            withPlainTime(plainTimeLike = undefined) {
                const r = slots(this, ZONED);
                const { date } = localOf(r);
                if (plainTimeLike === undefined) return makeZoned(startOfDay(r.zone, date), r.zone, r.cal);
                const dt = checkDateTime({ date, time: toTime(plainTimeLike).time });
                return makeZoned(instantFor(r.zone, dt, "compatible"), r.zone, r.cal);
            },
            withTimeZone(timeZone) {
                const r = slots(this, ZONED);
                return makeZoned(r.ns, toTimeZone(timeZone), r.cal);
            },
            withCalendar(calendar) {
                const r = slots(this, ZONED);
                return makeZoned(r.ns, r.zone, toCalendarId(calendar));
            },
            add(temporalDurationLike, options = undefined) {
                return addToZoned(slots(this, ZONED), temporalDurationLike, 1, options);
            },
            subtract(temporalDurationLike, options = undefined) {
                return addToZoned(slots(this, ZONED), temporalDurationLike, -1, options);
            },
            until(other, options = undefined) {
                return untilZoned(false, slots(this, ZONED), other, options);
            },
            since(other, options = undefined) {
                return untilZoned(true, slots(this, ZONED), other, options);
            },
            round(roundTo) {
                const r = slots(this, ZONED);
                const { unit, step, mode } = roundSettings(roundTo, "day", false);
                if (step === 1n) return makeZoned(r.ns, r.zone, r.cal);
                const dt = localOf(r);
                if (unit === DAY) {
                    const start = startOfDay(r.zone, dt.date);
                    const end = startOfDay(r.zone, addDays(dt.date, 1));
                    return makeZoned(start + roundBig(r.ns - start, end - start, mode), r.zone, r.cal);
                }
                const rounded = checkDateTime(roundDateTime(dt, step, mode));
                const offset = offsetAt(r.zone, r.ns);
                return makeZoned(instantOfLocal(rounded.date, rounded.time, offset, false, r.zone, "compatible", "prefer", false), r.zone, r.cal);
            },
            equals(other) {
                const r = slots(this, ZONED);
                other = toZoned(other);
                return r.ns === other.ns && sameZone(r.zone, other.zone) && r.cal.id === other.cal.id;
            },
            toString(options = undefined) {
                const r = slots(this, ZONED);
                options = getOptionsObject(options);
                const showCalendar = showCalendarOf(options);
                const fraction = getFractionalDigits(options);
                const showOffset = getOption(options, "offset", SHOW_OFFSET, "auto");
                const mode = getRoundingMode(options, TRUNC);
                const unit = getUnit(options, "smallestUnit");
                const showZone = getOption(options, "timeZoneName", SHOW_ZONE, "auto");
                checkTimeUnit(unit);
                const { digits, step } = secondsPrecision(unit, fraction);
                return formatZoned(r, digits, showCalendar, showZone, showOffset, step, mode);
            },
            toLocaleString(locales = undefined, options = undefined) {
                return toLocaleStringOf(this, ZONED, locales, options);
            },
            toJSON() {
                return formatZoned(slots(this, ZONED), -1, "auto", "auto", "auto", 1n, TRUNC);
            },
            startOfDay() {
                const r = slots(this, ZONED);
                return makeZoned(startOfDay(r.zone, localOf(r).date), r.zone, r.cal);
            },
            getTimeZoneTransition(directionParam) {
                const r = slots(this, ZONED);
                if (directionParam === undefined) throw typeError("The direction is required");
                let options = directionParam;
                if (typeof options === "string") {
                    options = objectCreate(null);
                    options.direction = directionParam;
                } else {
                    options = getOptionsObject(options);
                }
                const forward = getOption(options, "direction", DIRECTION, undefined) === "next";
                if (r.zone.offset !== undefined) return null;
                // The second that starts before or at the instant, or the next one
                const seconds = forward ? floorSeconds(r.ns) : -floorSeconds(-r.ns);
                const at = zoneTransition(r.zone.index, seconds, forward);
                if (at === undefined || mathAbs(at) > 8640000000000) return null;
                return makeZoned(BigIntCtor(at) * 1000000000n, r.zone, r.cal);
            },
            toInstant() {
                return makeInstant(slots(this, ZONED).ns);
            },
            toPlainDate() {
                const r = slots(this, ZONED);
                return makeDate(localOf(r).date, r.cal);
            },
            toPlainTime() {
                return makeTime(localOf(slots(this, ZONED)).time);
            },
            toPlainDateTime() {
                const r = slots(this, ZONED);
                const dt = localOf(r);
                return makeDateTime(dt.date, dt.time, r.cal);
            },
        }, zonedGetters);

        // --- Temporal.Now ---

        const nowNs = () => BigIntCtor(dateNow()) * 1000000n;
        const zoneOrSystem = (value) => value === undefined ? systemZone() : toTimeZone(value);
        const Now = objectCreate(objectProto);
        defineProperty(Now, symToStringTag, { __proto__: null, value: "Temporal.Now", writable: false, enumerable: false, configurable: true });
        defineProperty(Temporal, "Now", { __proto__: null, value: Now, writable: true, enumerable: false, configurable: true });
        defineMethods(Now, {
            timeZoneId() {
                return systemZone().id;
            },
            instant() {
                return makeInstant(nowNs());
            },
            plainDateTimeISO(temporalTimeZoneLike = undefined) {
                const { date, time } = dateTimeAt(zoneOrSystem(temporalTimeZoneLike), nowNs());
                return makeDateTime(date, time, ISO);
            },
            zonedDateTimeISO(temporalTimeZoneLike = undefined) {
                return makeZoned(nowNs(), zoneOrSystem(temporalTimeZoneLike), ISO);
            },
            plainDateISO(temporalTimeZoneLike = undefined) {
                return makeDate(dateTimeAt(zoneOrSystem(temporalTimeZoneLike), nowNs()).date, ISO);
            },
            plainTimeISO(temporalTimeZoneLike = undefined) {
                return makeTime(dateTimeAt(zoneOrSystem(temporalTimeZoneLike), nowNs()).time);
            },
        });
        // For intl.js
        const internals = {
            __proto__: null, Temporal, makeInstant, recordOf, kindOf, DATE, TIME, DATE_TIME, YEAR_MONTH, MONTH_DAY, INSTANT, ZONED, DURATION, systemZone, NOON,
            MIDNIGHT, zoneOfIdentifier, offsetAt, dateTimeAt, dateTimeFromNs, instantFor, utcNs, toCalendar, calendarField, CALENDARS,
            dayOfWeek, epochDays, dateFromDays, toDuration, durationSign, durationTime, checkDateTime, formatOffset, calendarYear, monthCodeNumber, formatDate,
        };
        return internals;
    }

    let internals;
    const getTemporal = __vm__.lib.lazyGlobal("Temporal", () => {
        internals = load();
        return internals.Temporal;
    });
    // For intl.js
    const getInternals = __vm__.lib.temporal = () => {
        getTemporal();
        return internals;
    };
    vmDefineBuiltin(Date.prototype, "toTemporalInstant", {
        toTemporalInstant() {
            if (slotOf(this) !== "Date") throw new TypeErrorCtor("The receiver is not a Date");
            const ms = vmCall(dateGetTime, this);
            if (ms !== ms) throw new RangeErrorCtor("Invalid date");
            const { makeInstant } = getInternals();
            return makeInstant(BigIntCtor(ms) * 1000000n);
        },
    }.toTemporalInstant, 0, false);
})();
