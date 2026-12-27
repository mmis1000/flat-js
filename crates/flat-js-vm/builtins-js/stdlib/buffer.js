// `ArrayBuffer`, `Atomics` and `DataView`

// --- ArrayBuffer / SharedArrayBuffer ES262 ToIndex + options.maxByteLength ---
function toIndex(v) {
    if (v === undefined) return 0;
    const n = +v;
    const integer = (n !== n || n === 0) ? 0 : (n === Infinity || n === -Infinity ? n : n - (n % 1));
    if (integer < 0 || integer > 9007199254740991) {
        throw new RangeErrorCtor("Invalid index: " + integer);
    }
    return integer;
}

function bufferSlice(proto, kind, Ctor) {
    const isShared = kind === "SharedArrayBuffer";
    const getLength = objectGetOwnPropertyDescriptor(proto, "byteLength").get;
    const getDetached = isShared ? undefined : objectGetOwnPropertyDescriptor(proto, "detached").get;
    const isImmutable = isShared ? undefined : objectGetOwnPropertyDescriptor(proto, "immutable").get;
    const live = (buf) => {
        if (slotOf(buf) !== kind) throw new TypeErrorCtor("Receiver is not " + (isShared ? "a SharedArrayBuffer" : "an ArrayBuffer"));
        if (!isShared && rApply(getDetached, buf, [])) throw new TypeErrorCtor("ArrayBuffer is detached");
    };
    const Bytes = Uint8ArrayCtor;
    const setBytes = Bytes.prototype.set;
    const { sharesMemory } = __vm__;
    return function slice(start, end) {
        live(this);
        const len = rApply(getLength, this, []);
        const from = clampIndex(start, len);
        const to = end === undefined ? len : clampIndex(end, len);
        const size = to > from ? to - from : 0;
        const C = speciesConstructor(this, Ctor);
        const out = new C(size);
        live(out);
        if (!isShared && rApply(isImmutable, out, [])) throw new TypeErrorCtor("Species constructor returned an immutable buffer");
        if (sharesMemory(out, this)) throw new TypeErrorCtor("Species constructor returned the same buffer");
        if (rApply(getLength, out, []) < size) throw new TypeErrorCtor("Species constructor returned a buffer that is too small");
        live(this);
        const now = rApply(getLength, this, []);
        const count = (to < now ? to : now) - from;
        if (count > 0) rApply(setBytes, new Bytes(out, 0, count), [new Bytes(this, from, count)]);
        return out;
    };
}
function clampIndex(v, len) {
    const n = toIntOrInf(v);
    return n < 0 ? (len + n > 0 ? len + n : 0) : (n < len ? n : len);
}

