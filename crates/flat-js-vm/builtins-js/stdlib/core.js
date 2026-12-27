// The abstract operations of the specification, and everything that must be captured before user code can replace it.

// Captured before user code can replace them; see scripts/check-vm-builtins.cjs
let AggregateErrorCtor = AggregateError;
const AtomicsObj = Atomics;
const NumberCtor = Number;
const ProxyCtor = Proxy;
const ErrorCtor = Error;
const ReferenceErrorCtor = ReferenceError;
const StringCtor = String;
let SuppressedErrorCtor = SuppressedError;
const SyntaxErrorCtor = SyntaxError;
const Uint8ArrayCtor = Uint8Array;
const arrIndexOf = Array.prototype.indexOf;
const arrJoin = Array.prototype.join;
const arrPop = Array.prototype.pop;
// Appends without the setters that a program may have put on Array.prototype or Object.prototype
const arrPush = __vm__.append;
const indirectEval = eval;
const isFiniteFn = isFinite;
const mathCeil = Math.ceil;
const mathFloor = Math.floor;
const mathMax = Math.max;
const mathMin = Math.min;
let objIsPrototypeOf = Object.prototype.isPrototypeOf;
let objectCreate = Object.create;
let objectFreeze = Object.freeze;
let objectGetOwnPropertyDescriptor = Object.getOwnPropertyDescriptor;
let objectGetOwnPropertyNames = Object.getOwnPropertyNames;
let objectGetPrototypeOf = Object.getPrototypeOf;
let objectIs = Object.is;
let objectKeys = Object.keys;
let objectPreventExtensions = Object.preventExtensions;
let objectSetPrototypeOf = Object.setPrototypeOf;
const promiseThen = __vm__.promiseThen;
const realmGlobal = globalThis;
let reflectDefineProperty = Reflect.defineProperty;
let reflectDeleteProperty = Reflect.deleteProperty;
let reflectGet = Reflect.get;
let reflectGetOwnPropertyDescriptor = Reflect.getOwnPropertyDescriptor;
// For lazyGlobal in fallbacks.js: all other functions that read or change attributes use these
__vm__.revealing = [
    objectFreeze, Object.seal, Object.defineProperty, reflectDefineProperty,
    objectGetOwnPropertyDescriptor, reflectGetOwnPropertyDescriptor,
];
let reflectHas = Reflect.has;
let reflectOwnKeys = Reflect.ownKeys;
let rejectPromise = Promise.reject;
let resolvePromise = Promise.resolve;
const strCharAt = String.prototype.charAt;
const strCharCodeAt = String.prototype.charCodeAt;
const strSlice = String.prototype.slice;
const symAsyncDispose = Symbol.asyncDispose;
const symDispose = Symbol.dispose;
const symToStringTag = Symbol.toStringTag;
const symbolKeyFor = Symbol.keyFor;
let taSort = Object.getPrototypeOf(Uint8Array.prototype).sort;
const vmCall = __vm__.call;
const weakGet = WeakMap.prototype.get;
const weakHas = WeakMap.prototype.has;
const weakSet = WeakMap.prototype.set;
const defineProperty = Object.defineProperty;
const TypeErrorCtor = TypeError;
const RangeErrorCtor = RangeError;
const ArrayCtor = Array;
const BigIntCtor = BigInt;
const ObjectCtor = Object;
const MapCtor = Map;
const SetCtor = Set;
const PromiseCtor = Promise;
const symIterator = Symbol.iterator;
const symAsyncIterator = Symbol.asyncIterator;
const symSpecies = Symbol.species;
const strProto = String.prototype;
const arrProto = Array.prototype;
const mapProto = Map.prototype;
const setProto = Set.prototype;
const iterProto = typeof Iterator !== "undefined" ? Iterator.prototype : null;

const vmDefineBuiltin = __vm__.defineBuiltin;
const vmNextPresentIndex = __vm__.nextPresentIndex;
const vmPrevPresentIndex = __vm__.prevPresentIndex;
const vmSortTypedArray = __vm__.sortTypedArray;
const vmSortPrimitives = __vm__.sortPrimitives;

