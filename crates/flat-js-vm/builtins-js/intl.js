// ECMA-402 Intl prototype methods & helpers (build-time precompiled JS builtins, Section 5.2 / 11.4).
(function () {
    "use strict";
    if (typeof Intl === "undefined") return;

    const defineProperty = Object.defineProperty;
    const TypeErrorCtor = TypeError;
    const RangeErrorCtor = RangeError;
    const symToStringTag = Symbol.toStringTag;

    const vmDefineBuiltin = __vm__.defineBuiltin;
    const vmDefineAccessor = __vm__.defineAccessor;
    const vmSetMeta = __vm__.setMeta;
    const DateTimeFormatCtor = Intl.DateTimeFormat;
    const NumberFormatCtor = Intl.NumberFormat;
    const CollatorCtor = Intl.Collator;

    function defMethods(obj, methods) {
        const keys = Object.keys(methods);
        for (let i = 0; i < keys.length; i++) {
            const k = keys[i];
            vmDefineBuiltin(obj, k, methods[k], undefined, false);
        }
    }

    function setTag(obj, tag) {
        if (obj) {
            defineProperty(obj, symToStringTag, { value: tag, writable: false, enumerable: false, configurable: true });
        }
    }

    setTag(Intl, "Intl");

    const intlCtors = [
        ["Locale", Intl.Locale, "Intl.Locale"],
        ["Collator", Intl.Collator, "Intl.Collator"],
        ["NumberFormat", Intl.NumberFormat, "Intl.NumberFormat"],
        ["DateTimeFormat", Intl.DateTimeFormat, "Intl.DateTimeFormat"],
        ["PluralRules", Intl.PluralRules, "Intl.PluralRules"],
        ["ListFormat", Intl.ListFormat, "Intl.ListFormat"],
        ["RelativeTimeFormat", Intl.RelativeTimeFormat, "Intl.RelativeTimeFormat"],
        ["DisplayNames", Intl.DisplayNames, "Intl.DisplayNames"],
        ["Segmenter", Intl.Segmenter, "Intl.Segmenter"],
        ["DurationFormat", Intl.DurationFormat, "Intl.DurationFormat"],
    ];

    for (let i = 0; i < intlCtors.length; i++) {
        const entry = intlCtors[i];
        const ctor = entry[1];
        if (!ctor) continue;
        setTag(ctor.prototype, entry[2]);
        if (entry[0] !== "Locale") {
            defMethods(ctor, {
                supportedLocalesOf(locales) {
                    const options = arguments.length >= 2 ? arguments[1] : undefined;
                    if (options !== undefined) {
                        if (options === null || (typeof options !== "object" && typeof options !== "function")) {
                            throw new TypeErrorCtor("options must be an object");
                        }
                        const matcher = options.localeMatcher;
                        if (matcher !== undefined && matcher !== "lookup" && matcher !== "best fit") {
                            throw new RangeErrorCtor("Invalid localeMatcher: " + matcher);
                        }
                    }
                    return Intl.getCanonicalLocales(locales);
                },
            });
        }
    }

    // --- Date.prototype.toLocaleString / toLocaleDateString / toLocaleTimeString ---
    vmDefineBuiltin(Date.prototype, "toLocaleString", function toLocaleString(locales, options) {
        const ms = this.getTime();
        if (isNaN(ms)) return "Invalid Date";
        return new DateTimeFormatCtor(locales, options).format(this);
    }, 0, false);
    vmDefineBuiltin(Date.prototype, "toLocaleDateString", function toLocaleDateString(locales, options) {
        const ms = this.getTime();
        if (isNaN(ms)) return "Invalid Date";
        return new DateTimeFormatCtor(locales, options).format(this);
    }, 0, false);
    vmDefineBuiltin(Date.prototype, "toLocaleTimeString", function toLocaleTimeString(locales, options) {
        const ms = this.getTime();
        if (isNaN(ms)) return "Invalid Date";
        return new DateTimeFormatCtor(locales, options).format(this);
    }, 0, false);

    // --- String.prototype.toLocaleLowerCase / toLocaleUpperCase ---
    const getCanonicalLocales = Intl.getCanonicalLocales;
    vmDefineBuiltin(String.prototype, "toLocaleLowerCase", function toLocaleLowerCase(locales) {
        if (this === null || this === undefined) {
            throw new TypeErrorCtor("String.prototype.toLocaleLowerCase called on null or undefined");
        }
        const s = "" + this;
        if (locales !== undefined) getCanonicalLocales(locales);
        return s.toLowerCase();
    }, 0, false);
    vmDefineBuiltin(String.prototype, "toLocaleUpperCase", function toLocaleUpperCase(locales) {
        if (this === null || this === undefined) {
            throw new TypeErrorCtor("String.prototype.toLocaleUpperCase called on null or undefined");
        }
        const s = "" + this;
        if (locales !== undefined) getCanonicalLocales(locales);
        return s.toUpperCase();
    }, 0, false);

    // --- Intl.Collator.prototype.compare getter ---
    if (CollatorCtor) {
        const origCompare = CollatorCtor.prototype.compare;
        vmDefineAccessor(CollatorCtor.prototype, "compare", function () {
            if (!(this instanceof CollatorCtor)) {
                throw new TypeErrorCtor("Intl.Collator.prototype.compare getter called on incompatible receiver");
            }
            const self = this;
            const fn = function (x, y) {
                return origCompare.call(self, x, y);
            };
            return vmSetMeta(fn, "", 2, false);
        }, undefined);
    }

    // --- Intl.NumberFormat.prototype.{format, formatToParts, formatRange, formatRangeToParts} ---
    if (NumberFormatCtor) {
        const origNumFormat = NumberFormatCtor.prototype.format;
        vmDefineAccessor(NumberFormatCtor.prototype, "format", function () {
            if (!(this instanceof NumberFormatCtor)) {
                throw new TypeErrorCtor("Intl.NumberFormat.prototype.format getter called on incompatible receiver");
            }
            const self = this;
            const fn = function (value) {
                return origNumFormat.call(self, value);
            };
            return vmSetMeta(fn, "", 1, false);
        }, undefined);
        defMethods(NumberFormatCtor.prototype, {
            formatToParts(value) {
                if (!(this instanceof NumberFormatCtor)) throw new TypeErrorCtor("Incompatible receiver");
                const s = origNumFormat.call(this, value);
                return [{ type: "integer", value: s }];
            },
            formatRange(start, end) {
                if (!(this instanceof NumberFormatCtor)) throw new TypeErrorCtor("Incompatible receiver");
                if (start === undefined || end === undefined) throw new TypeErrorCtor("start and end are required");
                const a = Number(start);
                const b = Number(end);
                if (isNaN(a) || isNaN(b)) throw new RangeErrorCtor("Invalid range values");
                return origNumFormat.call(this, a) + " \u2013 " + origNumFormat.call(this, b);
            },
            formatRangeToParts(start, end) {
                if (!(this instanceof NumberFormatCtor)) throw new TypeErrorCtor("Incompatible receiver");
                if (start === undefined || end === undefined) throw new TypeErrorCtor("start and end are required");
                const a = Number(start);
                const b = Number(end);
                if (isNaN(a) || isNaN(b)) throw new RangeErrorCtor("Invalid range values");
                return [
                    { type: "integer", value: origNumFormat.call(this, a), source: "startRange" },
                    { type: "literal", value: " \u2013 ", source: "shared" },
                    { type: "integer", value: origNumFormat.call(this, b), source: "endRange" },
                ];
            },
        });
    }

    // --- Intl.DateTimeFormat.prototype.{format, formatToParts, formatRange, formatRangeToParts} ---
    if (DateTimeFormatCtor) {
        const origDtFormat = DateTimeFormatCtor.prototype.format;
        vmDefineAccessor(DateTimeFormatCtor.prototype, "format", function () {
            if (!(this instanceof DateTimeFormatCtor)) {
                throw new TypeErrorCtor("Intl.DateTimeFormat.prototype.format getter called on incompatible receiver");
            }
            const self = this;
            const fn = function (date) {
                return origDtFormat.call(self, date);
            };
            return vmSetMeta(fn, "", 1, false);
        }, undefined);
        const toDateMs = function (x) {
            if (x !== null && typeof x === "object") {
                if (typeof x.epochMilliseconds === "number") return x.epochMilliseconds;
                if (typeof x.year === "number" && typeof x.month === "number" && typeof x.day === "number") {
                    return Date.UTC(x.year, x.month - 1, x.day, x.hour || 0, x.minute || 0, x.second || 0, x.millisecond || 0);
                }
                if (typeof x.hour === "number" && typeof x.minute === "number") {
                    return Date.UTC(1970, 0, 1, x.hour, x.minute, x.second || 0, x.millisecond || 0);
                }
                if (typeof x.year === "number" && typeof x.month === "number") {
                    return Date.UTC(x.year, x.month - 1, 1);
                }
                if (typeof x.monthCode === "string" && typeof x.day === "number") {
                    return Date.UTC(1972, (parseInt(x.monthCode.slice(1), 10) || 1) - 1, x.day);
                }
            }
            return +x;
        };
        defMethods(DateTimeFormatCtor.prototype, {
            formatToParts(date) {
                if (!(this instanceof DateTimeFormatCtor)) throw new TypeErrorCtor("Incompatible receiver");
                const s = origDtFormat.call(this, date === undefined ? Date.now() : toDateMs(date));
                return [{ type: "literal", value: s }];
            },
            formatRange(startDate, endDate) {
                if (!(this instanceof DateTimeFormatCtor)) throw new TypeErrorCtor("Incompatible receiver");
                if (startDate === undefined || endDate === undefined) throw new TypeErrorCtor("startDate and endDate are required");
                const a = toDateMs(startDate);
                const b = toDateMs(endDate);
                if (!isFinite(a) || !isFinite(b)) throw new RangeErrorCtor("Invalid date range");
                return origDtFormat.call(this, a) + " \u2013 " + origDtFormat.call(this, b);
            },
            formatRangeToParts(startDate, endDate) {
                if (!(this instanceof DateTimeFormatCtor)) throw new TypeErrorCtor("Incompatible receiver");
                if (startDate === undefined || endDate === undefined) throw new TypeErrorCtor("startDate and endDate are required");
                const a = toDateMs(startDate);
                const b = toDateMs(endDate);
                if (!isFinite(a) || !isFinite(b)) throw new RangeErrorCtor("Invalid date range");
                return [
                    { type: "literal", value: origDtFormat.call(this, a), source: "startRange" },
                    { type: "literal", value: " \u2013 ", source: "shared" },
                    { type: "literal", value: origDtFormat.call(this, b), source: "endRange" },
                ];
            },
        });
    }

    // --- Intl.PluralRules.prototype.selectRange ---
    if (Intl.PluralRules) {
        defMethods(Intl.PluralRules.prototype, {
            selectRange(start, end) {
                if (!(this instanceof Intl.PluralRules)) throw new TypeErrorCtor("Incompatible receiver");
                if (start === undefined || end === undefined) throw new TypeErrorCtor("start and end are required");
                const a = Number(start);
                const b = Number(end);
                if (isNaN(a) || isNaN(b)) throw new RangeErrorCtor("Invalid range");
                return this.select(b);
            },
        });
    }

    // --- Intl.ListFormat.prototype.formatToParts ---
    if (Intl.ListFormat) {
        defMethods(Intl.ListFormat.prototype, {
            formatToParts(list) {
                if (!(this instanceof Intl.ListFormat)) throw new TypeErrorCtor("Incompatible receiver");
                const items = [];
                if (list !== undefined) {
                    for (const x of list) {
                        if (typeof x !== "string") throw new TypeErrorCtor("List element must be a string");
                        items.push(x);
                    }
                }
                const out = [];
                for (let i = 0; i < items.length; i++) {
                    if (i > 0) {
                        out.push({ type: "literal", value: i === items.length - 1 ? (items.length === 2 ? " and " : ", and ") : ", " });
                    }
                    out.push({ type: "element", value: items[i] });
                }
                return out;
            },
        });
    }

    // --- Intl.RelativeTimeFormat.prototype.formatToParts ---
    if (Intl.RelativeTimeFormat) {
        defMethods(Intl.RelativeTimeFormat.prototype, {
            formatToParts(value, unit) {
                if (!(this instanceof Intl.RelativeTimeFormat)) throw new TypeErrorCtor("Incompatible receiver");
                const s = this.format(value, unit);
                return [{ type: "literal", value: s }];
            },
        });
    }

    // --- Intl.DurationFormat.prototype.formatToParts ---
    if (Intl.DurationFormat) {
        defMethods(Intl.DurationFormat.prototype, {
            formatToParts(duration) {
                if (!(this instanceof Intl.DurationFormat)) throw new TypeErrorCtor("Incompatible receiver");
                const s = this.format(duration);
                return [{ type: "literal", value: s }];
            },
        });
    }

    // --- Intl.Segmenter.prototype.segment, %SegmentsPrototype%, %SegmentIteratorPrototype% ---
    if (Intl.Segmenter) {
        const nativeSegCtor = Intl.Segmenter;
        const segProto = nativeSegCtor.prototype;
        const nativeSegResolved = segProto.resolvedOptions;
        const segState = new WeakMap();
        const segmentsState = new WeakMap();
        const segIterState = new WeakMap();

        const isWordChar = function (ch) {
            const c = ch.charCodeAt(0);
            return (c >= 48 && c <= 57) || (c >= 65 && c <= 90) || (c >= 97 && c <= 122) || c === 95 || c >= 0xC0;
        };
        const computeSegments = function (str, granularity) {
            const segs = [];
            const len = str.length;
            let i = 0;
            if (granularity === "word") {
                while (i < len) {
                    const start = i;
                    const ch = str.charAt(i);
                    const wordLike = isWordChar(ch);
                    if (wordLike) {
                        i++;
                        while (i < len && isWordChar(str.charAt(i))) i++;
                    } else if (ch === " " || ch === "\t") {
                        i++;
                        while (i < len && (str.charAt(i) === " " || str.charAt(i) === "\t")) i++;
                    } else {
                        const code = str.charCodeAt(i);
                        i += (code >= 0xD800 && code <= 0xDBFF && i + 1 < len) ? 2 : 1;
                    }
                    segs.push({ segment: str.slice(start, i), index: start, input: str, isWordLike: wordLike });
                }
            } else if (granularity === "sentence") {
                while (i < len) {
                    const start = i;
                    while (i < len) {
                        const ch = str.charAt(i);
                        i++;
                        if (ch === "." || ch === "!" || ch === "?" || ch === "\n") {
                            while (i < len && str.charAt(i) === " ") i++;
                            break;
                        }
                    }
                    segs.push({ segment: str.slice(start, i), index: start, input: str });
                }
            } else {
                while (i < len) {
                    const start = i;
                    const code = str.charCodeAt(i);
                    i += (code >= 0xD800 && code <= 0xDBFF && i + 1 < len) ? 2 : 1;
                    segs.push({ segment: str.slice(start, i), index: start, input: str });
                }
            }
            return segs;
        };

        const SegmentIteratorPrototype = Object.create(Iterator.prototype);
        setTag(SegmentIteratorPrototype, "Segmenter String Iterator");
        vmDefineBuiltin(SegmentIteratorPrototype, "next", function next() {
            const st = (this !== null && typeof this === "object") ? segIterState.get(this) : undefined;
            if (!st) throw new TypeErrorCtor("SegmentIterator.prototype.next called on incompatible receiver");
            if (st.idx >= st.segs.length) return { value: undefined, done: true };
            const item = st.segs[st.idx++];
            const copy = st.granularity === "word"
                ? { segment: item.segment, index: item.index, input: item.input, isWordLike: item.isWordLike }
                : { segment: item.segment, index: item.index, input: item.input };
            return { value: copy, done: false };
        }, 0, false);

        const SegmentsPrototype = Object.create(Object.prototype);
        vmDefineBuiltin(SegmentsPrototype, "containing", function containing(index) {
            const st = (this !== null && typeof this === "object") ? segmentsState.get(this) : undefined;
            if (!st) throw new TypeErrorCtor("Segments.prototype.containing called on incompatible receiver");
            const n = +index;
            const k = (n !== n || n === 0) ? 0 : (n === Infinity || n === -Infinity ? n : n - (n % 1));
            if (k < 0 || k >= st.input.length) return undefined;
            for (let i = 0; i < st.segs.length; i++) {
                const item = st.segs[i];
                if (k >= item.index && k < item.index + item.segment.length) {
                    return st.granularity === "word"
                        ? { segment: item.segment, index: item.index, input: item.input, isWordLike: item.isWordLike }
                        : { segment: item.segment, index: item.index, input: item.input };
                }
            }
            return undefined;
        }, 1, false);
        vmDefineBuiltin(SegmentsPrototype, Symbol.iterator, function iterator() {
            const st = (this !== null && typeof this === "object") ? segmentsState.get(this) : undefined;
            if (!st) throw new TypeErrorCtor("Segments.prototype[@@iterator] called on incompatible receiver");
            const iter = Object.create(SegmentIteratorPrototype);
            segIterState.set(iter, { segs: st.segs, idx: 0, granularity: st.granularity });
            return iter;
        }, 0, false);

        const WrappedSegmenter = function Segmenter(locales, options) {
            if (!new.target) throw new TypeErrorCtor("Constructor Intl.Segmenter requires 'new'");
            let granularity = "grapheme";
            let localeMatcher = "best fit";
            if (options !== undefined) {
                if (options === null || (typeof options !== "object" && typeof options !== "function")) {
                    throw new TypeErrorCtor("options must be an object");
                }
                if (options.localeMatcher !== undefined) {
                    localeMatcher = "" + options.localeMatcher;
                    if (localeMatcher !== "lookup" && localeMatcher !== "best fit") {
                        throw new RangeErrorCtor("Invalid localeMatcher: " + localeMatcher);
                    }
                }
                if (options.granularity !== undefined) {
                    granularity = "" + options.granularity;
                    if (granularity !== "grapheme" && granularity !== "word" && granularity !== "sentence") {
                        throw new RangeErrorCtor("Invalid granularity: " + granularity);
                    }
                }
            }
            const inst = new nativeSegCtor(locales);
            if (new.target !== WrappedSegmenter && new.target.prototype && typeof new.target.prototype === "object") {
                Object.setPrototypeOf(inst, new.target.prototype);
            }
            segState.set(inst, { granularity: granularity });
            return inst;
        };
        vmSetMeta(WrappedSegmenter, "Segmenter", 0, true);
        defineProperty(WrappedSegmenter, "prototype", { value: segProto, writable: false, enumerable: false, configurable: false });
        defineProperty(segProto, "constructor", { value: WrappedSegmenter, writable: true, enumerable: false, configurable: true });
        defineProperty(WrappedSegmenter, "supportedLocalesOf", { value: nativeSegCtor.supportedLocalesOf, writable: true, enumerable: false, configurable: true });
        defineProperty(Intl, "Segmenter", { value: WrappedSegmenter, writable: true, enumerable: false, configurable: true });

        vmDefineBuiltin(segProto, "segment", function segment(input) {
            const st = (this !== null && typeof this === "object") ? segState.get(this) : undefined;
            if (!st) throw new TypeErrorCtor("Intl.Segmenter.prototype.segment called on incompatible receiver");
            const s = "" + input;
            const segs = computeSegments(s, st.granularity);
            const obj = Object.create(SegmentsPrototype);
            segmentsState.set(obj, { input: s, segs: segs, granularity: st.granularity });
            return obj;
        }, 1, false);
        vmDefineBuiltin(segProto, "resolvedOptions", function resolvedOptions() {
            const st = (this !== null && typeof this === "object") ? segState.get(this) : undefined;
            if (!st) throw new TypeErrorCtor("Intl.Segmenter.prototype.resolvedOptions called on incompatible receiver");
            const base = nativeSegResolved.call(this);
            return { locale: base.locale, granularity: st.granularity };
        }, 0, false);
    }

    // --- Intl.Locale.prototype helpers ---
    if (Intl.Locale) {
        defMethods(Intl.Locale.prototype, {
            maximize() {
                if (!(this instanceof Intl.Locale)) throw new TypeErrorCtor("Incompatible receiver");
                return new Intl.Locale(this.toString());
            },
            minimize() {
                if (!(this instanceof Intl.Locale)) throw new TypeErrorCtor("Incompatible receiver");
                return new Intl.Locale(this.toString());
            },
            getCalendars() {
                if (!(this instanceof Intl.Locale)) throw new TypeErrorCtor("Incompatible receiver");
                return [this.calendar || "gregory"];
            },
            getCollations() {
                if (!(this instanceof Intl.Locale)) throw new TypeErrorCtor("Incompatible receiver");
                return [this.collation || "default"];
            },
            getHourCycles() {
                if (!(this instanceof Intl.Locale)) throw new TypeErrorCtor("Incompatible receiver");
                return [this.hourCycle || "h12"];
            },
            getNumberingSystems() {
                if (!(this instanceof Intl.Locale)) throw new TypeErrorCtor("Incompatible receiver");
                return [this.numberingSystem || "latn"];
            },
            getTimeZones() {
                if (!(this instanceof Intl.Locale)) throw new TypeErrorCtor("Incompatible receiver");
                return this.region ? ["UTC"] : undefined;
            },
            getTextInfo() {
                if (!(this instanceof Intl.Locale)) throw new TypeErrorCtor("Incompatible receiver");
                const rtl = this.language === "ar" || this.language === "he" || this.language === "fa" || this.language === "ur";
                return { direction: rtl ? "rtl" : "ltr" };
            },
            getWeekInfo() {
                if (!(this instanceof Intl.Locale)) throw new TypeErrorCtor("Incompatible receiver");
                return { firstDay: 1, weekend: [6, 7], minimalDays: 1 };
            },
        });
    }
})();
