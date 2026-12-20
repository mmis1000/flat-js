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
        defMethods(DateTimeFormatCtor.prototype, {
            formatToParts(date) {
                if (!(this instanceof DateTimeFormatCtor)) throw new TypeErrorCtor("Incompatible receiver");
                const s = origDtFormat.call(this, date);
                return [{ type: "literal", value: s }];
            },
            formatRange(startDate, endDate) {
                if (!(this instanceof DateTimeFormatCtor)) throw new TypeErrorCtor("Incompatible receiver");
                if (startDate === undefined || endDate === undefined) throw new TypeErrorCtor("startDate and endDate are required");
                const a = Number(startDate);
                const b = Number(endDate);
                if (!isFinite(a) || !isFinite(b)) throw new RangeErrorCtor("Invalid date range");
                return origDtFormat.call(this, a) + " \u2013 " + origDtFormat.call(this, b);
            },
            formatRangeToParts(startDate, endDate) {
                if (!(this instanceof DateTimeFormatCtor)) throw new TypeErrorCtor("Incompatible receiver");
                if (startDate === undefined || endDate === undefined) throw new TypeErrorCtor("startDate and endDate are required");
                const a = Number(startDate);
                const b = Number(endDate);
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
