// Typed arrays

// --- TypedArray.prototype callback & ES2023 methods ---
const taProtoParent = Object.getPrototypeOf(Uint8Array.prototype);
const taProto = (taProtoParent && taProtoParent !== Object.prototype) ? taProtoParent : Uint8Array.prototype;
if (taProto && taProto !== Object.prototype) {
    const validateTypedArray = __vm__.validateTA;
    const taInfo = __vm__.taInfo;
    // (target, targetIndex, source, sourceIndex, count, forward): false if elements have to be copied one by one
    const copyElements = __vm__.typedArrayCopy;
    const fillElements = __vm__.typedArrayFill;
    const reverseElements = __vm__.typedArrayReverse;
    const joinElements = __vm__.typedArrayJoin;
    // (array, value, from, to, mode); FIND_LAST goes down from `from`. Also in loops.rs
    const findElement = __vm__.typedArrayFind;
    const FIND_FIRST = 0, FIND_LAST = 1, FIND_NAN_TOO = 2;
    const holdsBigInt = (ta) => taInfo(ta, TA_HOLDS_BIGINT);
    const toElement = (ta, v) => taInfo(ta, TA_HOLDS_BIGINT) ? toBigInt(v) : +v;
    // Current length, 0 when the buffer is gone
    const liveLength = (ta) => {
        const n = taInfo(ta, TA_LENGTH);
        return n > 0 ? n : 0;
    };
    __vm__.defineRootHook("[setElement]", (O, P, V) => { O[P] = toElement(O, V); });
    // TypedArrayCreateFromCtor
    function taCreate(Ctor, args, readOnly) {
        const out = rConstruct(Ctor, args);
        const outLen = validateTypedArray(out, !readOnly);
        if (args.length === 1 && typeof args[0] === "number" && outLen < args[0]) {
            throw new TypeErrorCtor("Derived TypedArray constructor created too small array");
        }
        return out;
    }
    // The values of an iterable, without running the iterator of a plain array
    const arrayValues = arrProto.values;
    const arrayIterProto = Object.getPrototypeOf([].values());
    const arrayIterNext = arrayIterProto.next;
    const { moveArrayIterator, peek } = __vm__;
    // A step of an array iterator that reads a getter or a proxy, which may throw or use the iterator itself.
    // The kinds of the Rust constants ARRAY_STEP_*
    const STEP_KEYS = 1, STEP_ENTRIES = 2;
    __vm__.defineRootHook("[arrayStep]", (iter, O, index, kind) => {
        if (index >= toLength(O.length)) {
            moveArrayIterator(iter, -1);
            return { value: undefined, done: true };
        }
        moveArrayIterator(iter, index + 1);
        const value = kind === STEP_KEYS ? index : O[index];
        return { value: kind === STEP_ENTRIES ? [index, value] : value, done: false };
    });
    function valuesOf(obj, method) {
        const list = rawList();
        let n = 0;
        if (method === arrayValues && isArrayFn(obj) && peek(arrayIterProto, "next") === arrayIterNext) {
            for (;; n++) {
                const len = obj.length;
                // The same as `n < toLength(len)`: a proxy may have a length like 2.5, or one that is not a number
                if (!(n + 1 <= (typeof len === "number" ? len : toLength(len)))) return list;
                list[n] = obj[n];
            }
        }
        const rec = openIterator(obj, method);
        for (let v = stepValue(rec); v !== DONE; v = stepValue(rec)) list[n++] = v;
        return list;
    }
    const taCtorByTag = Object.create(null);
    function taSpeciesCreateArgs(exemplar, argsList, readOnly) {
        const defaultCtor = taCtorByTag[taKind(exemplar)];
        const C = exemplar.constructor;
        let ctor;
        if (C === undefined) {
            ctor = defaultCtor;
        } else {
            if (!isObj(C)) {
                throw new TypeErrorCtor("TypedArray constructor is not an object");
            }
            const S = C[symSpecies];
            if (S === undefined || S === null) {
                ctor = defaultCtor;
            } else {
                if (!isConstructor(S)) throw new TypeErrorCtor("Species is not a constructor");
                ctor = S;
            }
        }
        const out = taCreate(ctor, argsList, readOnly);
        if (holdsBigInt(out) !== holdsBigInt(exemplar)) throw new TypeErrorCtor("Content types of the typed arrays differ");
        return out;
    }
    function taSpeciesCreate(exemplar, len) {
        return taSpeciesCreateArgs(exemplar, [len]);
    }
    def(taProto, "forEach", function forEach(cb) {
        const len = validateTypedArray(this);
        if (!isCallable(cb)) throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let i = 0; i < len; i++) vmCall(cb, thisArg, this[i], i, this);
    }, 1);
    def(taProto, "map", function map(cb) {
        const len = validateTypedArray(this);
        if (!isCallable(cb)) throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        const out = taSpeciesCreate(this, len);
        for (let i = 0; i < len; i++) out[i] = vmCall(cb, thisArg, this[i], i, this);
        return out;
    }, 1);
    def(taProto, "filter", function filter(cb) {
        const len = validateTypedArray(this);
        if (!isCallable(cb)) throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        const kept = [];
        for (let i = 0; i < len; i++) {
            const v = this[i];
            if (vmCall(cb, thisArg, v, i, this)) vmCall(arrPush, kept, v);
        }
        const out = taSpeciesCreate(this, kept.length);
        for (let i = 0; i < kept.length; i++) out[i] = kept[i];
        return out;
    }, 1);
    def(taProto, "reduce", function reduce(cb) {
        const len = validateTypedArray(this);
        if (!isCallable(cb)) throw new TypeErrorCtor("Callback is not a function");
        let i = 0;
        let acc;
        if (arguments.length >= 2) {
            acc = arguments[1];
        } else {
            if (len === 0) throw new TypeErrorCtor("Reduce of empty typed array with no initial value");
            acc = this[0];
            i = 1;
        }
        for (; i < len; i++) acc = cb(acc, this[i], i, this);
        return acc;
    }, 1);
    def(taProto, "reduceRight", function reduceRight(cb) {
        const len = validateTypedArray(this);
        if (!isCallable(cb)) throw new TypeErrorCtor("Callback is not a function");
        let i = len - 1;
        let acc;
        if (arguments.length >= 2) {
            acc = arguments[1];
        } else {
            if (len === 0) throw new TypeErrorCtor("Reduce of empty typed array with no initial value");
            acc = this[i--];
        }
        for (; i >= 0; i--) acc = cb(acc, this[i], i, this);
        return acc;
    }, 1);
    def(taProto, "some", function some(cb) {
        const len = validateTypedArray(this);
        if (!isCallable(cb)) throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let i = 0; i < len; i++) if (vmCall(cb, thisArg, this[i], i, this)) return true;
        return false;
    }, 1);
    def(taProto, "every", function every(cb) {
        const len = validateTypedArray(this);
        if (!isCallable(cb)) throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let i = 0; i < len; i++) if (!vmCall(cb, thisArg, this[i], i, this)) return false;
        return true;
    }, 1);
    def(taProto, "find", function find(cb) {
        const len = validateTypedArray(this);
        if (!isCallable(cb)) throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let i = 0; i < len; i++) {
            const v = this[i];
            if (vmCall(cb, thisArg, v, i, this)) return v;
        }
        return undefined;
    }, 1);
    def(taProto, "findIndex", function findIndex(cb) {
        const len = validateTypedArray(this);
        if (!isCallable(cb)) throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let i = 0; i < len; i++) if (vmCall(cb, thisArg, this[i], i, this)) return i;
        return -1;
    }, 1);
    def(taProto, "findLast", function findLast(cb) {
        const len = validateTypedArray(this);
        if (!isCallable(cb)) throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let i = len - 1; i >= 0; i--) {
            const v = this[i];
            if (vmCall(cb, thisArg, v, i, this)) return v;
        }
        return undefined;
    }, 1);
    def(taProto, "findLastIndex", function findLastIndex(cb) {
        const len = validateTypedArray(this);
        if (!isCallable(cb)) throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let i = len - 1; i >= 0; i--) if (vmCall(cb, thisArg, this[i], i, this)) return i;
        return -1;
    }, 1);
    def(taProto, "sort", function sort(comparefn) {
        if (comparefn !== undefined && !isCallable(comparefn)) {
            throw new TypeErrorCtor("The comparison function must be either a function or undefined");
        }
        const len = validateTypedArray(this, true);
        if (comparefn === undefined) {
            vmSortTypedArray(this);
            return this;
        }
        let items = rawList();
        for (let i = 0; i < len; i++) items[i] = this[i];
        items = mergeSort(items, len, (a, b) => +comparefn(a, b));
        for (let i = 0; i < len; i++) this[i] = items[i];
        return this;
    }, 1);
    function taDefaultCtor(exemplar) {
        return taCtorByTag[taKind(exemplar)];
    }
    def(taProto, "toSorted", function toSorted(comparefn) {
        if (comparefn !== undefined && !isCallable(comparefn)) {
            throw new TypeErrorCtor("The comparison function must be either a function or undefined");
        }
        const len = validateTypedArray(this);
        const C = taDefaultCtor(this);
        const copy = new C(len);
        copyElements(copy, 0, this, 0, len);
        return vmCall(taSort, copy, comparefn);
    }, 1);
    def(taProto, "toReversed", function toReversed() {
        const len = validateTypedArray(this);
        const C = taDefaultCtor(this);
        const copy = new C(len);
        copyElements(copy, 0, this, 0, len);
        reverseElements(copy);
        return copy;
    }, 0);
    def(taProto, "at", function at(index) {
        const len = validateTypedArray(this);
        let k = toIntOrInf(index);
        if (k < 0) k += len;
        if (k < 0 || k >= len) return undefined;
        return this[k];
    }, 1);
    def(taProto, "with", function withMethod(index, value) {
        const len = validateTypedArray(this);
        let k = toIntOrInf(index);
        if (k < 0) k += len;
        const val = toElement(this, value);
        const curLen = liveLength(this);
        if (k < 0 || k >= curLen) throw new RangeErrorCtor("Invalid typed array index");
        const C = taDefaultCtor(this);
        const out = new C(len);
        copyElements(out, 0, this, 0, len);
        out[k] = val;
        return out;
    }, 2);
    def(taProto, "indexOf", function indexOf(searchElement, fromIndex) {
        const len = validateTypedArray(this);
        if (len === 0) return -1;
        const n = arguments.length >= 2 ? toIntOrInf(fromIndex) : 0;
        if (n >= len) return -1;
        let k = n >= 0 ? n : len + n;
        if (k < 0) k = 0;
        const end = mathMin(len, liveLength(this));
        return findElement(this, searchElement, k, end, FIND_FIRST);
    }, 1);
    def(taProto, "lastIndexOf", function lastIndexOf(searchElement, fromIndex) {
        const len = validateTypedArray(this);
        if (len === 0) return -1;
        const n = arguments.length >= 2 ? toIntOrInf(fromIndex) : len - 1;
        const k = mathMin(n >= 0 ? (n < len - 1 ? n : len - 1) : len + n, liveLength(this) - 1);
        return k < 0 ? -1 : findElement(this, searchElement, k, 0, FIND_LAST);
    }, 1);
    def(taProto, "includes", function includes(searchElement, fromIndex) {
        const len = validateTypedArray(this);
        if (len === 0) return false;
        const n = arguments.length >= 2 ? toIntOrInf(fromIndex) : 0;
        if (n >= len) return false;
        let k = n >= 0 ? n : len + n;
        if (k < 0) k = 0;
        // Elements that a conversion above removed read as undefined
        if (searchElement === undefined) return mathMax(k, liveLength(this)) < len;
        return findElement(this, searchElement, k, len, FIND_NAN_TOO) >= 0;
    }, 1);
    def(taProto, "join", function join(separator) {
        const len = validateTypedArray(this);
        const sep = separator === undefined ? "," : toStr(separator);
        if (liveLength(this) === len) {
            const text = joinElements(this, sep);
            if (text !== undefined) return text;
        }
        let out = "";
        for (let i = 0; i < len; i++) {
            if (i > 0) out += sep;
            const el = this[i];
            if (el !== undefined) out += "" + el;
        }
        return out;
    }, 1);
    def(taProto, "reverse", function reverse() {
        validateTypedArray(this, true);
        reverseElements(this);
        return this;
    }, 0);
    def(taProto, "fill", function fill(value, start, end) {
        const len = validateTypedArray(this, true);
        const val = toElement(this, value);
        let k = start === undefined ? 0 : toIntOrInf(start);
        k = k < 0 ? mathMax(len + k, 0) : mathMin(k, len);
        let fin = end === undefined ? len : toIntOrInf(end);
        fin = fin < 0 ? mathMax(len + fin, 0) : mathMin(fin, len);
        const curLen = validateTypedArray(this);
        if (fin > curLen) fin = curLen;
        if (k < fin) fillElements(this, val, k, fin);
        return this;
    }, 1);
    def(taProto, "copyWithin", function copyWithin(target, start, end) {
        const len = validateTypedArray(this, true);
        let to = toIntOrInf(target);
        to = to < 0 ? mathMax(len + to, 0) : mathMin(to, len);
        let from = toIntOrInf(start);
        from = from < 0 ? mathMax(len + from, 0) : mathMin(from, len);
        let fin = end === undefined ? len : toIntOrInf(end);
        fin = fin < 0 ? mathMax(len + fin, 0) : mathMin(fin, len);
        let count = mathMin(fin - from, len - to);
        if (count > 0) {
            const curLen = validateTypedArray(this);
            if (from + count > curLen) count = curLen - from;
            if (to + count > curLen) count = curLen - to;
            if (count > 0) copyElements(this, to, this, from, count);
        }
        return this;
    }, 2);
    const taBuffer = Object.getOwnPropertyDescriptor(taProto, "buffer").get;
    const taTag = Object.getOwnPropertyDescriptor(taProto, Symbol.toStringTag).get;
    def(taProto, "subarray", function subarray(begin, end) {
        const buffer = rApply(taBuffer, this, []);
        const srcLen = liveLength(this);
        const bpe = taCtorByTag[rApply(taTag, this, [])].BYTES_PER_ELEMENT;
        const k = clampIndex(begin, srcLen);
        const fin = end === undefined ? srcLen : clampIndex(end, srcLen);
        const args = [buffer, taInfo(this, TA_BYTE_OFFSET) + k * bpe];
        if (!taInfo(this, TA_TRACKS_LENGTH) || end !== undefined) createData(args, 2, fin > k ? fin - k : 0);
        return taSpeciesCreateArgs(this, args, true);
    }, 2);
    def(taProto, "slice", function slice(start, end) {
        const len = validateTypedArray(this);
        let k = start === undefined ? 0 : toIntOrInf(start);
        k = k < 0 ? mathMax(len + k, 0) : mathMin(k, len);
        let fin = end === undefined ? len : toIntOrInf(end);
        fin = fin < 0 ? mathMax(len + fin, 0) : mathMin(fin, len);
        const count = mathMax(fin - k, 0);
        const out = taSpeciesCreate(this, count);
        if (count > 0) {
            const curLen = validateTypedArray(this);
            if (!copyElements(out, 0, this, k, count, true)) {
                for (let i = 0; i < count && k + i < curLen; i++) out[i] = this[k + i];
            }
        }
        return out;
    }, 2);
    def(taProto, "set", function set(source, offset) {
        if (slotOf(this) !== "TypedArray") throw new TypeErrorCtor("TypedArray.prototype.set called on incompatible receiver");
        if (taInfo(this, TA_IMMUTABLE)) throw new TypeErrorCtor("Cannot write to an immutable ArrayBuffer");
        const targetOffset = toIntOrInf(offset);
        if (targetOffset < 0) throw new RangeErrorCtor("offset is out of bounds");
        const targetLen = validateTypedArray(this);
        if (slotOf(source) === "TypedArray") {
            const srcLen = validateTypedArray(source);
            if (holdsBigInt(this) !== holdsBigInt(source)) throw new TypeErrorCtor("Cannot mix BigInt and other types");
            if (srcLen + targetOffset > targetLen) throw new RangeErrorCtor("Source is too large");
            copyElements(this, targetOffset, source, 0, srcLen);
        } else {
            const src = toObj(source);
            const srcLen = toLength(src.length);
            if (srcLen + targetOffset > targetLen) throw new RangeErrorCtor("Source is too large");
            for (let i = 0; i < srcLen; i++) this[targetOffset + i] = src[i];
        }
    }, 1);
    def(taProto, "toLocaleString", function toLocaleString(locales, options) {
        const len = validateTypedArray(this);
        let out = "";
        for (let i = 0; i < len; i++) {
            if (i > 0) out += ",";
            const el = this[i];
            if (el !== undefined && el !== null) {
                out += toStr(el.toLocaleString(locales, options)); // observable
            }
        }
        return out;
    }, 0);
    const arrKeysFn = arrProto.keys;
    const arrValuesFn = arrProto.values;
    const arrEntriesFn = arrProto.entries;
    def(taProto, "keys", function keys() {
        validateTypedArray(this);
        return vmCall(arrKeysFn, this);
    }, 0);
    def(taProto, "values", function values() {
        validateTypedArray(this);
        return vmCall(arrValuesFn, this);
    }, 0);
    def(taProto, "entries", function entries() {
        validateTypedArray(this);
        return vmCall(arrEntriesFn, this);
    }, 0);
    defineProperty(taProto, symIterator, { value: taProto.values, writable: true, enumerable: false, configurable: true });
    defineProperty(taProto, "toString", { value: arrProto.toString, writable: true, enumerable: false, configurable: true });
    const taCtor = taProto.constructor;
    if (taCtor && taCtor !== Object) {
        def(taCtor, "of", function of() {
            const len = arguments.length;
            if (!isConstructor(this)) throw new TypeErrorCtor("TypedArray.of requires a constructor");
            const out = taCreate(this, [len]);
            for (let i = 0; i < len; i++) out[i] = arguments[i];
            return out;
        }, 0);
        def(taCtor, "from", function from(source, mapfn, thisArg) {
            if (!isConstructor(this)) throw new TypeErrorCtor("TypedArray.from requires a constructor");
            if (mapfn !== undefined && !isCallable(mapfn)) throw new TypeErrorCtor("mapfn must be a function");
            const method = source[symIterator];
            const items = method !== undefined && method !== null ? valuesOf(source, method) : toObj(source);
            const len = toLength(items.length);
            const out = taCreate(this, [len]);
            for (let i = 0; i < len; i++) {
                const v = items[i];
                out[i] = mapfn !== undefined ? rApply(mapfn, thisArg, [v, i]) : v;
            }
            return out;
        }, 1);

        // Wrap all concrete TypedArray constructors so `new TA(arrayLike)` & `new TA(iterable)` work!
        const taNames = [
            "Int8Array", "Uint8Array", "Uint8ClampedArray",
            "Int16Array", "Uint16Array", "Int32Array", "Uint32Array",
            "Float16Array", "Float32Array", "Float64Array", "BigInt64Array", "BigUint64Array",
        ];
        const getterOf = (proto, name) => objectGetOwnPropertyDescriptor(proto, name).get;
        const abDetached = getterOf(ArrayBuffer.prototype, "detached");
        const abByteLength = getterOf(ArrayBuffer.prototype, "byteLength");
        const abResizable = getterOf(ArrayBuffer.prototype, "resizable");
        const sabByteLength = getterOf(SharedArrayBuffer.prototype, "byteLength");
        const sabGrowable = getterOf(SharedArrayBuffer.prototype, "growable");
        for (let t = 0; t < taNames.length; t++) {
            const taName = taNames[t];
            const NativeTA = globalThis[taName];
            if (typeof NativeTA !== "function") continue;
            const concreteProto = NativeTA.prototype;
            const bpe = NativeTA.BYTES_PER_ELEMENT;
            const WrappedTA = function (arg0, arg1, arg2) {
                if (new.target === undefined) throw new TypeErrorCtor("Constructor " + taName + " requires 'new'");
                if (!isObj(arg0)) {
                    const len = toIndex(arg0);
                    return withProto(new NativeTA(len), new.target);
                }
                const proto = new.target === WrappedTA ? concreteProto : protoFor(new.target, concreteProto);
                const kind = slotOf(arg0);
                let inst;
                if (kind === "TypedArray") {
                    validateTypedArray(arg0);
                    inst = new NativeTA(arg0);
                    if (holdsBigInt(inst) !== holdsBigInt(arg0)) throw new TypeErrorCtor("Cannot mix BigInt and other types");
                } else if (kind === "ArrayBuffer" || kind === "SharedArrayBuffer") {
                    const offset = toIndex(arg1);
                    if (offset % bpe !== 0) throw new RangeErrorCtor("Start offset of " + taName + " should be a multiple of " + bpe);
                    const len = arg2 === undefined ? undefined : toIndex(arg2);
                    if (kind === "ArrayBuffer" && rApply(abDetached, arg0, [])) throw new TypeErrorCtor("ArrayBuffer is detached");
                    const size = rApply(kind === "ArrayBuffer" ? abByteLength : sabByteLength, arg0, []);
                    const fixed = !rApply(kind === "ArrayBuffer" ? abResizable : sabGrowable, arg0, []);
                    if (len === undefined && fixed && size % bpe !== 0) throw new RangeErrorCtor("Byte length of " + taName + " should be a multiple of " + bpe);
                    if (offset + (len === undefined ? 0 : len * bpe) > size) throw new RangeErrorCtor("Invalid typed array length");
                    inst = len === undefined ? new NativeTA(arg0, offset) : new NativeTA(arg0, offset, len);
                } else {
                    const method = arg0[symIterator];
                    const items = method !== undefined && method !== null ? valuesOf(arg0, method) : arg0;
                    const len = toLength(items.length);
                    inst = new NativeTA(len);
                    for (let i = 0; i < len; i++) inst[i] = items[i];
                }
                if (proto !== concreteProto) rawSetProto(inst, proto);
                return inst;
            };
            function withProto(inst, newTarget) {
                if (newTarget !== WrappedTA) rawSetProto(inst, protoFor(newTarget, concreteProto));
                return inst;
            }
            __vm__.setMeta(WrappedTA, taName, 3, true);
            Object.setPrototypeOf(WrappedTA, taCtor);
            defineProperty(WrappedTA, "prototype", { value: concreteProto, writable: false, enumerable: false, configurable: false });
            defineProperty(WrappedTA, "BYTES_PER_ELEMENT", { value: bpe, writable: false, enumerable: false, configurable: false });
            defineProperty(concreteProto, "constructor", { value: WrappedTA, writable: true, enumerable: false, configurable: true });
            defineProperty(globalThis, taName, { value: WrappedTA, writable: true, enumerable: false, configurable: true });
            taCtorByTag[taName] = WrappedTA;
        }
    }
}

