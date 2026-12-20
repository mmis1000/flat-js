// ECMA-402 Intl prototype methods & helpers (build-time precompiled JS builtins, Section 5.2 / 11.4).
(function () {
    "use strict";
    if (typeof Intl === "undefined") return;

    const defineProperty = Object.defineProperty;
    const TypeErrorCtor = TypeError;
    const RangeErrorCtor = RangeError;
    const symToStringTag = Symbol.toStringTag;

    function defMethods(obj, methods) {
        const keys = Object.keys(methods);
        for (let i = 0; i < keys.length; i++) {
            const k = keys[i];
            defineProperty(obj, k, { value: methods[k], writable: true, enumerable: false, configurable: true });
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
    defMethods(Date.prototype, {
        toLocaleString(locales, options) {
            const ms = this.getTime();
            if (isNaN(ms)) return "Invalid Date";
            return new Intl.DateTimeFormat(locales, options).format(this);
        },
        toLocaleDateString(locales, options) {
            const ms = this.getTime();
            if (isNaN(ms)) return "Invalid Date";
            return new Intl.DateTimeFormat(locales, options).format(this);
        },
        toLocaleTimeString(locales, options) {
            const ms = this.getTime();
            if (isNaN(ms)) return "Invalid Date";
            return new Intl.DateTimeFormat(locales, options).format(this);
        },
    });

    // --- Intl.Collator.prototype.compare getter ---
    if (Intl.Collator) {
        const origCompare = Intl.Collator.prototype.compare;
        defineProperty(Intl.Collator.prototype, "compare", {
            get() {
                if (!(this instanceof Intl.Collator)) {
                    throw new TypeErrorCtor("Intl.Collator.prototype.compare getter called on incompatible receiver");
                }
                const self = this;
                const fn = function (x, y) {
                    return origCompare.call(self, x, y);
                };
                return fn;
            },
            enumerable: false,
            configurable: true,
        });
    }

    // --- Intl.NumberFormat.prototype.{formatToParts, formatRange, formatRangeToParts} ---
    if (Intl.NumberFormat) {
        defMethods(Intl.NumberFormat.prototype, {
            formatToParts(value) {
                if (!(this instanceof Intl.NumberFormat)) throw new TypeErrorCtor("Incompatible receiver");
                const s = this.format(value);
                return [{ type: "integer", value: s }];
            },
            formatRange(start, end) {
                if (!(this instanceof Intl.NumberFormat)) throw new TypeErrorCtor("Incompatible receiver");
                if (start === undefined || end === undefined) throw new TypeErrorCtor("start and end are required");
                const a = Number(start);
                const b = Number(end);
                if (isNaN(a) || isNaN(b)) throw new RangeErrorCtor("Invalid range values");
                return this.format(a) + " \u2013 " + this.format(b);
            },
            formatRangeToParts(start, end) {
                if (!(this instanceof Intl.NumberFormat)) throw new TypeErrorCtor("Incompatible receiver");
                if (start === undefined || end === undefined) throw new TypeErrorCtor("start and end are required");
                const a = Number(start);
                const b = Number(end);
                if (isNaN(a) || isNaN(b)) throw new RangeErrorCtor("Invalid range values");
                return [
                    { type: "integer", value: this.format(a), source: "startRange" },
                    { type: "literal", value: " \u2013 ", source: "shared" },
                    { type: "integer", value: this.format(b), source: "endRange" },
                ];
            },
        });
    }

    // --- Intl.DateTimeFormat.prototype.{formatToParts, formatRange, formatRangeToParts} ---
    if (Intl.DateTimeFormat) {
        defMethods(Intl.DateTimeFormat.prototype, {
            formatToParts(date) {
                if (!(this instanceof Intl.DateTimeFormat)) throw new TypeErrorCtor("Incompatible receiver");
                const s = this.format(date);
                return [{ type: "literal", value: s }];
            },
            formatRange(startDate, endDate) {
                if (!(this instanceof Intl.DateTimeFormat)) throw new TypeErrorCtor("Incompatible receiver");
                if (startDate === undefined || endDate === undefined) throw new TypeErrorCtor("startDate and endDate are required");
                const a = Number(startDate);
                const b = Number(endDate);
                if (!isFinite(a) || !isFinite(b)) throw new RangeErrorCtor("Invalid date range");
                return this.format(a) + " \u2013 " + this.format(b);
            },
            formatRangeToParts(startDate, endDate) {
                if (!(this instanceof Intl.DateTimeFormat)) throw new TypeErrorCtor("Incompatible receiver");
                if (startDate === undefined || endDate === undefined) throw new TypeErrorCtor("startDate and endDate are required");
                const a = Number(startDate);
                const b = Number(endDate);
                if (!isFinite(a) || !isFinite(b)) throw new RangeErrorCtor("Invalid date range");
                return [
                    { type: "literal", value: this.format(a), source: "startRange" },
                    { type: "literal", value: " \u2013 ", source: "shared" },
                    { type: "literal", value: this.format(b), source: "endRange" },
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
