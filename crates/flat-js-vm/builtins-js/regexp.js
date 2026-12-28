// RegExp (ES262 22.2) and the String.prototype methods that dispatch to it.
// `rxMatch` and `rxScan` are the native matcher; everything observable (exec, flags, lastIndex, species) is here.
(function regexpJs() {
    "use strict";
    // Captured before user code can replace them; see scripts/check-vm-builtins.cjs
    const mathMax = Math.max;
    const mathMin = Math.min;
    const numToString = Number.prototype.toString;
    const strCharAt = String.prototype.charAt;
    const strCharCodeAt = String.prototype.charCodeAt;
    const strIndexOf = String.prototype.indexOf;
    const strSlice = String.prototype.slice;
    const strTrim = String.prototype.trim;
    const vmCall = __vm__.call;
    const { isObj, isCallable, toStr, toObj, createData, protoFor, speciesConstructor } = __vm__.lib;
    const rApply = Reflect.apply;
    const is = Object.is;
    const TypeErrorCtor = TypeError;
    const defineProperty = Object.defineProperty;
    const objectCreate = Object.create;
    const setProto = Object.setPrototypeOf;
    const NativeRegExp = RegExp;
    const reProto = NativeRegExp.prototype;
    const strProto = String.prototype;
    const symMatch = Symbol.match;
    const symMatchAll = Symbol.matchAll;
    const symReplace = Symbol.replace;
    const symSearch = Symbol.search;
    const symSplit = Symbol.split;
    const vmDefineBuiltin = __vm__.defineBuiltin;
    // (R, S, lastIndex?, testOnly?) returns undefined when S or lastIndex needs conversion.
    // A successful test skips building the result array but still updates the legacy match.
    const rxMatch = __vm__.regexpMatch;
    // (R, S, mode, arg) with the SCAN_* modes
    const rxScan = __vm__.regexpScan;
    // The flags R was compiled with, or undefined when R is not a RegExp
    const rxFlags = __vm__.regexpFlags;
    // The pattern as it was given, not as `source` shows it
    const rxPattern = __vm__.regexpPattern;
    // (string, search, replacement, all) => string, or undefined if the result is too large
    const replaceText = __vm__.replaceText;
    // Reads a property without running getters
    const peek = __vm__.peek;
    const nativeSplit = strProto.split;

    const SCAN_STRINGS = 0; // every matched string, or null
    const SCAN_REPLACE = 1; // replace the matches with `arg`, which may contain `$1` and so on; undefined if the result is too large
    const SCAN_SPLIT = 2; // split into at most `arg` parts

    function def(obj, name, fn, len) {
        vmDefineBuiltin(obj, name, fn, len, false);
    }
    function toIntOrInf(v) {
        const n = +v;
        return n !== n ? 0 : n - (n % 1 || 0);
    }
    function toLength(v) {
        const n = toIntOrInf(v);
        return n > 0 ? (n < 9007199254740991 ? n : 9007199254740991) : 0;
    }
    function has(flags, flag) {
        return vmCall(strIndexOf, flags, flag) >= 0;
    }
    function isRegExp(v) {
        if (!isObj(v)) return false;
        const matcher = v[symMatch];
        return matcher !== undefined ? !!matcher : rxFlags(v) !== undefined;
    }
    function advance(S, index, unicode) {
        if (unicode && index + 1 < S.length) {
            const a = vmCall(strCharCodeAt, S, index);
            if (a >= 0xD800 && a <= 0xDBFF) {
                const b = vmCall(strCharCodeAt, S, index + 1);
                if (b >= 0xDC00 && b <= 0xDFFF) return index + 2;
            }
        }
        return index + 1;
    }

    // --- RegExp.prototype.exec & test ---
    def(reProto, "exec", function exec(string) {
        const m = rxMatch(this, string);
        if (m !== undefined) return m;
        const S = toStr(string);
        return rxMatch(this, S, toLength(this.lastIndex));
    }, 1);
    const defaultExec = reProto.exec;

    // RegExpExec
    function rxExec(R, S, testOnly) {
        const ex = R.exec;
        if (ex !== defaultExec && isCallable(ex)) {
            const res = rApply(ex, R, [S]);
            if (res !== null && !isObj(res)) {
                throw new TypeErrorCtor("RegExp exec method returned something other than an Object or null");
            }
            return res;
        }
        const m = rxMatch(R, S, undefined, testOnly);
        return m !== undefined ? m : rxMatch(R, S, toLength(R.lastIndex), testOnly);
    }
    // Whether matching R runs no user code, so the native scan gives the same result
    function isPlain(R, flags) {
        return rxFlags(R) === flags && peek(R, "exec") === defaultExec;
    }
    def(reProto, "test", function test(S) {
        if (!isObj(this)) throw new TypeErrorCtor("RegExp.prototype.test requires an object");
        return rxExec(this, typeof S === "string" ? S : toStr(S), true) !== null;
    }, 1);

    def(reProto, "toString", function toString() {
        if (!isObj(this)) throw new TypeErrorCtor("RegExp.prototype.toString requires an object");
        return "/" + toStr(this.source) + "/" + toStr(this.flags);
    }, 0);

    const flagsGetter = function flags() {
        const R = this;
        const original = rxFlags(R, true);
        if (original !== undefined) return original;
        if (!isObj(R)) throw new TypeErrorCtor("RegExp.prototype.flags getter called on non-object");
        let result = "";
        if (R.hasIndices) result += "d";
        if (R.global) result += "g";
        if (R.ignoreCase) result += "i";
        if (R.multiline) result += "m";
        if (R.dotAll) result += "s";
        if (R.unicode) result += "u";
        if (R.unicodeSets) result += "v";
        if (R.sticky) result += "y";
        return result;
    };
    __vm__.setMeta(flagsGetter, "get flags", 0, false);
    defineProperty(reProto, "flags", { get: flagsGetter, enumerable: false, configurable: true });

    // --- RegExp constructor ---
    const RegExpCtor = function RegExp(pattern, flags) {
        const patternIsRegExp = isRegExp(pattern);
        const newTarget = new.target !== undefined ? new.target : RegExpCtor;
        if (new.target === undefined && patternIsRegExp && flags === undefined && pattern.constructor === newTarget) {
            return pattern;
        }
        let P = pattern;
        let F = flags;
        const ownFlags = rxFlags(pattern);
        if (ownFlags !== undefined) {
            P = rxPattern(pattern);
            if (F === undefined) F = ownFlags;
        } else if (patternIsRegExp) {
            P = pattern.source;
            if (F === undefined) F = pattern.flags;
        }
        const proto = newTarget === RegExpCtor ? undefined : protoFor(newTarget, reProto);
        const pStr = P === undefined ? "" : toStr(P);
        const re = new NativeRegExp(pStr, F === undefined ? "" : toStr(F), newTarget !== RegExpCtor);
        if (proto !== undefined && proto !== reProto) setProto(re, proto);
        return re;
    };
    // RegExpCreate: also turns a RegExp into a pattern string
    function regExpCreate(P, F) {
        return new NativeRegExp(P === undefined ? "" : toStr(P), F, false);
    }
    __vm__.setMeta(RegExpCtor, "RegExp", 2, true);
    defineProperty(RegExpCtor, "prototype", { value: reProto, writable: false, enumerable: false, configurable: false });
    defineProperty(reProto, "constructor", { value: RegExpCtor, writable: true, enumerable: false, configurable: true });
    defineProperty(RegExpCtor, Symbol.species, Object.getOwnPropertyDescriptor(NativeRegExp, Symbol.species));
    defineProperty(globalThis, "RegExp", { value: RegExpCtor, writable: true, enumerable: false, configurable: true });

    // --- RegExp.escape ---
    const controlEscapes = { __proto__: null, "\t": "\\t", "\n": "\\n", "\v": "\\v", "\f": "\\f", "\r": "\\r" };
    const hex = (n, width) => {
        let s = vmCall(numToString, n, 16);
        while (s.length < width) s = "0" + s;
        return s;
    };
    def(RegExpCtor, "escape", function escape(S) {
        if (typeof S !== "string") throw new TypeErrorCtor("RegExp.escape requires a string argument");
        let out = "";
        for (let i = 0; i < S.length; i++) {
            const ch = vmCall(strCharAt, S, i);
            const code = vmCall(strCharCodeAt, S, i);
            const alnum = code >= 48 && code <= 57 || code >= 65 && code <= 90 || code >= 97 && code <= 122;
            if (alnum) {
                out += i === 0 ? "\\x" + hex(code, 2) : ch;
            } else if (vmCall(strIndexOf, "^$\\.*+?()[]{}|/", ch) >= 0) {
                out += "\\" + ch;
            } else if (controlEscapes[ch] !== undefined) {
                out += controlEscapes[ch];
            } else if (code >= 0xD800 && code <= 0xDFFF) {
                if (advance(S, i, true) === i + 2) {
                    out += ch + vmCall(strCharAt, S, ++i);
                } else {
                    out += "\\u" + hex(code, 4);
                }
            } else if (vmCall(strIndexOf, ",-=<>#&!%:;@~'`\"", ch) >= 0 || code > 32 && vmCall(strTrim, ch) === "" || code === 32) {
                out += code <= 0xFF ? "\\x" + hex(code, 2) : "\\u" + hex(code, 4);
            } else {
                out += ch;
            }
        }
        return out;
    }, 1);

    // --- Symbol methods ---
    def(reProto, symMatch, function (string) {
        if (!isObj(this)) throw new TypeErrorCtor("RegExp.prototype[@@match] requires an object");
        const S = toStr(string);
        const flags = toStr(this.flags);
        if (!has(flags, "g")) return rxExec(this, S);
        const unicode = has(flags, "u") || has(flags, "v");
        this.lastIndex = 0;
        if (isPlain(this, flags)) return rxScan(this, S, SCAN_STRINGS);
        const out = [];
        for (let n = 0; ; n++) {
            const m = rxExec(this, S);
            if (m === null) return n === 0 ? null : out;
            const str = toStr(m[0]);
            createData(out, n, str);
            if (str === "") this.lastIndex = advance(S, toLength(this.lastIndex), unicode);
        }
    }, 1);

    def(reProto, symSearch, function (string) {
        if (!isObj(this)) throw new TypeErrorCtor("RegExp.prototype[@@search] requires an object");
        const S = toStr(string);
        const previous = this.lastIndex;
        if (!is(previous, 0)) this.lastIndex = 0;
        const m = rxExec(this, S);
        if (!is(this.lastIndex, previous)) this.lastIndex = previous;
        return m === null ? -1 : m.index;
    }, 1);

    function getSubstitution(matched, str, pos, captures, repl, named) {
        let out = "";
        const len = repl.length;
        let i = 0;
        while (true) {
            const at = vmCall(strIndexOf, repl, "$", i);
            if (at < 0 || at + 1 >= len) return out + vmCall(strSlice, repl, i);
            out += vmCall(strSlice, repl, i, at);
            i = at + 2;
            const next = vmCall(strCharAt, repl, at + 1);
            if (next === "$") {
                out += "$";
            } else if (next === "&") {
                out += matched;
            } else if (next === "`") {
                out += vmCall(strSlice, str, 0, pos);
            } else if (next === "'") {
                out += vmCall(strSlice, str, pos + matched.length);
            } else if (next >= "0" && next <= "9") {
                const d2 = vmCall(strCharAt, repl, i);
                let n = +next;
                if (d2 >= "0" && d2 <= "9" && n * 10 + +d2 >= 1 && n * 10 + +d2 <= captures.length) {
                    n = n * 10 + +d2;
                    i++;
                }
                if (n >= 1 && n <= captures.length) {
                    if (captures[n - 1] !== undefined) out += captures[n - 1];
                } else {
                    out += "$" + next;
                }
            } else if (next === "<" && named !== undefined && vmCall(strIndexOf, repl, ">", i) >= 0) {
                const end = vmCall(strIndexOf, repl, ">", i);
                const capture = named[vmCall(strSlice, repl, i, end)];
                if (capture !== undefined) out += toStr(capture);
                i = end + 1;
            } else {
                out += "$";
                i = at + 1;
            }
        }
    }

    def(reProto, symReplace, function (string, replaceValue) {
        if (!isObj(this)) throw new TypeErrorCtor("RegExp.prototype[@@replace] requires an object");
        const S = toStr(string);
        const functional = isCallable(replaceValue);
        const repl = functional ? "" : toStr(replaceValue);
        const flags = toStr(this.flags);
        const global = has(flags, "g");
        const unicode = has(flags, "u") || has(flags, "v");
        if (global) this.lastIndex = 0;
        if (!functional && (global || !has(flags, "y")) && isPlain(this, flags) && (global || typeof this.lastIndex === "number")) {
            const replaced = rxScan(this, S, SCAN_REPLACE, repl);
            if (replaced !== undefined) return replaced;
        }
        const results = [];
        let count = 0;
        while (true) {
            const m = rxExec(this, S);
            if (m === null) break;
            createData(results, count++, m);
            if (!global) break;
            if (toStr(m[0]) === "") this.lastIndex = advance(S, toLength(this.lastIndex), unicode);
        }
        let out = "";
        let next = 0;
        for (let i = 0; i < count; i++) {
            const m = results[i];
            const nCaptures = toLength(m.length) - 1;
            const matched = toStr(m[0]);
            const pos = mathMax(mathMin(toIntOrInf(m.index), S.length), 0);
            const captures = [];
            for (let n = 1; n <= nCaptures; n++) {
                const c = m[n];
                createData(captures, n - 1, c === undefined ? c : toStr(c));
            }
            let named = m.groups;
            let replacement;
            if (functional) {
                const args = [matched];
                let n = 1;
                for (; n <= nCaptures; n++) createData(args, n, captures[n - 1]);
                createData(args, n++, pos);
                createData(args, n++, S);
                if (named !== undefined) createData(args, n, named);
                replacement = toStr(rApply(replaceValue, undefined, args));
            } else {
                if (named !== undefined) named = toObj(named);
                replacement = getSubstitution(matched, S, pos, captures, repl, named);
            }
            if (pos >= next) {
                out += vmCall(strSlice, S, next, pos) + replacement;
                next = pos + matched.length;
            }
        }
        return next >= S.length ? out : out + vmCall(strSlice, S, next);
    }, 2);

    def(reProto, symSplit, function (string, limit) {
        if (!isObj(this)) throw new TypeErrorCtor("RegExp.prototype[@@split] requires an object");
        const S = toStr(string);
        const C = speciesConstructor(this, RegExpCtor);
        const flags = toStr(this.flags);
        const unicode = has(flags, "u") || has(flags, "v");
        const splitterFlags = has(flags, "y") ? flags : flags + "y";
        let splitter;
        if (C === RegExpCtor && rxFlags(this) !== undefined) {
            this[symMatch]; // observable: creating the splitter reads it
            if ((limit === undefined || typeof limit === "number") && rxFlags(this) === flags && peek(reProto, "exec") === defaultExec) {
                return rxScan(this, S, SCAN_SPLIT, limit === undefined ? 4294967295 : limit >>> 0);
            }
            splitter = new NativeRegExp(rxPattern(this), splitterFlags, false);
        } else {
            splitter = new C(this, splitterFlags);
        }
        const out = [];
        let n = 0;
        const lim = limit === undefined ? 4294967295 : limit >>> 0;
        if (lim === 0) return out;
        const size = S.length;
        if (size === 0) {
            if (rxExec(splitter, S) === null) createData(out, 0, S);
            return out;
        }
        let p = 0;
        let q = 0;
        while (q < size) {
            splitter.lastIndex = q;
            const m = rxExec(splitter, S);
            const e = m === null ? p : mathMin(toLength(splitter.lastIndex), size);
            if (e === p) {
                q = advance(S, q, unicode);
                continue;
            }
            createData(out, n++, vmCall(strSlice, S, p, q));
            if (n === lim) return out;
            p = e;
            const nCaptures = toLength(m.length) - 1;
            for (let i = 1; i <= nCaptures; i++) {
                createData(out, n++, m[i]);
                if (n === lim) return out;
            }
            q = p;
        }
        createData(out, n, vmCall(strSlice, S, p));
        return out;
    }, 2);

    const iterState = __vm__.states.regexpStringIterator || (__vm__.states.regexpStringIterator = new WeakMap());
    const getState = WeakMap.prototype.get;
    const setState = WeakMap.prototype.set;
    const RegExpStringIteratorPrototype = objectCreate(Iterator.prototype);
    defineProperty(RegExpStringIteratorPrototype, Symbol.toStringTag, {
        value: "RegExp String Iterator", writable: false, enumerable: false, configurable: true,
    });
    def(RegExpStringIteratorPrototype, "next", function next() {
        const st = isObj(this) ? rApply(getState, iterState, [this]) : undefined;
        if (st === undefined) {
            throw new TypeErrorCtor("RegExp String Iterator.prototype.next called on incompatible receiver");
        }
        if (st.done) return { value: undefined, done: true };
        const m = rxExec(st.matcher, st.str);
        if (m === null) {
            st.done = true;
            return { value: undefined, done: true };
        }
        if (!st.global) {
            st.done = true;
        } else if (toStr(m[0]) === "") {
            st.matcher.lastIndex = advance(st.str, toLength(st.matcher.lastIndex), st.unicode);
        }
        return { value: m, done: false };
    }, 0);
    def(reProto, symMatchAll, function (string) {
        if (!isObj(this)) throw new TypeErrorCtor("RegExp.prototype[@@matchAll] requires an object");
        const S = toStr(string);
        const C = speciesConstructor(this, RegExpCtor);
        const flags = toStr(this.flags);
        const matcher = new C(this, flags);
        matcher.lastIndex = toLength(this.lastIndex);
        const iter = objectCreate(RegExpStringIteratorPrototype);
        rApply(setState, iterState, [iter, {
            matcher, str: S, global: has(flags, "g"), unicode: has(flags, "u") || has(flags, "v"), done: false,
        }]);
        return iter;
    }, 1);

    // --- String.prototype methods ---
    // The method `v[symbol]` when `v` is an object that has one. Primitives never do: ES2025 skips them.
    function dispatch(self, v, symbol, name) {
        if (self === null || self === undefined) {
            throw new TypeErrorCtor("String.prototype." + name + " called on null or undefined");
        }
        if (!isObj(v)) return undefined;
        const method = v[symbol];
        return method === null ? undefined : method;
    }
    function requireGlobal(v, name) {
        if (!isRegExp(v)) return;
        const flags = v.flags;
        if (flags === undefined || flags === null || !has(toStr(flags), "g")) {
            throw new TypeErrorCtor("String.prototype." + name + " called with a non-global RegExp argument");
        }
    }
    def(strProto, "match", function match(regexp) {
        const matcher = dispatch(this, regexp, symMatch, "match");
        if (matcher !== undefined) return rApply(matcher, regexp, [this]);
        const S = toStr(this);
        return regExpCreate(regexp, "")[symMatch](S); // observable
    }, 1);
    def(strProto, "search", function search(regexp) {
        const searcher = dispatch(this, regexp, symSearch, "search");
        if (searcher !== undefined) return rApply(searcher, regexp, [this]);
        const S = toStr(this);
        return regExpCreate(regexp, "")[symSearch](S); // observable
    }, 1);
    def(strProto, "matchAll", function matchAll(regexp) {
        if (this !== null && this !== undefined && isObj(regexp)) requireGlobal(regexp, "matchAll");
        const matcher = dispatch(this, regexp, symMatchAll, "matchAll");
        if (matcher !== undefined) return rApply(matcher, regexp, [this]);
        const S = toStr(this);
        return regExpCreate(regexp, "g")[symMatchAll](S); // observable
    }, 1);
    def(strProto, "split", function split(separator, limit) {
        const splitter = dispatch(this, separator, symSplit, "split");
        if (splitter !== undefined) return rApply(splitter, separator, [this, limit]);
        const S = toStr(this);
        const lim = limit === undefined ? 4294967295 : limit >>> 0;
        const R = toStr(separator);
        if (lim === 0) return [];
        if (separator === undefined) return [S];
        return rApply(nativeSplit, S, [R, lim]);
    }, 2);
    def(strProto, "replace", function replace(searchValue, replaceValue) {
        const replacer = dispatch(this, searchValue, symReplace, "replace");
        if (replacer !== undefined) return rApply(replacer, searchValue, [this, replaceValue]);
        const S = toStr(this);
        const search = toStr(searchValue);
        const functional = isCallable(replaceValue);
        const repl = functional ? "" : toStr(replaceValue);
        if (!functional) {
            const out = replaceText(S, search, repl, false);
            if (out !== undefined) return out;
        }
        const pos = vmCall(strIndexOf, S, search);
        if (pos < 0) return S;
        const replacement = functional
            ? toStr(replaceValue(search, pos, S))
            : getSubstitution(search, S, pos, [], repl);
        return vmCall(strSlice, S, 0, pos) + replacement + vmCall(strSlice, S, pos + search.length);
    }, 2);
    def(strProto, "replaceAll", function replaceAll(searchValue, replaceValue) {
        if (this !== null && this !== undefined && isObj(searchValue)) requireGlobal(searchValue, "replaceAll");
        const replacer = dispatch(this, searchValue, symReplace, "replaceAll");
        if (replacer !== undefined) return rApply(replacer, searchValue, [this, replaceValue]);
        const S = toStr(this);
        const search = toStr(searchValue);
        const functional = isCallable(replaceValue);
        const repl = functional ? "" : toStr(replaceValue);
        if (!functional) {
            const out = replaceText(S, search, repl, true);
            if (out !== undefined) return out;
        }
        const step = mathMax(search.length, 1);
        let end = 0;
        let out = "";
        let pos = vmCall(strIndexOf, S, search, 0);
        while (pos !== -1) {
            const replacement = functional
                ? toStr(replaceValue(search, pos, S))
                : getSubstitution(search, S, pos, [], repl);
            out += vmCall(strSlice, S, end, pos) + replacement;
            end = pos + search.length;
            if (pos + step > S.length) break;
            pos = vmCall(strIndexOf, S, search, pos + step);
        }
        return end < S.length ? out + vmCall(strSlice, S, end) : out;
    }, 2);
})();
