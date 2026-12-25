// ES262 Annex B: features kept for old web pages. (`__proto__`, `__defineGetter__` and `trimLeft` are in stdlib.)
(function () {
    "use strict";
    // Captured before user code can replace them; see scripts/check-vm-builtins.cjs
    const vmCall = __vm__.call;
    const vmDefineBuiltin = __vm__.defineBuiltin;
    const { isObj, toStr } = __vm__.lib;
    const rApply = Reflect.apply;
    const defineProperty = Object.defineProperty;
    const objectGetOwnPropertyDescriptor = Object.getOwnPropertyDescriptor;
    const TypeErrorCtor = TypeError;
    const NativeDate = Date;
    const RegExpCtor = RegExp;
    const dateProto = Date.prototype;
    const reProto = RegExp.prototype;
    const strProto = String.prototype;
    const numToString = Number.prototype.toString;
    const strCharAt = strProto.charAt;
    const strCharCodeAt = strProto.charCodeAt;
    const strIndexOf = strProto.indexOf;
    const strSlice = strProto.slice;
    const strToUpperCase = strProto.toUpperCase;
    const fromCharCode = String.fromCharCode;

    function def(obj, name, fn, len) {
        vmDefineBuiltin(obj, name, fn, len, false);
    }
    function toIntOrInf(v) {
        const n = +v;
        return n !== n ? 0 : n - (n % 1 || 0);
    }
    function thisStr(v, name) {
        if (v === null || v === undefined) throw new TypeErrorCtor("String.prototype." + name + " called on null or undefined");
        return toStr(v);
    }

    // --- escape and unescape ---
    const UNESCAPED = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789@*_+-./";
    function hex(n, width) {
        let s = vmCall(strToUpperCase, vmCall(numToString, n, 16));
        while (s.length < width) s = "0" + s;
        return s;
    }
    def(globalThis, "escape", function escape(string) {
        const S = toStr(string);
        let out = "";
        let from = 0;
        for (let i = 0; i < S.length; i++) {
            if (vmCall(strIndexOf, UNESCAPED, vmCall(strCharAt, S, i)) >= 0) continue;
            const code = vmCall(strCharCodeAt, S, i);
            out += vmCall(strSlice, S, from, i) + (code < 256 ? "%" + hex(code, 2) : "%u" + hex(code, 4));
            from = i + 1;
        }
        return out + vmCall(strSlice, S, from);
    }, 1);
    // The number in the `width` hexadecimal digits at `i`, or -1
    function parseHex(S, i, width) {
        if (i + width > S.length) return -1;
        let n = 0;
        for (let k = i; k < i + width; k++) {
            const c = vmCall(strCharCodeAt, S, k);
            const d = c >= 48 && c <= 57 ? c - 48 : c >= 65 && c <= 70 ? c - 55 : c >= 97 && c <= 102 ? c - 87 : -1;
            if (d < 0) return -1;
            n = n * 16 + d;
        }
        return n;
    }
    def(globalThis, "unescape", function unescape(string) {
        const S = toStr(string);
        let out = "";
        let from = 0;
        for (let i = vmCall(strIndexOf, S, "%", 0); i >= 0; i = vmCall(strIndexOf, S, "%", i)) {
            const wide = vmCall(strCharAt, S, i + 1) === "u";
            const code = wide ? parseHex(S, i + 2, 4) : parseHex(S, i + 1, 2);
            if (code < 0) {
                i++;
                continue;
            }
            out += vmCall(strSlice, S, from, i) + fromCharCode(code);
            i += wide ? 6 : 3;
            from = i;
        }
        return out + vmCall(strSlice, S, from);
    }, 1);

    // --- String.prototype ---
    def(strProto, "substr", function substr(start, length) {
        const S = thisStr(this, "substr");
        const size = S.length;
        let from = toIntOrInf(start);
        if (from < 0) from = size + from > 0 ? size + from : 0;
        const count = length === undefined ? size : toIntOrInf(length);
        const to = from + count < size ? from + count : size;
        return from < to ? vmCall(strSlice, S, from, to) : "";
    }, 2);
    // CreateHTML
    function html(name, tag, attribute) {
        const make = function (value) {
            const S = thisStr(this, name);
            let open = "<" + tag;
            if (attribute !== "") {
                const V = toStr(value);
                open += " " + attribute + '="';
                let from = 0;
                for (let i = vmCall(strIndexOf, V, '"', 0); i >= 0; i = vmCall(strIndexOf, V, '"', from)) {
                    open += vmCall(strSlice, V, from, i) + "&quot;";
                    from = i + 1;
                }
                open += vmCall(strSlice, V, from) + '"';
            }
            return open + ">" + S + "</" + tag + ">";
        };
        def(strProto, name, make, attribute === "" ? 0 : 1);
    }
    html("anchor", "a", "name");
    html("big", "big", "");
    html("blink", "blink", "");
    html("bold", "b", "");
    html("fixed", "tt", "");
    html("fontcolor", "font", "color");
    html("fontsize", "font", "size");
    html("italics", "i", "");
    html("link", "a", "href");
    html("small", "small", "");
    html("strike", "strike", "");
    html("sub", "sub", "");
    html("sup", "sup", "");

    // --- Date.prototype ---
    const getTime = dateProto.getTime;
    const setTime = dateProto.setTime;
    const getFullYear = dateProto.getFullYear;
    const setFullYear = dateProto.setFullYear;
    def(dateProto, "getYear", function getYear() {
        rApply(getTime, this, []);
        return rApply(getFullYear, this, []) - 1900;
    }, 0);
    def(dateProto, "setYear", function setYear(year) {
        const t = rApply(getTime, this, []);
        const y = +year;
        if (y !== y) return rApply(setTime, this, [NaN]);
        const yi = toIntOrInf(y);
        const date = new NativeDate(t !== t ? 0 : t);
        return rApply(setTime, this, [rApply(setFullYear, date, [yi >= 0 && yi <= 99 ? yi + 1900 : yi])]);
    }, 1);
    defineProperty(dateProto, "toGMTString", {
        value: dateProto.toUTCString, writable: true, enumerable: false, configurable: true,
    });

    // --- RegExp.prototype.compile ---
    const rxFlags = __vm__.regexpFlags;
    const rxInit = __vm__.regexpInit;
    // Whether the RegExp was made by this realm's RegExp itself, not by a subclass
    const rxIsLegacy = __vm__.regexpIsLegacy;
    const sourceGetter = objectGetOwnPropertyDescriptor(reProto, "source").get;
    def(reProto, "compile", function compile(pattern, flags) {
        if (!isObj(this) || rxFlags(this) === undefined) throw new TypeErrorCtor("RegExp.prototype.compile requires a RegExp");
        if (!rxIsLegacy(this)) throw new TypeErrorCtor("RegExp.prototype.compile does not work on subclass instances or in another realm");
        let P = pattern;
        let F = flags;
        const ownFlags = rxFlags(pattern);
        if (ownFlags !== undefined) {
            if (flags !== undefined) throw new TypeErrorCtor("RegExp.prototype.compile: flags given together with a RegExp");
            P = rApply(sourceGetter, pattern, []);
            F = ownFlags;
        }
        P = P === undefined ? "" : toStr(P);
        F = F === undefined ? "" : toStr(F);
        rxInit(this, P, F);
        this.lastIndex = 0;
        return this;
    }, 2);

    // --- Properties of RegExp about the last match ---
    const rxLast = __vm__.regexpLast;
    // What `rxLast` can return, as in regexp.rs
    const LAST_INPUT = 0;
    const LAST_MATCH = 1;
    const LAST_PAREN = 2;
    const LAST_LEFT_CONTEXT = 3;
    const LAST_RIGHT_CONTEXT = 4;
    const LAST_GROUP = 10; // plus the number of the group
    const rxSetInput = __vm__.regexpSetInput;
    function legacy(names, which) {
        for (let i = 0; i < names.length; i++) {
            const name = names[i];
            const get = function () {
                if (this !== RegExpCtor) throw new TypeErrorCtor("RegExp." + name + " getter called on another object");
                return rxLast(which);
            };
            let set;
            if (which === LAST_INPUT) {
                set = function (value) {
                    if (this !== RegExpCtor) throw new TypeErrorCtor("RegExp." + name + " setter called on another object");
                    rxSetInput(toStr(value));
                };
            }
            __vm__.defineAccessor(RegExpCtor, name, get, set);
        }
    }
    legacy(["input", "$_"], LAST_INPUT);
    legacy(["lastMatch", "$&"], LAST_MATCH);
    legacy(["lastParen", "$+"], LAST_PAREN);
    legacy(["leftContext", "$`"], LAST_LEFT_CONTEXT);
    legacy(["rightContext", "$'"], LAST_RIGHT_CONTEXT);
    for (let n = 1; n <= 9; n++) legacy(["$" + n], LAST_GROUP + n);
})();
