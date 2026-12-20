// ES2026 Temporal methods (build-time precompiled JS builtins, Section 5.2 / 11.4).
(function () {
    "use strict";
    if (typeof Temporal === "undefined") return;

    const defineProperty = Object.defineProperty;
    const TypeErrorCtor = TypeError;
    const RangeErrorCtor = RangeError;
    const symToStringTag = Symbol.toStringTag;

    function def(obj, name, fn) {
        defineProperty(obj, name, { value: fn, writable: true, enumerable: false, configurable: true });
    }

    function setTag(proto, tag) {
        defineProperty(proto, symToStringTag, { value: tag, writable: false, enumerable: false, configurable: true });
    }

    function isLeapYear(y) {
        return (y % 4 === 0 && y % 100 !== 0) || (y % 400 === 0);
    }

    function daysInMonth(y, m) {
        if (m === 2) return isLeapYear(y) ? 29 : 28;
        if (m === 4 || m === 6 || m === 9 || m === 11) return 30;
        return 31;
    }

    function toIntFinite(v, name) {
        const n = Number(v);
        if (!isFinite(n)) throw new RangeErrorCtor(name + " must be finite");
        return Math.trunc(n);
    }

    function daysFromCivil(y, m, d) {
        const yy = y - (m <= 2 ? 1 : 0);
        const era = Math.floor(yy / 400);
        const yoe = yy - era * 400;
        const doy = Math.floor((153 * (m + (m > 2 ? -3 : 9)) + 2) / 5) + d - 1;
        const doe = yoe * 365 + Math.floor(yoe / 4) - Math.floor(yoe / 100) + doy;
        return era * 146097 + doe - 719468;
    }

    function civilFromDays(z) {
        const zz = z + 719468;
        const era = Math.floor(zz / 146097);
        const doe = zz - era * 146097;
        const yoe = Math.floor((doe - Math.floor(doe / 1460) + Math.floor(doe / 36524) - Math.floor(doe / 146096)) / 365);
        let y = yoe + era * 400;
        const doy = doe - (365 * yoe + Math.floor(yoe / 4) - Math.floor(yoe / 100));
        const mp = Math.floor((5 * doy + 2) / 153);
        const d = doy - Math.floor((153 * mp + 2) / 5) + 1;
        const m = mp + (mp < 10 ? 3 : -9);
        if (m <= 2) y += 1;
        return [y, m, d];
    }

    function checkOverflowOption(options) {
        if (options === undefined) return "constrain";
        if (options === null || typeof options !== "object") {
            throw new TypeErrorCtor("options must be an object");
        }
        const ov = options.overflow;
        if (ov === undefined) return "constrain";
        const s = String(ov);
        if (s !== "constrain" && s !== "reject") {
            throw new RangeErrorCtor("Invalid overflow option: " + s);
        }
        return s;
    }

    function parseIsoDateStrict(str) {
        if (typeof str !== "string" || str.length === 0) {
            throw new RangeErrorCtor("Invalid ISO date string");
        }
        if (str.indexOf("\u2212") !== -1) {
            throw new RangeErrorCtor("Variant minus sign not allowed");
        }
        // Validate bracket annotations if present
        let cal = "iso8601";
        let calCount = 0;
        let hasCriticalCal = false;
        let core = str;
        const brIdx = str.indexOf("[");
        if (brIdx !== -1) {
            core = str.slice(0, brIdx);
            let rest = str.slice(brIdx);
            while (rest.length > 0) {
                if (rest[0] !== "[") throw new RangeErrorCtor("Invalid annotation syntax");
                const end = rest.indexOf("]");
                if (end === -1) throw new RangeErrorCtor("Unterminated annotation");
                const inner = rest.slice(1, end);
                rest = rest.slice(end + 1);
                if (inner.indexOf("=") !== -1) {
                    const eq = inner.indexOf("=");
                    let key = inner.slice(0, eq);
                    const val = inner.slice(eq + 1);
                    let critical = false;
                    if (key.startsWith("!")) {
                        critical = true;
                        key = key.slice(1);
                    }
                    if (!/^[a-z_][a-z0-9_-]*$/.test(key)) {
                        throw new RangeErrorCtor("Invalid annotation key: " + key);
                    }
                    if (key === "u-ca") {
                        calCount++;
                        if (critical) hasCriticalCal = true;
                        if (calCount === 1) cal = val;
                    } else if (critical) {
                        throw new RangeErrorCtor("Unknown critical annotation: " + key);
                    }
                }
            }
            if (calCount > 1 && hasCriticalCal) {
                throw new RangeErrorCtor("Multiple calendar annotations with critical flag");
            }
        }
        // Split date / time
        let datePart = core;
        let timePart = null;
        const tIdx = core.indexOf("T") !== -1 ? core.indexOf("T") : (core.indexOf("t") !== -1 ? core.indexOf("t") : core.indexOf(" "));
        if (tIdx !== -1) {
            datePart = core.slice(0, tIdx);
            timePart = core.slice(tIdx + 1);
            if (timePart.indexOf("Z") !== -1 || timePart.indexOf("z") !== -1) {
                // Allowed only for Instant/ZDT; check decimals
            }
            const dotIdx = timePart.indexOf(".");
            if (dotIdx !== -1) {
                let fracLen = 0;
                for (let i = dotIdx + 1; i < timePart.length; i++) {
                    const c = timePart.charCodeAt(i);
                    if (c >= 48 && c <= 57) fracLen++;
                    else break;
                }
                if (fracLen > 9) throw new RangeErrorCtor("More than 9 fractional second digits");
            }
        }
        if (datePart.startsWith("-000000")) {
            throw new RangeErrorCtor("Negative zero extended year is invalid");
        }
        const m = /^([+-]\d{6}|\d{4})-?(\d{2})-?(\d{2})$/.exec(datePart);
        if (!m) throw new RangeErrorCtor("Invalid ISO date: " + str);
        const y = Number(m[1]);
        const mo = Number(m[2]);
        const d = Number(m[3]);
        if (mo < 1 || mo > 12 || d < 1 || d > daysInMonth(y, mo)) {
            throw new RangeErrorCtor("Invalid date components");
        }
        return { year: y, month: mo, day: d, calendar: cal, timePart: timePart };
    }

    function parseIsoTimeStrict(str) {
        if (typeof str !== "string" || str.length === 0) {
            throw new RangeErrorCtor("Invalid ISO time string");
        }
        let core = str;
        const brIdx = core.indexOf("[");
        if (brIdx !== -1) core = core.slice(0, brIdx);
        const tIdx = core.indexOf("T") !== -1 ? core.indexOf("T") : core.indexOf("t");
        if (tIdx !== -1) core = core.slice(tIdx + 1);
        const m = /^(\d{2})(?::?(\d{2})(?::?(\d{2})(?:[.,](\d{1,9}))?)?)?$/.exec(core);
        if (!m) throw new RangeErrorCtor("Invalid ISO time: " + str);
        const hour = Number(m[1]);
        const minute = m[2] !== undefined ? Number(m[2]) : 0;
        let second = m[3] !== undefined ? Number(m[3]) : 0;
        if (second === 60) second = 59;
        let nsTotal = 0;
        if (m[4] !== undefined) {
            const frac = (m[4] + "000000000").slice(0, 9);
            nsTotal = Number(frac);
        }
        const millisecond = Math.floor(nsTotal / 1000000);
        const microsecond = Math.floor((nsTotal % 1000000) / 1000);
        const nanosecond = nsTotal % 1000;
        return { hour, minute, second, millisecond, microsecond, nanosecond };
    }

    function parseIsoDurationStrict(str) {
        if (typeof str !== "string" || str.length === 0) {
            throw new RangeErrorCtor("Invalid ISO duration string");
        }
        const m = /^([+-])?P(?:(\d+)Y)?(?:(\d+)M)?(?:(\d+)W)?(?:(\d+)D)?(?:T(?:(\d+)H)?(?:(\d+)M)?(?:(\d+)(?:[.,](\d{1,9}))?S)?)?$/i.exec(str);
        if (!m) throw new RangeErrorCtor("Invalid ISO duration: " + str);
        const sign = m[1] === "-" ? -1 : 1;
        const g = function (idx) { return m[idx] !== undefined ? sign * Number(m[idx]) : 0; };
        let ms = 0, us = 0, ns = 0;
        if (m[9] !== undefined) {
            const frac = Number((m[9] + "000000000").slice(0, 9));
            ms = sign * Math.floor(frac / 1000000);
            us = sign * Math.floor((frac % 1000000) / 1000);
            ns = sign * (frac % 1000);
        }
        return new Temporal.Duration(g(2), g(3), g(4), g(5), g(6), g(7), g(8), ms, us, ns);
    }

    function coerceDuration(item) {
        if (item instanceof Temporal.Duration) return item;
        if (typeof item === "string") return parseIsoDurationStrict(item);
        if (item === null || typeof item !== "object") {
            throw new TypeErrorCtor("Invalid Duration input");
        }
        const fields = ["years", "months", "weeks", "days", "hours", "minutes", "seconds", "milliseconds", "microseconds", "nanoseconds"];
        const vals = [];
        let any = false;
        for (let i = 0; i < fields.length; i++) {
            const v = item[fields[i]];
            if (v !== undefined) {
                any = true;
                vals.push(toIntFinite(v, fields[i]));
            } else {
                vals.push(0);
            }
        }
        if (!any) throw new TypeErrorCtor("Duration property bag has no recognized fields");
        return new Temporal.Duration(vals[0], vals[1], vals[2], vals[3], vals[4], vals[5], vals[6], vals[7], vals[8], vals[9]);
    }

    function addDaysToYMD(y, m, d, years, months, weeks, days, overflow) {
        let ny = y + years;
        let nm = m + months;
        while (nm > 12) { nm -= 12; ny += 1; }
        while (nm < 1) { nm += 12; ny -= 1; }
        const maxD = daysInMonth(ny, nm);
        let nd = d;
        if (nd > maxD) {
            if (overflow === "reject") throw new RangeErrorCtor("Day out of range");
            nd = maxD;
        }
        const totalDays = daysFromCivil(ny, nm, nd) + weeks * 7 + days;
        return civilFromDays(totalDays);
    }

    // --- Temporal.PlainDate ---
    const PD = Temporal.PlainDate;
    setTag(PD.prototype, "Temporal.PlainDate");

    def(PD, "from", function from(item, options) {
        const overflow = checkOverflowOption(options);
        if (item instanceof PD) {
            return new PD(item.year, item.month, item.day, item.calendarId);
        }
        if (typeof item === "string") {
            const p = parseIsoDateStrict(item);
            return new PD(p.year, p.month, p.day, p.calendar);
        }
        if (item === null || typeof item !== "object") {
            throw new TypeErrorCtor("PlainDate.from requires an object or string");
        }
        const yRaw = item.year;
        if (yRaw === undefined) throw new TypeErrorCtor("Missing year property");
        const y = toIntFinite(yRaw, "year");
        let mo;
        if (item.month !== undefined) {
            mo = toIntFinite(item.month, "month");
        } else if (item.monthCode !== undefined) {
            const mc = String(item.monthCode);
            const mm = /^M(\d{2})$/.exec(mc);
            if (!mm) throw new RangeErrorCtor("Invalid monthCode: " + mc);
            mo = Number(mm[1]);
        } else {
            throw new TypeErrorCtor("Missing month or monthCode property");
        }
        if (item.day === undefined) throw new TypeErrorCtor("Missing day property");
        let d = toIntFinite(item.day, "day");
        if (overflow === "constrain") {
            if (mo < 1) mo = 1;
            if (mo > 12) mo = 12;
            const maxD = daysInMonth(y, mo);
            if (d < 1) d = 1;
            if (d > maxD) d = maxD;
        }
        let cal = "iso8601";
        if (item.calendar !== undefined) {
            cal = String(item.calendar);
            if (cal.length === 0) throw new RangeErrorCtor("Invalid calendar");
        } else if (item.calendarId !== undefined) {
            cal = String(item.calendarId);
        }
        return new PD(y, mo, d, cal);
    });

    def(PD, "compare", function compare(one, two) {
        const a = PD.from(one);
        const b = PD.from(two);
        if (a.year !== b.year) return a.year < b.year ? -1 : 1;
        if (a.month !== b.month) return a.month < b.month ? -1 : 1;
        if (a.day !== b.day) return a.day < b.day ? -1 : 1;
        return 0;
    });

    def(PD.prototype, "equals", function equals(other) {
        if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
        const b = PD.from(other);
        return this.year === b.year && this.month === b.month && this.day === b.day && this.calendarId === b.calendarId;
    });

    def(PD.prototype, "with", function withFn(temporalDateLike, options) {
        if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
        if (temporalDateLike === null || typeof temporalDateLike !== "object") {
            throw new TypeErrorCtor("PlainDate.prototype.with requires an object");
        }
        const overflow = checkOverflowOption(options);
        const y = temporalDateLike.year !== undefined ? toIntFinite(temporalDateLike.year, "year") : this.year;
        let mo = this.month;
        if (temporalDateLike.month !== undefined) mo = toIntFinite(temporalDateLike.month, "month");
        else if (temporalDateLike.monthCode !== undefined) {
            const mm = /^M(\d{2})$/.exec(String(temporalDateLike.monthCode));
            if (!mm) throw new RangeErrorCtor("Invalid monthCode");
            mo = Number(mm[1]);
        }
        let d = temporalDateLike.day !== undefined ? toIntFinite(temporalDateLike.day, "day") : this.day;
        if (overflow === "constrain") {
            if (mo < 1) mo = 1;
            if (mo > 12) mo = 12;
            const maxD = daysInMonth(y, mo);
            if (d < 1) d = 1;
            if (d > maxD) d = maxD;
        }
        return new PD(y, mo, d, this.calendarId);
    });

    def(PD.prototype, "add", function add(durLike, options) {
        if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
        const dur = coerceDuration(durLike);
        const overflow = checkOverflowOption(options);
        const ymd = addDaysToYMD(this.year, this.month, this.day, dur.years, dur.months, dur.weeks, dur.days, overflow);
        return new PD(ymd[0], ymd[1], ymd[2], this.calendarId);
    });

    def(PD.prototype, "subtract", function subtract(durLike, options) {
        if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
        const dur = coerceDuration(durLike);
        const overflow = checkOverflowOption(options);
        const ymd = addDaysToYMD(this.year, this.month, this.day, -dur.years, -dur.months, -dur.weeks, -dur.days, overflow);
        return new PD(ymd[0], ymd[1], ymd[2], this.calendarId);
    });

    def(PD.prototype, "until", function until(other) {
        if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
        const b = PD.from(other);
        const diff = daysFromCivil(b.year, b.month, b.day) - daysFromCivil(this.year, this.month, this.day);
        return new Temporal.Duration(0, 0, 0, diff);
    });

    def(PD.prototype, "since", function since(other) {
        if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
        const b = PD.from(other);
        const diff = daysFromCivil(this.year, this.month, this.day) - daysFromCivil(b.year, b.month, b.day);
        return new Temporal.Duration(0, 0, 0, diff);
    });

    def(PD.prototype, "toPlainDateTime", function toPlainDateTime(plainTime) {
        if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
        if (plainTime === undefined) return new Temporal.PlainDateTime(this.year, this.month, this.day);
        const t = Temporal.PlainTime.from(plainTime);
        return new Temporal.PlainDateTime(this.year, this.month, this.day, t.hour, t.minute, t.second, t.millisecond, t.microsecond, t.nanosecond, this.calendarId);
    });

    def(PD.prototype, "toPlainYearMonth", function toPlainYearMonth() {
        if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
        return new Temporal.PlainYearMonth(this.year, this.month);
    });

    def(PD.prototype, "toPlainMonthDay", function toPlainMonthDay() {
        if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
        return new Temporal.PlainMonthDay(this.month, this.day);
    });

    // --- Temporal.PlainTime ---
    const PT = Temporal.PlainTime;
    setTag(PT.prototype, "Temporal.PlainTime");

    def(PT, "from", function from(item, options) {
        checkOverflowOption(options);
        if (item instanceof PT) {
            return new PT(item.hour, item.minute, item.second, item.millisecond, item.microsecond, item.nanosecond);
        }
        if (typeof item === "string") {
            const p = parseIsoTimeStrict(item);
            return new PT(p.hour, p.minute, p.second, p.millisecond, p.microsecond, p.nanosecond);
        }
        if (item === null || typeof item !== "object") {
            throw new TypeErrorCtor("PlainTime.from requires an object or string");
        }
        const g = function (k) { return item[k] !== undefined ? toIntFinite(item[k], k) : 0; };
        return new PT(g("hour"), g("minute"), g("second"), g("millisecond"), g("microsecond"), g("nanosecond"));
    });

    def(PT, "compare", function compare(one, two) {
        const a = PT.from(one);
        const b = PT.from(two);
        const keys = ["hour", "minute", "second", "millisecond", "microsecond", "nanosecond"];
        for (let i = 0; i < keys.length; i++) {
            if (a[keys[i]] !== b[keys[i]]) return a[keys[i]] < b[keys[i]] ? -1 : 1;
        }
        return 0;
    });

    def(PT.prototype, "equals", function equals(other) {
        if (!(this instanceof PT)) throw new TypeErrorCtor("Incompatible receiver");
        return PT.compare(this, other) === 0;
    });

    def(PT.prototype, "with", function withFn(like, options) {
        if (!(this instanceof PT)) throw new TypeErrorCtor("Incompatible receiver");
        if (like === null || typeof like !== "object") throw new TypeErrorCtor("PlainTime.prototype.with requires an object");
        checkOverflowOption(options);
        const g = function (k, cur) { return like[k] !== undefined ? toIntFinite(like[k], k) : cur; };
        return new PT(
            g("hour", this.hour), g("minute", this.minute), g("second", this.second),
            g("millisecond", this.millisecond), g("microsecond", this.microsecond), g("nanosecond", this.nanosecond)
        );
    });

    // --- Temporal.PlainDateTime ---
    const PDT = Temporal.PlainDateTime;
    setTag(PDT.prototype, "Temporal.PlainDateTime");

    def(PDT, "from", function from(item, options) {
        checkOverflowOption(options);
        if (item instanceof PDT) {
            return new PDT(item.year, item.month, item.day, item.hour, item.minute, item.second, item.millisecond, item.microsecond, item.nanosecond, item.calendarId);
        }
        if (typeof item === "string") {
            const dp = parseIsoDateStrict(item);
            const tp = dp.timePart ? parseIsoTimeStrict(dp.timePart) : { hour: 0, minute: 0, second: 0, millisecond: 0, microsecond: 0, nanosecond: 0 };
            return new PDT(dp.year, dp.month, dp.day, tp.hour, tp.minute, tp.second, tp.millisecond, tp.microsecond, tp.nanosecond, dp.calendar);
        }
        const d = PD.from(item, options);
        const g = function (k) { return item[k] !== undefined ? toIntFinite(item[k], k) : 0; };
        return new PDT(d.year, d.month, d.day, g("hour"), g("minute"), g("second"), g("millisecond"), g("microsecond"), g("nanosecond"), d.calendarId);
    });

    def(PDT, "compare", function compare(one, two) {
        const a = PDT.from(one);
        const b = PDT.from(two);
        const keys = ["year", "month", "day", "hour", "minute", "second", "millisecond", "microsecond", "nanosecond"];
        for (let i = 0; i < keys.length; i++) {
            if (a[keys[i]] !== b[keys[i]]) return a[keys[i]] < b[keys[i]] ? -1 : 1;
        }
        return 0;
    });

    def(PDT.prototype, "equals", function equals(other) {
        if (!(this instanceof PDT)) throw new TypeErrorCtor("Incompatible receiver");
        return PDT.compare(this, other) === 0;
    });

    def(PDT.prototype, "toPlainDate", function toPlainDate() {
        if (!(this instanceof PDT)) throw new TypeErrorCtor("Incompatible receiver");
        return new PD(this.year, this.month, this.day, this.calendarId);
    });

    def(PDT.prototype, "toPlainTime", function toPlainTime() {
        if (!(this instanceof PDT)) throw new TypeErrorCtor("Incompatible receiver");
        return new PT(this.hour, this.minute, this.second, this.millisecond, this.microsecond, this.nanosecond);
    });

    // --- Temporal.Duration ---
    const Dur = Temporal.Duration;
    setTag(Dur.prototype, "Temporal.Duration");

    def(Dur, "from", function from(item) {
        return coerceDuration(item);
    });

    def(Dur.prototype, "negated", function negated() {
        if (!(this instanceof Dur)) throw new TypeErrorCtor("Incompatible receiver");
        return new Dur(-this.years, -this.months, -this.weeks, -this.days, -this.hours, -this.minutes, -this.seconds, -this.milliseconds, -this.microseconds, -this.nanoseconds);
    });

    def(Dur.prototype, "abs", function abs() {
        if (!(this instanceof Dur)) throw new TypeErrorCtor("Incompatible receiver");
        return new Dur(Math.abs(this.years), Math.abs(this.months), Math.abs(this.weeks), Math.abs(this.days), Math.abs(this.hours), Math.abs(this.minutes), Math.abs(this.seconds), Math.abs(this.milliseconds), Math.abs(this.microseconds), Math.abs(this.nanoseconds));
    });

    // --- Temporal.Instant ---
    const Inst = Temporal.Instant;
    setTag(Inst.prototype, "Temporal.Instant");

    def(Inst, "fromEpochNanoseconds", function fromEpochNanoseconds(ns) {
        if (typeof ns !== "bigint") throw new TypeErrorCtor("epochNanoseconds must be a BigInt");
        return new Inst(ns);
    });

    def(Inst, "from", function from(item) {
        if (item instanceof Inst) return Inst.fromEpochMilliseconds(item.epochMilliseconds);
        if (typeof item === "string") {
            const ms = Date.parse(item);
            if (isNaN(ms)) throw new RangeErrorCtor("Invalid Instant string: " + item);
            return Inst.fromEpochMilliseconds(ms);
        }
        throw new TypeErrorCtor("Invalid Instant input");
    });

    def(Inst, "compare", function compare(one, two) {
        const a = Inst.from(one);
        const b = Inst.from(two);
        return a.epochMilliseconds < b.epochMilliseconds ? -1 : a.epochMilliseconds > b.epochMilliseconds ? 1 : 0;
    });

    def(Inst.prototype, "equals", function equals(other) {
        if (!(this instanceof Inst)) throw new TypeErrorCtor("Incompatible receiver");
        return Inst.compare(this, other) === 0;
    });

    def(Inst.prototype, "toString", function toString() {
        if (!(this instanceof Inst)) throw new TypeErrorCtor("Incompatible receiver");
        return new Date(this.epochMilliseconds).toISOString();
    });

    def(Inst.prototype, "toJSON", function toJSON() {
        return this.toString();
    });

    // --- Temporal.PlainYearMonth / PlainMonthDay / ZonedDateTime tags ---
    setTag(Temporal.PlainYearMonth.prototype, "Temporal.PlainYearMonth");
    setTag(Temporal.PlainMonthDay.prototype, "Temporal.PlainMonthDay");
    setTag(Temporal.ZonedDateTime.prototype, "Temporal.ZonedDateTime");
    setTag(Temporal, "Temporal");
    setTag(Temporal.Now, "Temporal.Now");
})();