function def(obj, name, fn, len) {
    vmDefineBuiltin(obj, name, fn, len, false);
}

// The native method stays, and `fn` runs only when the script could notice a difference (`Vm::is_plain_call`)
const NOT_PLAIN = 65536;
const vmSetFallback = __vm__.setFallback;
function defFallback(obj, name, fn) {
    vmSetFallback(obj[name], fn, NOT_PLAIN);
}

function toLength(v) {
    const n = +v;
    if (!(n > 0)) return 0;
    if (n >= 9007199254740991) return 9007199254740991;
    return n - (n % 1);
}

// --- ES262 abstract operations, also used by the later files through `__vm__.lib` ---
const rApply = Reflect.apply;
const rConstruct = Reflect.construct;
const isArrayFn = Array.isArray;
const slotOf = __vm__.slotOf;
// (typed array, field) with one of the TA_* fields, which are also in typed_array.rs; for a DataView always TA_IMMUTABLE
const vmTaInfo = __vm__.taInfo;
const TA_LENGTH = 0; // -1 when out of bounds
const TA_BYTE_OFFSET = 1;
const TA_TRACKS_LENGTH = 2; // whether the length follows the buffer
const TA_HOLDS_BIGINT = 3;
const TA_IMMUTABLE = 4;
const taKindGetter = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), Symbol.toStringTag).get;
// "Int8Array" etc., or undefined for anything but a typed array
function taKind(v) {
    return vmCall(taKindGetter, v);
}
const realmProto = __vm__.realmProto;
const isConstructor = __vm__.isConstructor;
// Not `typeof`, which says "undefined" for an object like `document.all` (see `Heap::mark_htmldda`)
const isObj = __vm__.isObj;
const isCallable = __vm__.isCallable;
const symToPrimitive = Symbol.toPrimitive;
const symUnscopables = Symbol.unscopables;
// Proxy-aware versions of the Object functions, filled in once they are defined
const full = { __proto__: null, defineProperty, keys: Object.keys, proxyInfo: __vm__.proxyInfo };
function toPrim(v, hint) {
    if (!isObj(v)) return v;
    const exotic = v[symToPrimitive];
    if (exotic !== undefined && exotic !== null) {
        if (!isCallable(exotic)) throw new TypeErrorCtor("Symbol.toPrimitive is not a function");
        const res = rApply(exotic, v, [hint]);
        if (!isObj(res)) return res;
    } else {
        for (let i = 0; i < 2; i++) {
            const m = (hint === "string") === (i === 0) ? v.toString : v.valueOf;
            if (isCallable(m)) {
                const res = rApply(m, v, []);
                if (!isObj(res)) return res;
            }
        }
    }
    throw new TypeErrorCtor("Cannot convert object to primitive value");
}
function toStr(v) {
    if (typeof v === "string") return v;
    const p = toPrim(v, "string");
    if (typeof p === "symbol") throw new TypeErrorCtor("Cannot convert a Symbol value to a string");
    return `${p}`;
}
function toKey(v) {
    if (typeof v === "string") return v;
    const p = toPrim(v, "string");
    return typeof p === "symbol" ? p : toStr(p);
}
function toObj(v) {
    if (v === undefined || v === null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    return ObjectCtor(v);
}
function toBigInt(v) {
    const p = toPrim(v, "number");
    if (typeof p === "bigint") return p;
    if (typeof p !== "string" && typeof p !== "boolean") throw new TypeErrorCtor("Cannot convert value to a BigInt");
    return BigIntCtor(p);
}
// CreateDataPropertyOrThrow
const vmCreateData = __vm__.createData;
const nativeIsEnumerable = Object.prototype.propertyIsEnumerable;
function createData(O, k, value) {
    if (!vmCreateData(O, k, value)) full.defineProperty(O, k, { __proto__: null, value, writable: true, enumerable: true, configurable: true });
}
// GetPrototypeFromConstructor
function protoFor(newTarget, defaultProto) {
    const proto = newTarget.prototype;
    return isObj(proto) ? proto : realmProto(newTarget, defaultProto);
}
function speciesConstructor(O, defaultCtor) {
    const C = O.constructor;
    if (C === undefined) return defaultCtor;
    if (!isObj(C)) throw new TypeErrorCtor("The .constructor property is not an object");
    const S = C[symSpecies];
    if (S === undefined || S === null) return defaultCtor;
    if (!isConstructor(S)) throw new TypeErrorCtor("Symbol.species is not a constructor");
    return S;
}
// Close an iterator because of an error, which wins over any error from `return`
function closeQuietly(iter) {
    try {
        const ret = iter.return;
        if (ret !== undefined && ret !== null) rApply(ret, iter, []);
    } catch (_) {}
}
function closeNormally(iter) {
    const ret = iter.return;
    if (ret === undefined || ret === null) return;
    if (!isObj(rApply(ret, iter, []))) throw new TypeErrorCtor("Iterator result is not an object");
}
// GetIterator for a method that is already looked up; `stepValue` returns DONE at the end
const DONE = { __proto__: null };
function openIterator(obj, method) {
    if (!isCallable(method)) throw new TypeErrorCtor("Object is not iterable");
    const iter = rApply(method, obj, []);
    if (!isObj(iter)) throw new TypeErrorCtor("Iterator is not an object");
    return { __proto__: null, iter, next: iter.next };
}
function stepValue(rec) {
    const res = rApply(rec.next, rec.iter, []);
    if (!isObj(res)) throw new TypeErrorCtor("Iterator result is not an object");
    return res.done ? DONE : res.value;
}
// Call `fn` for each value. Unlike for-of, an error inside a function `fn` calls closes the iterator too.
function iterate(iterable, fn) {
    if (iterable === undefined || iterable === null) throw new TypeErrorCtor("Object is not iterable");
    const rec = openIterator(iterable, iterable[symIterator]);
    while (true) {
        const value = stepValue(rec);
        if (value === DONE) return;
        try {
            fn(value);
        } catch (e) {
            closeQuietly(rec.iter);
            throw e;
        }
    }
}
// Internal slots by object, for all realms: a method also works on objects from another one
if (!__vm__.states) __vm__.states = { __proto__: null };
__vm__.lib = { __proto__: null, isObj, isCallable, toPrim, toStr, toObj, createData, protoFor, iterate, speciesConstructor };

// Lists without a prototype, so that holes and accessors on Array.prototype can't interfere
const rawSetProto = Object.setPrototypeOf;
function rawList() {
    return rawSetProto([], null);
}
// Sort the first `n` entries of a raw list; returns the list with the result
function mergeSort(arr, n, cmp) {
    let from = arr;
    let to = rawList();
    for (let width = 1; width < n; width *= 2) {
        for (let left = 0; left < n; left += 2 * width) {
            const mid = left + width < n ? left + width : n;
            const right = left + 2 * width < n ? left + 2 * width : n;
            let i = left;
            let j = mid;
            let k = left;
            while (i < mid && j < right) {
                if (cmp(from[i], from[j]) > 0) to[k++] = from[j++];
                else to[k++] = from[i++];
            }
            while (i < mid) to[k++] = from[i++];
            while (j < right) to[k++] = from[j++];
        }
        const swap = from;
        from = to;
        to = swap;
    }
    return from;
}
// Sorts the values of `obj`; `undefined` goes last and holes are left out or read as undefined
function sortedValues(obj, len, comparefn, skipHoles) {
    const items = rawList();
    const isDefault = comparefn === undefined;
    let n = 0;
    let undefCount = 0;
    for (let i = 0; i < len; i++) {
        if (skipHoles && !(i in obj)) continue;
        const v = obj[i];
        if (v === undefined) undefCount++;
        else items[n++] = v;
    }
    // Only objects and symbols need the comparison function here: their text is up to the program
    const list = isDefault && vmSortPrimitives(items, n)
        ? items
        : mergeSort(items, n, isDefault ? defaultCompare : (a, b) => +comparefn(a, b));
    for (let i = 0; i < undefCount; i++) list[n++] = undefined;
    list.length = n;
    return list;
}

function defaultCompare(a, b) {
    const sa = toStr(a);
    const sb = toStr(b);
    return sa < sb ? -1 : sa > sb ? 1 : 0;
}
