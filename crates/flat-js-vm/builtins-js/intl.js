// Intl, after the operations of ECMA-402. `locale.rs` has the syntax of language tags and the tables of locales.
(function intlJs() {
    "use strict";
    // Captured before user code can replace them; see scripts/check-vm-builtins.cjs
    const { isObj, isCallable, toStr, toPrim, toObj, createData } = __vm__.lib;
    const vmDefineBuiltin = __vm__.defineBuiltin;
    const defineAccessor = __vm__.defineAccessor;
    const setMeta = __vm__.setMeta;
    const makeRecord = __vm__.makeRecord;
    const recordOf = __vm__.recordOf;
    const localeTag = __vm__.localeTag;
    const likelySubtags = __vm__.likelySubtags;
    const localeData = __vm__.localeData;
    const intlData = __vm__.intlData;
    const collate = __vm__.collate;
    const segments = __vm__.segments;
    const localeCase = __vm__.localeCase;
    const iteratorProto = Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]()));
    const getTemporal = __vm__.lib.temporal;
    const slotOf = __vm__.slotOf;
    const vmCall = __vm__.call;
    const rApply = Reflect.apply;
    const defineProperty = Object.defineProperty;
    const objectCreate = Object.create;
    const objectKeys = Object.keys;
    const objectProto = Object.prototype;
    const setPrototypeOf = Object.setPrototypeOf;
    const hasInstance = Function.prototype[Symbol.hasInstance];
    const jsonParse = JSON.parse;
    const mathFloor = Math.floor;
    const mathMax = Math.max;
    const mathMin = Math.min;
    const mathTrunc = Math.trunc;
    const BigIntCtor = BigInt;
    const SymbolCtor = Symbol;
    const numberValueOf = Number.prototype.valueOf;
    const bigIntValueOf = BigInt.prototype.valueOf;
    const TypeErrorCtor = TypeError;
    const RangeErrorCtor = RangeError;
    const strIndexOf = String.prototype.indexOf;
    const symIterator = Symbol.iterator;
    const strCharCodeAt = String.prototype.charCodeAt;
    const dateNow = Date.now;
    const dateGetTime = Date.prototype.getTime;
    const strRepeat = String.prototype.repeat;
    const strTrim = String.prototype.trim;
    const strSlice = String.prototype.slice;
    const strSplit = String.prototype.split;
    const strToLowerCase = String.prototype.toLowerCase;
    const strToUpperCase = String.prototype.toUpperCase;
    const regExpTest = __vm__.regexpTest;
    const symToStringTag = Symbol.toStringTag;

    const protos = { __proto__: null };
    const protoFor = __vm__.lib.lazyPrototypes("[intlPrototype]", (kind) => {
        getIntl();
        return protos[kind];
    });

    // What the functions outside of Intl use, filled in by `load`
    const shared = { __proto__: null };

    // Everything below runs when a program first uses Intl
    function load() {
        function typeError(message) {
            return new TypeErrorCtor(message);
        }
        function rangeError(message) {
            return new RangeErrorCtor(message);
        }
        const indexOf = (s, search) => rApply(strIndexOf, s, [search]);
        const slice = (s, from, to) => rApply(strSlice, s, [from, to]);
        const repeat = (s, count) => rApply(strRepeat, s, [count]);
        const split = (s, separator) => rApply(strSplit, s, [separator]);
        const lower = (s) => rApply(strToLowerCase, s, []);
        const upper = (s) => rApply(strToUpperCase, s, []);
        const matches = (pattern, s) => regExpTest(pattern, s);
        // Appends to an array that a program may see
        function push(array, value) {
            createData(array, array.length, value);
        }

        // --- Options ---

        const ANY = null;
        function coerceOptions(options) {
            return options === undefined ? objectCreate(null) : toObj(options);
        }
        function getOptionsObject(options) {
            if (options === undefined) return objectCreate(null);
            if (isObj(options)) return options;
            throw typeError("The options must be an object");
        }
        // `values` has the allowed strings as keys, or is ANY
        function getOption(options, name, values, fallback) {
            const value = options[name];
            if (value === undefined) return fallback;
            const text = toStr(value);
            if (values !== ANY && values[text] === undefined) {
                throw rangeError("Invalid value for the option '" + name + "': " + text);
            }
            return text;
        }
        function getBooleanOption(options, name, fallback) {
            const value = options[name];
            return value === undefined ? fallback : !!value;
        }

        // --- Definitions ---

        const Intl = objectCreate(objectProto);
        defineProperty(Intl, symToStringTag, { __proto__: null, value: "Intl", writable: false, enumerable: false, configurable: true });
        function defineMethods(target, methods) {
            const names = objectKeys(methods);
            for (let i = 0; i < names.length; i++) vmDefineBuiltin(target, names[i], methods[names[i]], undefined, false);
        }
        // The slots of `this`
        function slots(value, kind) {
            const r = recordOf(value);
            if (r === undefined || r.service !== kind) throw typeError("The receiver is not an Intl." + kind);
            return r;
        }
        function requireNew(newTarget, kind) {
            if (newTarget === undefined) throw typeError("Constructor Intl." + kind + " requires 'new'");
        }
        function construct(newTarget, kind, record) {
            return makeRecord(protoFor(newTarget, kind), record);
        }
        function defineType(kind, length, ctor, statics, methods, getters) {
            const proto = ctor.prototype;
            protos[kind] = proto;
            setMeta(ctor, kind, length, true);
            defineProperty(ctor, "prototype", { __proto__: null, value: proto, writable: false, enumerable: false, configurable: false });
            defineProperty(proto, "constructor", { __proto__: null, value: ctor, writable: true, enumerable: false, configurable: true });
            defineProperty(proto, symToStringTag, { __proto__: null, value: "Intl." + kind, writable: false, enumerable: false, configurable: true });
            defineMethods(ctor, statics);
            const getterNames = objectKeys(getters);
            for (let i = 0; i < getterNames.length; i++) {
                const get = getters[getterNames[i]];
                defineAccessor(proto, getterNames[i], { get() { return get(slots(this, kind)); } }.get, undefined);
            }
            defineMethods(proto, methods);
            defineProperty(Intl, kind, { __proto__: null, value: ctor, writable: true, enumerable: false, configurable: true });
        }

        // --- Language tags ---

        const TYPE = /^[a-z0-9]{3,8}(-[a-z0-9]{3,8})*$/i;
        // The parts of a canonical tag: `base`, the text of the extensions but `u`, and the keywords of `u`
        function parseNewTag(tag) {
            const parts = split(tag, "-");
            const count = parts.length;
            const result = {
                __proto__: null, base: parts[0], language: parts[0], script: undefined, region: undefined, variants: undefined,
                attributes: "", others: "", rest: "", keywords: { __proto__: null },
            };
            let i = 1;
            for (; i < count && parts[i].length > 1; i++) {
                const part = parts[i];
                result.base += "-" + part;
                if (matches(/^[A-Z][a-z]{3}$/, part)) result.script = part;
                else if (matches(/^([A-Z]{2}|\d{3})$/, part)) result.region = part;
                else result.variants = result.variants === undefined ? part : result.variants + "-" + part;
            }
            while (i < count) {
                const singleton = parts[i++];
                if (singleton === "x") {
                    result.rest = "-x";
                    while (i < count) result.rest += "-" + parts[i++];
                } else if (singleton === "u") {
                    while (i < count && parts[i].length > 2) result.attributes += "-" + parts[i++];
                    while (i < count && parts[i].length === 2) {
                        const key = parts[i++];
                        let value = "";
                        while (i < count && parts[i].length > 2) value += (value === "" ? "" : "-") + parts[i++];
                        result.keywords[key] = value;
                    }
                } else {
                    result.others += "-" + singleton;
                    while (i < count && parts[i].length > 1) result.others += "-" + parts[i++];
                }
            }
            return result;
        }
        // The same, for those who don't change the result. Programs use few tags again and again.
        let parsedTags = { __proto__: null };
        let parsedCount = 0;
        function parseTag(tag) {
            const known = parsedTags[tag];
            if (known !== undefined) return known;
            if (++parsedCount > 256) {
                parsedTags = { __proto__: null };
                parsedCount = 1;
            }
            return parsedTags[tag] = parseNewTag(tag);
        }
        function buildTag(base, parsed) {
            const { keywords } = parsed;
            let extension = parsed.attributes;
            const keys = objectKeys(keywords);
            for (let i = 0; i < keys.length; i++) {
                const value = keywords[keys[i]];
                extension += "-" + keys[i] + (value === "" ? "" : "-" + value);
            }
            return localeTag(base + parsed.others + (extension === "" ? "" : "-u" + extension) + parsed.rest);
        }
        function canonicalTag(tag) {
            const result = localeTag(tag);
            if (result === undefined) throw rangeError("Invalid language tag: " + tag);
            return result;
        }
        function canonicalizeLocaleList(locales) {
            const result = [];
            if (locales === undefined) return result;
            const seen = { __proto__: null };
            const add = (value) => {
                let tag;
                const r = recordOf(value);
                if (r !== undefined && r.service === "Locale") {
                    tag = r.tag;
                } else {
                    if (typeof value !== "string" && !isObj(value)) throw typeError("A locale must be a string or an object");
                    tag = canonicalTag(toStr(value));
                }
                if (seen[tag] === undefined) {
                    seen[tag] = true;
                    push(result, tag);
                }
            };
            const single = recordOf(locales);
            if (typeof locales === "string" || (single !== undefined && single.service === "Locale")) {
                add(locales);
                return result;
            }
            const list = toObj(locales);
            const length = mathMin(mathTrunc(+list.length) || 0, 9007199254740991);
            for (let i = 0; i < length; i++) {
                if (i in list) add(list[i]);
            }
            return result;
        }

        // --- Intl.Locale ---

        const CASE_FIRST = { __proto__: null, upper: true, lower: true, false: true };
        const HOUR_CYCLE = { __proto__: null, h11: true, h12: true, h23: true, h24: true };
        const WEEKDAYS = ["sun", "mon", "tue", "wed", "thu", "fri", "sat", "sun"];
        const WEEKDAY_NUMBERS = { __proto__: null, mon: 1, tue: 2, wed: 3, thu: 4, fri: 5, sat: 6, sun: 7 };
        function getTypeOption(options, name) {
            const value = getOption(options, name, ANY, undefined);
            if (value !== undefined && !matches(TYPE, value)) throw rangeError("Invalid value for the option '" + name + "': " + value);
            return value;
        }
        function getSubtagOption(options, name, pattern) {
            const value = getOption(options, name, ANY, undefined);
            if (value !== undefined && !matches(pattern, value)) throw rangeError("Invalid value for the option '" + name + "': " + value);
            return value;
        }
        function localeFromTag(tag) {
            const parsed = parseTag(tag);
            return { __proto__: null, service: "Locale", tag, parsed };
        }
        const makeLocale = (tag) => makeRecord(protos.Locale, localeFromTag(tag));
        // The region whose customs count: that of the keyword `rg`, of the tag, or the likely one
        function regionOf(parsed) {
            const { rg } = parsed.keywords;
            if (rg !== undefined && matches(/^[a-z]{2}/, rg)) return upper(slice(rg, 0, 2));
            return parsed.region || parseTag(likelySubtags(parsed.base, true)).region || "001";
        }
        function regionData(table, region) {
            return localeData(table, region) || localeData(table, "001");
        }
        // The value of a keyword alone, or else the entries of a list with commas
        function listOf(keyword, text) {
            const result = [];
            if (keyword !== undefined && keyword !== "") {
                push(result, keyword);
                return result;
            }
            const values = split(text, ",");
            for (let i = 0; i < values.length; i++) push(result, values[i]);
            return result;
        }
        function hourCyclesOf(parsed) {
            const region = regionOf(parsed);
            if (region === "419") return "h12,h23";
            return localeData("hourCycles", parsed.language + "-" + region) || regionData("hourCycles", region);
        }
        function numberingSystemOf(base) {
            const max = parseTag(likelySubtags(base, true));
            const tag = max.language + "-" + max.script;
            return localeData("numberingSystems", tag + "-" + max.region) || localeData("numberingSystems", tag)
                || (likelySubtags(max.language, true) === tag + "-" + parseTag(likelySubtags(max.language, true)).region
                    && localeData("numberingSystems", max.language)) || "latn";
        }
        const keyword = (key) => (r) => r.parsed.keywords[key];
        defineType("Locale", 1, function Locale(tag, options) {
            requireNew(new.target, "Locale");
            const proto = protoFor(new.target, "Locale");
            if (typeof tag !== "string" && !isObj(tag)) throw typeError("The tag must be a string or an object");
            const other = recordOf(tag);
            tag = other !== undefined && other.service === "Locale" ? other.tag : toStr(tag);
            options = coerceOptions(options);
            const parsed = parseNewTag(canonicalTag(tag));
            const language = getSubtagOption(options, "language", /^([a-z]{2,3}|[a-z]{5,8})$/i);
            const script = getSubtagOption(options, "script", /^[a-z]{4}$/i);
            const region = getSubtagOption(options, "region", /^([a-z]{2}|\d{3})$/i);
            const variants = getSubtagOption(options, "variants", /^([a-z0-9]{5,8}|\d[a-z0-9]{3})(-([a-z0-9]{5,8}|\d[a-z0-9]{3}))*$/i);
            let base = language || parsed.language;
            if (script || parsed.script) base += "-" + (script || parsed.script);
            if (region || parsed.region) base += "-" + (region || parsed.region);
            if (variants || parsed.variants) base += "-" + (variants || parsed.variants);
            const canonicalBase = localeTag(base);
            if (canonicalBase === undefined) throw rangeError("Invalid language tag: " + base);
            const { keywords } = parsed;
            const set = (key, value) => {
                if (value !== undefined) keywords[key] = lower(value);
            };
            const calendar = getTypeOption(options, "calendar");
            const collation = getTypeOption(options, "collation");
            let firstDay = getOption(options, "firstDayOfWeek", ANY, undefined);
            if (firstDay !== undefined) {
                if (matches(/^[0-7]$/, firstDay)) firstDay = WEEKDAYS[+firstDay];
                if (!matches(TYPE, firstDay)) throw rangeError("Invalid value for the option 'firstDayOfWeek': " + firstDay);
            }
            const hourCycle = getOption(options, "hourCycle", HOUR_CYCLE, undefined);
            const caseFirst = getOption(options, "caseFirst", CASE_FIRST, undefined);
            const numeric = getBooleanOption(options, "numeric", undefined);
            const numberingSystem = getTypeOption(options, "numberingSystem");
            set("ca", calendar);
            set("co", collation);
            set("fw", firstDay);
            set("hc", hourCycle);
            set("kf", caseFirst);
            if (numeric !== undefined) set("kn", numeric ? "" : "false");
            set("nu", numberingSystem);
            return makeRecord(proto, localeFromTag(buildTag(canonicalBase, parsed)));
        }, {}, {
            maximize() {
                return makeLocale(likelySubtags(slots(this, "Locale").tag, true));
            },
            minimize() {
                return makeLocale(likelySubtags(slots(this, "Locale").tag, false));
            },
            toString() {
                return slots(this, "Locale").tag;
            },
            getCalendars() {
                const { parsed } = slots(this, "Locale");
                return listOf(parsed.keywords.ca, regionData("calendars", regionOf(parsed)));
            },
            getCollations() {
                const { parsed } = slots(this, "Locale");
                return listOf(parsed.keywords.co, localeData("collations", parsed.language) || "emoji,eor");
            },
            getHourCycles() {
                const { parsed } = slots(this, "Locale");
                return listOf(parsed.keywords.hc, hourCyclesOf(parsed));
            },
            getNumberingSystems() {
                const { parsed } = slots(this, "Locale");
                return listOf(parsed.keywords.nu, numberingSystemOf(parsed.base));
            },
            getTimeZones() {
                const { region } = slots(this, "Locale").parsed;
                if (region === undefined) return undefined;
                const zones = localeData("zones", region);
                return zones === undefined ? [] : listOf(undefined, zones);
            },
            getTextInfo() {
                const { script } = parseTag(likelySubtags(slots(this, "Locale").parsed.base, true));
                return { direction: script === undefined ? undefined : localeData("direction", script) || "ltr" };
            },
            getWeekInfo() {
                const { parsed } = slots(this, "Locale");
                const week = regionData("week", regionOf(parsed));
                const weekend = [];
                for (let i = 1; i < week.length; i++) push(weekend, +week[i]);
                const { fw } = parsed.keywords;
                return { firstDay: (fw !== undefined && WEEKDAY_NUMBERS[fw]) || +week[0], weekend };
            },
        }, {
            baseName: (r) => r.parsed.base,
            calendar: keyword("ca"),
            caseFirst: keyword("kf"),
            collation: keyword("co"),
            firstDayOfWeek: keyword("fw"),
            hourCycle: keyword("hc"),
            language: (r) => r.parsed.language,
            numberingSystem: keyword("nu"),
            numeric: (r) => r.parsed.keywords.kn === "" || r.parsed.keywords.kn === "true",
            region: (r) => r.parsed.region,
            script: (r) => r.parsed.script,
            variants: (r) => r.parsed.variants,
        });

        // --- Data and the choice of a locale ---

        // The parsed sections have no prototypes that a program could change
        function withoutPrototypes(value) {
            if (!isObj(value)) return value;
            const keys = objectKeys(value);
            for (let i = 0; i < keys.length; i++) withoutPrototypes(value[keys[i]]);
            return setPrototypeOf(value, null);
        }
        const loaded = { __proto__: null };
        function section(name) {
            return loaded[name] || (loaded[name] = withoutPrototypes(jsonParse(intlData(name))));
        }
        const common = section("common");
        const DATA_LOCALES = { __proto__: null };
        const AVAILABLE = { __proto__: null };
        for (let i = 0; i < common.locales.length; i++) DATA_LOCALES[common.locales[i]] = true;
        for (let i = 0; i < common.available.length; i++) AVAILABLE[common.available[i]] = true;
        const DEFAULT_LOCALE = "en-US";
        // The locale whose data an available locale uses
        const dataLocales = { __proto__: null };
        const dataLocale = (locale) => dataLocales[locale] || (dataLocales[locale] = findDataLocale(locale));
        function findDataLocale(locale) {
            if (DATA_LOCALES[locale]) return locale;
            const max = parseTag(likelySubtags(locale, true));
            const { language, region } = max;
            if (language === "zh") return max.script === "Hant" ? "zh-Hant" : "zh";
            if (language === "es") return matches(/^(ES|EA|IC|GQ|PH)$/, region) ? "es" : "es-419";
            if (language === "pt") return region === "BR" ? "pt" : "pt-PT";
            if (language === "en") return matches(/^(US|AS|GU|MH|MP|PH|PR|UM|VI|BI|CA)$/, region) ? "en" : "en-GB";
            return language;
        }
        const dataOf = (locale, kind) => section(dataLocale(locale) + "/" + kind);
        function bestAvailable(base) {
            let candidate = base;
            while (true) {
                if (AVAILABLE[candidate]) return candidate;
                let at = candidate.length - 1;
                while (at >= 0 && candidate[at] !== "-") at--;
                if (at < 0) return undefined;
                candidate = slice(candidate, 0, at);
            }
        }
        const MATCHER = { __proto__: null, lookup: true, "best fit": true };
        // `keys` are those of the extension that the service uses, and `options` the values that options gave.
        // `supports(key, value, locale)` tells whether a value can be used. The result has the values.
        function resolveLocale(requested, keys, options, supports) {
            let found;
            let keywords;
            for (let i = 0; i < requested.length && found === undefined; i++) {
                const parsed = parseTag(requested[i]);
                found = bestAvailable(parsed.base);
                if (found !== undefined) keywords = parsed.keywords;
            }
            if (found === undefined) found = DEFAULT_LOCALE;
            const result = { __proto__: null, locale: found, base: found };
            let extension = "";
            for (let i = 0; i < keys.length; i++) {
                const key = keys[i];
                let value;
                let shown = "";
                if (keywords !== undefined && keywords[key] !== undefined) {
                    const wanted = keywords[key];
                    if (supports(key, wanted === "" ? "true" : wanted, found)) {
                        value = wanted === "" ? "true" : wanted;
                        shown = "-" + key + (wanted === "" ? "" : "-" + wanted);
                    }
                }
                if (options[key] === null) {
                    // Another option decides
                    value = undefined;
                    shown = "";
                } else if (options[key] !== undefined) {
                    const text = canonicalType(key, options[key]);
                    if (text !== value && supports(key, text, found)) {
                        value = text;
                        shown = "";
                    }
                }
                result[key] = value;
                extension += shown;
            }
            if (extension !== "") result.locale = found + "-u" + extension;
            return result;
        }
        function canonicalType(key, value) {
            const tag = localeTag("und-u-" + key + "-" + value);
            if (tag === undefined) return value;
            const canonical = parseTag(tag).keywords[key];
            return canonical === "" ? "true" : canonical;
        }
        const getMatcher = (options) => getOption(options, "localeMatcher", MATCHER, "best fit");
        function supportedLocalesOf(locales) {
            const requested = canonicalizeLocaleList(locales);
            const options = arguments.length > 1 && arguments[1] !== undefined ? toObj(arguments[1]) : undefined;
            if (options !== undefined) getMatcher(options);
            const result = [];
            for (let i = 0; i < requested.length; i++) {
                if (bestAvailable(parseTag(requested[i]).base) !== undefined) push(result, requested[i]);
            }
            return result;
        }
        const SERVICE_STATICS = {
            supportedLocalesOf(locales) {
                return supportedLocalesOf(locales, arguments.length > 1 ? arguments[1] : undefined);
            },
        };
        const isNumberingSystem = (value) => common.digits[value] !== undefined;
        const defaultNumberingSystem = (locale) => DATA_LOCALES[locale] ? dataOf(locale, "number").digits : numberingSystemOf(locale);

        // --- Exact decimal numbers ---

        // `kind` 0 is finite, 1 infinite and 2 NaN. The value of the digits is `0.digits * 10 ** exponent`, without zeros
        // at the start or end, so that zero has no digits.
        function decimal(negative, digits, exponent) {
            let start = 0;
            let end = digits.length;
            while (start < end && digits[start] === "0") start++;
            while (end > start && digits[end - 1] === "0") end--;
            if (start === end) return { __proto__: null, kind: 0, negative, digits: "", exponent: 1 };
            return { __proto__: null, kind: 0, negative, digits: slice(digits, start, end), exponent: exponent - start };
        }
        const special = (kind, negative) => ({ __proto__: null, kind, negative, digits: "", exponent: 1 });
        function decimalFromText(text) {
            const negative = text[0] === "-";
            if (negative || text[0] === "+") text = slice(text, 1);
            let exponent = 0;
            const e = indexOf(lower(text), "e");
            if (e >= 0) {
                exponent = +slice(text, e + 1);
                text = slice(text, 0, e);
            }
            const dot = indexOf(text, ".");
            if (dot < 0) return decimal(negative, text, exponent + text.length);
            return decimal(negative, slice(text, 0, dot) + slice(text, dot + 1), exponent + dot);
        }
        function decimalFromNumber(n) {
            if (n !== n) return special(2, false);
            if (n === Infinity || n === -Infinity) return special(1, n < 0);
            if (n === 0) return decimal(1 / n < 0, "", 0);
            return decimalFromText(`${n}`);
        }
        // ToIntlMathematicalValue
        function toDecimal(value) {
            const primitive = toPrim(value, "number");
            if (typeof primitive === "bigint") return decimalFromText(`${primitive}`);
            if (typeof primitive === "string") {
                const text = rApply(strTrim, primitive, []);
                const n = +text;
                if (n === n && n !== Infinity && n !== -Infinity && matches(/^[+-]?(\d+\.?\d*|\.\d+)(e[+-]?\d+)?$/i, text)) {
                    return decimalFromText(text);
                }
                return decimalFromNumber(n);
            }
            return decimalFromNumber(+primitive);
        }
        const shifted = (x, power) => x.digits === "" ? x : { __proto__: null, kind: x.kind, negative: x.negative, digits: x.digits, exponent: x.exponent + power };

        const ROUNDING = {
            __proto__: null, ceil: true, floor: true, expand: true, trunc: true, halfCeil: true, halfFloor: true, halfExpand: true,
            halfTrunc: true, halfEven: true,
        };
        // Whether the magnitude goes up. `half` compares the rest with a half: -1, 0 or 1.
        function roundsUp(mode, negative, half, odd) {
            if (mode === "ceil") return !negative;
            if (mode === "floor") return negative;
            if (mode === "expand") return true;
            if (mode === "trunc") return false;
            if (half !== 0) return half > 0;
            if (mode === "halfCeil") return !negative;
            if (mode === "halfFloor") return negative;
            if (mode === "halfExpand") return true;
            if (mode === "halfTrunc") return false;
            return odd;
        }
        // The digits of the magnitude in units of `10 ** -places`, rounded to a multiple of `increment`
        function roundDigits(x, places, increment, mode) {
            const count = x.exponent + places;
            const { digits } = x;
            let whole;
            if (count <= 0 || digits === "") whole = "0";
            else if (count >= digits.length) whole = digits + repeat("0", count - digits.length);
            else whole = slice(digits, 0, count);
            const exact = digits === "" || count >= digits.length;
            if (exact && increment === 1) return whole;
            // Compares the part that is cut off with a half
            let rest = -1;
            if (!exact && count >= 0) {
                const first = digits[count];
                rest = first > "5" || (first === "5" && digits.length > count + 1) ? 1 : first === "5" ? 0 : -1;
            }
            if (increment === 1) {
                const odd = +whole[whole.length - 1] % 2 === 1;
                return roundsUp(mode, x.negative, rest, odd) ? `${BigIntCtor(whole) + 1n}` : whole;
            }
            const n = BigIntCtor(whole);
            const step = BigIntCtor(increment);
            const over = n % step;
            if (over === 0n && exact) return whole;
            const twice = over * 2n;
            let half;
            if (increment % 2 === 1) half = twice > step ? 1 : twice + 1n < step ? -1 : rest;
            else half = twice > step ? 1 : twice < step ? -1 : exact ? 0 : 1;
            const lowerMultiple = n - over;
            const up = roundsUp(mode, x.negative, half, lowerMultiple / step % 2n === 1n);
            return `${up ? lowerMultiple + step : lowerMultiple}`;
        }

        // --- Options for digits ---

        function numberInRange(value, min, max, name) {
            value = +value;
            if (!(value >= min && value <= max)) throw rangeError("The option '" + name + "' is out of range");
            return mathFloor(value);
        }
        function getNumberOption(options, name, min, max, fallback) {
            const value = options[name];
            return value === undefined ? fallback : numberInRange(value, min, max, name);
        }
        const defaultNumber = (value, min, max, fallback, name) => value === undefined ? fallback : numberInRange(value, min, max, name);
        const INCREMENTS = {
            __proto__: null, 1: true, 2: true, 5: true, 10: true, 20: true, 25: true, 50: true, 100: true, 200: true, 250: true, 500: true,
            1000: true, 2000: true, 2500: true, 5000: true,
        };
        const PRIORITY = { __proto__: null, auto: true, morePrecision: true, lessPrecision: true };
        const TRAILING = { __proto__: null, auto: true, stripIfInteger: true };
        const FRACTION = "fraction", SIGNIFICANT = "significant", MORE = "morePrecision", LESS = "lessPrecision";
        function setDigitOptions(r, options, minDefault, maxDefault, notation) {
            const minInteger = getNumberOption(options, "minimumIntegerDigits", 1, 21, 1);
            let minFraction = options.minimumFractionDigits;
            let maxFraction = options.maximumFractionDigits;
            const minSignificant = options.minimumSignificantDigits;
            const maxSignificant = options.maximumSignificantDigits;
            r.minInteger = minInteger;
            const increment = getNumberOption(options, "roundingIncrement", 1, 5000, 1);
            if (!INCREMENTS[increment]) throw rangeError("Invalid value for the option 'roundingIncrement': " + increment);
            const mode = getOption(options, "roundingMode", ROUNDING, "halfExpand");
            const priority = getOption(options, "roundingPriority", PRIORITY, "auto");
            const trailing = getOption(options, "trailingZeroDisplay", TRAILING, "auto");
            if (increment !== 1) maxDefault = minDefault;
            r.increment = increment;
            r.mode = mode;
            r.trailing = trailing;
            const hasSignificant = minSignificant !== undefined || maxSignificant !== undefined;
            const hasFraction = minFraction !== undefined || maxFraction !== undefined;
            let needSignificant = true;
            let needFraction = true;
            if (priority === "auto") {
                needSignificant = hasSignificant;
                if (needSignificant || (!hasFraction && notation === "compact")) needFraction = false;
            }
            if (needSignificant) {
                r.minSignificant = 1;
                r.maxSignificant = 21;
                if (hasSignificant) {
                    r.minSignificant = defaultNumber(minSignificant, 1, 21, 1, "minimumSignificantDigits");
                    r.maxSignificant = defaultNumber(maxSignificant, r.minSignificant, 21, 21, "maximumSignificantDigits");
                }
            }
            if (needFraction) {
                if (hasFraction) {
                    minFraction = defaultNumber(minFraction, 0, 100, undefined, "minimumFractionDigits");
                    maxFraction = defaultNumber(maxFraction, 0, 100, undefined, "maximumFractionDigits");
                    if (minFraction === undefined) minFraction = mathMin(minDefault, maxFraction);
                    else if (maxFraction === undefined) maxFraction = mathMax(maxDefault, minFraction);
                    else if (minFraction > maxFraction) throw rangeError("The option 'maximumFractionDigits' is out of range");
                    r.minFraction = minFraction;
                    r.maxFraction = maxFraction;
                } else {
                    r.minFraction = minDefault;
                    r.maxFraction = maxDefault;
                }
            }
            r.priority = "auto";
            if (!needSignificant && !needFraction) {
                r.minFraction = 0;
                r.maxFraction = 0;
                r.minSignificant = 1;
                r.maxSignificant = 2;
                r.rounding = r.priority = MORE;
            } else if (priority !== "auto") {
                r.rounding = r.priority = priority;
            } else {
                r.rounding = hasSignificant ? SIGNIFICANT : FRACTION;
            }
            if (increment !== 1) {
                if (r.rounding !== FRACTION) throw typeError("The option 'roundingIncrement' needs fraction digits");
                if (r.maxFraction !== r.minFraction) throw rangeError("The option 'roundingIncrement' needs a fixed number of fraction digits");
            }
        }
        // FormatNumericToString: `{ integer, fraction, zero, magnitude }`, where the magnitude is the exponent of the first digit
        function formatDigits(r, x) {
            let digits;
            let places;
            let least = 0;
            const significant = () => {
                places = r.maxSignificant - x.exponent;
                digits = roundDigits(x, places, 1, r.mode);
                if (x.digits === "") digits = repeat("0", r.maxSignificant);
                // Rounding can add a digit
                if (digits.length > r.maxSignificant) {
                    digits = slice(digits, 0, -1);
                    places--;
                }
                least = r.minSignificant;
            };
            const fixed = () => {
                places = r.maxFraction;
                digits = roundDigits(x, places, r.increment, r.mode);
                least = -1;
            };
            if (r.rounding === SIGNIFICANT) significant();
            else if (r.rounding === FRACTION) fixed();
            else {
                significant();
                // Compare the places that both round to
                if ((r.maxFraction > places) === (r.rounding === MORE)) fixed();
            }
            let integer;
            let fraction = "";
            if (places <= 0) {
                integer = digits === "0" ? digits : digits + repeat("0", -places);
            } else {
                if (digits.length <= places) digits = repeat("0", places + 1 - digits.length) + digits;
                integer = slice(digits, 0, digits.length - places);
                fraction = slice(digits, digits.length - places);
            }
            // Significant digits start at the first that is not zero, or at the first of zero itself
            let known;
            if (least < 0) {
                known = fraction.length - r.minFraction;
            } else {
                known = r.maxSignificant - least;
            }
            let end = fraction.length;
            while (known > 0 && end > 0 && fraction[end - 1] === "0") {
                end--;
                known--;
            }
            fraction = slice(fraction, 0, end);
            const all = integer + fraction;
            let first = 0;
            while (first < all.length && all[first] === "0") first++;
            const zero = first === all.length;
            let start = 0;
            while (start < integer.length - 1 && integer[start] === "0") start++;
            integer = slice(integer, start);
            const magnitude = zero ? 0 : integer !== "0" ? integer.length - 1 : -(first - (all.length - fraction.length)) - 1;
            if (r.trailing === "stripIfInteger" && matches(/^0*$/, fraction)) fraction = "";
            if (integer.length < r.minInteger) integer = repeat("0", r.minInteger - integer.length) + integer;
            return { __proto__: null, integer, fraction, zero, magnitude };
        }

        // --- Plural rules ---

        // The rules get: the absolute value `n` if it is an integer or else -1, its integer digits `i`, the number of
        // fraction digits `v`, those digits as a number `f`, and without the zeros at the end `t`, and the exponent `c` of
        // compact numbers.
        const oneInteger = (n, i, v) => i === 1 && v === 0 ? "one" : "other";
        const oneExactly = (n) => n === 1 ? "one" : "other";
        const million = (i, v, c) => (c === 0 && i !== 0 && i % 1000000 === 0 && v === 0) || c > 5;
        const oneOrMillion = (n, i, v, f, t, c) => million(i, v, c) ? "many" : i === 1 && v === 0 ? "one" : "other";
        const zeroOrOne = (n, i) => i === 0 || n === 1 ? "one" : "other";
        const between = (x, from, to) => x >= from && x <= to;
        const czech = (n, i, v) => v !== 0 ? "many" : i === 1 ? "one" : between(i, 2, 4) ? "few" : "other";
        const croatian = (n, i, v, f) => {
            const last = (x) => x % 10 === 1 && x % 100 !== 11 ? "one" : between(x % 10, 2, 4) && !between(x % 100, 12, 14) ? "few" : "other";
            const result = v === 0 ? last(i) : "other";
            return result === "other" ? last(f) : result;
        };
        const russian = (n, i, v) => {
            if (v !== 0) return "other";
            if (i % 10 === 1 && i % 100 !== 11) return "one";
            return between(i % 10, 2, 4) && !between(i % 100, 12, 14) ? "few" : "many";
        };
        const other = () => "other";
        const CARDINAL = {
            __proto__: null, en: oneInteger, de: oneInteger, nl: oneInteger, sv: oneInteger, et: oneInteger, fi: oneInteger, ur: oneInteger,
            it: oneOrMillion, ca: oneOrMillion,
            es: (n, i, v, f, t, c) => million(i, v, c) ? "many" : n === 1 ? "one" : "other",
            pt: (n, i, v, f, t, c) => million(i, v, c) ? "many" : i === 0 || i === 1 ? "one" : "other",
            "pt-PT": oneOrMillion,
            fr: (n, i, v, f, t, c) => million(i, v, c) ? "many" : i === 0 || i === 1 ? "one" : "other",
            da: (n, i, v, f, t) => n === 1 || (t !== 0 && (i === 0 || i === 1)) ? "one" : "other",
            nb: oneExactly, bg: oneExactly, hu: oneExactly, el: oneExactly, tr: oneExactly, az: oneExactly, ta: oneExactly, te: oneExactly,
            pl: (n, i, v) => {
                if (v !== 0) return "other";
                if (i === 1) return "one";
                return between(i % 10, 2, 4) && !between(i % 100, 12, 14) ? "few" : "many";
            },
            cs: czech, sk: czech,
            ro: (n, i, v) => i === 1 && v === 0 ? "one" : v !== 0 || n === 0 || between(n % 100, 1, 19) ? "few" : "other",
            hr: croatian, sr: croatian, uk: russian, ru: russian,
            lt: (n, i, v, f) => {
                if (f !== 0) return "many";
                if (between(n % 100, 11, 19)) return "other";
                return n % 10 === 1 ? "one" : between(n % 10, 2, 9) ? "few" : "other";
            },
            lv: (n, i, v, f) => {
                if ((n >= 0 && (n % 10 === 0 || between(n % 100, 11, 19))) || (v === 2 && between(f % 100, 11, 19))) return "zero";
                if (n >= 0 && n % 10 === 1) return "one";
                return v !== 0 && f % 10 === 1 && (v !== 2 || f % 100 !== 11) ? "one" : "other";
            },
            sl: (n, i, v) => {
                if (v !== 0) return "few";
                return i % 100 === 1 ? "one" : i % 100 === 2 ? "two" : between(i % 100, 3, 4) ? "few" : "other";
            },
            he: (n, i, v) => (i === 1 && v === 0) || (i === 0 && v !== 0) ? "one" : i === 2 && v === 0 ? "two" : "other",
            ar: (n) => {
                if (n < 0) return "other";
                if (n < 3) return n === 0 ? "zero" : n === 1 ? "one" : "two";
                return between(n % 100, 3, 10) ? "few" : n % 100 > 10 ? "many" : "other";
            },
            fa: zeroOrOne, hi: zeroOrOne, bn: zeroOrOne, kn: zeroOrOne,
            th: other, vi: other, id: other, ms: other, ko: other, ja: other, zh: other,
        };
        const ORDINAL = {
            __proto__: null,
            en: (n) => {
                const last = between(n % 100, 11, 13) ? 0 : n % 10;
                return last === 1 ? "one" : last === 2 ? "two" : last === 3 ? "few" : "other";
            },
            fr: oneExactly, ro: oneExactly, vi: oneExactly, ms: oneExactly,
            it: (n) => n === 11 || n === 8 || n === 80 || n === 800 ? "many" : "other",
            ca: (n) => n === 1 || n === 3 ? "one" : n === 2 ? "two" : n === 4 ? "few" : "other",
            sv: (n) => (n % 10 === 1 || n % 10 === 2) && !between(n % 100, 11, 12) ? "one" : "other",
            hu: (n) => n === 1 || n === 5 ? "one" : "other",
            uk: (n) => n % 10 === 3 && n % 100 !== 13 ? "few" : "other",
            az: (n, i) => {
                const last = i % 10;
                const tens = i % 100;
                if (last === 1 || last === 2 || last === 5 || last === 7 || last === 8 || tens === 20 || tens === 50 || tens === 70 || tens === 80) return "one";
                if (last === 3 || last === 4 || (tens === 0 && i % 1000 !== 0)) return "few";
                return i === 0 || last === 6 || tens === 40 || tens === 60 || tens === 90 ? "many" : "other";
            },
            hi: (n) => n === 1 ? "one" : n === 2 || n === 3 ? "two" : n === 4 ? "few" : n === 6 ? "many" : "other",
            bn: (n) => n === 1 || n === 5 || between(n, 7, 10) ? "one" : n === 2 || n === 3 ? "two" : n === 4 ? "few" : n === 6 ? "many" : "other",
        };
        function pluralRule(locale, ordinal) {
            const { language } = parseTag(locale);
            if (ordinal) return ORDINAL[language] || other;
            return dataLocale(locale) === "pt-PT" ? CARDINAL["pt-PT"] : CARDINAL[language] || other;
        }
        // The category of digits from `formatDigits`
        function pluralOf(rule, digits, exponent) {
            const { integer, fraction } = digits;
            let end = fraction.length;
            while (end > 0 && fraction[end - 1] === "0") end--;
            // The rules only look at the last digits, and at whether the number is small
            const i = integer.length > 15 ? 1000000000 + +slice(integer, -9) : +integer;
            const f = +slice(fraction, -9);
            return rule(end === 0 ? i : -1, i, fraction.length, f, +slice(fraction, 0, end), exponent);
        }

        // --- Formatting of numbers ---

        const NUMBER = "\uE000", CURRENCY = "\uE001", UNIT = "\uE002", SIGN = "\uE003";
        const DECIMAL = 0, GROUP = 1, MINUS = 2, PLUS = 3, PERCENT = 4, EXPONENT = 5, NAN = 6, INFINITY = 7, RANGE = 8, APPROXIMATELY = 9;
        // The layers of text around a number, from the outside
        const OUTER = 0, MIDDLE = 1, INNER = 2;
        const part = (type, value) => ({ __proto__: null, type, value, layer: undefined, source: undefined });
        function symbolsOf(r) {
            const { symbols } = dataOf(r.base, "number");
            return symbols[r.numberingSystem] || common.symbols[r.numberingSystem] || symbols.latn;
        }
        function localDigits(numberingSystem, text) {
            if (numberingSystem === "latn") return text;
            const digits = common.digits[numberingSystem];
            const size = digits.length / 10;
            let result = "";
            for (let i = 0; i < text.length; i++) {
                const at = (9 - +text[i]) * size;
                result += slice(digits, at, at + size);
            }
            return result;
        }
        // Splits a pattern at its placeholders
        function addPattern(list, count, pattern, insert) {
            let literal = "";
            const flush = () => {
                if (literal !== "") list[count++] = part("literal", literal);
                literal = "";
            };
            for (let i = 0; i < pattern.length; i++) {
                const c = pattern[i];
                if (c === NUMBER || c === CURRENCY || c === SIGN || c === "%") {
                    flush();
                    count = insert(c, count);
                } else if (c === UNIT) {
                    flush();
                    let text = "";
                    while (pattern[++i] !== UNIT) text += pattern[i];
                    count = insert(UNIT, count, text);
                } else {
                    literal += c;
                }
            }
            flush();
            return count;
        }
        const forCategory = (values, category) => isObj(values) ? values[category] || values.other : values;
        // The patterns for the sign, percent and currency depend on the digits in Arabic
        function patternsOf(r) {
            const { patterns } = dataOf(r.base, "number");
            return patterns[r.numberingSystem] || patterns.latn;
        }
        function unitPattern(r, category) {
            const entry = dataOf(r.base, "number").units[r.unitDisplay === "long" ? 0 : r.unitDisplay === "short" ? 1 : 2];
            const single = entry[0], per = entry[1], specials = entry[2];
            const { unit } = r;
            if (single[unit] !== undefined) return forCategory(single[unit], category);
            if (specials[unit] !== undefined) return forCategory(specials[unit], category);
            const at = indexOf(unit, "-per-");
            const first = slice(unit, 0, at);
            const outer = per[slice(unit, at + 5)];
            const place = indexOf(outer, NUMBER);
            let inner = forCategory(single[first], category);
            if (first === "percent") inner = NUMBER + UNIT + "%" + UNIT;
            // The text around it is part of the unit
            const before = slice(outer, 0, place);
            const after = slice(outer, place + 1);
            const attach = (space, text, atStart) => atStart ? UNIT + text + UNIT + space : space + UNIT + text + UNIT;
            if (before !== "") {
                const text = rApply(strTrim, before, []);
                inner = inner[0] === UNIT ? UNIT + before + slice(inner, 1) : attach(slice(before, text.length), text, true) + inner;
            }
            if (after !== "") {
                const text = rApply(strTrim, after, []);
                inner = inner[inner.length - 1] === UNIT ? slice(inner, 0, -1) + after + UNIT
                    : inner + attach(slice(after, 0, after.length - text.length), text, false);
            }
            return inner;
        }
        // The patterns `[without sign, minus, plus]`
        function signedPatterns(r, category, finite) {
            const data = patternsOf(r);
            if (r.style === "percent") return data.percent;
            if (r.style === "currency" && r.currencyDisplay !== "name") {
                const pair = data.currency[r.currencySign === "accounting" ? 1 : 0];
                const forSymbol = pair[0], forLetters = pair[1];
                const symbol = currencyText(r, category);
                // Letters next to the number get a space
                if (!finite) return forSymbol;
                const first = indexOf(forSymbol[0], CURRENCY) < indexOf(forSymbol[0], NUMBER);
                return matches(first ? /[\p{S}\p{Z}]$/u : /^[\p{S}\p{Z}]/u, symbol) ? forSymbol : forLetters;
            }
            return data.decimal;
        }
        function currencyText(r, category) {
            const { currency, currencyDisplay } = r;
            const entry = currencyDisplay === "code" ? undefined : dataOf(r.base, "currency")[currency];
            if (entry === undefined) return currency;
            if (currencyDisplay === "name") return forCategory(entry[2], category);
            return entry[currencyDisplay === "narrowSymbol" ? 1 : 0] || currency;
        }
        function compactEntry(r, magnitude) {
            if (magnitude < 3) return undefined;
            const entry = dataOf(r.base, "number").compact[r.compactDisplay === "long" ? 1 : 0][mathMin(magnitude, 14) - 3];
            return entry[1] === NUMBER ? undefined : entry;
        }
        function exponentFor(r, magnitude) {
            if (r.notation === "scientific") return magnitude;
            if (r.notation === "engineering") return mathFloor(magnitude / 3) * 3;
            const entry = compactEntry(r, magnitude);
            return entry === undefined ? 0 : mathMin(magnitude, 14) - entry[0] + 1;
        }
        // The rounded digits of a number with the exponent of its notation
        function roundNumber(r, x) {
            if (r.style === "percent") x = shifted(x, 2);
            let exponent = 0;
            let digits;
            if (r.notation === "standard" || x.digits === "") {
                digits = formatDigits(r, x);
            } else {
                exponent = exponentFor(r, x.exponent - 1);
                digits = formatDigits(r, shifted(x, -exponent));
                if (!digits.zero && digits.magnitude !== x.exponent - 1 - exponent) {
                    exponent = exponentFor(r, x.exponent);
                    digits = formatDigits(r, shifted(x, -exponent));
                }
            }
            digits.exponent = exponent;
            return digits;
        }
        // Appends the parts of a grouped integer
        function addInteger(r, symbols, list, count, integer) {
            const { groups } = dataOf(r.base, "number");
            const sizes = groups[r.style === "percent" ? 1 : r.style !== "currency" || r.currencyDisplay === "name" ? 0 : r.currencySign === "accounting" ? 3 : 2];
            const minimum = r.useGrouping === "min2" ? 2 : r.useGrouping === "always" ? 1 : sizes[2];
            const add = (from, to) => {
                list[count++] = part("integer", localDigits(r.numberingSystem, slice(integer, from, to)));
            };
            if (r.useGrouping === false || integer.length < sizes[0] + minimum) {
                add(0, integer.length);
                return count;
            }
            const head = (integer.length - sizes[0]) % sizes[1] || sizes[1];
            for (let from = 0, to = head; from < integer.length;) {
                if (from > 0) list[count++] = part("group", symbols[GROUP]);
                add(from, to);
                from = to;
                to = integer.length - to === sizes[0] ? integer.length : to + sizes[1];
            }
            return count;
        }
        // The list of parts of a number. `approximate` adds the sign for "about".
        function numberParts(r, x, approximate) {
            const symbols = symbolsOf(r);
            const list = { __proto__: null, length: 0, start: 0, end: 0 };
            const digits = x.kind === 0 ? roundNumber(r, x) : undefined;
            const zero = x.kind === 0 ? digits.zero : x.kind === 2;
            const { signDisplay } = r;
            let sign = 0;
            if (signDisplay === "always") sign = x.negative ? 1 : 2;
            else if (signDisplay === "exceptZero") sign = zero ? 0 : x.negative ? 1 : 2;
            else if (signDisplay === "negative") sign = x.negative && !zero ? 1 : 0;
            else if (signDisplay === "auto") sign = x.negative ? 1 : 0;
            const exponent = digits === undefined ? 0 : digits.exponent;
            const compact = r.notation === "compact" && exponent !== 0;
            const category = digits === undefined ? "other" : pluralOf(r.rule, digits, compact ? exponent : 0);
            // A unit is around the sign and currency, and those are around the text of the compact notation
            const middle = signedPatterns(r, category, x.kind === 0)[approximate && sign === 0 ? 2 : sign];
            const inner = compact ? forCategory(compactEntry(r, exponent + mathMax(digits.magnitude, 0))[1], category) : NUMBER;
            const outer = r.style === "unit" ? unitPattern(r, category)
                : r.style === "currency" && r.currencyDisplay === "name" ? forCategory(dataOf(r.base, "number").currencyName, category) : NUMBER;
            const insert = (c, count, text) => {
                if (c === SIGN) {
                    if (approximate) list[count++] = part("approximatelySign", symbols[APPROXIMATELY]);
                    if (sign === 1) list[count++] = part("minusSign", symbols[MINUS]);
                    if (sign === 2) list[count++] = part("plusSign", symbols[PLUS]);
                } else if (c === "%") {
                    list[count++] = part("percentSign", symbols[PERCENT]);
                } else if (c === CURRENCY) {
                    list[count++] = part("currency", currencyText(r, category));
                } else if (c === UNIT) {
                    list[count++] = part(layer === INNER ? "compact" : "unit", text);
                } else if (x.kind === 2) {
                    list[count++] = part("nan", symbols[NAN]);
                } else if (x.kind === 1) {
                    list[count++] = part("infinity", symbols[INFINITY]);
                } else {
                    count = addInteger(r, symbols, list, count, digits.integer);
                    if (digits.fraction !== "") {
                        list[count++] = part("decimal", symbols[DECIMAL]);
                        list[count++] = part("fraction", localDigits(r.numberingSystem, digits.fraction));
                    }
                    if (r.notation === "scientific" || r.notation === "engineering") {
                        list[count++] = part("exponentSeparator", symbols[EXPONENT]);
                        if (exponent < 0) list[count++] = part("exponentMinusSign", symbols[MINUS]);
                        list[count++] = part("exponentInteger", localDigits(r.numberingSystem, `${exponent < 0 ? -exponent : exponent}`));
                    }
                }
                return count;
            };
            // Adds the parts of a pattern before or after the number
            let layer = OUTER;
            const add = (pattern, atEnd) => {
                const at = indexOf(pattern, NUMBER);
                const from = list.length;
                list.length = addPattern(list, from, atEnd ? slice(pattern, at + 1) : slice(pattern, 0, at < 0 ? pattern.length : at), insert);
                for (let i = from; i < list.length; i++) list[i].layer = layer;
            };
            add(outer, false);
            layer = MIDDLE;
            add(middle, false);
            layer = INNER;
            add(inner, false);
            list.start = list.length;
            layer = OUTER;
            // Some words stand for the number too
            if (indexOf(inner, NUMBER) >= 0 && indexOf(outer, NUMBER) >= 0) list.length = insert(NUMBER, list.length);
            list.end = list.length;
            layer = INNER;
            if (indexOf(inner, NUMBER) >= 0) add(inner, true);
            layer = MIDDLE;
            add(middle, true);
            layer = OUTER;
            if (indexOf(outer, NUMBER) >= 0) add(outer, true);
            return list;
        }
        function joinParts(list) {
            let text = "";
            for (let i = 0; i < list.length; i++) text += list[i].value;
            return text;
        }
        // The parts for a program, with a property `name` for each if it is given
        function partsArray(list, name, value) {
            const result = [];
            for (let i = 0; i < list.length; i++) {
                const entry = { type: list[i].type, value: list[i].value };
                const extra = value === undefined ? list[i][name] : value;
                if (name !== undefined && extra !== undefined) createData(entry, name, extra);
                push(result, entry);
            }
            return result;
        }
        const formatNumber = (r, x) => joinParts(numberParts(r, x, false));
        // The text of a layer around a number, and its length
        function layerText(list, layer) {
            let text = "";
            let length = 0;
            for (let i = 0; i < list.length; i++) {
                if (i === list.start) text += NUMBER;
                if (list[i].layer !== layer) continue;
                text += list[i].type + ":" + list[i].value + ";";
                length += list[i].value.length;
            }
            return { __proto__: null, text, length };
        }
        function numberRangeParts(r, x, y) {
            if (x.kind === 2 || y.kind === 2) throw rangeError("A range can't have NaN");
            const start = numberParts(r, x, false);
            const end = numberParts(r, y, false);
            const result = { __proto__: null, length: 0 };
            const add = (list, from, to, source) => {
                for (let i = from; i < to; i++) {
                    list[i].source = source;
                    result[result.length++] = list[i];
                }
            };
            if (joinParts(start) === joinParts(end)) {
                const same = numberParts(r, x, true);
                add(same, 0, same.length, "shared");
                return result;
            }
            // Layers that are the same on both sides are only shown once
            let collapsed = -1;
            let around = 0;
            for (let layer = OUTER; layer <= INNER; layer++) {
                const a = layerText(start, layer);
                if (collapsed === layer - 1 && a.text === layerText(end, layer).text) collapsed = layer;
                if (layer !== OUTER) around += a.length;
            }
            const exponential = r.notation === "scientific" || r.notation === "engineering";
            if (around <= 1) collapsed = mathMin(collapsed, OUTER);
            let spaced = exponential && x.kind === 0;
            for (let i = 0; i < start.length; i++) {
                if (start[i].layer > collapsed) spaced = true;
            }
            const isShared = (entry) => entry.layer <= collapsed;
            const addShared = (list, from, to) => {
                for (let i = from; i < to; i++) {
                    if (isShared(list[i])) add(list, i, i + 1, "shared");
                }
            };
            const addOwn = (list, source) => {
                for (let i = 0; i < list.length; i++) {
                    if (!isShared(list[i])) add(list, i, i + 1, source);
                }
            };
            let separator = symbolsOf(r)[RANGE];
            if (spaced && separator[0] !== " ") separator = " " + separator + " ";
            addShared(start, 0, start.start);
            addOwn(start, "startRange");
            const literal = part("literal", separator);
            literal.source = "shared";
            result[result.length++] = literal;
            addOwn(end, "endRange");
            addShared(end, end.end, end.length);
            return result;
        }

        // --- Intl.NumberFormat ---

        const NUMBER_STYLE = { __proto__: null, decimal: true, percent: true, currency: true, unit: true };
        const CURRENCY_DISPLAY = { __proto__: null, code: true, symbol: true, narrowSymbol: true, name: true };
        const CURRENCY_SIGN = { __proto__: null, standard: true, accounting: true };
        const UNIT_DISPLAY = { __proto__: null, short: true, narrow: true, long: true };
        const NOTATION = { __proto__: null, standard: true, scientific: true, engineering: true, compact: true };
        const COMPACT_DISPLAY = { __proto__: null, short: true, long: true };
        const SIGN_DISPLAY = { __proto__: null, auto: true, never: true, always: true, exceptZero: true, negative: true };
        const GROUPING = { __proto__: null, min2: true, auto: true, always: true, true: true, false: true };
        const SIMPLE_UNITS = { __proto__: null };
        const unitList = split(localeData("values", "unit"), ",");
        for (let i = 0; i < unitList.length; i++) SIMPLE_UNITS[unitList[i]] = true;
        function isUnit(unit) {
            if (SIMPLE_UNITS[unit]) return true;
            const at = indexOf(unit, "-per-");
            return at > 0 && SIMPLE_UNITS[slice(unit, 0, at)] === true && SIMPLE_UNITS[slice(unit, at + 5)] === true;
        }
        const numberOptionSupport = (key, value) => isNumberingSystem(value);
        const NU = ["nu"];
        function setNumberFormat(r, locales, options) {
            const requested = canonicalizeLocaleList(locales);
            options = coerceOptions(options);
            getMatcher(options);
            const numberingSystem = getTypeOption(options, "numberingSystem");
            const resolved = resolveLocale(requested, NU, { __proto__: null, nu: numberingSystem }, numberOptionSupport);
            r.locale = resolved.locale;
            r.base = resolved.base;
            r.numberingSystem = resolved.nu || defaultNumberingSystem(resolved.base);
            const style = getOption(options, "style", NUMBER_STYLE, "decimal");
            r.style = style;
            const currency = getOption(options, "currency", ANY, undefined);
            if (currency === undefined) {
                if (style === "currency") throw typeError("The option 'currency' is required");
            } else if (!matches(/^[a-z]{3}$/i, currency)) {
                throw rangeError("Invalid value for the option 'currency': " + currency);
            }
            const currencyDisplay = getOption(options, "currencyDisplay", CURRENCY_DISPLAY, "symbol");
            const currencySign = getOption(options, "currencySign", CURRENCY_SIGN, "standard");
            const unit = getOption(options, "unit", ANY, undefined);
            if (unit === undefined) {
                if (style === "unit") throw typeError("The option 'unit' is required");
            } else if (!isUnit(unit)) {
                throw rangeError("Invalid value for the option 'unit': " + unit);
            }
            const unitDisplay = getOption(options, "unitDisplay", UNIT_DISPLAY, "short");
            if (style === "currency") {
                r.currency = upper(currency);
                r.currencyDisplay = currencyDisplay;
                r.currencySign = currencySign;
            }
            if (style === "unit") {
                r.unit = unit;
                r.unitDisplay = unitDisplay;
            }
            const notation = getOption(options, "notation", NOTATION, "standard");
            r.notation = notation;
            let minimum = 0;
            let maximum = style === "percent" ? 0 : 3;
            if (style === "currency" && notation === "standard") {
                const digits = common.currencyDigits[r.currency];
                minimum = maximum = digits === undefined ? 2 : digits;
            }
            setDigitOptions(r, options, minimum, maximum, notation);
            const compactDisplay = getOption(options, "compactDisplay", COMPACT_DISPLAY, "short");
            const defaultGrouping = notation === "compact" ? "min2" : "auto";
            if (notation === "compact") r.compactDisplay = compactDisplay;
            const grouping = options.useGrouping;
            if (grouping === undefined) r.useGrouping = defaultGrouping;
            else if (grouping === true) r.useGrouping = "always";
            else if (!grouping) r.useGrouping = false;
            else {
                const text = toStr(grouping);
                if (!GROUPING[text]) throw rangeError("Invalid value for the option 'useGrouping': " + text);
                r.useGrouping = text === "true" || text === "false" ? defaultGrouping : text;
            }
            r.signDisplay = getOption(options, "signDisplay", SIGN_DISPLAY, "auto");
            r.rule = pluralRule(r.base, false);
            return r;
        }
        function addDigitOptions(result, r) {
            result.minimumIntegerDigits = r.minInteger;
            if (r.minFraction !== undefined) {
                result.minimumFractionDigits = r.minFraction;
                result.maximumFractionDigits = r.maxFraction;
            }
            if (r.minSignificant !== undefined) {
                result.minimumSignificantDigits = r.minSignificant;
                result.maximumSignificantDigits = r.maxSignificant;
            }
        }
        // Results have own properties however Object.prototype changed
        function plainObject(record) {
            const result = {};
            const keys = objectKeys(record);
            for (let i = 0; i < keys.length; i++) {
                if (record[keys[i]] !== undefined) createData(result, keys[i], record[keys[i]]);
            }
            return result;
        }
        const legacySymbol = SymbolCtor("IntlLegacyConstructedSymbol");
        // Constructors that also work without `new`, on an object that inherits from their prototype
        function legacyObject(self, newTarget, ctor, object) {
            if (newTarget === undefined && rApply(hasInstance, ctor, [self])) {
                defineProperty(self, legacySymbol, { __proto__: null, value: object, writable: false, enumerable: false, configurable: false });
                return self;
            }
            return object;
        }
        const legacyConstructors = { __proto__: null, NumberFormat: undefined, DateTimeFormat: undefined };
        function legacySlots(value, kind) {
            const r = recordOf(value);
            if (r === undefined && isObj(value) && rApply(hasInstance, legacyConstructors[kind], [value])) return slots(value[legacySymbol], kind); // observable
            return slots(value, kind);
        }
        const NumberFormat = function NumberFormat(locales, options) {
            const target = new.target === undefined ? NumberFormat : new.target;
            const proto = protoFor(target, "NumberFormat");
            const r = setNumberFormat({ __proto__: null, service: "NumberFormat", bound: undefined }, locales, options);
            return legacyObject(this, new.target, NumberFormat, makeRecord(proto, r));
        };
        legacyConstructors.NumberFormat = NumberFormat;
        defineType("NumberFormat", 0, NumberFormat, SERVICE_STATICS, {
            formatToParts(value) {
                const r = slots(this, "NumberFormat");
                return partsArray(numberParts(r, toDecimal(value), false));
            },
            formatRange(start, end) {
                const r = slots(this, "NumberFormat");
                if (start === undefined || end === undefined) throw typeError("A range needs a start and an end");
                const x = toDecimal(start);
                return joinParts(numberRangeParts(r, x, toDecimal(end)));
            },
            formatRangeToParts(start, end) {
                const r = slots(this, "NumberFormat");
                if (start === undefined || end === undefined) throw typeError("A range needs a start and an end");
                const x = toDecimal(start);
                return partsArray(numberRangeParts(r, x, toDecimal(end)), "source");
            },
            resolvedOptions() {
                const r = legacySlots(this, "NumberFormat");
                const result = {
                    __proto__: null, locale: r.locale, numberingSystem: r.numberingSystem, style: r.style, currency: r.currency,
                    currencyDisplay: r.currencyDisplay, currencySign: r.currencySign, unit: r.unit, unitDisplay: r.unitDisplay,
                };
                addDigitOptions(result, r);
                result.useGrouping = r.useGrouping;
                result.notation = r.notation;
                result.compactDisplay = r.compactDisplay;
                result.signDisplay = r.signDisplay;
                result.roundingIncrement = r.increment;
                result.roundingMode = r.mode;
                result.roundingPriority = r.priority;
                result.trailingZeroDisplay = r.trailing;
                return plainObject(result);
            },
        }, {});
        defineAccessor(protos.NumberFormat, "format", {
            get() {
                const r = legacySlots(this, "NumberFormat");
                if (r.bound === undefined) r.bound = setMeta((value) => formatNumber(r, toDecimal(value)), "", 1, false);
                return r.bound;
            },
        }.get, undefined);
        shared.formatNumber = (value, locales, options) => formatNumber(setNumberFormat({ __proto__: null }, locales, options), decimalFromText(value));
        shared.formatPlainNumber = (value, locales, options) => formatNumber(setNumberFormat({ __proto__: null }, locales, options), decimalFromNumber(value));

        // --- Intl.PluralRules ---

        const PLURAL_TYPE = { __proto__: null, cardinal: true, ordinal: true };
        const NO_KEYS = [];
        const CATEGORIES = ["zero", "one", "two", "few", "many", "other"];
        function pluralCategory(r, x) {
            if (x.kind !== 0) return "other";
            const digits = roundNumber(r, x);
            return pluralOf(r.rule, digits, r.notation === "compact" ? digits.exponent : 0);
        }
        // Every category that some small number has
        const knownCategories = { __proto__: null };
        function categoriesOf(r) {
            const key = r.type + dataLocale(r.base);
            if (knownCategories[key] !== undefined) return knownCategories[key];
            const seen = { __proto__: null };
            const add = (integer, fraction, exponent) => {
                seen[pluralOf(r.rule, { __proto__: null, integer, fraction }, exponent)] = true;
            };
            for (let i = 0; i < 1001; i++) {
                add(`${i}`, "", 0);
                if (r.type === "cardinal" && i < 100) add("0", `${i}`, 0);
            }
            if (r.type === "cardinal") add("1000000", "", 0);
            seen.other = true;
            const categories = newList();
            for (let i = 0; i < CATEGORIES.length; i++) {
                if (seen[CATEGORIES[i]]) categories[categories.length++] = CATEGORIES[i];
            }
            return knownCategories[key] = categories;
        }
        defineType("PluralRules", 0, function PluralRules(locales, options) {
            requireNew(new.target, "PluralRules");
            const proto = protoFor(new.target, "PluralRules");
            const r = { __proto__: null, service: "PluralRules", style: "decimal" };
            const requested = canonicalizeLocaleList(locales);
            options = coerceOptions(options);
            getMatcher(options);
            r.type = getOption(options, "type", PLURAL_TYPE, "cardinal");
            r.notation = getOption(options, "notation", NOTATION, "standard");
            const compactDisplay = getOption(options, "compactDisplay", COMPACT_DISPLAY, "short");
            if (r.notation === "compact") r.compactDisplay = compactDisplay;
            setDigitOptions(r, options, 0, 3, r.notation);
            const resolved = resolveLocale(requested, NO_KEYS, { __proto__: null }, undefined);
            r.locale = resolved.locale;
            r.base = resolved.base;
            r.rule = pluralRule(r.base, r.type === "ordinal");
            return makeRecord(proto, r);
        }, SERVICE_STATICS, {
            select(value) {
                const r = slots(this, "PluralRules");
                return pluralCategory(r, decimalFromNumber(+value));
            },
            selectRange(start, end) {
                const r = slots(this, "PluralRules");
                if (start === undefined || end === undefined) throw typeError("A range needs a start and an end");
                const x = decimalFromNumber(+start);
                const y = decimalFromNumber(+end);
                if (x.kind === 2 || y.kind === 2) throw rangeError("A range can't have NaN");
                const first = pluralCategory(r, x);
                const last = pluralCategory(r, y);
                if (r.type === "ordinal") return last;
                return dataOf(r.base, "number").ranges[first + "-" + last] || last;
            },
            resolvedOptions() {
                const r = slots(this, "PluralRules");
                const result = { __proto__: null, locale: r.locale, type: r.type, notation: r.notation, compactDisplay: r.compactDisplay };
                addDigitOptions(result, r);
                const categories = [];
                const known = categoriesOf(r);
                for (let i = 0; i < known.length; i++) push(categories, known[i]);
                result.pluralCategories = categories;
                result.roundingIncrement = r.increment;
                result.roundingMode = r.mode;
                result.roundingPriority = r.priority;
                result.trailingZeroDisplay = r.trailing;
                return plainObject(result);
            },
        }, {});

        // --- Intl.DateTimeFormat ---

        const { zoneOfIdentifier, offsetAt, dateFromDays, kindOf, epochDays, toCalendar, calendarField, monthCodeNumber, toDuration, durationSign, CALENDARS, NOON, systemZone } = getTemporal();
        const { DATE, TIME, DATE_TIME, YEAR_MONTH, MONTH_DAY, INSTANT, ZONED, DURATION } = getTemporal();
        // The placeholders in the patterns of dates, each with a variant after it
        const ERA = "\uE010", YEAR = "\uE011", MONTH = "\uE012", DAY = "\uE013", WEEKDAY = "\uE014", PERIOD = "\uE015", HOUR = "\uE016";
        const MINUTE = "\uE017", SECOND = "\uE018", FRACTIONAL = "\uE019", ZONE_NAME = "\uE01A", RELATED_YEAR = "\uE01B", YEAR_NAME = "\uE01C";
        const FROM_START = "\uE020", FROM_END = "\uE021", SHARED = "\uE022";
        const PART_TYPES = {
            __proto__: null, [ERA]: "era", [YEAR]: "year", [MONTH]: "month", [DAY]: "day", [WEEKDAY]: "weekday", [PERIOD]: "dayPeriod",
            [HOUR]: "hour", [MINUTE]: "minute", [SECOND]: "second", [FRACTIONAL]: "fractionalSecond", [ZONE_NAME]: "timeZoneName",
            [RELATED_YEAR]: "relatedYear", [YEAR_NAME]: "yearName",
        };
        const TEXT_WIDTH = { __proto__: null, narrow: true, short: true, long: true };
        const DIGIT_WIDTH = { __proto__: null, "2-digit": true, numeric: true };
        const MONTH_WIDTH = { __proto__: null, "2-digit": true, numeric: true, narrow: true, short: true, long: true };
        const ZONE_WIDTH = { __proto__: null, short: true, long: true, shortOffset: true, longOffset: true, shortGeneric: true, longGeneric: true };
        const STYLE = { __proto__: null, full: 1, long: 2, medium: 3, short: 4 };
        const FORMAT_MATCHER = { __proto__: null, basic: true, "best fit": true };
        // The components in the order in which options are read. FRACTION_DIGITS is a number.
        const FRACTION_DIGITS = "fractionalSecondDigits";
        const COMPONENTS = ["weekday", "era", "year", "month", "day", "dayPeriod", "hour", "minute", "second", FRACTION_DIGITS, "timeZoneName"];
        const COMPONENT_VALUES = {
            __proto__: null, weekday: TEXT_WIDTH, era: TEXT_WIDTH, year: DIGIT_WIDTH, month: MONTH_WIDTH, day: DIGIT_WIDTH, dayPeriod: TEXT_WIDTH,
            hour: DIGIT_WIDTH, minute: DIGIT_WIDTH, second: DIGIT_WIDTH, timeZoneName: ZONE_WIDTH,
        };
        const DATE_PARTS = ["weekday", "year", "month", "day"];
        const TIME_PARTS = ["dayPeriod", "hour", "minute", "second", FRACTION_DIGITS];
        const ANY_PARTS = ["weekday", "year", "month", "day", "dayPeriod", "hour", "minute", "second", FRACTION_DIGITS];
        const YMD = ["year", "month", "day"];
        const HMS = ["hour", "minute", "second"];
        const YMDHMS = ["year", "month", "day", "hour", "minute", "second"];
        const YM = ["year", "month"];
        const MD = ["month", "day"];
        // What the kinds of values need, and what they show without options
        const REQUIRED = { __proto__: null, [DATE]: DATE_PARTS, [TIME]: TIME_PARTS, [DATE_TIME]: ANY_PARTS, [YEAR_MONTH]: YM, [MONTH_DAY]: MD, [INSTANT]: ANY_PARTS };
        const DEFAULTS = { __proto__: null, [DATE]: YMD, [TIME]: HMS, [DATE_TIME]: YMDHMS, [YEAR_MONTH]: YM, [MONTH_DAY]: MD, [INSTANT]: YMDHMS };
        const PLAIN = "plain"; // Numbers, which use the options as they are
        const ERA_CODES = {
            __proto__: null, gregory: ["bce", "ce"], buddhist: ["be"], roc: ["broc", "roc"], japanese: ["meiji", "taisho", "showa", "heisei", "reiwa"],
            coptic: ["", "am"], ethiopic: ["aa", "am"], ethioaa: ["aa"], hebrew: ["am"], indian: ["shaka"], persian: ["ap"],
            "islamic-civil": ["bh", "ah"], "islamic-tbla": ["bh", "ah"], "islamic-umalqura": ["bh", "ah"],
        };
        function indexOfValue(list, value) {
            for (let i = 0; i < list.length; i++) {
                if (list[i] === value) return i;
            }
            return -1;
        }
        const calendarIdOf = (value) => value === "islamic" || value === "islamic-rgsa" ? "islamic-civil" : value;
        const isCalendar = (value) => CALENDARS[calendarIdOf(value)] !== undefined;
        const DTF_KEYS = ["ca", "hc", "nu"];
        const dateOptionSupport = (key, value) => key === "ca" ? isCalendar(value) : key === "hc" ? HOUR_CYCLE[value] === true : isNumberingSystem(value);

        function setDateFormat(r, locales, options, required, defaults, zoneId) {
            const requested = canonicalizeLocaleList(locales);
            options = coerceOptions(options);
            getMatcher(options);
            const calendar = getTypeOption(options, "calendar");
            const numberingSystem = getTypeOption(options, "numberingSystem");
            const hour12 = getBooleanOption(options, "hour12");
            const hourCycle = getOption(options, "hourCycle", HOUR_CYCLE, undefined);
            const wanted = { __proto__: null, ca: calendar, hc: hour12 === undefined ? hourCycle : null, nu: numberingSystem };
            const resolved = resolveLocale(requested, DTF_KEYS, wanted, dateOptionSupport);
            const { base } = resolved;
            r.locale = resolved.locale;
            r.base = base;
            const parsed = parseTag(base);
            r.calendar = calendarIdOf(resolved.ca || firstOf(regionData("calendars", regionOf(parsed))));
            r.numberingSystem = resolved.nu || defaultNumberingSystem(base);
            const zone = options.timeZone;
            if (zone === undefined) {
                r.zone = zoneId === undefined ? systemZone() : zoneOfIdentifier(zoneId);
            } else {
                if (zoneId !== undefined) throw typeError("The value already has a time zone");
                const id = toStr(zone);
                r.zone = zoneOfIdentifier(id);
                if (r.zone === undefined) throw rangeError("Invalid time zone: " + id);
            }
            const f = { __proto__: null };
            let explicit = false;
            for (let i = 0; i < COMPONENTS.length; i++) {
                const name = COMPONENTS[i];
                const value = name === FRACTION_DIGITS ? getNumberOption(options, name, 1, 3, undefined)
                    : getOption(options, name, COMPONENT_VALUES[name], undefined);
                f[name] = value;
                if (value !== undefined) explicit = true;
            }
            getOption(options, "formatMatcher", FORMAT_MATCHER, "best fit");
            r.dateStyle = getOption(options, "dateStyle", STYLE, undefined);
            r.timeStyle = getOption(options, "timeStyle", STYLE, undefined);
            r.given = f;
            r.plans = { __proto__: null };
            if (r.dateStyle !== undefined || r.timeStyle !== undefined) {
                if (explicit) throw typeError("dateStyle and timeStyle can't be used with other components");
                if (required === DATE_PARTS && r.timeStyle !== undefined) throw typeError("timeStyle can't be used for a date");
                if (required === TIME_PARTS && r.dateStyle !== undefined) throw typeError("dateStyle can't be used for a time");
                r.shown = undefined;
            } else {
                const shown = r.shown = { __proto__: null };
                for (let i = 0; i < COMPONENTS.length; i++) shown[COMPONENTS[i]] = f[COMPONENTS[i]];
                let needsDefaults = true;
                for (let i = 0; i < required.length; i++) {
                    if (f[required[i]] !== undefined) needsDefaults = false;
                }
                if (needsDefaults) {
                    for (let i = 0; i < defaults.length; i++) shown[defaults[i]] = "numeric";
                    if (zoneId !== undefined && shown.timeZoneName === undefined) shown.timeZoneName = "short";
                }
            }
            let cycle = resolved.hc;
            const twelve = parsed.language === "ja" ? "h11" : "h12";
            const cycles = split(hourCyclesOf(parsed), ",");
            if (hour12 !== undefined) cycle = hour12 ? twelve : "h23";
            else if (!cycle) cycle = cycles[0];
            r.hourCycle = cycle;
            return r;
        }
        const firstOf = (text) => {
            const at = indexOf(text, ",");
            return at < 0 ? text : slice(text, 0, at);
        };
        const isTwelve = (r) => r.hourCycle === "h12" || r.hourCycle === "h11";
        const hasHour = (r) => r.shown === undefined ? r.timeStyle !== undefined : r.shown.hour !== undefined;

        // The data of a calendar. Most only have the patterns that differ from those of a general one.
        function calendarData(base, calendar) {
            const { sections } = dataOf(base, calendar === "gregory" ? "date" : "calendars");
            const s = sections[calendar];
            if (s.list === undefined) {
                const strings = s.patterns[0];
                const indexes = s.patterns[1];
                const list = [];
                if (s.changes === undefined) {
                    for (let i = 0; i < indexes.length; i++) push(list, strings[indexes[i]]);
                } else {
                    const general = calendarData(base, "buddhist").list;
                    for (let i = 0; i < general.length; i++) push(list, general[i]);
                    for (let i = 0; i < indexes.length; i++) createData(list, s.changes[i], strings[indexes[i]]);
                }
                s.list = setPrototypeOf(list, null);
            }
            return s;
        }
        const WEEKDAY_INDEX = { __proto__: null, short: 1, long: 2, narrow: 3 };
        const MONTH_INDEX = { __proto__: null, "2-digit": 1, numeric: 1, short: 2, long: 3, narrow: 4 };
        function datePattern(r, f) {
            const index = (f.weekday === undefined ? 0 : WEEKDAY_INDEX[f.weekday]) * 40 + (f.era === undefined ? 0 : 20)
                + (f.year === undefined ? 0 : 10) + (f.month === undefined ? 0 : MONTH_INDEX[f.month]) * 2 + (f.day === undefined ? 0 : 1);
            return calendarData(r.base, r.calendar).list[index];
        }
        // 0, 1 and 2 are for an hour, with minutes, and with seconds, and then come minutes, with seconds, and seconds
        function timeIndex(f) {
            if (f.hour !== undefined) return f.second !== undefined ? 2 : f.minute !== undefined ? 1 : 0;
            if (f.minute !== undefined) return f.second !== undefined ? 4 : 3;
            return f.second !== undefined ? 5 : -1;
        }
        const zoneIndex = (name) => name === undefined ? 0 : name === "long" || name === "longGeneric" ? 2 : 1;
        function timePattern(r, f) {
            const { time } = dataOf(r.base, "date");
            const index = timeIndex(f);
            const zone = f.timeZoneName;
            let pattern;
            if (index < 0) {
                pattern = f.dayPeriod === undefined ? "" : time.dayPeriods[WEEKDAY_INDEX[f.dayPeriod] - 1][3];
                if (f[FRACTION_DIGITS] !== undefined) pattern += (pattern === "" ? "" : " ") + FRACTIONAL + "1";
                if (zone !== undefined) pattern += (pattern === "" ? "" : " ") + ZONE_NAME + "1";
                return pattern;
            }
            const set = time.patterns[isTwelve(r) ? 0 : 1];
            pattern = set[zoneIndex(zone)][index];
            if (f.dayPeriod !== undefined && index < 3 && isTwelve(r)) {
                const plain = set[0][index];
                const at = indexOf(pattern, plain);
                pattern = slice(pattern, 0, at) + time.dayPeriods[WEEKDAY_INDEX[f.dayPeriod] - 1][index] + slice(pattern, at + plain.length);
            }
            if (f[FRACTION_DIGITS] !== undefined) {
                const at = indexOf(pattern, SECOND);
                const separator = r.numberingSystem === "latn" ? slice(time.fraction, 2, -2) : symbolsOf(r)[DECIMAL];
                if (at < 0) pattern += " " + FRACTIONAL + "1";
                else pattern = slice(pattern, 0, at + 2) + separator + FRACTIONAL + "1" + slice(pattern, at + 2);
            }
            return pattern;
        }
        // Which of the patterns for a date with a time to use
        function joinIndex(plan) {
            const { f, style } = plan;
            if (style >= 0) return 3 - style;
            const width = f.month === undefined ? 0 : MONTH_INDEX[f.month];
            return width === 3 ? f.weekday === undefined ? 2 : 3 : width === 2 || width === 4 ? 1 : 0;
        }
        // The date and the time in the pattern of both
        function joined(join, date, time) {
            if (join === "") return date + time;
            const text = insideOf(join, date);
            const at = indexOf(text, CURRENCY);
            return slice(text, 0, at) + time + slice(text, at + 1);
        }
        // The parts of a format: patterns for the date and the time, and the one that has both
        function planOf(r, kind) {
            const found = r.plans[kind];
            if (found !== undefined) return found;
            const plan = { __proto__: null, date: "", time: "", join: "", f: undefined, list: undefined, style: -1, timeStyle: -1, kind };
            const { time } = dataOf(r.base, "date");
            if (r.shown === undefined) {
                let dateStyle = r.dateStyle === undefined ? -1 : STYLE[r.dateStyle] - 1;
                let timeStyle = r.timeStyle === undefined ? -1 : STYLE[r.timeStyle] - 1;
                if (kind === TIME) dateStyle = -1;
                if (kind === DATE || kind === YEAR_MONTH || kind === MONTH_DAY) timeStyle = -1;
                if (dateStyle < 0 && timeStyle < 0) throw typeError("The format has no component of the value");
                const { styles } = calendarData(r.base, r.calendar);
                plan.f = { __proto__: null };
                if (kind === YEAR_MONTH || kind === MONTH_DAY) {
                    const { f } = plan;
                    f.month = dateStyle < 2 ? "long" : dateStyle === 2 && indexOf(styles[2], MONTH + "1") < 0 && indexOf(styles[2], MONTH + "2") < 0 ? "short" : "numeric";
                    if (kind === MONTH_DAY) f.day = "numeric";
                    else f.year = indexOf(styles[dateStyle], YEAR + "2") < 0 ? "numeric" : "2-digit";
                    plan.date = datePattern(r, f);
                } else {
                    if (dateStyle >= 0) plan.date = styles[dateStyle];
                    if (timeStyle >= 0) {
                        if (kind !== PLAIN && kind !== INSTANT && timeStyle < 2) timeStyle = 2;
                        plan.time = time.styles[isTwelve(r) ? 0 : 1][timeStyle];
                    }
                    if (dateStyle >= 0 && timeStyle >= 0) plan.join = time.styleJoin[dateStyle];
                    plan.style = dateStyle;
                    plan.timeStyle = timeStyle;
                }
            } else {
                const f = kind === PLAIN ? r.shown : componentsFor(r.given, kind);
                plan.f = f;
                plan.date = datePattern(r, f);
                plan.time = timePattern(r, f);
                if (plan.date !== "" && plan.time !== "") {
                    const index = timeIndex(f);
                    const width = f.month === undefined ? 0 : MONTH_INDEX[f.month];
                    plan.join = time.join[joinIndex(plan)];
                    if (f.weekday !== undefined && f.era === undefined && f.year === undefined && width === 0 && f.day === undefined && index >= 0 && index < 3) {
                        const special = time.weekdays[isTwelve(r) ? 0 : 1][f.weekday === "long" ? 1 : 0][index];
                        if (special) plan.join = special;
                    }
                }
            }
            plan.pattern = joined(plan.join, plan.date, plan.time);
            return r.plans[kind] = plan;
        }
        // GetDateTimeFormat for a Temporal type
        function componentsFor(given, kind) {
            const f = { __proto__: null };
            const required = REQUIRED[kind];
            let any = false;
            for (let i = 0; i < ANY_PARTS.length; i++) {
                if (given[ANY_PARTS[i]] !== undefined) any = true;
            }
            if (kind !== TIME && kind !== MONTH_DAY) f.era = given.era;
            if (kind === INSTANT) f.timeZoneName = given.timeZoneName;
            let needsDefaults = true;
            for (let i = 0; i < required.length; i++) {
                const value = given[required[i]];
                f[required[i]] = value;
                if (value !== undefined) needsDefaults = false;
            }
            if (needsDefaults) {
                if (any && kind !== INSTANT) throw typeError("The format has no component of the value");
                for (let i = 0; i < DEFAULTS[kind].length; i++) f[DEFAULTS[kind][i]] = "numeric";
            }
            return f;
        }

        // The fields of a value in local time. `days` counts from 1970, and the rest is the time of the day.
        function localTime(days, date, time, offset, ms) {
            return { __proto__: null, days, date, h: time.h, mi: time.mi, s: time.s, ms: time.ms, offset, epoch: ms, cal: undefined, eraCode: undefined, eraYear: undefined };
        }
        function fromEpoch(r, ms) {
            const offset = offsetAt(r.zone, BigIntCtor(ms) * 1000000n) / 1e6;
            const local = ms + mathFloor(offset);
            const days = mathFloor(local / 86400000);
            const rest = local - days * 86400000;
            const s = mathFloor(rest / 1000);
            return localTime(days, dateFromDays(days), { __proto__: null, h: mathFloor(s / 3600), mi: mathFloor(s / 60) % 60, s: s % 60, ms: rest % 1000 }, offset, ms);
        }
        // A number, or a Temporal object that isn't converted
        function toFormattable(value) {
            const kind = kindOf(value);
            return kind === 0 || kind === DURATION ? +value : value;
        }
        const kindOfFormattable = (value) => typeof value === "number" ? PLAIN : kindOf(value);
        function clipTime(value) {
            if (!(value >= -8.64e15 && value <= 8.64e15)) throw rangeError("Invalid time value");
            return value < 0 ? -mathFloor(-value) + 0 : mathFloor(value);
        }
        // `{ plan, fields }` for a formattable value
        function prepare(r, value) {
            if (typeof value === "number") return { __proto__: null, fields: fromEpoch(r, clipTime(value)), plan: planOf(r, PLAIN) };
            const v = recordOf(value);
            const { kind } = v;
            if (kind === ZONED) throw typeError("Use toLocaleString for a ZonedDateTime");
            if (kind === INSTANT) {
                const ms = v.ns / 1000000n;
                return { __proto__: null, fields: fromEpoch(r, +toStr(ms * 1000000n > v.ns ? ms - 1n : ms)), plan: planOf(r, kind) };
            }
            if (kind !== TIME) checkCalendar(r, v.cal.id, kind === DATE || kind === DATE_TIME);
            const date = kind === TIME ? { __proto__: null, y: 1970, m: 1, d: 1 } : kind === DATE_TIME ? v.dt.date : v.date;
            const time = kind === TIME ? v.time : kind === DATE_TIME ? v.dt.time : NOON;
            return { __proto__: null, fields: localTime(epochDays(date), date, time, 0, undefined), plan: planOf(r, kind) };
        }
        function checkCalendar(r, id, isoIsFine) {
            if (id !== r.calendar && !(isoIsFine && id === "iso8601")) {
                throw rangeError("The calendar " + id + " of the value doesn't match the calendar " + r.calendar + " of the format");
            }
        }

        const pad2 = (n) => n < 10 ? "0" + n : `${n}`;
        const HEBREW_DIGITS = ["", "אבגדהוזחט", "יכלמנסעפצ", "קרשת"];
        function hebrewNumber(n) {
            let text = "";
            if (n >= 1000) {
                text = hebrewNumber(mathFloor(n / 1000));
                n %= 1000;
                if (n === 0) return text + " אלפים";
            }
            let rest = "";
            while (n >= 400) {
                rest += "ת";
                n -= 400;
            }
            if (n >= 100) rest += HEBREW_DIGITS[3][mathFloor(n / 100) - 1];
            n %= 100;
            // 15 and 16 would look like the name of God
            if (n === 15 || n === 16) rest += "ט" + HEBREW_DIGITS[1][n - 10];
            else {
                if (n >= 10) rest += HEBREW_DIGITS[2][mathFloor(n / 10) - 1];
                if (n % 10 > 0) rest += HEBREW_DIGITS[1][n % 10 - 1];
            }
            if (rest.length > 1) rest = slice(rest, 0, -1) + "״" + rest[rest.length - 1];
            else if (rest !== "") rest += "׳";
            return text + rest;
        }
        function calendarOf(r, v) {
            if (v.cal === undefined) {
                const cal = CALENDARS[r.calendar];
                v.cal = toCalendar(cal, v.date);
                v.eraCode = calendarField(cal, v.date, "era");
                const eraYear = calendarField(cal, v.date, "eraYear");
                v.eraYear = eraYear;
            }
            return v.cal;
        }
        // A name for a variant of a placeholder. The names of capital letters are those of the Gregorian calendar.
        function namesOf(r, field, variant) {
            const code = vmCall(strCharCodeAt, variant, 0);
            const { names } = calendarData(r.base, code < 97 ? "gregory" : r.calendar);
            return names[field][code - (code < 97 ? 65 : 97)];
        }
        const isDigit = (variant) => variant === "1" || variant === "2";
        function monthText(r, v, variant) {
            const { monthCode } = calendarOf(r, v);
            const number = monthCodeNumber(monthCode);
            const month = mathFloor(number);
            const { calendar } = r;
            if (calendar === "hebrew") {
                // The month before the leap month has a number and a name of its own in leap years
                const at = number > 5.5 ? month : mathFloor(number + 0.5) - 1;
                const inLeapYear = month === 6 && calendarField(CALENDARS.hebrew, v.date, "monthsInYear") === 13;
                if (isDigit(variant)) return digitsText(r, at + 1, variant);
                return namesOf(r, "month", variant)[inLeapYear ? 13 : at];
            }
            let text = isDigit(variant) ? digitsText(r, month, variant) : namesOf(r, "month", variant)[month - 1];
            if (number !== month) {
                const pattern = calendarData(r.base, calendar).leap[isDigit(variant) ? 0 : 1];
                text = insideOf(pattern, text);
            }
            return text;
        }
        function insideOf(outer, inner) {
            const at = indexOf(outer, NUMBER);
            return at < 0 ? outer : slice(outer, 0, at) + inner + slice(outer, at + 1);
        }
        const digitsText = (r, n, variant) => localDigits(r.numberingSystem, variant === "2" ? pad2(n) : `${n}`);
        function eraText(r, v, f, variant) {
            calendarOf(r, v);
            let { calendar } = r;
            let code = v.eraCode;
            if (calendar === "iso8601") code = v.date.y > 0 ? "ce" : "bce";
            if (code === "ce" || code === "bce") calendar = "gregory";
            const data = calendarData(r.base, calendar);
            if (f.era !== undefined || calendar !== r.calendar) variant = data.eras[(WEEKDAY_INDEX[f.era] || 1) - 1];
            const list = vmCall(strCharCodeAt, variant, 0) < 97 ? calendarData(r.base, "gregory").names.era : data.names.era;
            const at = vmCall(strCharCodeAt, variant, 0);
            return list[at - (at < 97 ? 65 : 97)][indexOfValue(ERA_CODES[calendar] || ERA_CODES.gregory, code)];
        }
        const cycleYear = (year) => ((year - 4) % 60 + 60) % 60 + 1;
        function fieldText(r, plan, v, field, variant) {
            const { f } = plan;
            switch (field) {
                case ERA: return eraText(r, v, f, variant);
                case YEAR: {
                    calendarOf(r, v);
                    // In the calendars with leap months this is the year in a cycle of 60
                    const year = r.calendar === "iso8601" ? v.date.y : v.eraYear !== undefined ? v.eraYear : cycleYear(v.cal.year);
                    if (variant === "h") return hebrewNumber(year);
                    if (variant === "2" || f.year === "2-digit") return digitsText(r, (year < 0 ? -year : year) % 100, "2");
                    return year < 0 ? symbolsOf(r)[MINUS] + digitsText(r, -year, "1") : digitsText(r, year, "1");
                }
                case RELATED_YEAR: return digitsText(r, calendarOf(r, v).year, "1");
                case YEAR_NAME: {
                    const { cycle } = calendarData(r.base, r.calendar);
                    const { year } = calendarOf(r, v);
                    return cycle === undefined ? digitsText(r, cycleYear(year), "1") : cycle[cycleYear(year) - 1];
                }
                case MONTH: return monthText(r, v, f.month === "2-digit" && variant === "1" ? "2" : variant);
                case DAY: {
                    const { day } = calendarOf(r, v);
                    return isDigit(variant) ? digitsText(r, day, f.day === "2-digit" ? "2" : variant) : namesOf(r, "day", variant)[day - 1];
                }
                case WEEKDAY: return namesOf(r, "weekday", variant)[((v.days + 4) % 7 + 7) % 7];
                case PERIOD: {
                    const list = dataOf(r.base, "date").time.names[vmCall(strCharCodeAt, variant, 0) - 97];
                    if (list.length === 2) return list[v.h < 12 ? 0 : 1];
                    const exact = (v.mi === 0 || indexOf(plan.time, MINUTE) < 0) && (v.s === 0 || indexOf(plan.time, SECOND) < 0);
                    return list[v.h + (list.length === 48 && exact ? 24 : 0)];
                }
                case HOUR: {
                    const { hourCycle } = r;
                    const h = hourCycle === "h23" ? v.h : hourCycle === "h24" ? v.h || 24 : hourCycle === "h11" ? v.h % 12 : v.h % 12 || 12;
                    return digitsText(r, h, f.hour === "2-digit" ? "2" : variant);
                }
                case MINUTE: return digitsText(r, v.mi, variant);
                case SECOND: return digitsText(r, v.s, variant);
                case FRACTIONAL: {
                    const digits = slice("00" + v.ms, -3);
                    return localDigits(r.numberingSystem, slice(digits, 0, f[FRACTION_DIGITS]));
                }
                default: return zoneText(r, v, f.timeZoneName || (plan.timeStyle === 0 ? "long" : "short"));
            }
        }
        function offsetText(r, offset, long) {
            const { gmt } = dataOf(r.base, "zones");
            const total = mathFloor((offset < 0 ? -offset : offset) / 1000);
            if (total === 0) {
                const text = gmt[(long ? 5 : 4) + (r.zone.offset === undefined ? 0 : 2)];
                let result = "";
                for (let i = 0; i < text.length; i++) result += text[i] >= "0" && text[i] <= "9" ? localDigits(r.numberingSystem, text[i]) : text[i];
                return result;
            }
            const h = mathFloor(total / 3600);
            const mi = mathFloor(total / 60) % 60;
            const s = total % 60;
            const pattern = gmt[(offset < 0 ? 1 : 0) + (long ? 2 : 0)];
            const hour = indexOf(pattern, HOUR);
            const minute = indexOf(pattern, MINUTE);
            const local = (text) => localDigits(r.numberingSystem, text);
            const separator = slice(pattern, hour + 1, minute);
            return slice(pattern, 0, hour) + local(long ? pad2(h) : `${h}`) + (long || mi !== 0 || s !== 0 ? separator + local(pad2(mi)) : "")
                + (s !== 0 ? separator + local(pad2(s)) : "") + slice(pattern, minute + 1);
        }
        function zoneText(r, v, width) {
            const { zone } = r;
            const long = width[0] === "l";
            if (width === "shortOffset" || width === "longOffset" || zone.offset !== undefined) return offsetText(r, v.offset, long);
            const { names } = dataOf(r.base, "zones");
            const entry = names[common.zones[zone.primary] === undefined ? common.zones[zone.id] : common.zones[zone.primary]];
            if (entry === undefined) return offsetText(r, v.offset, long);
            let text;
            if (width === "longGeneric") text = entry[4];
            else if (width === "shortGeneric") text = entry[5] || entry[4];
            else {
                // The larger offset of a year is summer time
                const { y } = v.date;
                const at = (month) => offsetAt(zone, BigIntCtor(epochDays({ __proto__: null, y, m: month, d: 1 })) * 86400000000000n) / 1e6;
                const summer = v.offset > mathMin(at(1), at(7));
                text = entry[(long ? 0 : 2) + (summer ? 1 : 0)];
            }
            return text || offsetText(r, v.offset, long);
        }
        // Adds the parts of a pattern. Parts of a range are from `start` or `end`.
        function addDateParts(list, r, plan, pattern, start, end) {
            let source;
            let v = start;
            let literal = "";
            const flush = () => {
                if (literal === "") return;
                const entry = part("literal", literal);
                entry.source = source;
                list[list.length++] = entry;
                literal = "";
            };
            for (let i = 0; i < pattern.length; i++) {
                const c = pattern[i];
                if (c === FROM_START || c === FROM_END || c === SHARED) {
                    flush();
                    source = c === FROM_START ? "startRange" : c === FROM_END ? "endRange" : "shared";
                    v = c === FROM_END ? end : start;
                } else if (PART_TYPES[c] !== undefined) {
                    flush();
                    const entry = part(PART_TYPES[c], fieldText(r, plan, v, c, pattern[++i]));
                    entry.source = source;
                    list[list.length++] = entry;
                } else {
                    literal += c;
                }
            }
            flush();
            return list;
        }
        const newList = () => ({ __proto__: null, length: 0 });
        function dateParts(r, value) {
            const { plan, fields } = prepare(r, value);
            return addDateParts(newList(), r, plan, plan.pattern, fields, fields);
        }
        const formatDateValue = (r, value) => joinParts(dateParts(r, value));

        // The patterns of ranges only have the variants of numbers, so the rest is taken from the pattern of one value
        function withVariants(pattern, plain) {
            let result = "";
            for (let i = 0; i < pattern.length; i++) {
                const c = pattern[i];
                result += c;
                if (PART_TYPES[c] === undefined) continue;
                let variant = pattern[++i];
                if (variant === "x") {
                    const at = indexOf(plain, c);
                    if (at < 0) return undefined;
                    variant = plain[at + 1];
                }
                result += variant;
            }
            return result;
        }
        // The same format in the general calendar, whose ranges the others use
        function generalPattern(r, plan) {
            const general = { __proto__: null, base: r.base, calendar: "buddhist" };
            return plan.style >= 0 ? calendarData(r.base, "buddhist").styles[plan.style] : datePattern(general, plan.f);
        }
        function dateRangePattern(r, plan, difference) {
            if (r.calendar === "chinese" || r.calendar === "dangi" || r.calendar === "iso8601") return undefined;
            const { f } = plan;
            const table = dataOf(r.base, r.calendar === "gregory" ? "date" : "calendars").ranges;
            let index;
            if (plan.style >= 0) index = 96 + plan.style;
            else {
                const weekday = f.weekday === undefined ? 0 : f.weekday === "long" ? 2 : 1;
                const month = f.month === undefined ? 0 : MONTH_INDEX[f.month] === 4 ? 2 : MONTH_INDEX[f.month];
                index = (((weekday * 2 + (f.era === undefined ? 0 : 1)) * 2 + (f.year === undefined ? 0 : 1)) * 4 + month) * 2 + (f.day === undefined ? 0 : 1);
            }
            if (r.calendar !== "gregory" && plan.date !== generalPattern(r, plan)) return undefined;
            return withVariants(table[0][table[1][index * 3 + difference]], plan.date);
        }
        function timeRangePattern(r, plan, difference) {
            const { f } = plan;
            let index = timeIndex(f);
            let zone = f.timeZoneName !== undefined;
            if (plan.timeStyle >= 0) {
                index = plan.timeStyle === 3 ? 1 : 2;
                zone = plan.timeStyle < 2;
            }
            if (index < 0 || index > 2 || f[FRACTION_DIGITS] !== undefined) return undefined;
            return withVariants(dataOf(r.base, "date").time.ranges[isTwelve(r) ? 0 : 1][zone ? 1 : 0][index][difference], plan.time);
        }
        function dateRangeParts(r, start, end) {
            const kind = kindOfFormattable(start);
            if (kind !== kindOfFormattable(end)) throw typeError("Both ends of a range must have the same type");
            if (kind !== PLAIN && kind !== TIME && kind !== INSTANT && kind !== ZONED) {
                if (recordOf(start).cal !== recordOf(end).cal) throw rangeError("Both ends of a range must have the same calendar");
            }
            const x = prepare(r, start);
            const y = prepare(r, end);
            let { plan } = x;
            const a = x.fields;
            const b = y.fields;
            const from = calendarOf(r, a);
            const to = calendarOf(r, b);
            const same = addDateParts(newList(), r, plan, SHARED + plan.pattern, a, a);
            if (joinParts(same) === joinParts(addDateParts(newList(), r, plan, plan.pattern, b, b))) {
                if (plan.date !== "" || a.days === b.days) return same;
            }
            if (plan.time !== "") {
                // Ranges don't use the number of digits that was asked for hours
                const { f } = plan;
                plan = { __proto__: plan, f: { __proto__: f, hour: f.hour === undefined ? undefined : "numeric" } };
            }
            const { fallback: fallbacks, rangeJoin } = dataOf(r.base, "date").time;
            const fallback = fallbacks[plan.time === "" ? 0 : 1];
            let pattern;
            if (a.days !== b.days) {
                if (plan.time === "") {
                    pattern = dateRangePattern(r, plan, from.year !== to.year || a.eraCode !== b.eraCode ? 0 : from.monthCode !== to.monthCode ? 1 : 2);
                } else if (plan.date === "") {
                    // Times of different days need the days
                    const date = datePattern(r, { __proto__: null, year: "numeric", month: "numeric", day: "numeric" });
                    pattern = joined(dataOf(r.base, "date").time.join[0], date, plan.time);
                    pattern = FROM_START + pattern + SHARED + fallback + FROM_END + pattern;
                }
            } else if (plan.time !== "") {
                const difference = isTwelve(r) && (a.h < 12) !== (b.h < 12) ? 0 : a.h !== b.h ? 1 : a.mi !== b.mi ? 2 : 3;
                pattern = timeRangePattern(r, plan, difference);
                if (pattern !== undefined && plan.date !== "") {
                    pattern = SHARED + joined(rangeJoin[joinIndex(plan)] || plan.join, plan.date, pattern + SHARED);
                }
            }
            if (pattern === undefined) pattern = FROM_START + plan.pattern + SHARED + fallback + FROM_END + plan.pattern;
            return addDateParts(newList(), r, plan, pattern, a, b);
        }

        const newDateFormat = (locales, options, required, defaults, zoneId) =>
            setDateFormat({ __proto__: null, service: "DateTimeFormat", bound: undefined }, locales, options, required, defaults, zoneId);
        const DateTimeFormat = function DateTimeFormat(locales, options) {
            const target = new.target === undefined ? DateTimeFormat : new.target;
            const proto = protoFor(target, "DateTimeFormat");
            const r = newDateFormat(locales, options, ANY_PARTS, YMD, undefined);
            return legacyObject(this, new.target, DateTimeFormat, makeRecord(proto, r));
        };
        const valueOrNow = (value) => value === undefined ? dateNow() : toFormattable(value);
        legacyConstructors.DateTimeFormat = DateTimeFormat;
        defineType("DateTimeFormat", 0, DateTimeFormat, SERVICE_STATICS, {
            formatToParts(date) {
                const r = slots(this, "DateTimeFormat");
                return partsArray(dateParts(r, valueOrNow(date)));
            },
            formatRange(startDate, endDate) {
                const r = slots(this, "DateTimeFormat");
                if (startDate === undefined || endDate === undefined) throw typeError("A range needs a start and an end");
                const start = toFormattable(startDate);
                return joinParts(dateRangeParts(r, start, toFormattable(endDate)));
            },
            formatRangeToParts(startDate, endDate) {
                const r = slots(this, "DateTimeFormat");
                if (startDate === undefined || endDate === undefined) throw typeError("A range needs a start and an end");
                const start = toFormattable(startDate);
                return partsArray(dateRangeParts(r, start, toFormattable(endDate)), "source");
            },
            resolvedOptions() {
                const r = legacySlots(this, "DateTimeFormat");
                const { zone, shown } = r;
                const result = { __proto__: null, locale: r.locale, calendar: r.calendar, numberingSystem: r.numberingSystem, timeZone: zone.id };
                if (hasHour(r)) {
                    result.hourCycle = r.hourCycle;
                    result.hour12 = isTwelve(r);
                }
                if (shown !== undefined) {
                    const { pattern } = planOf(r, PLAIN);
                    for (let i = 0; i < COMPONENTS.length; i++) {
                        const name = COMPONENTS[i];
                        let value = shown[name];
                        // Numbers can have more digits than the option
                        const code = name === "month" ? MONTH : name === "day" ? DAY : name === "hour" ? HOUR : name === "minute" ? MINUTE : name === "second" ? SECOND : "";
                        if (value === "numeric" || ((code === MINUTE || code === SECOND) && value !== undefined)) {
                            const at = code === "" ? -1 : indexOf(pattern, code);
                            if (at >= 0) value = pattern[at + 1] === "2" ? "2-digit" : "numeric";
                        }
                        if (name === "dayPeriod" && indexOf(pattern, PERIOD) < 0) value = undefined;
                        result[name] = value;
                    }
                }
                result.dateStyle = r.dateStyle;
                result.timeStyle = r.timeStyle;
                return plainObject(result);
            },
        }, {});
        defineAccessor(protos.DateTimeFormat, "format", {
            get() {
                const r = legacySlots(this, "DateTimeFormat");
                if (r.bound === undefined) r.bound = setMeta((date) => formatDateValue(r, valueOrNow(date)), "", 1, false);
                return r.bound;
            },
        }.get, undefined);
        // `what` is 0 for both, 1 for the date and 2 for the time
        shared.formatDate = (ms, what, locales, options) => {
            const r = newDateFormat(locales, options, what === 0 ? ANY_PARTS : what === 1 ? DATE_PARTS : TIME_PARTS, what === 0 ? YMDHMS : what === 1 ? YMD : HMS, undefined);
            return formatDateValue(r, ms);
        };
        shared.formatTemporal = (value, kind, locales, options) => {
            if (kind === DURATION) return shared.formatDuration(value, locales, options);
            const v = recordOf(value);
            if (kind === ZONED) {
                const r = newDateFormat(locales, options, ANY_PARTS, YMDHMS, v.zone.id);
                checkCalendar(r, v.cal.id, true);
                const ms = v.ns / 1000000n;
                return formatDateValue(r, +toStr(ms * 1000000n > v.ns ? ms - 1n : ms));
            }
            const isTime = kind === TIME;
            const isAny = kind === INSTANT || kind === DATE_TIME;
            const r = newDateFormat(locales, options, isAny ? ANY_PARTS : isTime ? TIME_PARTS : DATE_PARTS, isAny ? YMDHMS : isTime ? HMS : YMD, undefined);
            return formatDateValue(r, value);
        };

        // --- Intl.ListFormat ---

        const LIST_TYPE = { __proto__: null, conjunction: 0, disjunction: 1, unit: 2 };
        const TEXT_STYLE = { __proto__: null, long: 0, short: 1, narrow: 2 };
        const wordsOf = (locale) => dataOf(locale, "words");
        // What the services without keywords in their locale have in common
        function setLocale(r, requested) {
            const resolved = resolveLocale(requested, NO_KEYS, { __proto__: null }, undefined);
            r.locale = resolved.locale;
            r.base = resolved.base;
        }
        function stringList(iterable) {
            const list = newList();
            if (iterable === undefined) return list;
            const method = iterable[symIterator]; // observable
            if (!isCallable(method)) throw typeError("The value is not iterable");
            const iterator = rApply(method, iterable, []);
            if (!isObj(iterator)) throw typeError("The iterator is not an object");
            const { next } = iterator; // observable
            while (true) {
                const step = rApply(next, iterator, []);
                if (!isObj(step)) throw typeError("The result of an iterator is not an object");
                if (step.done) return list;
                const { value } = step;
                if (typeof value !== "string") {
                    try {
                        const close = iterator.return; // observable
                        if (close !== undefined && close !== null) rApply(close, iterator, []);
                    } catch (e) {
                        // The error below matters more
                    }
                    throw typeError("The list must have strings");
                }
                list[list.length++] = value;
            }
        }
        // The text before the element `i` of a list
        function listSeparator(r, list, i) {
            const { length } = list;
            const patterns = wordsOf(r.base).list[r.type][r.style];
            const text = patterns[length === 2 ? 0 : i === length - 1 ? 3 : i === 1 ? 1 : 2];
            if (i < length - 1) return text;
            const { language } = parseTag(r.base);
            // Spanish avoids the same sound twice, and Hebrew has a hyphen before other scripts
            if (language === "es") {
                if (text === " y " && matches(/^(i|hi(?!e|a)|y($|[^a-záéíóú]))/i, list[i])) return " e ";
                if (text === " o " && matches(/^(o|ho|8|11($|[^\d]|000($|[^\d])))/i, list[i])) return " u ";
            }
            if (language === "he" && text[text.length - 1] === "ו" && !matches(/^[\u0590-\u05FF]/, list[i])) return text + "-";
            return text;
        }
        function listParts(r, list) {
            const result = newList();
            for (let i = 0; i < list.length; i++) {
                const text = i === 0 ? "" : listSeparator(r, list, i);
                if (text !== "") result[result.length++] = part("literal", text);
                result[result.length++] = part("element", list[i]);
            }
            return result;
        }
        defineType("ListFormat", 0, function ListFormat(locales, options) {
            requireNew(new.target, "ListFormat");
            const proto = protoFor(new.target, "ListFormat");
            const r = { __proto__: null, service: "ListFormat" };
            const requested = canonicalizeLocaleList(locales);
            options = getOptionsObject(options);
            getMatcher(options);
            setLocale(r, requested);
            r.typeName = getOption(options, "type", LIST_TYPE, "conjunction");
            r.styleName = getOption(options, "style", TEXT_STYLE, "long");
            r.type = LIST_TYPE[r.typeName];
            r.style = TEXT_STYLE[r.styleName];
            return makeRecord(proto, r);
        }, SERVICE_STATICS, {
            format(list) {
                const r = slots(this, "ListFormat");
                return joinParts(listParts(r, stringList(list)));
            },
            formatToParts(list) {
                const r = slots(this, "ListFormat");
                return partsArray(listParts(r, stringList(list)));
            },
            resolvedOptions() {
                const r = slots(this, "ListFormat");
                return { locale: r.locale, type: r.typeName, style: r.styleName };
            },
        }, {});

        // --- Intl.RelativeTimeFormat ---

        const RELATIVE_UNITS = { __proto__: null, second: 0, minute: 1, hour: 2, day: 3, week: 4, month: 5, quarter: 6, year: 7 };
        const NUMERIC = { __proto__: null, always: true, auto: true };
        // The locale and digits of a service that formats numbers
        function setNumberLocale(r, requested, numberingSystem) {
            const resolved = resolveLocale(requested, NU, { __proto__: null, nu: numberingSystem }, numberOptionSupport);
            r.locale = resolved.locale;
            r.base = resolved.base;
            r.numberingSystem = resolved.nu || defaultNumberingSystem(resolved.base);
        }
        const plainNumberFormat = (r, options) => setNumberFormat({ __proto__: null }, r.base, options);
        function relativeParts(r, value, unitName) {
            const unit = RELATIVE_UNITS[unitName] === undefined && slice(unitName, -1) === "s" ? slice(unitName, 0, -1) : unitName;
            const index = RELATIVE_UNITS[unit];
            if (index === undefined) throw rangeError("Invalid unit: " + unitName);
            if (value !== value || value === Infinity || value === -Infinity) throw rangeError("The value must be finite");
            const data = wordsOf(r.base).relative[index][r.style];
            const list = newList();
            if (r.numeric === "auto") {
                const word = data[2][`${value}`];
                if (word !== undefined) {
                    list[list.length++] = part("literal", word);
                    return list;
                }
            }
            const past = value < 0 || (value === 0 && 1 / value < 0);
            const number = decimalFromNumber(past ? -value : value);
            const pattern = forCategory(data[past ? 0 : 1], pluralOf(r.format.rule, roundNumber(r.format, number), 0));
            const at = indexOf(pattern, NUMBER);
            const add = (text) => {
                if (text !== "") list[list.length++] = part("literal", text);
            };
            add(at < 0 ? pattern : slice(pattern, 0, at));
            if (at >= 0) {
                const parts = numberParts(r.format, number, false);
                for (let i = 0; i < parts.length; i++) {
                    parts[i].unit = unit;
                    list[list.length++] = parts[i];
                }
                add(slice(pattern, at + 1));
            }
            return list;
        }
        defineType("RelativeTimeFormat", 0, function RelativeTimeFormat(locales, options) {
            requireNew(new.target, "RelativeTimeFormat");
            const proto = protoFor(new.target, "RelativeTimeFormat");
            const r = { __proto__: null, service: "RelativeTimeFormat" };
            const requested = canonicalizeLocaleList(locales);
            options = coerceOptions(options);
            getMatcher(options);
            setNumberLocale(r, requested, getTypeOption(options, "numberingSystem"));
            r.styleName = getOption(options, "style", TEXT_STYLE, "long");
            r.style = TEXT_STYLE[r.styleName];
            r.numeric = getOption(options, "numeric", NUMERIC, "always");
            r.format = plainNumberFormat(r, { __proto__: null, numberingSystem: r.numberingSystem });
            return makeRecord(proto, r);
        }, SERVICE_STATICS, {
            format(value, unit) {
                const r = slots(this, "RelativeTimeFormat");
                value = +value;
                return joinParts(relativeParts(r, value, toStr(unit)));
            },
            formatToParts(value, unit) {
                const r = slots(this, "RelativeTimeFormat");
                value = +value;
                return partsArray(relativeParts(r, value, toStr(unit)), "unit");
            },
            resolvedOptions() {
                const r = slots(this, "RelativeTimeFormat");
                return { locale: r.locale, style: r.styleName, numeric: r.numeric, numberingSystem: r.numberingSystem };
            },
        }, {});

        // --- Intl.DurationFormat ---

        const DURATION_STYLE = { __proto__: null, long: true, short: true, narrow: true, digital: true };
        const CLOCK_STYLE = { __proto__: null, long: true, short: true, narrow: true, numeric: true, "2-digit": true };
        const SMALL_STYLE = { __proto__: null, long: true, short: true, narrow: true, numeric: true };
        const DISPLAY = { __proto__: null, auto: true, always: true };
        const DURATION_UNITS = ["years", "months", "weeks", "days", "hours", "minutes", "seconds", "milliseconds", "microseconds", "nanoseconds"];
        // The style "numeric" of what is less than a second makes it a fraction of the seconds
        const FRACTIONAL_STYLE = "fractional";
        const isClockStyle = (style) => style === "numeric" || style === "2-digit";
        function durationUnit(options, index, base, previous) {
            const unit = DURATION_UNITS[index];
            const isSmall = index > 6;
            const isMinuteOrSecond = index === 5 || index === 6;
            const numericBefore = previous === FRACTIONAL_STYLE || isClockStyle(previous);
            let style = getOption(options, unit, index < 4 ? TEXT_STYLE : isSmall ? SMALL_STYLE : CLOCK_STYLE, undefined);
            let shown = "always";
            if (style === undefined) {
                if (base === "digital") {
                    style = index < 4 ? "short" : isMinuteOrSecond ? "2-digit" : "numeric";
                    if (index < 4 || isSmall) shown = "auto";
                } else if (numericBefore) {
                    style = "numeric";
                    if (!isMinuteOrSecond) shown = "auto";
                } else {
                    style = base;
                    shown = "auto";
                }
            }
            if (style === "numeric" && isSmall) {
                style = FRACTIONAL_STYLE;
                shown = "auto";
            }
            const display = getOption(options, unit + "Display", DISPLAY, shown);
            if ((display === "always" && style === FRACTIONAL_STYLE) || (previous === FRACTIONAL_STYLE && style !== FRACTIONAL_STYLE)
                || (isClockStyle(previous) && style !== FRACTIONAL_STYLE && !isClockStyle(style))) {
                throw rangeError("The options for '" + unit + "' don't fit those of the unit before it");
            }
            if (isMinuteOrSecond && isClockStyle(previous)) style = "2-digit";
            return { __proto__: null, style, display };
        }
        // The seconds, milliseconds or microseconds with the smaller units as a fraction
        function withFraction(duration, index) {
            let ns = 0n;
            for (let i = index; i < 10; i++) ns = ns * 1000n + BigIntCtor(duration[DURATION_UNITS[i]]);
            return shifted(decimalFromText(`${ns}`), (index - 9) * 3);
        }
        function durationParts(r, duration) {
            const isNegative = durationSign(duration) < 0;
            // Each entry of the list has the parts of one element
            const list = newList();
            let current;
            let first = true;
            const { separator } = wordsOf(r.base);
            for (let i = 0; i < 10; i++) {
                const unit = DURATION_UNITS[i];
                const { style, display } = r.units[i];
                let value = decimalFromNumber(duration[unit]);
                const options = { __proto__: null, numberingSystem: r.numberingSystem };
                let done = false;
                if (i >= 6 && i < 9 && r.units[i + 1].style === FRACTIONAL_STYLE) {
                    value = withFraction(duration, i);
                    options.maximumFractionDigits = r.fractionalDigits === undefined ? 9 : r.fractionalDigits;
                    options.minimumFractionDigits = r.fractionalDigits === undefined ? 0 : r.fractionalDigits;
                    options.roundingMode = "trunc";
                    done = true;
                }
                let required = false;
                if (i === 5 && current !== undefined) {
                    required = r.units[6].display === "always" || duration.seconds !== 0 || duration.milliseconds !== 0
                        || duration.microseconds !== 0 || duration.nanoseconds !== 0;
                }
                if (value.digits !== "" || display !== "auto" || required) {
                    if (first) {
                        // Only the first number shows the sign
                        if (value.digits === "" && isNegative) value = decimal(true, "", 0);
                        else if (value.digits === "") value = decimal(false, "", 0);
                        first = false;
                    } else {
                        options.signDisplay = "never";
                    }
                    const isClock = isClockStyle(style);
                    if (style === "2-digit") options.minimumIntegerDigits = 2;
                    if (isClock) {
                        options.useGrouping = false;
                    } else {
                        options.style = "unit";
                        options.unit = slice(unit, 0, -1);
                        options.unitDisplay = style;
                    }
                    const parts = numberParts(plainNumberFormat(r, options), value, false);
                    let target = current;
                    if (target === undefined) {
                        target = newList();
                        list[list.length++] = target;
                        if (isClock) current = target;
                    } else {
                        target[target.length++] = part("literal", separator);
                    }
                    for (let k = 0; k < parts.length; k++) {
                        parts[k].unit = slice(unit, 0, -1);
                        target[target.length++] = parts[k];
                    }
                }
                if (done) break;
            }
            const texts = newList();
            for (let i = 0; i < list.length; i++) texts[texts.length++] = joinParts(list[i]);
            const joined = { __proto__: null, base: r.base, type: 2, style: TEXT_STYLE[r.style === "digital" ? "short" : r.style] };
            const result = newList();
            for (let i = 0; i < list.length; i++) {
                const text = i === 0 ? "" : listSeparator(joined, texts, i);
                if (text !== "") result[result.length++] = part("literal", text);
                for (let k = 0; k < list[i].length; k++) result[result.length++] = list[i][k];
            }
            return result;
        }
        function setDurationFormat(r, locales, options) {
            const requested = canonicalizeLocaleList(locales);
            options = getOptionsObject(options);
            getMatcher(options);
            setNumberLocale(r, requested, getTypeOption(options, "numberingSystem"));
            r.style = getOption(options, "style", DURATION_STYLE, "short");
            r.units = newList();
            let previous = "";
            for (let i = 0; i < 10; i++) {
                const unit = r.units[i] = durationUnit(options, i, r.style, previous);
                if (i > 3) previous = unit.style;
            }
            r.fractionalDigits = getNumberOption(options, "fractionalDigits", 0, 9, undefined);
            return r;
        }
        defineType("DurationFormat", 0, function DurationFormat(locales, options) {
            requireNew(new.target, "DurationFormat");
            const proto = protoFor(new.target, "DurationFormat");
            return makeRecord(proto, setDurationFormat({ __proto__: null, service: "DurationFormat" }, locales, options));
        }, SERVICE_STATICS, {
            format(duration) {
                const r = slots(this, "DurationFormat");
                return joinParts(durationParts(r, toDuration(duration)));
            },
            formatToParts(duration) {
                const r = slots(this, "DurationFormat");
                return partsArray(durationParts(r, toDuration(duration)), "unit");
            },
            resolvedOptions() {
                const r = slots(this, "DurationFormat");
                const result = { __proto__: null, locale: r.locale, numberingSystem: r.numberingSystem, style: r.style };
                for (let i = 0; i < 10; i++) {
                    const { style, display } = r.units[i];
                    result[DURATION_UNITS[i]] = style === FRACTIONAL_STYLE ? "numeric" : style;
                    result[DURATION_UNITS[i] + "Display"] = display;
                }
                result.fractionalDigits = r.fractionalDigits;
                return plainObject(result);
            },
        }, {});
        shared.formatDuration = (duration, locales, options) =>
            joinParts(durationParts(setDurationFormat({ __proto__: null }, locales, options), toDuration(duration)));

        // --- Intl.DisplayNames ---

        const NAME_TYPE = { __proto__: null, language: true, region: true, script: true, currency: true, calendar: true, dateTimeField: true };
        const FALLBACK = { __proto__: null, code: true, none: true };
        const LANGUAGE_DISPLAY = { __proto__: null, dialect: true, standard: true };
        function languageName(r, code) {
            const { names } = wordsOf(r.base);
            const parsed = parseTag(code);
            const { language, script, region, variants } = parsed;
            const isShort = r.style !== "long";
            const nameOf = (tag) => (isShort && names.languageShort[tag]) || names.dialect[tag];
            let name;
            let useScript = script !== undefined;
            let useRegion = region !== undefined;
            // Names like "British English" don't have both
            if (r.languageDisplay === "dialect" && !(useScript && useRegion)) {
                if (useScript) name = nameOf(language + "-" + script);
                if (name !== undefined) useScript = false;
                else if (useRegion) {
                    name = nameOf(language + "-" + region);
                    if (name !== undefined) useRegion = false;
                }
            }
            if (name === undefined) name = (isShort && names.languageShort[language]) || names.language[language];
            if (name === undefined) {
                if (r.fallback === "none") return undefined;
                if (!useScript && !useRegion && variants === undefined) return code;
                name = language;
            }
            let rest = "";
            const add = (text) => {
                rest += (rest === "" ? "" : names.wrap[1]) + text;
            };
            if (useScript) add(names.scriptInside[script] || names.script[script] || script);
            if (useRegion) add(regionName(names, region, isShort) || region);
            if (variants !== undefined) {
                const list = split(upper(variants), "-");
                for (let i = 0; i < list.length; i++) add(list[i]);
            }
            return rest === "" ? name : name + names.wrap[0] + rest + names.wrap[2];
        }
        const regionName = (names, code, isShort) => (isShort && names.regionShort[code]) || names.region[code];
        function displayName(r, code) {
            const invalid = () => rangeError("Invalid code for the type '" + r.type + "': " + code);
            const { type } = r;
            const { names } = wordsOf(r.base);
            let name;
            if (type === "language") {
                const tag = matches(/^[a-z]{2,8}(-[a-z0-9]{2,8})*$/i, code) && !matches(/^([a-z]{4}|root)(-|$)/i, code) ? localeTag(code) : undefined;
                if (tag === undefined) throw invalid();
                code = tag;
                name = languageName(r, code);
            } else if (type === "region") {
                if (!matches(/^([a-z]{2}|\d{3})$/i, code)) throw invalid();
                code = upper(code);
                name = regionName(names, code, r.style !== "long");
            } else if (type === "script") {
                if (!matches(/^[a-z]{4}$/i, code)) throw invalid();
                code = upper(code[0]) + lower(slice(code, 1));
                name = names.script[code];
            } else if (type === "calendar") {
                if (!matches(TYPE, code)) throw invalid();
                code = lower(code);
                name = names.calendar[code];
            } else if (type === "dateTimeField") {
                name = names.field[TEXT_STYLE[r.style]][code];
                if (name === undefined) throw invalid();
            } else {
                if (!matches(/^[a-z]{3}$/i, code)) throw invalid();
                code = upper(code);
                const entry = dataOf(r.base, "currency")[code];
                if (entry !== undefined) {
                    const plural = entry[2];
                    name = entry[3] || (isObj(plural) ? plural.one || plural.other : plural);
                }
            }
            return name === undefined && r.fallback === "code" ? code : name;
        }
        defineType("DisplayNames", 2, function DisplayNames(locales, options) {
            requireNew(new.target, "DisplayNames");
            const proto = protoFor(new.target, "DisplayNames");
            const r = { __proto__: null, service: "DisplayNames" };
            const requested = canonicalizeLocaleList(locales);
            if (options === undefined) throw typeError("The options are required");
            options = getOptionsObject(options);
            getMatcher(options);
            r.style = getOption(options, "style", TEXT_STYLE, "long");
            r.type = getOption(options, "type", NAME_TYPE, undefined);
            if (r.type === undefined) throw typeError("The option 'type' is required");
            r.fallback = getOption(options, "fallback", FALLBACK, "code");
            setLocale(r, requested);
            r.languageDisplay = getOption(options, "languageDisplay", LANGUAGE_DISPLAY, "dialect");
            return makeRecord(proto, r);
        }, SERVICE_STATICS, {
            of(code) {
                const r = slots(this, "DisplayNames");
                return displayName(r, toStr(code));
            },
            resolvedOptions() {
                const r = slots(this, "DisplayNames");
                const { type } = r;
                return plainObject({
                    __proto__: null, locale: r.locale, style: r.style, type, fallback: r.fallback,
                    languageDisplay: type === "language" ? r.languageDisplay : undefined,
                });
            },
        }, {});

        // --- Intl.Collator ---

        const USAGE = { __proto__: null, sort: true, search: true };
        const SENSITIVITY = { __proto__: null, base: 0, accent: 1, case: 2, variant: 3 };
        const COLLATOR_KEYS = ["co", "kf", "kn"];
        const { collators } = common;
        const OWN_ORDER = { __proto__: null };
        for (let i = 0; i < collators.own.length; i++) OWN_ORDER[collators.own[i]] = true;
        function supportsCollation(key, value, locale) {
            if (key === "kn") return value === "true" || value === "false";
            if (key === "kf") return CASE_FIRST[value] === true;
            if (value === "eor") return true;
            const list = collators.collations[parseTag(locale).language];
            for (let i = 0; list !== undefined && i < list.length; i++) {
                if (list[i] === value) return true;
            }
            return false;
        }
        function setCollator(r, locales, options) {
            const requested = canonicalizeLocaleList(locales);
            options = coerceOptions(options);
            r.usage = getOption(options, "usage", USAGE, "sort");
            getMatcher(options);
            const collation = getTypeOption(options, "collation");
            const numeric = getBooleanOption(options, "numeric", undefined);
            const caseFirst = getOption(options, "caseFirst", CASE_FIRST, undefined);
            const resolved = resolveLocale(requested, COLLATOR_KEYS, {
                __proto__: null, co: collation, kn: numeric === undefined ? undefined : `${numeric}`, kf: caseFirst,
            }, supportsCollation);
            const data = dataLocale(resolved.base);
            r.locale = resolved.locale;
            r.collation = resolved.co || "default";
            r.numeric = resolved.kn === "true";
            r.caseFirst = resolved.kf || collators.caseFirst[data] || "false";
            r.sensitivity = getOption(options, "sensitivity", SENSITIVITY, "variant");
            r.ignorePunctuation = getBooleanOption(options, "ignorePunctuation", collators.ignorePunctuation[data] === true);
            // A search in German finds "ä" as "ae"
            const name = resolved.co === "eor" ? "eor" : resolved.co !== undefined ? parseTag(data).language + "-" + resolved.co
                : data === "de" && r.usage === "search" ? "de-phonebk" : data;
            r.order = OWN_ORDER[name] ? name : "root";
            r.bits = SENSITIVITY[r.sensitivity] + (r.ignorePunctuation ? 4 : 0) + (r.numeric ? 8 : 0)
                + (r.caseFirst === "upper" ? 16 : r.caseFirst === "lower" ? 32 : 0);
            return r;
        }
        defineType("Collator", 0, function Collator(locales, options) {
            // It can be called without `new`
            const proto = protoFor(new.target === undefined ? Collator : new.target, "Collator");
            return makeRecord(proto, setCollator({ __proto__: null, service: "Collator" }, locales, options));
        }, SERVICE_STATICS, {
            resolvedOptions() {
                const r = slots(this, "Collator");
                return {
                    locale: r.locale, usage: r.usage, sensitivity: r.sensitivity, ignorePunctuation: r.ignorePunctuation,
                    collation: r.collation, numeric: r.numeric, caseFirst: r.caseFirst,
                };
            },
        }, {
            compare(r) {
                if (r.bound === undefined) r.bound = setMeta((x, y) => collate(r.order, r.bits, toStr(x), toStr(y)), "", 2, false);
                return r.bound;
            },
        });
        shared.compareStrings = (a, b, locales, options) => {
            const r = setCollator({ __proto__: null }, locales, options);
            return collate(r.order, r.bits, a, b);
        };

        // --- Intl.Segmenter ---

        const GRANULARITY = { __proto__: null, grapheme: 0, word: 1, sentence: 2 };
        // The segment that ends at `ends[i]`
        function segmentData(r, i) {
            const index = i === 0 ? 0 : mathTrunc(r.ends[i - 1] / 2);
            const end = r.ends[i];
            const result = { segment: slice(r.string, index, mathTrunc(end / 2)), index, input: r.string };
            if (r.level === 1) createData(result, "isWordLike", end % 2 === 1);
            return result;
        }
        const segmentsProto = objectCreate(objectProto);
        defineMethods(segmentsProto, {
            containing(index) {
                const r = slots(this, "Segments");
                const n = mathTrunc(+index) || 0;
                const { ends } = r;
                if (n < 0 || n >= r.string.length) return undefined;
                // The first segment that ends after the index
                let from = 0;
                let to = ends.length - 1;
                while (from < to) {
                    const middle = mathTrunc((from + to) / 2);
                    if (mathTrunc(ends[middle] / 2) > n) to = middle;
                    else from = middle + 1;
                }
                return segmentData(r, from);
            },
        });
        vmDefineBuiltin(segmentsProto, symIterator, {
            [symIterator]() {
                const { ends, string, level } = slots(this, "Segments");
                return makeRecord(segmentIteratorProto, { __proto__: null, service: "SegmentIterator", ends, string, level, next: 0 });
            },
        }[symIterator], undefined, false);
        const segmentIteratorProto = objectCreate(iteratorProto);
        defineMethods(segmentIteratorProto, {
            next() {
                const r = slots(this, "SegmentIterator");
                if (r.next >= r.ends.length) return { value: undefined, done: true };
                return { value: segmentData(r, r.next++), done: false };
            },
        });
        defineProperty(segmentIteratorProto, symToStringTag, {
            __proto__: null, value: "Segmenter String Iterator", writable: false, enumerable: false, configurable: true,
        });
        defineType("Segmenter", 0, function Segmenter(locales, options) {
            requireNew(new.target, "Segmenter");
            const proto = protoFor(new.target, "Segmenter");
            const r = { __proto__: null, service: "Segmenter" };
            const requested = canonicalizeLocaleList(locales);
            options = getOptionsObject(options);
            getMatcher(options);
            setLocale(r, requested);
            r.granularity = getOption(options, "granularity", GRANULARITY, "grapheme");
            return makeRecord(proto, r);
        }, SERVICE_STATICS, {
            segment(text) {
                const r = slots(this, "Segmenter");
                const string = toStr(text);
                const level = GRANULARITY[r.granularity];
                return makeRecord(segmentsProto, { __proto__: null, service: "Segments", string, level, ends: segments(level, string) });
            },
            resolvedOptions() {
                const r = slots(this, "Segmenter");
                return { locale: r.locale, granularity: r.granularity };
            },
        }, {});

        // The language of the first locale if letters have another case in it
        shared.caseLanguage = (locales) => {
            const requested = canonicalizeLocaleList(locales);
            const { language } = parseTag(requested.length === 0 ? DEFAULT_LOCALE : requested[0]);
            return language === "tr" || language === "az" || language === "lt" ? language : "";
        };

        // --- Functions of Intl ---

        defineMethods(Intl, {
            getCanonicalLocales(locales) {
                return canonicalizeLocaleList(locales);
            },
            supportedValuesOf(key) {
                key = toStr(key);
                const values = localeData("values", key);
                if (values === undefined) throw rangeError("Invalid key: " + key);
                return listOf(undefined, values);
            },
        });
        return Intl;
    }

    const loadTemporal = __vm__.lib.temporal;
    const getIntl = __vm__.lib.lazyGlobal("Intl", () => {
        // Before anything of `Intl` exists, so that what belongs to which of them does not depend on the order
        loadTemporal();
        return load();
    });

    // --- The functions of other objects that depend on the locale ---

    vmDefineBuiltin(Number.prototype, "toLocaleString", {
        toLocaleString(locales = undefined, options = undefined) {
            const value = rApply(numberValueOf, this, []);
            getIntl();
            const { formatPlainNumber } = shared;
            return formatPlainNumber(value, locales, options);
        },
    }.toLocaleString, 0, false);
    // Dates are formatted in parts: 0 is for both, 1 for the date and 2 for the time
    function formatDate(date, what, locales, options) {
        const ms = rApply(dateGetTime, date, []);
        if (ms !== ms) return "Invalid Date";
        getIntl();
        const format = shared.formatDate;
        return format(ms, what, locales, options);
    }
    function stringOf(value) {
        if (value === undefined || value === null) throw new TypeErrorCtor("The receiver is null or undefined");
        return toStr(value);
    }
    function changeCase(value, locales, isUpper) {
        let text = stringOf(value);
        if (locales !== undefined) {
            getIntl();
            const { caseLanguage } = shared;
            const language = caseLanguage(locales);
            if (language !== "") text = localeCase(text, language, isUpper);
        }
        return rApply(isUpper ? strToUpperCase : strToLowerCase, text, []);
    }
    const stringMethods = {
        localeCompare(that) {
            const text = stringOf(this);
            const other = toStr(that);
            const locales = arguments.length > 1 ? arguments[1] : undefined;
            const options = arguments.length > 2 ? arguments[2] : undefined;
            // English has the root order
            if (locales === undefined && options === undefined) return collate("root", 3, text, other);
            getIntl();
            const { compareStrings } = shared;
            return compareStrings(text, other, locales, options);
        },
        toLocaleLowerCase(locales = undefined) {
            return changeCase(this, locales, false);
        },
        toLocaleUpperCase(locales = undefined) {
            return changeCase(this, locales, true);
        },
    };
    vmDefineBuiltin(String.prototype, "localeCompare", stringMethods.localeCompare, 1, false);
    vmDefineBuiltin(String.prototype, "toLocaleLowerCase", stringMethods.toLocaleLowerCase, 0, false);
    vmDefineBuiltin(String.prototype, "toLocaleUpperCase", stringMethods.toLocaleUpperCase, 0, false);
    const dateMethods = {
        toLocaleString(locales = undefined, options = undefined) {
            return formatDate(this, 0, locales, options);
        },
        toLocaleDateString(locales = undefined, options = undefined) {
            return formatDate(this, 1, locales, options);
        },
        toLocaleTimeString(locales = undefined, options = undefined) {
            return formatDate(this, 2, locales, options);
        },
    };
    vmDefineBuiltin(Date.prototype, "toLocaleString", dateMethods.toLocaleString, 0, false);
    vmDefineBuiltin(Date.prototype, "toLocaleDateString", dateMethods.toLocaleDateString, 0, false);
    vmDefineBuiltin(Date.prototype, "toLocaleTimeString", dateMethods.toLocaleTimeString, 0, false);
    __vm__.lib.formatTemporal = (value, kind, locales, options) => {
        getIntl();
        const { formatTemporal } = shared;
        return formatTemporal(value, kind, locales, options);
    };
    vmDefineBuiltin(BigInt.prototype, "toLocaleString", {
        toLocaleString(locales = undefined, options = undefined) {
            const value = rApply(bigIntValueOf, this, []);
            getIntl();
            const { formatNumber } = shared;
            return formatNumber(`${value}`, locales, options);
        },
    }.toLocaleString, 0, false);
})();
