// ES2026 Temporal methods (build-time precompiled JS builtins, Section 5.2 / 11.4).
(function () {
    "use strict";
    if (typeof Temporal === "undefined") return;

    const defineProperty = Object.defineProperty;
    const TypeErrorCtor = TypeError;
    const RangeErrorCtor = RangeError;
    const symToStringTag = Symbol.toStringTag;

    const vmDefineBuiltin = __vm__.defineBuiltin;

    function defMethods(obj, methods) {
        const keys = Object.keys(methods);
        for (let i = 0; i < keys.length; i++) {
            const k = keys[i];
            vmDefineBuiltin(obj, k, methods[k], undefined, false);
        }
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
        if (options === null || (typeof options !== "object" && typeof options !== "function")) {
            throw new TypeErrorCtor("options must be an object");
        }
        const ov = options.overflow;
        if (ov === undefined) return "constrain";
        const s = `${ov}`;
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
        if (str.indexOf("\u2212") !== -1) {
            throw new RangeErrorCtor("Variant minus sign not allowed");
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
        const m = /^([+-])?P(?:(\d+)Y)?(?:(\d+)M)?(?:(\d+)W)?(?:(\d+)D)?(?:T(?:(\d+)(?:[.,](\d{1,9}))?H)?(?:(\d+)(?:[.,](\d{1,9}))?M)?(?:(\d+)(?:[.,](\d{1,9}))?S)?)?$/i.exec(str);
        if (!m) throw new RangeErrorCtor("Invalid ISO duration: " + str);
        if (!m[2] && !m[3] && !m[4] && !m[5] && !m[6] && !m[8] && !m[10]) {
            throw new RangeErrorCtor("Invalid ISO duration: " + str);
        }
        if (m[7] !== undefined && (m[8] !== undefined || m[10] !== undefined)) {
            throw new RangeErrorCtor("Fractional hours cannot be followed by minutes or seconds");
        }
        if (m[9] !== undefined && m[10] !== undefined) {
            throw new RangeErrorCtor("Fractional minutes cannot be followed by seconds");
        }
        const sign = m[1] === "-" ? -1 : 1;
        const g = function (idx) { return m[idx] !== undefined ? sign * Number(m[idx]) : 0; };
        let h = g(6), min = g(8), sec = g(10), ms = 0, us = 0, ns = 0;
        if (m[7] !== undefined) {
            const fracNs = BigInt((m[7] + "000000000").slice(0, 9)) * 3600n;
            let rem = fracNs;
            min = sign * Number(rem / 60000000000n); rem %= 60000000000n;
            sec = sign * Number(rem / 1000000000n); rem %= 1000000000n;
            ms = sign * Number(rem / 1000000n); rem %= 1000000n;
            us = sign * Number(rem / 1000n); rem %= 1000n;
            ns = sign * Number(rem);
        } else if (m[9] !== undefined) {
            const fracNs = BigInt((m[9] + "000000000").slice(0, 9)) * 60n;
            let rem = fracNs;
            sec = sign * Number(rem / 1000000000n); rem %= 1000000000n;
            ms = sign * Number(rem / 1000000n); rem %= 1000000n;
            us = sign * Number(rem / 1000n); rem %= 1000n;
            ns = sign * Number(rem);
        } else if (m[11] !== undefined) {
            const frac = Number((m[11] + "000000000").slice(0, 9));
            ms = sign * Math.floor(frac / 1000000);
            us = sign * Math.floor((frac % 1000000) / 1000);
            ns = sign * (frac % 1000);
        }
        return new Temporal.Duration(g(2), g(3), g(4), g(5), h, min, sec, ms, us, ns);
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

    function timeToNs(t) {
        return (((t.hour * 60 + t.minute) * 60 + t.second) * 1000 + t.millisecond) * 1000000 + t.microsecond * 1000 + t.nanosecond;
    }

    function nsToPlainTime(ns) {
        const dayNs = 86400000000000;
        const wrapped = ((ns % dayNs) + dayNs) % dayNs;
        const nanosecond = wrapped % 1000;
        const usTotal = Math.floor(wrapped / 1000);
        const microsecond = usTotal % 1000;
        const msTotal = Math.floor(usTotal / 1000);
        const millisecond = msTotal % 1000;
        const sTotal = Math.floor(msTotal / 1000);
        const second = sTotal % 60;
        const mTotal = Math.floor(sTotal / 60);
        const minute = mTotal % 60;
        const hour = Math.floor(mTotal / 60) % 24;
        return new Temporal.PlainTime(hour, minute, second, millisecond, microsecond, nanosecond);
    }

    // --- Temporal.PlainDate ---
    const PD = Temporal.PlainDate;
    setTag(PD.prototype, "Temporal.PlainDate");

    defMethods(PD, {
        from(item) {
            const options = arguments.length >= 2 ? arguments[1] : undefined;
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
                cal = (item.calendar !== null && typeof item.calendar === "object" && typeof item.calendar.calendarId === "string")
                    ? item.calendar.calendarId
                    : `${item.calendar}`;
                if (cal.length === 0) throw new RangeErrorCtor("Invalid calendar");
            } else if (item.calendarId !== undefined) {
                cal = "" + item.calendarId;
            }
            return new PD(y, mo, d, cal);
        },
        compare(one, two) {
            const a = PD.from(one);
            const b = PD.from(two);
            if (a.year !== b.year) return a.year < b.year ? -1 : 1;
            if (a.month !== b.month) return a.month < b.month ? -1 : 1;
            if (a.day !== b.day) return a.day < b.day ? -1 : 1;
            return 0;
        },
    });

    defMethods(PD.prototype, {
        equals(other) {
            if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
            const b = PD.from(other);
            return this.year === b.year && this.month === b.month && this.day === b.day && this.calendarId === b.calendarId;
        },
        with(temporalDateLike) {
            if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
            if (temporalDateLike === null || typeof temporalDateLike !== "object") {
                throw new TypeErrorCtor("PlainDate.prototype.with requires an object");
            }
            const options = arguments.length >= 2 ? arguments[1] : undefined;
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
        },
        withCalendar(calendar) {
            if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
            const cal = String(calendar);
            if (cal.length === 0) throw new RangeErrorCtor("Invalid calendar");
            return new PD(this.year, this.month, this.day, cal);
        },
        add(durLike) {
            if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
            const options = arguments.length >= 2 ? arguments[1] : undefined;
            const dur = coerceDuration(durLike);
            const overflow = checkOverflowOption(options);
            const ymd = addDaysToYMD(this.year, this.month, this.day, dur.years, dur.months, dur.weeks, dur.days, overflow);
            return new PD(ymd[0], ymd[1], ymd[2], this.calendarId);
        },
        subtract(durLike) {
            if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
            const options = arguments.length >= 2 ? arguments[1] : undefined;
            const dur = coerceDuration(durLike);
            const overflow = checkOverflowOption(options);
            const ymd = addDaysToYMD(this.year, this.month, this.day, -dur.years, -dur.months, -dur.weeks, -dur.days, overflow);
            return new PD(ymd[0], ymd[1], ymd[2], this.calendarId);
        },
        until(other) {
            if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
            const b = PD.from(other);
            const diff = daysFromCivil(b.year, b.month, b.day) - daysFromCivil(this.year, this.month, this.day);
            return new Temporal.Duration(0, 0, 0, diff);
        },
        since(other) {
            if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
            const b = PD.from(other);
            const diff = daysFromCivil(this.year, this.month, this.day) - daysFromCivil(b.year, b.month, b.day);
            return new Temporal.Duration(0, 0, 0, diff);
        },
        toPlainDateTime(plainTime) {
            if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
            if (plainTime === undefined) return new Temporal.PlainDateTime(this.year, this.month, this.day);
            const t = Temporal.PlainTime.from(plainTime);
            return new Temporal.PlainDateTime(this.year, this.month, this.day, t.hour, t.minute, t.second, t.millisecond, t.microsecond, t.nanosecond, this.calendarId);
        },
        toPlainYearMonth() {
            if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
            return new Temporal.PlainYearMonth(this.year, this.month);
        },
        toPlainMonthDay() {
            if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
            return new Temporal.PlainMonthDay(this.month, this.day);
        },
        toZonedDateTime(item) {
            if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
            let tz = "UTC";
            let pt = null;
            if (typeof item === "string") {
                if (item.length === 0) throw new RangeErrorCtor("Invalid timeZone");
                tz = item;
            } else if (item !== null && typeof item === "object") {
                if (item.timeZone === undefined) throw new TypeErrorCtor("Missing timeZone");
                tz = String(item.timeZone);
                if (tz.length === 0) throw new RangeErrorCtor("Invalid timeZone");
                if (item.plainTime !== undefined) pt = Temporal.PlainTime.from(item.plainTime);
            } else {
                throw new TypeErrorCtor("Invalid argument to toZonedDateTime");
            }
            const ms = Date.UTC(this.year, this.month - 1, this.day, pt ? pt.hour : 0, pt ? pt.minute : 0, pt ? pt.second : 0, pt ? pt.millisecond : 0);
            return new Temporal.ZonedDateTime(BigInt(ms) * 1000000n, tz, this.calendarId);
        },
        toLocaleString() {
            if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
            return this.toString();
        },
    });

    // --- Temporal.PlainTime ---
    const PT = Temporal.PlainTime;
    setTag(PT.prototype, "Temporal.PlainTime");

    defMethods(PT, {
        from(item) {
            const options = arguments.length >= 2 ? arguments[1] : undefined;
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
        },
        compare(one, two) {
            const a = PT.from(one);
            const b = PT.from(two);
            const keys = ["hour", "minute", "second", "millisecond", "microsecond", "nanosecond"];
            for (let i = 0; i < keys.length; i++) {
                if (a[keys[i]] !== b[keys[i]]) return a[keys[i]] < b[keys[i]] ? -1 : 1;
            }
            return 0;
        },
    });

    defMethods(PT.prototype, {
        equals(other) {
            if (!(this instanceof PT)) throw new TypeErrorCtor("Incompatible receiver");
            return PT.compare(this, other) === 0;
        },
        with(like) {
            if (!(this instanceof PT)) throw new TypeErrorCtor("Incompatible receiver");
            if (like === null || typeof like !== "object") throw new TypeErrorCtor("PlainTime.prototype.with requires an object");
            const options = arguments.length >= 2 ? arguments[1] : undefined;
            checkOverflowOption(options);
            const g = function (k, cur) { return like[k] !== undefined ? toIntFinite(like[k], k) : cur; };
            return new PT(
                g("hour", this.hour), g("minute", this.minute), g("second", this.second),
                g("millisecond", this.millisecond), g("microsecond", this.microsecond), g("nanosecond", this.nanosecond)
            );
        },
        add(durLike) {
            if (!(this instanceof PT)) throw new TypeErrorCtor("Incompatible receiver");
            const d = coerceDuration(durLike);
            const deltaNs = (((d.hours * 60 + d.minutes) * 60 + d.seconds) * 1000 + d.milliseconds) * 1000000 + d.microseconds * 1000 + d.nanoseconds;
            return nsToPlainTime(timeToNs(this) + deltaNs);
        },
        subtract(durLike) {
            if (!(this instanceof PT)) throw new TypeErrorCtor("Incompatible receiver");
            const d = coerceDuration(durLike);
            const deltaNs = (((d.hours * 60 + d.minutes) * 60 + d.seconds) * 1000 + d.milliseconds) * 1000000 + d.microseconds * 1000 + d.nanoseconds;
            return nsToPlainTime(timeToNs(this) - deltaNs);
        },
        until(other) {
            if (!(this instanceof PT)) throw new TypeErrorCtor("Incompatible receiver");
            const b = PT.from(other);
            const diffNs = timeToNs(b) - timeToNs(this);
            const sign = diffNs < 0 ? -1 : 1;
            const abs = Math.abs(diffNs);
            const ns = abs % 1000;
            const us = Math.floor(abs / 1000) % 1000;
            const ms = Math.floor(abs / 1000000) % 1000;
            const s = Math.floor(abs / 1000000000) % 60;
            const m = Math.floor(abs / 60000000000) % 60;
            const h = Math.floor(abs / 3600000000000);
            return new Temporal.Duration(0, 0, 0, 0, sign * h, sign * m, sign * s, sign * ms, sign * us, sign * ns);
        },
        since(other) {
            if (!(this instanceof PT)) throw new TypeErrorCtor("Incompatible receiver");
            return PT.from(other).until(this);
        },
        round(roundTo) {
            if (!(this instanceof PT)) throw new TypeErrorCtor("Incompatible receiver");
            if (roundTo === undefined) throw new TypeErrorCtor("roundTo is required");
            const unit = typeof roundTo === "string" ? roundTo : (roundTo !== null && typeof roundTo === "object" ? String(roundTo.smallestUnit) : "");
            const mults = { hour: 3600000000000, hours: 3600000000000, minute: 60000000000, minutes: 60000000000, second: 1000000000, seconds: 1000000000, millisecond: 1000000, milliseconds: 1000000, microsecond: 1000, microseconds: 1000, nanosecond: 1, nanoseconds: 1 };
            const mult = mults[unit];
            if (mult === undefined) throw new RangeErrorCtor("Invalid smallestUnit: " + unit);
            const rounded = Math.round(timeToNs(this) / mult) * mult;
            return nsToPlainTime(rounded);
        },
        toLocaleString() {
            if (!(this instanceof PT)) throw new TypeErrorCtor("Incompatible receiver");
            return this.toString();
        },
    });

    // --- Temporal.PlainDateTime ---
    const PDT = Temporal.PlainDateTime;
    setTag(PDT.prototype, "Temporal.PlainDateTime");

    defMethods(PDT, {
        from(item) {
            const options = arguments.length >= 2 ? arguments[1] : undefined;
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
        },
        compare(one, two) {
            const a = PDT.from(one);
            const b = PDT.from(two);
            const keys = ["year", "month", "day", "hour", "minute", "second", "millisecond", "microsecond", "nanosecond"];
            for (let i = 0; i < keys.length; i++) {
                if (a[keys[i]] !== b[keys[i]]) return a[keys[i]] < b[keys[i]] ? -1 : 1;
            }
            return 0;
        },
    });

    defMethods(PDT.prototype, {
        equals(other) {
            if (!(this instanceof PDT)) throw new TypeErrorCtor("Incompatible receiver");
            return PDT.compare(this, other) === 0;
        },
        with(like) {
            if (!(this instanceof PDT)) throw new TypeErrorCtor("Incompatible receiver");
            const options = arguments.length >= 2 ? arguments[1] : undefined;
            const d = this.toPlainDate().with(like, options);
            const t = this.toPlainTime().with(like, options);
            return new PDT(d.year, d.month, d.day, t.hour, t.minute, t.second, t.millisecond, t.microsecond, t.nanosecond, this.calendarId);
        },
        withPlainTime(pt) {
            if (!(this instanceof PDT)) throw new TypeErrorCtor("Incompatible receiver");
            const t = pt === undefined ? new PT() : PT.from(pt);
            return new PDT(this.year, this.month, this.day, t.hour, t.minute, t.second, t.millisecond, t.microsecond, t.nanosecond, this.calendarId);
        },
        toPlainDate() {
            if (!(this instanceof PDT)) throw new TypeErrorCtor("Incompatible receiver");
            return new PD(this.year, this.month, this.day, this.calendarId);
        },
        toPlainTime() {
            if (!(this instanceof PDT)) throw new TypeErrorCtor("Incompatible receiver");
            return new PT(this.hour, this.minute, this.second, this.millisecond, this.microsecond, this.nanosecond);
        },
        toPlainYearMonth() {
            if (!(this instanceof PDT)) throw new TypeErrorCtor("Incompatible receiver");
            return new Temporal.PlainYearMonth(this.year, this.month);
        },
        toPlainMonthDay() {
            if (!(this instanceof PDT)) throw new TypeErrorCtor("Incompatible receiver");
            return new Temporal.PlainMonthDay(this.month, this.day);
        },
        toLocaleString() {
            if (!(this instanceof PDT)) throw new TypeErrorCtor("Incompatible receiver");
            return this.toString();
        },
    });

    const VALID_UNITS = {
        year: 1, years: 1, month: 1, months: 1, week: 1, weeks: 1, day: 1, days: 1,
        hour: 1, hours: 1, minute: 1, minutes: 1, second: 1, seconds: 1,
        millisecond: 1, milliseconds: 1, microsecond: 1, microseconds: 1, nanosecond: 1, nanoseconds: 1,
        auto: 1,
    };
    const VALID_ROUNDING_MODES = {
        ceil: 1, floor: 1, expand: 1, trunc: 1,
        halfCeil: 1, halfFloor: 1, halfExpand: 1, halfTrunc: 1, halfEven: 1,
    };
    function validateUnitOpt(val, name, allowAuto) {
        if (val === undefined) return undefined;
        if (typeof val !== "string" || !VALID_UNITS[val] || (!allowAuto && val === "auto")) {
            throw new RangeErrorCtor("Invalid " + name + ": " + val);
        }
        return val;
    }
    function validateDisambiguationOpt(options) {
        if (options === undefined) return "compatible";
        if (options === null || (typeof options !== "object" && typeof options !== "function")) {
            throw new TypeErrorCtor("options must be an object");
        }
        const d = options.disambiguation;
        if (d === undefined) return "compatible";
        if (typeof d !== "string" || (d !== "compatible" && d !== "earlier" && d !== "later" && d !== "reject")) {
            throw new RangeErrorCtor("Invalid disambiguation: " + d);
        }
        return d;
    }
    function durationTotalNs(d) {
        return (((BigInt(d.days) * 24n + BigInt(d.hours)) * 60n + BigInt(d.minutes)) * 60n + BigInt(d.seconds)) * 1000000000n
            + BigInt(d.milliseconds) * 1000000n + BigInt(d.microseconds) * 1000n + BigInt(d.nanoseconds);
    }

    // --- Temporal.Duration ---
    const Dur = Temporal.Duration;
    setTag(Dur.prototype, "Temporal.Duration");

    defMethods(Dur, {
        from(item) {
            return coerceDuration(item);
        },
        compare(one, two) {
            const options = arguments.length >= 3 ? arguments[2] : undefined;
            if (options !== undefined && (options === null || (typeof options !== "object" && typeof options !== "function"))) {
                throw new TypeErrorCtor("options must be an object");
            }
            const a = coerceDuration(one);
            const b = coerceDuration(two);
            if ((a.years !== 0 || a.months !== 0 || a.weeks !== 0 || b.years !== 0 || b.months !== 0 || b.weeks !== 0)
                && (!options || options.relativeTo === undefined)) {
                throw new RangeErrorCtor("relativeTo is required to compare calendar durations");
            }
            const na = durationTotalNs(a);
            const nb = durationTotalNs(b);
            return na < nb ? -1 : na > nb ? 1 : 0;
        },
    });

    defMethods(Dur.prototype, {
        negated() {
            if (!(this instanceof Dur)) throw new TypeErrorCtor("Incompatible receiver");
            return new Dur(-this.years, -this.months, -this.weeks, -this.days, -this.hours, -this.minutes, -this.seconds, -this.milliseconds, -this.microseconds, -this.nanoseconds);
        },
        abs() {
            if (!(this instanceof Dur)) throw new TypeErrorCtor("Incompatible receiver");
            return new Dur(Math.abs(this.years), Math.abs(this.months), Math.abs(this.weeks), Math.abs(this.days), Math.abs(this.hours), Math.abs(this.minutes), Math.abs(this.seconds), Math.abs(this.milliseconds), Math.abs(this.microseconds), Math.abs(this.nanoseconds));
        },
        with(like) {
            if (!(this instanceof Dur)) throw new TypeErrorCtor("Incompatible receiver");
            if (like === null || typeof like !== "object") throw new TypeErrorCtor("Duration.prototype.with requires an object");
            const g = function (k, cur) { return like[k] !== undefined ? toIntFinite(like[k], k) : cur; };
            return new Dur(
                g("years", this.years), g("months", this.months), g("weeks", this.weeks), g("days", this.days),
                g("hours", this.hours), g("minutes", this.minutes), g("seconds", this.seconds),
                g("milliseconds", this.milliseconds), g("microseconds", this.microseconds), g("nanoseconds", this.nanoseconds)
            );
        },
        add(other) {
            if (!(this instanceof Dur)) throw new TypeErrorCtor("Incompatible receiver");
            const b = coerceDuration(other);
            if (this.years !== 0 || this.months !== 0 || this.weeks !== 0 || b.years !== 0 || b.months !== 0 || b.weeks !== 0) {
                throw new RangeErrorCtor("Duration.prototype.add does not support calendar units (years, months, weeks)");
            }
            const total = durationTotalNs(this) + durationTotalNs(b);
            const neg = total < 0n;
            let rem = neg ? -total : total;
            const sgn = neg && rem !== 0n ? -1 : 1;
            const days = Number(rem / 86400000000000n) * sgn; rem %= 86400000000000n;
            const hours = Number(rem / 3600000000000n) * sgn; rem %= 3600000000000n;
            const minutes = Number(rem / 60000000000n) * sgn; rem %= 60000000000n;
            const seconds = Number(rem / 1000000000n) * sgn; rem %= 1000000000n;
            const ms = Number(rem / 1000000n) * sgn; rem %= 1000000n;
            const us = Number(rem / 1000n) * sgn; rem %= 1000n;
            const nsec = Number(rem) * sgn;
            return new Dur(0, 0, 0, days, hours, minutes, seconds, ms, us, nsec);
        },
        subtract(other) {
            if (!(this instanceof Dur)) throw new TypeErrorCtor("Incompatible receiver");
            const b = coerceDuration(other);
            return this.add(b.negated());
        },
        round(roundTo) {
            if (!(this instanceof Dur)) throw new TypeErrorCtor("Incompatible receiver");
            if (roundTo === undefined) throw new TypeErrorCtor("roundTo is required");
            let opts;
            let lu;
            let su;
            let roundingMode = "halfExpand";
            let roundingIncrement = 1;
            if (typeof roundTo === "string") {
                su = validateUnitOpt(roundTo, "smallestUnit", false);
                opts = { smallestUnit: su };
            } else if (roundTo !== null && (typeof roundTo === "object" || typeof roundTo === "function")) {
                opts = roundTo;
                lu = validateUnitOpt(opts.largestUnit, "largestUnit", true);
                if (opts.roundingIncrement !== undefined) {
                    const incNum = Number(opts.roundingIncrement);
                    if (!isFinite(incNum)) throw new RangeErrorCtor("Invalid roundingIncrement");
                    const incInt = Math.trunc(incNum);
                    if (incInt < 1 || incInt > 1e9) throw new RangeErrorCtor("roundingIncrement out of range");
                    roundingIncrement = incInt;
                }
                if (opts.roundingMode !== undefined) {
                    const rm = String(opts.roundingMode);
                    if (!VALID_ROUNDING_MODES[rm]) throw new RangeErrorCtor("Invalid roundingMode");
                    roundingMode = rm;
                }
                su = validateUnitOpt(opts.smallestUnit, "smallestUnit", false);
                if (lu === undefined && su === undefined) {
                    throw new RangeErrorCtor("At least one of largestUnit or smallestUnit is required");
                }
            } else {
                throw new TypeErrorCtor("roundTo must be a string or object");
            }
            const unitNs = {
                nanosecond: 1n, nanoseconds: 1n,
                microsecond: 1000n, microseconds: 1000n,
                millisecond: 1000000n, milliseconds: 1000000n,
                second: 1000000000n, seconds: 1000000000n,
                minute: 60000000000n, minutes: 60000000000n,
                hour: 3600000000000n, hours: 3600000000000n,
                day: 86400000000000n, days: 86400000000000n,
            };
            const effSu = su || "nanosecond";
            if (this.years === 0 && this.months === 0 && this.weeks === 0 && unitNs[effSu] !== undefined) {
                const step = unitNs[effSu] * BigInt(roundingIncrement);
                let ns = durationTotalNs(this);
                const neg = ns < 0n;
                const absNs = neg ? -ns : ns;
                const q = absNs / step;
                const r = absNs % step;
                let roundedQ = q;
                if (r !== 0n) {
                    const twice = r * 2n;
                    if (roundingMode === "ceil") roundedQ = neg ? q : q + 1n;
                    else if (roundingMode === "floor") roundedQ = neg ? q + 1n : q;
                    else if (roundingMode === "expand") roundedQ = q + 1n;
                    else if (roundingMode === "trunc") roundedQ = q;
                    else if (roundingMode === "halfCeil") roundedQ = twice > step || (twice === step && !neg) ? q + 1n : q;
                    else if (roundingMode === "halfFloor") roundedQ = twice > step || (twice === step && neg) ? q + 1n : q;
                    else if (roundingMode === "halfTrunc") roundedQ = twice > step ? q + 1n : q;
                    else if (roundingMode === "halfEven") roundedQ = twice > step || (twice === step && (q & 1n) === 1n) ? q + 1n : q;
                    else roundedQ = twice >= step ? q + 1n : q; // halfExpand
                }
                let rem = roundedQ * step;
                const sgn = neg && rem !== 0n ? -1 : 1;
                const days = Number(rem / 86400000000000n) * sgn; rem %= 86400000000000n;
                const hours = Number(rem / 3600000000000n) * sgn; rem %= 3600000000000n;
                const minutes = Number(rem / 60000000000n) * sgn; rem %= 60000000000n;
                const seconds = Number(rem / 1000000000n) * sgn; rem %= 1000000000n;
                const ms = Number(rem / 1000000n) * sgn; rem %= 1000000n;
                const us = Number(rem / 1000n) * sgn; rem %= 1000n;
                const nsec = Number(rem) * sgn;
                return new Dur(0, 0, 0, days, hours, minutes, seconds, ms, us, nsec);
            }
            return new Dur(this.years, this.months, this.weeks, this.days, this.hours, this.minutes, this.seconds, this.milliseconds, this.microseconds, this.nanoseconds);
        },
        total(totalOf) {
            if (!(this instanceof Dur)) throw new TypeErrorCtor("Incompatible receiver");
            if (totalOf === undefined) throw new TypeErrorCtor("totalOf is required");
            let unit;
            if (typeof totalOf === "string") {
                unit = validateUnitOpt(totalOf, "unit", false);
            } else if (totalOf !== null && (typeof totalOf === "object" || typeof totalOf === "function")) {
                unit = validateUnitOpt(totalOf.unit, "unit", false);
                if (unit === undefined) throw new RangeErrorCtor("unit is required");
            } else {
                throw new TypeErrorCtor("totalOf must be a string or object");
            }
            const ns = Number(durationTotalNs(this));
            if (unit === "nanosecond" || unit === "nanoseconds") return ns;
            if (unit === "microsecond" || unit === "microseconds") return ns / 1e3;
            if (unit === "millisecond" || unit === "milliseconds") return ns / 1e6;
            if (unit === "second" || unit === "seconds") return ns / 1e9;
            if (unit === "minute" || unit === "minutes") return ns / 60e9;
            if (unit === "hour" || unit === "hours") return ns / 3600e9;
            if (unit === "day" || unit === "days") return ns / 86400e9;
            return ns / 86400e9;
        },
        toLocaleString() {
            if (!(this instanceof Dur)) throw new TypeErrorCtor("Incompatible receiver");
            return this.toString();
        },
    });
    const nativeDurToString = Dur.prototype.toString;
    defMethods(Dur.prototype, {
        toString(options) {
            if (!(this instanceof Dur)) throw new TypeErrorCtor("Incompatible receiver");
            if (options !== undefined) {
                if (options === null || (typeof options !== "object" && typeof options !== "function")) {
                    throw new TypeErrorCtor("options must be an object");
                }
                if (options.fractionalSecondDigits !== undefined && options.fractionalSecondDigits !== "auto") {
                    const d = Number(options.fractionalSecondDigits);
                    if (!isFinite(d) || d < 0 || d > 9) throw new RangeErrorCtor("Invalid fractionalSecondDigits");
                }
                if (options.roundingMode !== undefined) {
                    const rm = String(options.roundingMode);
                    if (!VALID_ROUNDING_MODES[rm]) throw new RangeErrorCtor("Invalid roundingMode");
                }
                if (options.smallestUnit !== undefined) {
                    const su = String(options.smallestUnit);
                    if (su !== "second" && su !== "seconds" && su !== "millisecond" && su !== "milliseconds" &&
                        su !== "microsecond" && su !== "microseconds" && su !== "nanosecond" && su !== "nanoseconds") {
                        throw new RangeErrorCtor("Invalid smallestUnit for Duration.prototype.toString");
                    }
                }
            }
            return nativeDurToString.call(this);
        },
    });

    // --- Temporal.Instant ---
    const Inst = Temporal.Instant;
    setTag(Inst.prototype, "Temporal.Instant");
    defineProperty(Inst.prototype, "epochNanoseconds", {
        get() {
            if (!(this instanceof Inst)) throw new TypeErrorCtor("Incompatible receiver");
            return BigInt(this.epochMilliseconds) * 1000000n;
        },
        enumerable: false,
        configurable: true,
    });

    defMethods(Inst, {
        fromEpochNanoseconds(ns) {
            if (typeof ns !== "bigint") throw new TypeErrorCtor("epochNanoseconds must be a BigInt");
            return new Inst(ns);
        },
        from(item) {
            if (item instanceof Inst) return Inst.fromEpochMilliseconds(item.epochMilliseconds);
            if (typeof item === "string") {
                if (item.startsWith("-000000") || item.indexOf("\u2212") !== -1) {
                    throw new RangeErrorCtor("Invalid Instant string: " + item);
                }
                const core = item.replace(/\[[^\]]*\]/g, "");
                const m = /^([+-]\d{6}|\d{4})-?(\d{2})-?(\d{2})[Tt ](\d{2}):?(\d{2})(?::?(\d{2})(?:[.,](\d{1,9}))?)?([Zz]|[+-]\d{2}(?::?\d{2}(?::?\d{2}(?:[.,]\d{1,9})?)?)?)$/.exec(core);
                if (!m) {
                    throw new RangeErrorCtor("Invalid Instant string: " + item);
                }
                const y = Number(m[1]);
                const mo = Number(m[2]);
                const d = Number(m[3]);
                const hh = Number(m[4]);
                const mi = Number(m[5]);
                const ss = m[6] ? Number(m[6]) : 0;
                const frac = m[7] ? Number((m[7] + "000000000").slice(0, 9)) : 0;
                if (mo < 1 || mo > 12 || d < 1 || d > daysInMonth(y, mo) || hh > 23 || mi > 59 || ss > 60) {
                    throw new RangeErrorCtor("Invalid Instant date/time: " + item);
                }
                const secClamped = ss === 60 ? 59 : ss;
                let offNs = 0n;
                const tz = m[8];
                if (tz !== "Z" && tz !== "z") {
                    const om = /^([+-])(\d{2})(?::?(\d{2})(?::?(\d{2})(?:[.,](\d{1,9}))?)?)?$/.exec(tz);
                    if (!om) throw new RangeErrorCtor("Invalid UTC offset: " + tz);
                    const oh = Number(om[2]);
                    const omin = om[3] ? Number(om[3]) : 0;
                    const os = om[4] ? Number(om[4]) : 0;
                    const ofrac = om[5] ? Number((om[5] + "000000000").slice(0, 9)) : 0;
                    if (oh > 23 || omin > 59 || os > 59) throw new RangeErrorCtor("UTC offset out of range: " + tz);
                    offNs = (BigInt(oh * 3600 + omin * 60 + os) * 1000000000n + BigInt(ofrac)) * (om[1] === "-" ? -1n : 1n);
                }
                const days = BigInt(daysFromCivil(y, mo, d));
                const ns = (days * 86400n + BigInt(hh * 3600 + mi * 60 + secClamped)) * 1000000000n + BigInt(frac) - offNs;
                return new Inst(ns);
            }
            throw new TypeErrorCtor("Invalid Instant input");
        },
        compare(one, two) {
            const a = Inst.from(one);
            const b = Inst.from(two);
            return a.epochMilliseconds < b.epochMilliseconds ? -1 : a.epochMilliseconds > b.epochMilliseconds ? 1 : 0;
        },
    });

    defMethods(Inst.prototype, {
        equals(other) {
            if (!(this instanceof Inst)) throw new TypeErrorCtor("Incompatible receiver");
            return Inst.compare(this, other) === 0;
        },
        add(durLike) {
            if (!(this instanceof Inst)) throw new TypeErrorCtor("Incompatible receiver");
            const d = coerceDuration(durLike);
            if (d.years !== 0 || d.months !== 0 || d.weeks !== 0 || d.days !== 0) {
                throw new RangeErrorCtor("Instant.prototype.add does not support calendar units");
            }
            const deltaMs = ((d.hours * 60 + d.minutes) * 60 + d.seconds) * 1000 + d.milliseconds + Math.trunc(d.microseconds / 1000) + Math.trunc(d.nanoseconds / 1000000);
            return Inst.fromEpochMilliseconds(this.epochMilliseconds + deltaMs);
        },
        subtract(durLike) {
            if (!(this instanceof Inst)) throw new TypeErrorCtor("Incompatible receiver");
            return this.add(coerceDuration(durLike).negated());
        },
        until(other) {
            if (!(this instanceof Inst)) throw new TypeErrorCtor("Incompatible receiver");
            const b = Inst.from(other);
            const diffMs = b.epochMilliseconds - this.epochMilliseconds;
            const s = Math.trunc(diffMs / 1000);
            const ms = diffMs - s * 1000;
            return new Dur(0, 0, 0, 0, 0, 0, s, ms, 0, 0);
        },
        since(other) {
            if (!(this instanceof Inst)) throw new TypeErrorCtor("Incompatible receiver");
            return Inst.from(other).until(this);
        },
        round(roundTo) {
            if (!(this instanceof Inst)) throw new TypeErrorCtor("Incompatible receiver");
            if (roundTo === undefined) throw new TypeErrorCtor("roundTo is required");
            let su;
            let roundingMode = "halfExpand";
            let roundingIncrement = 1;
            const validUnits = {
                hour: 3600000000000n, hours: 3600000000000n,
                minute: 60000000000n, minutes: 60000000000n,
                second: 1000000000n, seconds: 1000000000n,
                millisecond: 1000000n, milliseconds: 1000000n,
                microsecond: 1000n, microseconds: 1000n,
                nanosecond: 1n, nanoseconds: 1n,
            };
            if (typeof roundTo === "string") {
                if (validUnits[roundTo] === undefined) throw new RangeErrorCtor("Invalid smallestUnit");
                su = roundTo;
            } else if (roundTo !== null && (typeof roundTo === "object" || typeof roundTo === "function")) {
                if (roundTo.roundingIncrement !== undefined) {
                    const incNum = Number(roundTo.roundingIncrement);
                    if (!isFinite(incNum)) throw new RangeErrorCtor("Invalid roundingIncrement");
                    const incInt = Math.trunc(incNum);
                    if (incInt < 1 || incInt > 1e9) throw new RangeErrorCtor("roundingIncrement out of range");
                    roundingIncrement = incInt;
                }
                if (roundTo.roundingMode !== undefined) {
                    const rm = String(roundTo.roundingMode);
                    if (!VALID_ROUNDING_MODES[rm]) throw new RangeErrorCtor("Invalid roundingMode");
                    roundingMode = rm;
                }
                if (roundTo.smallestUnit === undefined) throw new RangeErrorCtor("smallestUnit is required");
                su = String(roundTo.smallestUnit);
                if (validUnits[su] === undefined) throw new RangeErrorCtor("Invalid smallestUnit");
            } else {
                throw new TypeErrorCtor("roundTo must be a string or object");
            }
            const step = validUnits[su] * BigInt(roundingIncrement);
            const ns = this.epochNanoseconds;
            const neg = ns < 0n;
            const absNs = neg ? -ns : ns;
            const q = absNs / step;
            const r = absNs % step;
            let roundedQ = q;
            if (r !== 0n) {
                const twice = r * 2n;
                if (roundingMode === "ceil") roundedQ = neg ? q : q + 1n;
                else if (roundingMode === "floor") roundedQ = neg ? q + 1n : q;
                else if (roundingMode === "expand") roundedQ = q + 1n;
                else if (roundingMode === "trunc") roundedQ = q;
                else if (roundingMode === "halfCeil") roundedQ = twice > step || (twice === step && !neg) ? q + 1n : q;
                else if (roundingMode === "halfFloor") roundedQ = twice > step || (twice === step && neg) ? q + 1n : q;
                else if (roundingMode === "halfTrunc") roundedQ = twice > step ? q + 1n : q;
                else if (roundingMode === "halfEven") roundedQ = twice > step || (twice === step && (q & 1n) === 1n) ? q + 1n : q;
                else roundedQ = twice >= step ? q + 1n : q;
            }
            const outNs = (neg ? -roundedQ : roundedQ) * step;
            return new Inst(outNs);
        },
        toZonedDateTimeISO(tz) {
            if (!(this instanceof Inst)) throw new TypeErrorCtor("Incompatible receiver");
            return new Temporal.ZonedDateTime(BigInt(this.epochMilliseconds) * 1000000n, String(tz), "iso8601");
        },
        toString() {
            if (!(this instanceof Inst)) throw new TypeErrorCtor("Incompatible receiver");
            return new Date(this.epochMilliseconds).toISOString();
        },
        toJSON() {
            return this.toString();
        },
        toLocaleString() {
            return this.toString();
        },
    });

    // --- Temporal.PlainYearMonth / PlainMonthDay / ZonedDateTime ---
    const PYM = Temporal.PlainYearMonth;
    setTag(PYM.prototype, "Temporal.PlainYearMonth");
    defMethods(PYM, {
        from(item) {
            const options = arguments.length >= 2 ? arguments[1] : undefined;
            const overflow = checkOverflowOption(options);
            if (item instanceof PYM) return new PYM(item.year, item.month);
            if (typeof item === "string") {
                if (item.startsWith("-000000")) throw new RangeErrorCtor("Negative zero extended year is invalid");
                const m = /^([+-]\d{6}|\d{4})-?(\d{2})/.exec(item);
                if (!m) throw new RangeErrorCtor("Invalid PlainYearMonth string");
                return new PYM(Number(m[1]), Number(m[2]));
            }
            if (item === null || typeof item !== "object") throw new TypeErrorCtor("Invalid PlainYearMonth input");
            if (item.calendar !== undefined) {
                const cal = (item.calendar !== null && typeof item.calendar === "object" && typeof item.calendar.calendarId === "string")
                    ? item.calendar.calendarId.toLowerCase()
                    : ("" + item.calendar).toLowerCase();
                if (cal.length === 0) throw new RangeErrorCtor("Invalid calendar");
            }
            if (item.year === undefined) throw new TypeErrorCtor("Missing year property");
            const y = toIntFinite(item.year, "year");
            let mo;
            if (item.monthCode !== undefined) {
                const mc = "" + item.monthCode;
                const mm = /^M(\d{2})$/.exec(mc);
                if (!mm) throw new RangeErrorCtor("Invalid monthCode: " + mc);
                mo = Number(mm[1]);
                if (item.month !== undefined && toIntFinite(item.month, "month") !== mo) {
                    throw new RangeErrorCtor("month and monthCode disagree");
                }
            } else if (item.month !== undefined) {
                mo = toIntFinite(item.month, "month");
            } else {
                throw new TypeErrorCtor("Missing month or monthCode property");
            }
            if (overflow === "constrain") {
                if (mo < 1) mo = 1;
                if (mo > 12) mo = 12;
            }
            return new PYM(y, mo);
        },
        compare(one, two) {
            const a = PYM.from(one);
            const b = PYM.from(two);
            if (a.year !== b.year) return a.year < b.year ? -1 : 1;
            if (a.month !== b.month) return a.month < b.month ? -1 : 1;
            return 0;
        },
    });
    defMethods(PYM.prototype, {
        equals(other) {
            if (!(this instanceof PYM)) throw new TypeErrorCtor("Incompatible receiver");
            return PYM.compare(this, other) === 0;
        },
        toPlainDate(item) {
            if (!(this instanceof PYM)) throw new TypeErrorCtor("Incompatible receiver");
            if (item === null || typeof item !== "object") throw new TypeErrorCtor("day object required");
            const rawD = toIntFinite(item.day, "day");
            const maxD = daysInMonth(this.year, this.month);
            const d = rawD < 1 ? 1 : rawD > maxD ? maxD : rawD;
            return new PD(this.year, this.month, d, this.calendarId);
        },
        toLocaleString() { return this.toString(); },
    });

    const PMD = Temporal.PlainMonthDay;
    setTag(PMD.prototype, "Temporal.PlainMonthDay");
    defMethods(PMD, {
        from(item) {
            const options = arguments.length >= 2 ? arguments[1] : undefined;
            const overflow = checkOverflowOption(options);
            if (item instanceof PMD) return new PMD(item.month, item.day);
            if (typeof item === "string") {
                let m = /^(?:--)?(\d{2})-?(\d{2})(?:\[[^\]]*\])*$/.exec(item);
                if (m) return new PMD(Number(m[1]), Number(m[2]));
                const parsed = parseIsoDateStrict(item);
                if (parsed) return new PMD(parsed.month, parsed.day);
                throw new RangeErrorCtor("Invalid PlainMonthDay string");
            }
            if (item === null || typeof item !== "object") throw new TypeErrorCtor("Invalid PlainMonthDay input");
            if (item.calendar !== undefined) {
                const cal = String(item.calendar).toLowerCase();
                if (cal !== "iso8601") throw new RangeErrorCtor("Unsupported calendar: " + item.calendar);
            }
            let mo;
            if (item.monthCode !== undefined) {
                const mc = String(item.monthCode);
                const mm = /^M(\d{2})$/.exec(mc);
                if (!mm) throw new RangeErrorCtor("Invalid monthCode: " + mc);
                mo = Number(mm[1]);
                if (item.month !== undefined && toIntFinite(item.month, "month") !== mo) {
                    throw new RangeErrorCtor("month and monthCode disagree");
                }
            } else if (item.month !== undefined) {
                mo = toIntFinite(item.month, "month");
            } else {
                throw new TypeErrorCtor("Missing month or monthCode");
            }
            if (item.day === undefined) throw new TypeErrorCtor("Missing day");
            let d = toIntFinite(item.day, "day");
            if (overflow === "constrain") {
                if (mo < 1) mo = 1;
                if (mo > 12) mo = 12;
                const maxD = daysInMonth(1972, mo);
                if (d < 1) d = 1;
                if (d > maxD) d = maxD;
            }
            return new PMD(mo, d);
        },
    });
    defMethods(PMD.prototype, {
        equals(other) {
            if (!(this instanceof PMD)) throw new TypeErrorCtor("Incompatible receiver");
            const b = PMD.from(other);
            return this.month === b.month && this.day === b.day;
        },
        toPlainDate(item) {
            if (!(this instanceof PMD)) throw new TypeErrorCtor("Incompatible receiver");
            if (item === null || typeof item !== "object") throw new TypeErrorCtor("year object required");
            const y = toIntFinite(item.year, "year");
            const maxD = daysInMonth(y, this.month);
            const d = this.day > maxD ? maxD : this.day;
            return new PD(y, this.month, d, this.calendarId);
        },
        toJSON() {
            if (!(this instanceof PMD)) throw new TypeErrorCtor("Incompatible receiver");
            return this.toString();
        },
        toLocaleString() { return this.toString(); },
    });

    const ZDT = Temporal.ZonedDateTime;
    setTag(ZDT.prototype, "Temporal.ZonedDateTime");
    const vmDefineAccessor = __vm__.defineAccessor;
    function zdtDate(z) {
        if (!(z instanceof ZDT)) throw new TypeErrorCtor("Incompatible receiver");
        return new Date(z.epochMilliseconds);
    }
    vmDefineAccessor(ZDT.prototype, "year", function () { return zdtDate(this).getUTCFullYear(); }, undefined);
    vmDefineAccessor(ZDT.prototype, "month", function () { return zdtDate(this).getUTCMonth() + 1; }, undefined);
    vmDefineAccessor(ZDT.prototype, "monthCode", function () {
        const m = zdtDate(this).getUTCMonth() + 1;
        return m < 10 ? "M0" + m : "M" + m;
    }, undefined);
    vmDefineAccessor(ZDT.prototype, "day", function () { return zdtDate(this).getUTCDate(); }, undefined);
    vmDefineAccessor(ZDT.prototype, "hour", function () { return zdtDate(this).getUTCHours(); }, undefined);
    vmDefineAccessor(ZDT.prototype, "minute", function () { return zdtDate(this).getUTCMinutes(); }, undefined);
    vmDefineAccessor(ZDT.prototype, "second", function () { return zdtDate(this).getUTCSeconds(); }, undefined);
    vmDefineAccessor(ZDT.prototype, "millisecond", function () { return zdtDate(this).getUTCMilliseconds(); }, undefined);
    vmDefineAccessor(ZDT.prototype, "microsecond", function () {
        if (!(this instanceof ZDT)) throw new TypeErrorCtor("Incompatible receiver");
        return 0;
    }, undefined);
    vmDefineAccessor(ZDT.prototype, "nanosecond", function () {
        if (!(this instanceof ZDT)) throw new TypeErrorCtor("Incompatible receiver");
        return 0;
    }, undefined);
    vmDefineAccessor(ZDT.prototype, "era", function () {
        if (!(this instanceof ZDT)) throw new TypeErrorCtor("Incompatible receiver");
        return undefined;
    }, undefined);
    vmDefineAccessor(ZDT.prototype, "eraYear", function () {
        if (!(this instanceof ZDT)) throw new TypeErrorCtor("Incompatible receiver");
        return undefined;
    }, undefined);
    vmDefineAccessor(ZDT.prototype, "monthsInYear", function () {
        if (!(this instanceof ZDT)) throw new TypeErrorCtor("Incompatible receiver");
        return 12;
    }, undefined);
    vmDefineAccessor(ZDT.prototype, "inLeapYear", function () {
        return isLeapYear(zdtDate(this).getUTCFullYear());
    }, undefined);
    vmDefineAccessor(ZDT.prototype, "daysInYear", function () {
        return isLeapYear(zdtDate(this).getUTCFullYear()) ? 366 : 365;
    }, undefined);
    vmDefineAccessor(ZDT.prototype, "daysInMonth", function () {
        const d = zdtDate(this);
        return daysInMonth(d.getUTCFullYear(), d.getUTCMonth() + 1);
    }, undefined);
    vmDefineAccessor(ZDT.prototype, "daysInWeek", function () {
        if (!(this instanceof ZDT)) throw new TypeErrorCtor("Incompatible receiver");
        return 7;
    }, undefined);
    vmDefineAccessor(ZDT.prototype, "hoursInDay", function () {
        if (!(this instanceof ZDT)) throw new TypeErrorCtor("Incompatible receiver");
        return 24;
    }, undefined);
    vmDefineAccessor(ZDT.prototype, "offset", function () {
        if (!(this instanceof ZDT)) throw new TypeErrorCtor("Incompatible receiver");
        return "+00:00";
    }, undefined);
    vmDefineAccessor(ZDT.prototype, "offsetNanoseconds", function () {
        if (!(this instanceof ZDT)) throw new TypeErrorCtor("Incompatible receiver");
        return 0;
    }, undefined);
    vmDefineAccessor(PD.prototype, "era", function () {
        if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
        return undefined;
    }, undefined);
    vmDefineAccessor(PD.prototype, "eraYear", function () {
        if (!(this instanceof PD)) throw new TypeErrorCtor("Incompatible receiver");
        return undefined;
    }, undefined);
    vmDefineAccessor(PDT.prototype, "era", function () {
        if (!(this instanceof PDT)) throw new TypeErrorCtor("Incompatible receiver");
        return undefined;
    }, undefined);
    vmDefineAccessor(PDT.prototype, "eraYear", function () {
        if (!(this instanceof PDT)) throw new TypeErrorCtor("Incompatible receiver");
        return undefined;
    }, undefined);
    vmDefineAccessor(PYM.prototype, "era", function () {
        if (!(this instanceof PYM)) throw new TypeErrorCtor("Incompatible receiver");
        return undefined;
    }, undefined);
    vmDefineAccessor(PYM.prototype, "eraYear", function () {
        if (!(this instanceof PYM)) throw new TypeErrorCtor("Incompatible receiver");
        return undefined;
    }, undefined);
    defMethods(ZDT, {
        compare(one, two) {
            const a = one instanceof ZDT ? one : ZDT.from(one);
            const b = two instanceof ZDT ? two : ZDT.from(two);
            const na = a.epochNanoseconds;
            const nb = b.epochNanoseconds;
            return na < nb ? -1 : na > nb ? 1 : 0;
        },
        from(item) {
            const options = arguments.length >= 2 ? arguments[1] : undefined;
            checkOverflowOption(options);
            validateDisambiguationOpt(options);
            if (options !== undefined && options.offset !== undefined) {
                const off = options.offset;
                if (typeof off !== "string" || (off !== "prefer" && off !== "use" && off !== "ignore" && off !== "reject")) {
                    throw new RangeErrorCtor("Invalid offset option: " + off);
                }
            }
            if (item instanceof ZDT) return new ZDT(item.epochNanoseconds, item.timeZoneId, item.calendarId);
            if (typeof item === "string") {
                if (item.startsWith("-000000")) {
                    throw new RangeErrorCtor("Negative zero extended year is invalid");
                }
                const tzMatch = /\[!?([A-Za-z_+-][A-Za-z0-9_./+-]*)\]/.exec(item);
                if (!tzMatch) throw new RangeErrorCtor("ZonedDateTime string requires time zone annotation: " + item);
                const tz = tzMatch[1];
                const core = item.replace(/\[[^\]]*\]/g, "");
                const ms = Date.parse(core);
                if (isNaN(ms)) throw new RangeErrorCtor("Invalid ZonedDateTime string: " + item);
                return new ZDT(BigInt(ms) * 1000000n, tz);
            }
            if (item === null || typeof item !== "object") throw new TypeErrorCtor("Invalid ZonedDateTime input");
            if (item.timeZone === undefined) throw new TypeErrorCtor("Missing timeZone property");
            const tz = "" + item.timeZone;
            const y = toIntFinite(item.year, "year");
            const mo = item.month !== undefined ? toIntFinite(item.month, "month") : 1;
            const d = item.day !== undefined ? toIntFinite(item.day, "day") : 1;
            const hr = item.hour !== undefined ? toIntFinite(item.hour, "hour") : 0;
            const mn = item.minute !== undefined ? toIntFinite(item.minute, "minute") : 0;
            const sc = item.second !== undefined ? toIntFinite(item.second, "second") : 0;
            const ms = item.millisecond !== undefined ? toIntFinite(item.millisecond, "millisecond") : 0;
            return new ZDT(BigInt(Date.UTC(y, mo - 1, d, hr, mn, sc, ms)) * 1000000n, tz);
        },
    });
    defMethods(ZDT.prototype, {
        toInstant() {
            if (!(this instanceof ZDT)) throw new TypeErrorCtor("Incompatible receiver");
            return Inst.fromEpochMilliseconds(this.epochMilliseconds);
        },
        toPlainDate() {
            const d = zdtDate(this);
            return new PD(d.getUTCFullYear(), d.getUTCMonth() + 1, d.getUTCDate());
        },
        toPlainTime() {
            const d = zdtDate(this);
            return new PT(d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds(), d.getUTCMilliseconds(), 0, 0);
        },
        toPlainDateTime() {
            const d = zdtDate(this);
            return new PDT(d.getUTCFullYear(), d.getUTCMonth() + 1, d.getUTCDate(), d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds(), d.getUTCMilliseconds(), 0, 0);
        },
        toPlainYearMonth() {
            const d = zdtDate(this);
            return new PYM(d.getUTCFullYear(), d.getUTCMonth() + 1);
        },
        toPlainMonthDay() {
            const d = zdtDate(this);
            return new PMD(d.getUTCMonth() + 1, d.getUTCDate());
        },
        equals(other) {
            if (!(this instanceof ZDT)) throw new TypeErrorCtor("Incompatible receiver");
            const b = other instanceof ZDT ? other : ZDT.from(other);
            return this.epochNanoseconds === b.epochNanoseconds && this.timeZoneId === b.timeZoneId;
        },
        toString() {
            if (!(this instanceof ZDT)) throw new TypeErrorCtor("Incompatible receiver");
            return new Date(this.epochMilliseconds).toISOString() + "[" + this.timeZoneId + "]";
        },
        toJSON() { return this.toString(); },
        toLocaleString() { return this.toString(); },
    });

    // --- Date.prototype.toTemporalInstant ---
    defMethods(Date.prototype, {
        toTemporalInstant() {
            const ms = this.getTime();
            if (!isFinite(ms)) throw new RangeErrorCtor("Invalid Date");
            return Inst.fromEpochMilliseconds(ms);
        },
    });

    setTag(Temporal, "Temporal");
    const dateNow = Date.now;
    defMethods(Temporal.Now, {
        instant() { return Inst.fromEpochMilliseconds(dateNow()); },
        plainDateISO() {
            const d = new Date(dateNow());
            return new PD(d.getUTCFullYear(), d.getUTCMonth() + 1, d.getUTCDate());
        },
        plainTimeISO() {
            const d = new Date(dateNow());
            return new PT(d.getUTCHours(), d.getUTCMinutes(), d.getUTCSeconds(), d.getUTCMilliseconds());
        },
    });
    setTag(Temporal.Now, "Temporal.Now");
    // --- Wrap Temporal constructors for ES2026 ToIntegerWithTruncation (Infinity -> RangeError + valueOf order) ---
    {
        const OrigPD = PD;
        function PlainDateCtor(isoYear, isoMonth, isoDay) {
            if (new.target === undefined) throw new TypeErrorCtor("Temporal.PlainDate requires 'new'");
            const y = toIntFinite(isoYear, "year");
            const m = toIntFinite(isoMonth, "month");
            const d = toIntFinite(isoDay, "day");
            const cal = arguments.length >= 4 && arguments[3] !== undefined ? `${arguments[3]}` : "iso8601";
            const inst = new OrigPD(y, m, d, cal);
            if (new.target !== PlainDateCtor && new.target.prototype && typeof new.target.prototype === "object") {
                Object.setPrototypeOf(inst, new.target.prototype);
            }
            return inst;
        }
        defineProperty(PlainDateCtor, "prototype", { value: OrigPD.prototype, writable: false, enumerable: false, configurable: false });
        defineProperty(OrigPD.prototype, "constructor", { value: PlainDateCtor, writable: true, enumerable: false, configurable: true });
        for (const k of ["from", "compare"]) defineProperty(PlainDateCtor, k, Object.getOwnPropertyDescriptor(OrigPD, k));
        __vm__.setMeta(PlainDateCtor, "PlainDate", 3, true);
        defineProperty(Temporal, "PlainDate", { value: PlainDateCtor, writable: true, enumerable: false, configurable: true });

        const OrigPT = PT;
        function PlainTimeCtor() {
            if (new.target === undefined) throw new TypeErrorCtor("Temporal.PlainTime requires 'new'");
            const h = arguments.length >= 1 && arguments[0] !== undefined ? toIntFinite(arguments[0], "hour") : 0;
            const mi = arguments.length >= 2 && arguments[1] !== undefined ? toIntFinite(arguments[1], "minute") : 0;
            const s = arguments.length >= 3 && arguments[2] !== undefined ? toIntFinite(arguments[2], "second") : 0;
            const ms = arguments.length >= 4 && arguments[3] !== undefined ? toIntFinite(arguments[3], "millisecond") : 0;
            const us = arguments.length >= 5 && arguments[4] !== undefined ? toIntFinite(arguments[4], "microsecond") : 0;
            const ns = arguments.length >= 6 && arguments[5] !== undefined ? toIntFinite(arguments[5], "nanosecond") : 0;
            const inst = new OrigPT(h, mi, s, ms, us, ns);
            if (new.target !== PlainTimeCtor && new.target.prototype && typeof new.target.prototype === "object") {
                Object.setPrototypeOf(inst, new.target.prototype);
            }
            return inst;
        }
        defineProperty(PlainTimeCtor, "prototype", { value: OrigPT.prototype, writable: false, enumerable: false, configurable: false });
        defineProperty(OrigPT.prototype, "constructor", { value: PlainTimeCtor, writable: true, enumerable: false, configurable: true });
        for (const k of ["from", "compare"]) defineProperty(PlainTimeCtor, k, Object.getOwnPropertyDescriptor(OrigPT, k));
        __vm__.setMeta(PlainTimeCtor, "PlainTime", 0, true);
        defineProperty(Temporal, "PlainTime", { value: PlainTimeCtor, writable: true, enumerable: false, configurable: true });

        const OrigPDT = PDT;
        function PlainDateTimeCtor(isoYear, isoMonth, isoDay) {
            if (new.target === undefined) throw new TypeErrorCtor("Temporal.PlainDateTime requires 'new'");
            const y = toIntFinite(isoYear, "year");
            const mo = toIntFinite(isoMonth, "month");
            const d = toIntFinite(isoDay, "day");
            const h = arguments.length >= 4 && arguments[3] !== undefined ? toIntFinite(arguments[3], "hour") : 0;
            const mi = arguments.length >= 5 && arguments[4] !== undefined ? toIntFinite(arguments[4], "minute") : 0;
            const s = arguments.length >= 6 && arguments[5] !== undefined ? toIntFinite(arguments[5], "second") : 0;
            const ms = arguments.length >= 7 && arguments[6] !== undefined ? toIntFinite(arguments[6], "millisecond") : 0;
            const us = arguments.length >= 8 && arguments[7] !== undefined ? toIntFinite(arguments[7], "microsecond") : 0;
            const ns = arguments.length >= 9 && arguments[8] !== undefined ? toIntFinite(arguments[8], "nanosecond") : 0;
            const cal = arguments.length >= 10 && arguments[9] !== undefined ? `${arguments[9]}` : "iso8601";
            const inst = new OrigPDT(y, mo, d, h, mi, s, ms, us, ns, cal);
            if (new.target !== PlainDateTimeCtor && new.target.prototype && typeof new.target.prototype === "object") {
                Object.setPrototypeOf(inst, new.target.prototype);
            }
            return inst;
        }
        defineProperty(PlainDateTimeCtor, "prototype", { value: OrigPDT.prototype, writable: false, enumerable: false, configurable: false });
        defineProperty(OrigPDT.prototype, "constructor", { value: PlainDateTimeCtor, writable: true, enumerable: false, configurable: true });
        for (const k of ["from", "compare"]) defineProperty(PlainDateTimeCtor, k, Object.getOwnPropertyDescriptor(OrigPDT, k));
        __vm__.setMeta(PlainDateTimeCtor, "PlainDateTime", 3, true);
        defineProperty(Temporal, "PlainDateTime", { value: PlainDateTimeCtor, writable: true, enumerable: false, configurable: true });
    }
})();