if (typeof ArrayBuffer === "function") {
    const nativeAB = ArrayBuffer;
    const abProto = nativeAB.prototype;
    const abIsView = nativeAB.isView;
    const abSpeciesDesc = Object.getOwnPropertyDescriptor(nativeAB, Symbol.species);
    const nativeABResize = abProto.resize;

    const WrappedAB = function ArrayBuffer(length, options) {
        if (new.target === undefined) {
            throw new TypeErrorCtor("Constructor ArrayBuffer requires 'new'");
        }
        const byteLength = toIndex(length);
        let hasMax = false;
        let maxByteLength = 0;
        if (isObj(options)) {
            const rawMax = options.maxByteLength;
            if (rawMax !== undefined) {
                maxByteLength = toIndex(rawMax);
                hasMax = true;
            }
        }
        if (hasMax && byteLength > maxByteLength) throw new RangeErrorCtor("Invalid array buffer max length");
        const proto = new.target === WrappedAB ? abProto : protoFor(new.target, abProto);
        const inst = hasMax
            ? new nativeAB(byteLength, { maxByteLength: maxByteLength })
            : new nativeAB(byteLength);
        if (proto !== abProto) objectSetPrototypeOf(inst, proto);
        return inst;
    };
    __vm__.setMeta(WrappedAB, "ArrayBuffer", 1, true);
    defineProperty(WrappedAB, "prototype", { value: abProto, writable: false, enumerable: false, configurable: false });
    defineProperty(abProto, "constructor", { value: WrappedAB, writable: true, enumerable: false, configurable: true });
    defineProperty(WrappedAB, "isView", { value: abIsView, writable: true, enumerable: false, configurable: true });
    if (abSpeciesDesc) defineProperty(WrappedAB, Symbol.species, abSpeciesDesc);
    defineProperty(globalThis, "ArrayBuffer", { value: WrappedAB, writable: true, enumerable: false, configurable: true });

    def(abProto, "slice", bufferSlice(abProto, "ArrayBuffer", WrappedAB), 2);

    const toImmutable = abProto.transferToImmutable;
    const abLength = objectGetOwnPropertyDescriptor(abProto, "byteLength").get;
    const abDetached = objectGetOwnPropertyDescriptor(abProto, "detached").get;
    const setBytes = Uint8ArrayCtor.prototype.set;
    def(abProto, "sliceToImmutable", function sliceToImmutable(start, end) {
        if (rApply(abDetached, this, [])) throw new TypeErrorCtor("ArrayBuffer is detached");
        const len = rApply(abLength, this, []);
        const from = clampIndex(start, len);
        const to = end === undefined ? len : clampIndex(end, len);
        const size = to > from ? to - from : 0;
        if (rApply(abDetached, this, [])) throw new TypeErrorCtor("ArrayBuffer is detached");
        if (rApply(abLength, this, []) < to) throw new RangeErrorCtor("ArrayBuffer has shrunk");
        const out = new nativeAB(size);
        rApply(setBytes, new Uint8ArrayCtor(out), [new Uint8ArrayCtor(this, from, size)]);
        return rApply(toImmutable, out, []);
    }, 2);

    if (typeof nativeABResize === "function") {
        const isResizable = objectGetOwnPropertyDescriptor(abProto, "resizable").get;
        def(abProto, "resize", function resize(newLength) {
            if (!rApply(isResizable, this, [])) throw new TypeErrorCtor("ArrayBuffer is not resizable");
            const n = toIndex(newLength);
            return vmCall(nativeABResize, this, n);
        }, 1);
    }
}

if (typeof SharedArrayBuffer === "function") {
    const nativeSAB = SharedArrayBuffer;
    const sabProto = nativeSAB.prototype;
    const sabSpeciesDesc = Object.getOwnPropertyDescriptor(nativeSAB, Symbol.species);
    const nativeSABGrow = sabProto.grow;

    const WrappedSAB = function SharedArrayBuffer(length, options) {
        if (new.target === undefined) {
            throw new TypeErrorCtor("Constructor SharedArrayBuffer requires 'new'");
        }
        const byteLength = toIndex(length);
        let hasMax = false;
        let maxByteLength = 0;
        if (isObj(options)) {
            const rawMax = options.maxByteLength;
            if (rawMax !== undefined) {
                maxByteLength = toIndex(rawMax);
                hasMax = true;
            }
        }
        if (hasMax && byteLength > maxByteLength) throw new RangeErrorCtor("Invalid array buffer max length");
        const proto = new.target === WrappedSAB ? sabProto : protoFor(new.target, sabProto);
        const inst = hasMax
            ? new nativeSAB(byteLength, { maxByteLength: maxByteLength })
            : new nativeSAB(byteLength);
        if (proto !== sabProto) objectSetPrototypeOf(inst, proto);
        return inst;
    };
    __vm__.setMeta(WrappedSAB, "SharedArrayBuffer", 1, true);
    defineProperty(WrappedSAB, "prototype", { value: sabProto, writable: false, enumerable: false, configurable: false });
    defineProperty(sabProto, "constructor", { value: WrappedSAB, writable: true, enumerable: false, configurable: true });
    if (sabSpeciesDesc) defineProperty(WrappedSAB, Symbol.species, sabSpeciesDesc);
    defineProperty(globalThis, "SharedArrayBuffer", { value: WrappedSAB, writable: true, enumerable: false, configurable: true });

    def(sabProto, "slice", bufferSlice(sabProto, "SharedArrayBuffer", WrappedSAB), 2);

    if (typeof nativeSABGrow === "function") {
        const isGrowable = objectGetOwnPropertyDescriptor(sabProto, "growable").get;
        def(sabProto, "grow", function grow(newLength) {
            if (!rApply(isGrowable, this, [])) throw new TypeErrorCtor("SharedArrayBuffer is not growable");
            const n = toIndex(newLength);
            return vmCall(nativeSABGrow, this, n);
        }, 1);
    }
}