// --- ES2026 Uint8Array Base64 & Hex methods ---
if (typeof Uint8Array === "function") {
    const SyntaxErrorCtor = SyntaxError;
    const B64_STD = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    const B64_URL = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    const HEX_CHARS = "0123456789abcdef";
    const validateTA = __vm__.validateTA;
    const U8Proto = Uint8Array.prototype;
    const tagOf = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(U8Proto), Symbol.toStringTag).get;
    function checkU8(self) {
        if (slotOf(self) !== "TypedArray" || rApply(tagOf, self, []) !== "Uint8Array") throw new TypeErrorCtor("Receiver must be a Uint8Array");
        return self;
    }
    function isAsciiWs(cc) {
        return cc === 0x09 || cc === 0x0A || cc === 0x0C || cc === 0x0D || cc === 0x20;
    }
    function b64Val(cc, isUrl) {
        if (cc >= 65 && cc <= 90) return cc - 65;
        if (cc >= 97 && cc <= 122) return cc - 71;
        if (cc >= 48 && cc <= 57) return cc + 4;
        if (isUrl) {
            if (cc === 45) return 62;
            if (cc === 95) return 63;
        } else {
            if (cc === 43) return 62;
            if (cc === 47) return 63;
        }
        return -1;
    }
    function hexVal(cc) {
        if (cc >= 48 && cc <= 57) return cc - 48;
        if (cc >= 65 && cc <= 70) return cc - 55;
        if (cc >= 97 && cc <= 102) return cc - 87;
        return -1;
    }
    function decodeB64Into(str, alphabet, lastChunkHandling, outArr, maxBytes) {
        const isUrl = alphabet === "base64url";
        const len = str.length;
        let i = 0;
        let written = 0;
        let read = 0;
        if (maxBytes === 0) return { read, written };
        const chunk = [0, 0, 0, 0];
        let chunkLen = 0;
        let chunkStart = 0;
        while (i < len) {
            const cc = vmCall(strCharCodeAt, str, i);
            if (isAsciiWs(cc)) { i++; continue; }
            if (cc === 61) { // '='
                if (chunkLen < 2) {
                    throw new SyntaxErrorCtor("Invalid base64 padding");
                }
                // Check remaining space before consuming padding
                const needed = chunkLen === 2 ? 1 : 2;
                if (maxBytes >= 0 && written + needed > maxBytes) {
                    return { read: chunkStart, written };
                }
                i++;
                if (chunkLen === 2) {
                    while (i < len && isAsciiWs(vmCall(strCharCodeAt, str, i))) i++;
                    if (i >= len && lastChunkHandling === "stop-before-partial") return { read, written };
                    if (i >= len || vmCall(strCharCodeAt, str, i) !== 61) {
                        throw new SyntaxErrorCtor("Missing second '=' padding in base64");
                    }
                    i++;
                }
                while (i < len && isAsciiWs(vmCall(strCharCodeAt, str, i))) i++;
                if (i < len) {
                    throw new SyntaxErrorCtor("Trailing characters after base64 padding");
                }
                if (chunkLen === 2) {
                    if (lastChunkHandling === "strict" && (chunk[1] & 0x0F) !== 0) {
                        throw new SyntaxErrorCtor("Non-zero padding bits in strict base64");
                    }
                    outArr[written++] = (chunk[0] << 2) | (chunk[1] >> 4);
                } else {
                    if (lastChunkHandling === "strict" && (chunk[2] & 0x03) !== 0) {
                        throw new SyntaxErrorCtor("Non-zero padding bits in strict base64");
                    }
                    outArr[written++] = (chunk[0] << 2) | (chunk[1] >> 4);
                    outArr[written++] = ((chunk[1] & 0x0F) << 4) | (chunk[2] >> 2);
                }
                return { read: len, written };
            }
            const v = b64Val(cc, isUrl);
            if (v === -1) {
                throw new SyntaxErrorCtor("Invalid character in base64 string");
            }
            if (chunkLen === 0) {
                if (maxBytes >= 0 && written >= maxBytes) {
                    return { read, written };
                }
                chunkStart = i;
            }
            chunk[chunkLen++] = v;
            i++;
            if (chunkLen === 4) {
                if (maxBytes >= 0 && written + 3 > maxBytes) {
                    return { read, written };
                }
                outArr[written++] = (chunk[0] << 2) | (chunk[1] >> 4);
                outArr[written++] = ((chunk[1] & 0x0F) << 4) | (chunk[2] >> 2);
                outArr[written++] = ((chunk[2] & 0x03) << 6) | chunk[3];
                chunkLen = 0;
                read = i;
                if (written === maxBytes) return { read, written };
            }
        }
        if (chunkLen === 0) {
            return { read: len, written };
        }
        if (lastChunkHandling === "stop-before-partial") {
            return { read, written };
        }
        if (chunkLen === 1) {
            throw new SyntaxErrorCtor("Invalid single trailing base64 character");
        }
        if (lastChunkHandling === "strict") {
            throw new SyntaxErrorCtor("Missing base64 padding in strict mode");
        }
        const needed = chunkLen === 2 ? 1 : 2;
        if (maxBytes >= 0 && written + needed > maxBytes) {
            return { read, written };
        }
        if (chunkLen === 2) {
            outArr[written++] = (chunk[0] << 2) | (chunk[1] >> 4);
        } else {
            outArr[written++] = (chunk[0] << 2) | (chunk[1] >> 4);
            outArr[written++] = ((chunk[1] & 0x0F) << 4) | (chunk[2] >> 2);
        }
        return { read: len, written };
    }
    function parseFromB64Opts(options) {
        if (options === undefined) return { alphabet: "base64", lastChunkHandling: "loose" };
        if (!isObj(options)) {
            throw new TypeErrorCtor("options must be an object");
        }
        const rawAlpha = options.alphabet;
        const alphabet = rawAlpha === undefined ? "base64" : rawAlpha;
        if (alphabet !== "base64" && alphabet !== "base64url") {
            throw new TypeErrorCtor("Invalid base64 alphabet");
        }
        const rawLch = options.lastChunkHandling;
        const lch = rawLch === undefined ? "loose" : rawLch;
        if (lch !== "loose" && lch !== "strict" && lch !== "stop-before-partial") {
            throw new TypeErrorCtor("Invalid lastChunkHandling option");
        }
        return { alphabet, lastChunkHandling: lch };
    }
    function fromBase64(string) {
        if (typeof string !== "string") throw new TypeErrorCtor("Uint8Array.fromBase64 requires a string");
        const opts = parseFromB64Opts(arguments.length >= 2 ? arguments[1] : undefined);
        const tmp = rawList();
        decodeB64Into(string, opts.alphabet, opts.lastChunkHandling, tmp, -1);
        const res = new Uint8ArrayCtor(tmp.length);
        for (let i = 0; i < tmp.length; i++) res[i] = tmp[i];
        return res;
    }
    function fromHex(string) {
        if (typeof string !== "string") throw new TypeErrorCtor("Uint8Array.fromHex requires a string");
        if ((string.length & 1) !== 0) throw new SyntaxErrorCtor("Hex string must have even length");
        const outLen = string.length >> 1;
        const res = new Uint8ArrayCtor(outLen);
        for (let i = 0; i < outLen; i++) {
            const hi = hexVal(vmCall(strCharCodeAt, string, i * 2));
            const lo = hexVal(vmCall(strCharCodeAt, string, i * 2 + 1));
            if (hi === -1 || lo === -1) throw new SyntaxErrorCtor("Invalid hex character");
            res[i] = (hi << 4) | lo;
        }
        return res;
    }
    function setFromBase64(string) {
        const ta = checkU8(this);
        if (vmTaInfo(ta, TA_IMMUTABLE)) throw new TypeErrorCtor("Cannot write to an immutable ArrayBuffer");
        if (typeof string !== "string") throw new TypeErrorCtor("setFromBase64 requires a string");
        const opts = parseFromB64Opts(arguments.length >= 2 ? arguments[1] : undefined);
        // `length` is a getter that the program can replace
        return decodeB64Into(string, opts.alphabet, opts.lastChunkHandling, ta, validateTA(ta));
    }
    function setFromHex(string) {
        const ta = checkU8(this);
        if (vmTaInfo(ta, TA_IMMUTABLE)) throw new TypeErrorCtor("Cannot write to an immutable ArrayBuffer");
        if (typeof string !== "string") throw new TypeErrorCtor("setFromHex requires a string");
        const len = validateTA(ta);
        if ((string.length & 1) !== 0) throw new SyntaxErrorCtor("Hex string must have even length");
        const maxPairs = mathMin(len, string.length >> 1);
        let written = 0;
        for (let i = 0; i < maxPairs; i++) {
            const hi = hexVal(vmCall(strCharCodeAt, string, i * 2));
            const lo = hexVal(vmCall(strCharCodeAt, string, i * 2 + 1));
            if (hi === -1 || lo === -1) throw new SyntaxErrorCtor("Invalid hex character");
            ta[written++] = (hi << 4) | lo;
        }
        return { read: written * 2, written };
    }
    function toBase64() {
        const ta = checkU8(this);
        const options = arguments.length >= 1 ? arguments[0] : undefined;
        let alphabet = "base64";
        let omitPadding = false;
        if (options !== undefined) {
            if (!isObj(options)) {
                throw new TypeErrorCtor("options must be an object");
            }
            const rawAlpha = options.alphabet;
            if (rawAlpha !== undefined) {
                if (rawAlpha !== "base64" && rawAlpha !== "base64url") {
                    throw new TypeErrorCtor("Invalid base64 alphabet");
                }
                alphabet = rawAlpha;
            }
            omitPadding = !!options.omitPadding;
        }
        const len = validateTA(ta);
        const chars = alphabet === "base64url" ? B64_URL : B64_STD;
        let out = "";
        let i = 0;
        for (; i + 2 < len; i += 3) {
            const n = (ta[i] << 16) | (ta[i + 1] << 8) | ta[i + 2];
            out += chars[(n >> 18) & 63] + chars[(n >> 12) & 63] + chars[(n >> 6) & 63] + chars[n & 63];
        }
        const rem = len - i;
        if (rem === 1) {
            const n = ta[i];
            out += chars[(n >> 2) & 63] + chars[(n & 3) << 4] + (omitPadding ? "" : "==");
        } else if (rem === 2) {
            const n = (ta[i] << 8) | ta[i + 1];
            out += chars[(n >> 10) & 63] + chars[(n >> 4) & 63] + chars[(n & 15) << 2] + (omitPadding ? "" : "=");
        }
        return out;
    }
    function toHex() {
        const ta = checkU8(this);
        const len = validateTA(ta);
        let out = "";
        for (let i = 0; i < len; i++) {
            const b = ta[i];
            out += HEX_CHARS[b >> 4] + HEX_CHARS[b & 15];
        }
        return out;
    }
    __vm__.setMeta(fromBase64, "fromBase64", 1, false);
    __vm__.setMeta(fromHex, "fromHex", 1, false);
    __vm__.setMeta(setFromBase64, "setFromBase64", 1, false);
    __vm__.setMeta(setFromHex, "setFromHex", 1, false);
    __vm__.setMeta(toBase64, "toBase64", 0, false);
    __vm__.setMeta(toHex, "toHex", 0, false);
    defineProperty(Uint8Array, "fromBase64", { value: fromBase64, writable: true, enumerable: false, configurable: true });
    defineProperty(Uint8Array, "fromHex", { value: fromHex, writable: true, enumerable: false, configurable: true });
    defineProperty(U8Proto, "setFromBase64", { value: setFromBase64, writable: true, enumerable: false, configurable: true });
    defineProperty(U8Proto, "setFromHex", { value: setFromHex, writable: true, enumerable: false, configurable: true });
    defineProperty(U8Proto, "toBase64", { value: toBase64, writable: true, enumerable: false, configurable: true });
    defineProperty(U8Proto, "toHex", { value: toHex, writable: true, enumerable: false, configurable: true });
}
