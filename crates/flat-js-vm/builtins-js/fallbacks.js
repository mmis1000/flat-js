// Conversions that need user code. The native built-ins only take primitives; `setFallback` makes the VM
// call one of these functions instead when an argument or `this` needs JS semantics (see FB_* in heap.rs).
// A fallback converts its inputs and calls the native function with primitives, so it is not entered again.
(function () {
    "use strict";
    const rApply = Reflect.apply;
    const rConstruct = Reflect.construct;
    const ErrorCtor = Error;
    const TypeErrorCtor = TypeError;
    const defineProperty = Object.defineProperty;
    const getProto = Object.getPrototypeOf;
    const setProto = Object.setPrototypeOf;
    const isArray = Array.isArray;
    const toObject = Object;
    const symIterator = Symbol.iterator;
    const symMatch = Symbol.match;
    const symToStringTag = Symbol.toStringTag;
    const setFallback = __vm__.setFallback;
    const BIND = 4096;
    const slotOf = __vm__.slotOf;
    const builtinTag = __vm__.builtinTag;
    const vmDefineBuiltin = __vm__.defineBuiltin;

    const ARG_OBJ = 1;
    const THIS_OBJ = 2;
    const THIS_NOT_ARRAY = 4;
    const CTOR_ITERABLE = 8;
    const ELEM_OBJ = 16;
    const LIST_1 = 32;
    const LIST_2 = 64;
    const HOLES = 128;
    const THIS_PRIM = 256;
    const BIGINT_OK = 512;
    const NOW = 1024;
    const NOT_ITERABLE = 8192;
    const ARG0_OBJ = 16384;

    function def(obj, name, fn, len) {
        vmDefineBuiltin(obj, name, fn, len, false);
    }
    const { isObj, toPrim, toStr, toObj, createData, protoFor, iterate } = __vm__.lib;
    function thisStr(v) {
        if (v === undefined || v === null) throw new TypeErrorCtor("String.prototype method called on null or undefined");
        return toStr(v);
    }
    function toLen(v) {
        const n = +v;
        if (!(n > 0)) return 0;
        return n >= 9007199254740991 ? 9007199254740991 : n - (n % 1);
    }
    // --- The constructors of primitives as callbacks, as in `array.map(String)`. Plain calls convert before the call. ---
    function convertFirst(native, hint) {
        setFallback(native, function (value) {
            value = toPrim(value, hint);
            return new.target === undefined ? native(value) : rConstruct(native, [value], new.target);
        }, ARG0_OBJ);
    }
    convertFirst(String, "string");
    convertFirst(Symbol, "string");
    convertFirst(Symbol.for, "string");
    convertFirst(Number, "number");
    convertFirst(BigInt, "number");

    // --- String.prototype: ToString(this), then each argument in order ---
    // s: string, r: string but not a RegExp, n: number, N: number unless undefined, S: string unless undefined
    function convert(kind, v) {
        if (kind === "n") return +v;
        if (v === undefined && (kind === "N" || kind === "S")) return v;
        if (kind === "N") return +v;
        if (kind === "r" && isObj(v)) {
            const matcher = v[symMatch];
            if (matcher !== undefined ? matcher : slotOf(v) === "RegExp") {
                throw new TypeErrorCtor("First argument must not be a regular expression");
            }
        }
        return toStr(v);
    }
    const strProto = String.prototype;
    function stringMethod(name, kinds) {
        const native = strProto[name];
        setFallback(native, function () {
            const s = thisStr(this);
            const args = [];
            for (let i = 0; i < arguments.length && i < kinds.length; i++) createData(args, i, convert(kinds[i], arguments[i]));
            return rApply(native, s, args);
        }, ARG_OBJ | THIS_OBJ);
    }
    const stringKinds = {
        __proto__: null,
        charAt: "n", charCodeAt: "n", at: "n", codePointAt: "n", slice: "nN", substring: "nN", substr: "nN",
        indexOf: "sn", lastIndexOf: "sn", includes: "rN", startsWith: "rN", endsWith: "rN", repeat: "n",
        normalize: "S", localeCompare: "s", trim: "", trimStart: "", trimEnd: "",
        toLowerCase: "", toUpperCase: "", toLocaleLowerCase: "", toLocaleUpperCase: "",
    };
    for (const name in stringKinds) {
        if (typeof strProto[name] === "function") stringMethod(name, stringKinds[name]);
    }
    const nativeConcat = strProto.concat;
    setFallback(nativeConcat, function () {
        let out = thisStr(this);
        for (let i = 0; i < arguments.length; i++) out += toStr(arguments[i]);
        return out;
    }, ARG_OBJ | THIS_OBJ);
    for (const name of ["padStart", "padEnd"]) {
        const native = strProto[name];
        setFallback(native, function (maxLength, fillString) {
            const s = thisStr(this);
            const len = toLen(maxLength);
            if (len <= s.length) return s;
            return rApply(native, s, [len, fillString === undefined ? " " : toStr(fillString)]);
        }, ARG_OBJ | THIS_OBJ);
    }
    const nativeStrIter = strProto[symIterator];
    setFallback(nativeStrIter, function () {
        return rApply(nativeStrIter, thisStr(this), []);
    }, THIS_OBJ);

    // --- Functions that convert every argument to a number, or a fixed list of kinds ---
    function numeric(obj, name, kinds) {
        const native = obj[name];
        if (typeof native !== "function") return;
        setFallback(native, function () {
            const args = [];
            const n = kinds === undefined ? arguments.length : kinds.length;
            for (let i = 0; i < n && i < arguments.length; i++) {
                createData(args, i, convert(kinds === undefined ? "n" : kinds[i], arguments[i]));
            }
            return rApply(native, this, args);
        }, ARG_OBJ);
    }
    numeric(globalThis, "isNaN", "n");
    numeric(globalThis, "isFinite", "n");
    numeric(globalThis, "parseFloat", "s");
    numeric(globalThis, "parseInt", "sn");
    numeric(String, "fromCharCode");
    numeric(Date, "UTC");
    numeric(Date, "parse", "s");
    const variadic = { __proto__: null, max: true, min: true, hypot: true };
    for (const name of Object.getOwnPropertyNames(Math)) {
        if (typeof Math[name] !== "function" || name === "sumPrecise" || name === "random") continue;
        numeric(Math, name, variadic[name] ? undefined : name === "atan2" || name === "pow" || name === "imul" ? "nn" : "n");
    }
    // Each code point is checked before the next one is converted
    const nativeFromCodePoint = String.fromCodePoint;
    setFallback(nativeFromCodePoint, function () {
        let out = "";
        for (let i = 0; i < arguments.length; i++) out += nativeFromCodePoint(+arguments[i]);
        return out;
    }, ARG_OBJ);

    // --- Date (the only time zone is UTC) ---
    // Date.now pauses the VM until the host supplies the time
    const NativeDate = Date;
    const dateNow = Date.now;
    const dateProto = Date.prototype;
    const dateToString = dateProto.toString;
    const nativeUTC = Date.UTC;
    const nativeParse = Date.parse;
    const nativeSetTime = dateProto.setTime;
    const timeOf = dateProto.getTime;
    setFallback(NativeDate, function () {
        if (new.target === undefined) return rApply(dateToString, new NativeDate(dateNow()), []);
        let t;
        if (arguments.length === 0) t = dateNow();
        else if (arguments.length === 1) {
            t = arguments[0];
            if (slotOf(t) === "Date") t = rApply(timeOf, t, []);
            else {
                t = toPrim(t, "default");
                t = typeof t === "string" ? nativeParse(t) : +t;
            }
        } else t = rApply(nativeUTC, undefined, numbers(arguments, 7));
        const date = new NativeDate(t);
        if (new.target !== NativeDate) setProto(date, protoFor(new.target, dateProto));
        return date;
    }, NOW | ARG_OBJ);
    function numbers(args, max) {
        const out = [];
        for (let i = 0; i < args.length && i < max; i++) createData(out, i, +args[i]);
        return out;
    }
    setFallback(nativeUTC, function () { return rApply(nativeUTC, undefined, numbers(arguments, 7)); }, ARG_OBJ);
    setFallback(nativeParse, function (string) { return nativeParse(toStr(string)); }, ARG_OBJ);
    setFallback(nativeSetTime, function (time) {
        rApply(timeOf, this, []);
        return rApply(nativeSetTime, this, [+time]);
    }, ARG_OBJ);

    const dateFields = ["getUTCFullYear", "getUTCMonth", "getUTCDate", "getUTCHours", "getUTCMinutes", "getUTCSeconds", "getUTCMilliseconds"];
    const dateGetters = [];
    for (let i = 0; i < 7; i++) dateGetters[i] = dateProto[dateFields[i]];
    const MS_400_YEARS = 12622780800000;
    // setX takes up to `count` fields, starting with field number `start`
    function dateSetter(name, start, count) {
        const setter = function () {
            const t = rApply(timeOf, this, []);
            const given = numbers(arguments, count);
            if (given.length === 0) given[0] = NaN;
            if (t !== t && start !== 0) return NaN;
            const old = new NativeDate(t !== t ? 0 : t);
            const f = [];
            for (let i = 0; i < 7; i++) {
                const j = i - start;
                createData(f, i, j >= 0 && j < given.length ? given[j] : rApply(dateGetters[i], old, []));
            }
            // Date.UTC reads the years 0 to 99 as 1900 to 1999
            const y = f[0];
            const shift = y > -1 && y < 100;
            if (shift) createData(f, 0, y + 400);
            const res = rApply(nativeUTC, undefined, f);
            return rApply(nativeSetTime, this, [shift ? res - MS_400_YEARS : res]);
        };
        def(dateProto, "set" + name, setter, count);
        def(dateProto, "setUTC" + name, function () { return rApply(setter, this, arguments); }, count);
    }
    dateSetter("FullYear", 0, 3);
    dateSetter("Month", 1, 2);
    dateSetter("Date", 2, 1);
    dateSetter("Hours", 3, 4);
    dateSetter("Minutes", 4, 3);
    dateSetter("Seconds", 5, 2);
    dateSetter("Milliseconds", 6, 1);

    def(dateProto, "toJSON", function toJSON(key) {
        const O = toObj(this);
        const tv = toPrim(O, "number");
        if (typeof tv === "number" && (tv !== tv || tv === Infinity || tv === -Infinity)) return null;
        return O.toISOString(); // observable
    }, 1);

    const nativeSumPrecise = Math.sumPrecise;
    def(Math, "sumPrecise", function sumPrecise(items) {
        const list = [];
        let n = 0;
        iterate(items, function (v) {
            if (typeof v !== "number") throw new TypeErrorCtor("Math.sumPrecise: element is not a number");
            createData(list, n++, v);
        });
        return nativeSumPrecise(list);
    }, 1);

    const numProto = Number.prototype;
    const numValueOf = numProto.valueOf;
    for (const name of ["toFixed", "toExponential", "toPrecision", "toString"]) {
        const native = numProto[name];
        setFallback(native, function (arg) {
            const n = rApply(numValueOf, this, []);
            return rApply(native, n, [arg === undefined ? arg : +arg]);
        }, ARG_OBJ);
    }

    // --- BigInt ---
    function toBigIntArg(v) {
        const p = toPrim(v, "number");
        if (typeof p === "symbol" || typeof p === "number") throw new TypeErrorCtor("Cannot convert value to a BigInt");
        return p;
    }
    for (const name of ["asIntN", "asUintN"]) {
        const native = BigInt[name];
        setFallback(native, function (bits, bigint) {
            const n = +toPrim(bits, "number");
            // Reject a bad bit count before converting the second argument
            native(n, 0n);
            return native(n, toBigIntArg(bigint));
        }, ARG_OBJ | BIGINT_OK);
    }
    const bigProto = BigInt.prototype;
    const nativeBigToString = bigProto.toString;
    const bigValueOf = bigProto.valueOf;
    setFallback(nativeBigToString, function toString(radix) {
        const b = rApply(bigValueOf, this, []);
        return rApply(nativeBigToString, b, [radix === undefined ? radix : +radix]);
    }, ARG_OBJ);

    // --- ArrayBuffer lengths ---
    for (const name of ["resize", "transfer", "transferToFixedLength"]) {
        const native = ArrayBuffer.prototype[name];
        setFallback(native, function (length) {
            if (slotOf(this) !== "ArrayBuffer") throw new TypeErrorCtor("Receiver is not an ArrayBuffer");
            return rApply(native, this, [+length]);
        }, ARG_OBJ);
    }
    const nativeGrow = SharedArrayBuffer.prototype.grow;
    setFallback(nativeGrow, function (length) {
        if (slotOf(this) !== "SharedArrayBuffer") throw new TypeErrorCtor("Receiver is not a SharedArrayBuffer");
        return rApply(nativeGrow, this, [+length]);
    }, ARG_OBJ);

    // --- Array.prototype on anything but a plain array ---
    const arrProto = Array.prototype;
    const MAX_LEN = 9007199254740991;
    function arrayFallback(name, mode, fn) {
        setFallback(arrProto[name], fn, mode);
    }
    arrayFallback("push", THIS_NOT_ARRAY, function () {
        const O = toObj(this);
        const len = toLen(O.length);
        const n = arguments.length;
        if (len + n > MAX_LEN) throw new TypeErrorCtor("Pushing " + n + " elements on an array-like of length " + len + " is disallowed");
        for (let i = 0; i < n; i++) O[len + i] = arguments[i];
        O.length = len + n;
        return len + n;
    });
    arrayFallback("pop", THIS_NOT_ARRAY | HOLES, function () {
        const O = toObj(this);
        const len = toLen(O.length);
        if (len === 0) {
            O.length = 0;
            return undefined;
        }
        const value = O[len - 1];
        delete O[len - 1];
        O.length = len - 1;
        return value;
    });
    arrayFallback("shift", THIS_NOT_ARRAY | HOLES, function () {
        const O = toObj(this);
        const len = toLen(O.length);
        if (len === 0) {
            O.length = 0;
            return undefined;
        }
        const first = O[0];
        for (let k = 1; k < len; k++) {
            if (k in O) O[k - 1] = O[k];
            else delete O[k - 1];
        }
        delete O[len - 1];
        O.length = len - 1;
        return first;
    });
    arrayFallback("unshift", THIS_NOT_ARRAY | HOLES, function () {
        const O = toObj(this);
        const len = toLen(O.length);
        const n = arguments.length;
        if (n > 0) {
            if (len + n > MAX_LEN) throw new TypeErrorCtor("Invalid array length");
            for (let k = len; k > 0; k--) {
                if (k - 1 in O) O[k + n - 1] = O[k - 1];
                else delete O[k + n - 1];
            }
            for (let i = 0; i < n; i++) O[i] = arguments[i];
        }
        O.length = len + n;
        return len + n;
    });
    arrayFallback("reverse", THIS_NOT_ARRAY | HOLES, function () {
        const O = toObj(this);
        const len = toLen(O.length);
        const middle = (len - (len % 2)) / 2;
        for (let lower = 0; lower < middle; lower++) {
            const upper = len - 1 - lower;
            const hasLower = lower in O;
            const lowerValue = hasLower ? O[lower] : undefined;
            const hasUpper = upper in O;
            const upperValue = hasUpper ? O[upper] : undefined;
            if (hasUpper) O[lower] = upperValue;
            else if (hasLower) delete O[lower];
            if (hasLower) O[upper] = lowerValue;
            else if (hasUpper) delete O[upper];
        }
        return O;
    });
    // Arrays being joined further up the call stack; a cycle joins as ""
    let joining = null;
    function joinWith(O, sep, elementToString) {
        for (let j = joining; j !== null; j = j.up) if (j.O === O) return "";
        const saved = joining;
        joining = { __proto__: null, O, up: saved };
        try {
            const len = toLen(O.length);
            const separator = sep === undefined ? "," : toStr(sep);
            let out = "";
            for (let k = 0; k < len; k++) {
                if (k > 0) out += separator;
                const v = O[k];
                if (v !== undefined && v !== null) out += elementToString(v);
            }
            return out;
        } finally {
            joining = saved;
        }
    }
    arrayFallback("join", ARG_OBJ | THIS_NOT_ARRAY | HOLES | ELEM_OBJ, function (separator) {
        return joinWith(toObj(this), separator, toStr);
    });
    def(arrProto, "toLocaleString", function toLocaleString(locales, options) {
        return joinWith(toObj(this), ",", function (v) { return toStr(v.toLocaleString(locales, options)); }); // observable
    }, 0);

    // --- Function.prototype.apply, Reflect.apply, Reflect.construct with an array-like list ---
    function listFrom(v) {
        if (!isObj(v)) throw new TypeErrorCtor("CreateListFromArrayLike called on non-object");
        const n = toLen(v.length);
        const list = [];
        for (let i = 0; i < n; i++) createData(list, i, v[i]);
        return list;
    }
    setFallback(Function.prototype.apply, function (thisArg, argArray) {
        if (typeof this !== "function") throw new TypeErrorCtor("Function.prototype.apply was called on a value that is not a function");
        return rApply(this, thisArg, listFrom(argArray));
    }, LIST_1);
    setFallback(rApply, function (target, thisArgument, argumentsList) {
        if (typeof target !== "function") throw new TypeErrorCtor("Reflect.apply target is not a function");
        return rApply(target, thisArgument, listFrom(argumentsList));
    }, LIST_2);
    const nativeBind = Function.prototype.bind;
    const getOwnDesc = Object.getOwnPropertyDescriptor;
    const defProp = Object.defineProperty;
    const nativeHasOwn = Object.prototype.hasOwnProperty;
    setFallback(nativeBind, function (thisArg) {
        if (typeof this !== "function") throw new TypeErrorCtor("Bind must be called on a function");
        const bound = nativeBindAll(this, arguments);
        let length = 0;
        if (rApply(nativeHasOwn, this, ["length"])) {
            const n = this.length;
            const extra = arguments.length > 1 ? arguments.length - 1 : 0;
            if (typeof n === "number") length = n === Infinity ? n : Math_max((n === n ? Math_trunc(n) : 0) - extra, 0);
        }
        const name = this.name;
        defProp(bound, "length", { __proto__: null, value: length, writable: false, enumerable: false, configurable: true });
        defProp(bound, "name", { __proto__: null, value: "bound " + (typeof name === "string" ? name : ""), writable: false, enumerable: false, configurable: true });
        return bound;
    }, BIND);
    const Math_max = Math.max;
    const Math_trunc = Math.trunc;
    const nativeBindAll = __vm__.bind;
    setFallback(rConstruct, function (target, argumentsList, newTarget) {
        // An empty list makes the native function check both constructors first, without calling anything
        const nt = arguments.length > 2 ? newTarget : target;
        rConstruct(toObject, [], target);
        rConstruct(toObject, [], nt);
        return rConstruct(target, listFrom(argumentsList), nt);
    }, LIST_1);

    // --- Function constructors: every argument becomes a string first ---
    function functionFallback(Ctor) {
        setFallback(Ctor, function () {
            const args = [];
            for (let i = 0; i < arguments.length; i++) createData(args, i, toStr(arguments[i]));
            return rConstruct(Ctor, args, new.target === undefined ? Ctor : new.target);
        }, ARG_OBJ);
    }
    functionFallback(Function);
    functionFallback(getProto(function* () {}).constructor);
    functionFallback(getProto(async function () {}).constructor);
    functionFallback(getProto(async function* () {}).constructor);

    // --- Map and Set constructors with an iterable ---
    function collectionFallback(Ctor, adderName, isMap) {
        const defaultProto = Ctor.prototype;
        setFallback(Ctor, function (iterable) {
            if (new.target === undefined) throw new TypeErrorCtor("Constructor " + (isMap ? "Map" : "Set") + " requires 'new'");
            const obj = new Ctor();
            if (new.target !== Ctor) setProto(obj, protoFor(new.target, defaultProto));
            const adder = obj[adderName];
            if (typeof adder !== "function") throw new TypeErrorCtor("'" + adderName + "' is not a function");
            iterate(iterable, function (item) {
                if (isMap) {
                    if (!isObj(item)) throw new TypeErrorCtor("Iterator value is not an entry object");
                    const k = item[0];
                    rApply(adder, obj, [k, item[1]]);
                } else {
                    rApply(adder, obj, [item]);
                }
            });
            return obj;
        }, CTOR_ITERABLE);
    }
    collectionFallback(Map, "set", true);
    collectionFallback(Set, "add", false);

    // --- Object.prototype ---
    const objProto = Object.prototype;
    const objectToString = function toString() {
        if (this === undefined) return "[object Undefined]";
        if (this === null) return "[object Null]";
        const O = toObject(this);
        const builtin = builtinTag(O);
        const tag = O[symToStringTag];
        return "[object " + (typeof tag === "string" ? tag : builtin) + "]";
    };
    def(objProto, "toString", objectToString, 0);
    def(objProto, "toLocaleString", function toLocaleString() {
        if (this === undefined || this === null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        return this.toString(); // observable
    }, 0);
    setFallback(objProto.valueOf, function () { return toObj(this); }, THIS_PRIM);
    def(arrProto, "toString", function toString() {
        const O = toObj(this);
        const join = O.join;
        return rApply(typeof join === "function" ? join : objectToString, O, []);
    }, 0);
    // The same function object by definition
    defineProperty(getProto(Uint8Array.prototype), "toString", { value: arrProto.toString, writable: true, enumerable: false, configurable: true });
    const getProtoAccessor = __vm__.setMeta(function () {
        return getProto(toObj(this));
    }, "get __proto__", 0, false);
    const setProtoAccessor = __vm__.setMeta(function (proto) {
        if (this === undefined || this === null) throw new TypeErrorCtor("Object.prototype.__proto__ called on null or undefined");
        if ((proto === null || isObj(proto)) && isObj(this)) setProto(this, proto);
    }, "set __proto__", 1, false);
    defineProperty(objProto, "__proto__", { get: getProtoAccessor, set: setProtoAccessor, enumerable: false, configurable: true });

    function defineHidden(obj, key, value) {
        defProp(obj, key, { __proto__: null, value, writable: true, enumerable: false, configurable: true });
    }
    // Native errors take a string message; the rest needs user code
    function errorFallback(Ctor, isAggregate) {
        const build = isAggregate
            ? function (errors, message, options) { return create(new.target, message, options, errors); }
            : function (message, options) { return create(new.target, message, options); };
        // Without an argument to convert, only a missing `errors` needs this
        function create(newTarget, message, options, errors) {
            const nt = newTarget === undefined ? Ctor : newTarget;
            const proto = nt === Ctor ? defaultProto : protoFor(nt, defaultProto);
            const text = message === undefined ? undefined : toStr(message);
            const err = isAggregate ? setProto(new ErrorCtor(text), defaultProto) : new Ctor(text);
            if (proto !== defaultProto) setProto(err, proto);
            if (isObj(options) && "cause" in options) defineHidden(err, "cause", options.cause);
            if (isAggregate) {
                const list = [];
                let n = 0;
                iterate(errors, (e) => createData(list, n++, e));
                delete err.errors;
                defineHidden(err, "errors", list);
            }
            return err;
        }
        const defaultProto = Ctor.prototype;
        setFallback(Ctor, build, isAggregate ? ARG_OBJ | NOT_ITERABLE : ARG_OBJ);
    }
    errorFallback(Error, false);
    errorFallback(TypeError, false);
    errorFallback(RangeError, false);
    errorFallback(ReferenceError, false);
    errorFallback(SyntaxError, false);
    errorFallback(EvalError, false);
    errorFallback(URIError, false);
    errorFallback(AggregateError, true);

    def(Error.prototype, "toString", function toString() {
        if (!isObj(this)) throw new TypeErrorCtor("Error.prototype.toString requires that 'this' be an Object");
        let name = this.name;
        name = name === undefined ? "Error" : toStr(name);
        let msg = this.message;
        msg = msg === undefined ? "" : toStr(msg);
        if (name === "") return msg;
        return msg === "" ? name : name + ": " + msg;
    }, 0);

    const nativeIsLockFree = Atomics.isLockFree;
    setFallback(nativeIsLockFree, function (size) { return nativeIsLockFree(+size); }, ARG_OBJ);

    // --- URI functions ---
    for (const native of [decodeURI, decodeURIComponent, encodeURI, encodeURIComponent]) {
        setFallback(native, function (uri) { return native(toStr(uri)); }, ARG_OBJ);
    }

    // --- FinalizationRegistry: tokens are tracked, callbacks never run ---
    if (typeof FinalizationRegistry === "function") {
        const WeakMapCtor = WeakMap;
        const wmGet = WeakMap.prototype.get;
        const wmSet = WeakMap.prototype.set;
        const wmDelete = WeakMap.prototype.delete;
        const keyFor = Symbol.keyFor;
        const tokens = new WeakMapCtor();
        const heldWeakly = function (v) {
            return isObj(v) || (typeof v === "symbol" && keyFor(v) === undefined);
        };
        const requireRegistry = function (v) {
            if (slotOf(v) !== "FinalizationRegistry") throw new TypeErrorCtor("Receiver is not a FinalizationRegistry");
        };
        const frProto = FinalizationRegistry.prototype;
        def(frProto, "register", function register(target, heldValue, unregisterToken) {
            requireRegistry(this);
            if (!heldWeakly(target)) throw new TypeErrorCtor("Invalid target for FinalizationRegistry.prototype.register");
            if (target === heldValue) throw new TypeErrorCtor("target and holdings must not be same");
            if (heldWeakly(unregisterToken)) {
                let own = rApply(wmGet, tokens, [this]);
                if (own === undefined) {
                    own = new WeakMapCtor();
                    rApply(wmSet, tokens, [this, own]);
                }
                rApply(wmSet, own, [unregisterToken, true]);
            } else if (unregisterToken !== undefined) {
                throw new TypeErrorCtor("Invalid unregister token");
            }
        }, 2);
        def(frProto, "unregister", function unregister(unregisterToken) {
            requireRegistry(this);
            if (!heldWeakly(unregisterToken)) throw new TypeErrorCtor("Invalid unregister token");
            const own = rApply(wmGet, tokens, [this]);
            return own !== undefined && rApply(wmDelete, own, [unregisterToken]);
        }, 1);
    }

    // --- Globals that are made on first use, because their many objects make every start and collection slower ---
    // Until then the global is an accessor. The functions that would show this load all of them first.
    const markLazy = __vm__.markLazy;
    const defineAccessor = __vm__.defineAccessor;
    const getOwnDescriptor = Object.getOwnPropertyDescriptor;
    const globalObject = globalThis;
    const { revealing } = __vm__;
    const pending = [];
    let pendingCount = 0;
    function markAll(on) {
        for (let i = 0; i < revealing.length; i++) markLazy(revealing[i], on);
    }
    // `load` runs after user code, so it must only use what its file captured before
    __vm__.lib.lazyGlobal = (name, load) => {
        let loaded = false;
        let value;
        const get = () => {
            if (!loaded) {
                value = load();
                loaded = true;
            }
            return value;
        };
        const settle = (v) => {
            markAll(false);
            defineProperty(globalObject, name, { __proto__: null, value: v, writable: true, enumerable: false, configurable: true });
            pendingCount--;
            if (pendingCount > 0) markAll(true);
        };
        const getter = () => {
            settle(get());
            return value;
        };
        defineAccessor(globalObject, name, getter, function (v) {
            if (this === globalObject) return settle(v);
            settle(get());
            this[name] = v; // observable
        });
        pendingCount++;
        createData(pending, pending.length, () => {
            const d = getOwnDescriptor(globalObject, name);
            if (d !== undefined && setProto(d, null).get === getter) settle(get());
        });
        markAll(true);
        return get;
    };
    // GetPrototypeFromConstructor for the classes of such a global. `prototypeOf` makes the global if necessary.
    const { realmHook, realmProto } = __vm__;
    __vm__.lib.lazyPrototypes = (hook, prototypeOf) => {
        __vm__.defineRootHook(hook, prototypeOf);
        return (newTarget, kind) => {
            const proto = newTarget.prototype;
            if (isObj(proto)) return proto;
            realmProto(newTarget, undefined); // Throws for a revoked proxy
            const other = realmHook(newTarget, hook);
            return other(kind);
        };
    };
    // `this` is the native function that was called
    __vm__.defineRootHook("[loadGlobals]", function () {
        markAll(false);
        for (let i = 0; i < pending.length; i++) {
            markAll(false);
            const reveal = pending[i];
            reveal();
        }
        markAll(false);
        return rApply(this, undefined, arguments);
    });
})();