// --- Atomics ES262 ValidateIntegerTypedArray + ValidateAtomicAccess + waitAsync ---
if (typeof Atomics === "object" && Atomics !== null) {
    const isValidAtomicTA = function (ta, waitableOnly) {
        if (!isObj(ta)) return false;
        const name = taKind(ta);
        if (waitableOnly) return name === "Int32Array" || name === "BigInt64Array";
        return name !== undefined && name !== "Uint8ClampedArray" && name !== "Float16Array"
            && name !== "Float32Array" && name !== "Float64Array";
    };
    const isBigIntTA = function (ta) {
        const name = taKind(ta);
        return name === "BigInt64Array" || name === "BigUint64Array";
    };
    const validateAtomic = function (ta, index, waitableOnly, writes) {
        if (!isValidAtomicTA(ta, waitableOnly)) {
            throw new TypeErrorCtor("Atomics operation requires an integer TypedArray");
        }
        if (writes && vmTaInfo(ta, TA_IMMUTABLE)) throw new TypeErrorCtor("Cannot write to an immutable ArrayBuffer");
        const len = vmTaInfo(ta, TA_LENGTH);
        if (len < 0) throw new TypeErrorCtor("TypedArray buffer is detached");
        const i = toIndex(index);
        if (i >= len) {
            throw new RangeErrorCtor("Atomics index out of range");
        }
        return i;
    };

    // Another agent can run between two instructions, but not during a read or write of an element
    const { atomicsSwap } = __vm__;
    const revalidate = function (ta, i) {
        const len = vmTaInfo(ta, TA_LENGTH);
        if (len < 0) throw new TypeErrorCtor("TypedArray buffer is detached");
        if (i >= len) throw new RangeErrorCtor("Atomics index out of range");
    };
    const toElement = function (ta, v) {
        return isBigIntTA(ta) ? toBigInt(v) : toIntOrInf(v);
    };
    def(Atomics, "load", function load(typedArray, index) {
        const i = validateAtomic(typedArray, index, false);
        revalidate(typedArray, i);
        return typedArray[i];
    }, 2);
    def(Atomics, "store", function store(typedArray, index, value) {
        const i = validateAtomic(typedArray, index, false, true);
        const v = toElement(typedArray, value);
        revalidate(typedArray, i);
        typedArray[i] = v;
        return v;
    }, 3);
    const defineOp = function (name, op) {
        def(AtomicsObj, name, function (typedArray, index, value) {
            const i = validateAtomic(typedArray, index, false, true);
            const v = toElement(typedArray, value);
            revalidate(typedArray, i);
            let old;
            do old = typedArray[i];
            while (!atomicsSwap(typedArray, i, old, old, op(old, typeof v === "number" ? v | 0 : v)));
            return old;
        }, 3);
        __vm__.setMeta(AtomicsObj[name], name, 3, false);
    };
    defineOp("add", (a, b) => a + b);
    defineOp("sub", (a, b) => a - b);
    defineOp("and", (a, b) => a & b);
    defineOp("or", (a, b) => a | b);
    defineOp("xor", (a, b) => a ^ b);
    defineOp("exchange", (a, b) => b);
    def(Atomics, "compareExchange", function compareExchange(typedArray, index, expectedValue, replacementValue) {
        const i = validateAtomic(typedArray, index, false, true);
        const expected = toElement(typedArray, expectedValue);
        const replacement = toElement(typedArray, replacementValue);
        revalidate(typedArray, i);
        let old;
        do old = typedArray[i];
        while (!atomicsSwap(typedArray, i, old, expected, replacement));
        return old;
    }, 4);
    const bigIntAsIntN = BigInt.asIntN;
    const taBufferOf = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), "buffer").get;
    const byteOffsetOf = function (ta, i) {
        return vmTaInfo(ta, TA_BYTE_OFFSET) + i * (isBigIntTA(ta) ? 8 : 4);
    };
    const { atomicsWait, atomicsWaitAsync, atomicsNotify } = __vm__;
    const dateNow = Date.now;
    // Returns "not-equal", "timed-out", or where the caller has to wait
    const startWait = function (ta, index, value, timeout, isSync) {
        if (!isValidAtomicTA(ta, true)) {
            throw new TypeErrorCtor("Atomics.wait requires an Int32Array or BigInt64Array");
        }
        const buffer = vmCall(taBufferOf, ta);
        if (slotOf(buffer) !== "SharedArrayBuffer") throw new TypeErrorCtor("Atomics.wait requires a shared typed array");
        const i = validateAtomic(ta, index, true);
        const v = isBigIntTA(ta) ? toBigInt(value) : value | 0;
        const t = +timeout;
        if (isSync && !atomicsWait()) throw new TypeErrorCtor("Atomics.wait cannot be called in this context");
        // Reading the clock can stop this agent, so that comes before looking at the value
        const deadline = t > 0 && t < Infinity ? dateNow() + t : Infinity;
        if (ta[i] !== (typeof v === "bigint" ? bigIntAsIntN(64, v) : v)) return "not-equal";
        return t <= 0 ? "timed-out" : { __proto__: null, buffer, at: byteOffsetOf(ta, i), deadline, v };
    };
    def(Atomics, "wait", function wait(typedArray, index, value, timeout) {
        const res = startWait(typedArray, index, value, timeout, true);
        return typeof res === "string" ? res : atomicsWait(res.buffer, res.at, res.deadline, res.v);
    }, 4);
    def(Atomics, "waitAsync", function waitAsync(typedArray, index, value, timeout) {
        const res = startWait(typedArray, index, value, timeout, false);
        if (typeof res === "string") return { async: false, value: res };
        let waits;
        const promise = new PromiseCtor((resolve) => { waits = atomicsWaitAsync(res.buffer, res.at, res.deadline, res.v, resolve); });
        if (!waits) return { async: false, value: "not-equal" };
        return { async: true, value: promise };
    }, 4);
    def(Atomics, "notify", function notify(typedArray, index, count) {
        const i = validateAtomic(typedArray, index, true);
        let max = Infinity;
        if (count !== undefined) max = toIntOrInf(count);
        const woken = atomicsNotify(vmCall(taBufferOf, typedArray), byteOffsetOf(typedArray, i), max);
        for (let k = 1; k < woken.length; k++) (0, woken[k])("ok");
        return woken[0];
    }, 3);
}

// --- DataView constructor & prototype wrappers (exact ES262 ToIndex, ToBigInt, ToBoolean, new.target order) ---
if (typeof DataView === "function") {
    const NativeDataView = DataView;
    const dvDetached = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "detached").get;
    const dvBufferLength = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength").get;
    const dvSharedLength = Object.getOwnPropertyDescriptor(SharedArrayBuffer.prototype, "byteLength").get;
    const dvProto = NativeDataView.prototype;
    const dvToIndex = function (v) {
        if (v === undefined) return 0;
        const n = +v;
        const i = n !== n || n === 0 ? 0 : (n > 0 ? mathFloor(n) : mathCeil(n));
        if (i < 0 || i > 9007199254740991) throw new RangeErrorCtor("Invalid DataView offset or length");
        return i;
    };
    const DataViewWrapper = function DataView(buffer, byteOffset, byteLength) {
        if (new.target === undefined) throw new TypeErrorCtor("Constructor DataView requires 'new'");
        const isShared = slotOf(buffer) === "SharedArrayBuffer";
        if (!isShared && slotOf(buffer) !== "ArrayBuffer") {
            throw new TypeErrorCtor("First argument to DataView constructor must be an ArrayBuffer");
        }
        const offset = dvToIndex(byteOffset);
        const sizeOf = () => {
            if (!isShared && rApply(dvDetached, buffer, [])) throw new TypeErrorCtor("ArrayBuffer is detached");
            return rApply(isShared ? dvSharedLength : dvBufferLength, buffer, []);
        };
        const checkEnd = (end, size) => {
            if (end > size) throw new RangeErrorCtor("Start offset is outside the bounds of the buffer");
        };
        const hasLen = byteLength !== undefined;
        const size = sizeOf();
        checkEnd(offset, size);
        // The length is checked against the size from before its conversion, and again once the prototype is known
        const viewByteLength = hasLen ? dvToIndex(byteLength) : 0;
        checkEnd(offset + viewByteLength, size);
        const customProto = new.target === DataViewWrapper ? null : protoFor(new.target, dvProto);
        checkEnd(offset + viewByteLength, sizeOf());
        const dv = hasLen ? new NativeDataView(buffer, offset, viewByteLength) : new NativeDataView(buffer, offset);
        if (customProto !== null) objectSetPrototypeOf(dv, customProto);
        return dv;
    };
    __vm__.setMeta(DataViewWrapper, "DataView", 1, true);
    defineProperty(DataViewWrapper, "prototype", { value: dvProto, writable: false, enumerable: false, configurable: false });
    defineProperty(dvProto, "constructor", { value: DataViewWrapper, writable: true, enumerable: false, configurable: true });
    defineProperty(globalThis, "DataView", { value: DataViewWrapper, writable: true, enumerable: false, configurable: true });

    const dvGetters = [
        "getInt8", "getUint8", "getInt16", "getUint16",
        "getInt32", "getUint32", "getFloat16", "getFloat32", "getFloat64",
        "getBigInt64", "getBigUint64",
    ];
    for (let i = 0; i < dvGetters.length; i++) {
        const name = dvGetters[i];
        const nativeFn = dvProto[name];
        if (typeof nativeFn !== "function") continue;
        def(dvProto, name, function (byteOffset, littleEndian) {
            if (slotOf(this) !== "DataView") {
                throw new TypeErrorCtor("DataView.prototype." + name + " called on incompatible receiver");
            }
            const off = dvToIndex(byteOffset);
            return rApply(nativeFn, this, [off, !!littleEndian]);
        }, 1);
        __vm__.setMeta(dvProto[name], name, 1, false);
    }

    const dvSetters = [
        ["setInt8", false], ["setUint8", false], ["setInt16", false], ["setUint16", false],
        ["setInt32", false], ["setUint32", false], ["setFloat16", false], ["setFloat32", false], ["setFloat64", false],
        ["setBigInt64", true], ["setBigUint64", true],
    ];
    for (let i = 0; i < dvSetters.length; i++) {
        const name = dvSetters[i][0];
        const isBigInt = dvSetters[i][1];
        const nativeFn = dvProto[name];
        if (typeof nativeFn !== "function") continue;
        def(dvProto, name, function (byteOffset, value, littleEndian) {
            if (slotOf(this) !== "DataView") {
                throw new TypeErrorCtor("DataView.prototype." + name + " called on incompatible receiver");
            }
            if (vmTaInfo(this, TA_IMMUTABLE)) throw new TypeErrorCtor("Cannot write to an immutable ArrayBuffer");
            const off = dvToIndex(byteOffset);
            const v = isBigInt ? toBigInt(value) : +value;
            return rApply(nativeFn, this, [off, v, !!littleEndian]);
        }, 2);
        __vm__.setMeta(dvProto[name], name, 2, false);
    }
}
