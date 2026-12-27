// `Map`, `Set` and grouping

// --- Object.groupBy & Map.groupBy ---
function groupInto(items, callbackfn, addTo) {
    if (items === undefined || items === null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    if (!isCallable(callbackfn)) throw new TypeErrorCtor("callbackfn is not a function");
    let k = 0;
    iterate(items, function (item) {
        const list = addTo(callbackfn(item, k++));
        createData(list, list.length, item);
    });
}
def(Object, "groupBy", function groupBy(items, callbackfn) {
    const out = { __proto__: null };
    groupInto(items, callbackfn, function (key) {
        const k = toKey(key);
        let list = out[k];
        if (list === undefined) createData(out, k, list = []);
        return list;
    });
    return out;
});
const mapGet = mapProto.get;
const mapSet = mapProto.set;
const mapHas = mapProto.has;
const mapEntries = mapProto.entries;
const mapIterNext = Object.getPrototypeOf(new MapCtor().entries()).next;
const setAdd = setProto.add;
const setHas = setProto.has;
const setDelete = setProto.delete;
const setValues = setProto.values;
const setSize = Object.getOwnPropertyDescriptor(setProto, "size").get;
const setIterNext = Object.getPrototypeOf(new SetCtor().values()).next;
def(MapCtor, "groupBy", function groupBy(items, callbackfn) {
    const out = new MapCtor();
    groupInto(items, callbackfn, function (key) {
        let list = rApply(mapGet, out, [key]);
        if (list === undefined) rApply(mapSet, out, [key, list = []]);
        return list;
    });
    return out;
});

// --- Map.prototype.forEach & Set.prototype.forEach (entries added meanwhile are visited too) ---
def(mapProto, "forEach", function forEach(callbackfn, thisArg) {
    const it = rApply(mapEntries, this, []);
    if (!isCallable(callbackfn)) throw new TypeErrorCtor("callbackfn is not a function");
    while (true) {
        const step = rApply(mapIterNext, it, []);
        if (step.done) return;
        const entry = step.value;
        rApply(callbackfn, thisArg, [entry[1], entry[0], this]);
    }
}, 1);
def(setProto, "forEach", function forEach(callbackfn, thisArg) {
    if (!isCallable(callbackfn)) {
        rApply(setSize, this, []);
        throw new TypeErrorCtor("callbackfn is not a function");
    }
    const self = this;
    eachInSet(self, function (v) { rApply(callbackfn, thisArg, [v, v, self]); });
}, 1);
// Stops early when `fn` returns true
function eachInSet(set, fn) {
    const it = rApply(setValues, set, []);
    while (true) {
        const step = rApply(setIterNext, it, []);
        if (step.done) return false;
        if (fn(step.value) === true) return true;
    }
}

// --- ES2025 Set.prototype set-algebra methods (GetSetRecord for any Set-like) ---
function getSetRecord(obj) {
    if (!isObj(obj)) {
        throw new TypeErrorCtor("Set method argument must be an object");
    }
    const rawSize = obj.size;
    const numSize = +rawSize;
    if (numSize !== numSize) throw new TypeErrorCtor("Set-like size is NaN");
    const intSize = numSize === Infinity ? Infinity : numSize === -Infinity ? -Infinity : numSize - (numSize % 1);
    if (intSize < 0) throw new RangeErrorCtor("Set-like size must be non-negative");
    const has = obj.has;
    if (!isCallable(has)) throw new TypeErrorCtor("Set-like object must have a callable has method");
    const keys = obj.keys;
    if (!isCallable(keys)) throw new TypeErrorCtor("Set-like object must have a callable keys method");
    return { set: obj, size: intSize, has, keys };
}

function keysOf(rec) {
    const iter = rApply(rec.keys, rec.set, []);
    if (!isObj(iter)) throw new TypeErrorCtor("Set-like keys() must return an object");
    return { __proto__: null, iter, next: iter.next };
}
function eachKey(keys, fn) {
    while (true) {
        const v = stepValue(keys);
        if (v === DONE) return;
        fn(v);
    }
}
function sizeOf(set) {
    return rApply(setSize, set, []);
}
function copySet(set) {
    const out = new SetCtor();
    eachInSet(set, function (v) { rApply(setAdd, out, [v]); });
    return out;
}

defFallback(setProto, "union", function union(other) {
    sizeOf(this);
    const keys = keysOf(getSetRecord(other));
    const out = copySet(this);
    eachKey(keys, function (v) { rApply(setAdd, out, [v]); });
    return out;
});

defFallback(setProto, "intersection", function intersection(other) {
    const O = this;
    sizeOf(O);
    const rec = getSetRecord(other);
    const out = new SetCtor();
    if (sizeOf(O) <= rec.size) {
        eachInSet(O, function (v) {
            if (rApply(rec.has, rec.set, [v])) rApply(setAdd, out, [v]);
        });
    } else {
        eachKey(keysOf(rec), function (v) {
            if (rApply(setHas, O, [v])) rApply(setAdd, out, [v]);
        });
    }
    return out;
});

defFallback(setProto, "difference", function difference(other) {
    const O = this;
    sizeOf(O);
    const rec = getSetRecord(other);
    const out = copySet(O);
    if (sizeOf(O) <= rec.size) {
        // `has` may change this set, but not the copy
        eachInSet(out, function (v) {
            if (rApply(rec.has, rec.set, [v])) rApply(setDelete, out, [v]);
        });
    } else {
        eachKey(keysOf(rec), function (v) { rApply(setDelete, out, [v]); });
    }
    return out;
});

defFallback(setProto, "symmetricDifference", function symmetricDifference(other) {
    const O = this;
    sizeOf(O);
    const keys = keysOf(getSetRecord(other));
    const out = copySet(O);
    eachKey(keys, function (v) {
        rApply(rApply(setHas, O, [v]) ? setDelete : setAdd, out, [v]);
    });
    return out;
});

defFallback(setProto, "isSubsetOf", function isSubsetOf(other) {
    sizeOf(this);
    const rec = getSetRecord(other);
    if (sizeOf(this) > rec.size) return false;
    return !eachInSet(this, function (v) { return !rApply(rec.has, rec.set, [v]); });
});

// Whether some key of `rec` is (or is not) in `set`; closes the iterator when it finds one
function someKey(rec, set, wanted) {
    const keys = keysOf(rec);
    while (true) {
        const v = stepValue(keys);
        if (v === DONE) return false;
        if (rApply(setHas, set, [v]) === wanted) {
            closeNormally(keys.iter);
            return true;
        }
    }
}

defFallback(setProto, "isSupersetOf", function isSupersetOf(other) {
    sizeOf(this);
    const rec = getSetRecord(other);
    return sizeOf(this) >= rec.size && !someKey(rec, this, false);
});

defFallback(setProto, "isDisjointFrom", function isDisjointFrom(other) {
    sizeOf(this);
    const rec = getSetRecord(other);
    if (sizeOf(this) > rec.size) return !someKey(rec, this, true);
    return !eachInSet(this, function (v) { return !!rApply(rec.has, rec.set, [v]); });
});

// --- Map & WeakMap.prototype.{getOrInsert, getOrInsertComputed} (TC39 upsert) ---
def(mapProto, "getOrInsert", function getOrInsert(key, value) {
    if (rApply(mapHas, this, [key])) return rApply(mapGet, this, [key]);
    rApply(mapSet, this, [key, value]);
    return value;
}, 2);
def(mapProto, "getOrInsertComputed", function getOrInsertComputed(key, callbackfn) {
    const found = rApply(mapHas, this, [key]);
    if (!isCallable(callbackfn)) throw new TypeErrorCtor("callbackfn is not a function");
    if (found) return rApply(mapGet, this, [key]);
    const value = callbackfn(key === 0 ? 0 : key);
    rApply(mapSet, this, [key, value]);
    return value;
}, 2);
function canBeHeldWeakly(key) {
    if (isObj(key)) return true;
    if (typeof key === "symbol" && symbolKeyFor(key) === undefined) return true;
    return false;
}

if (typeof WeakMap === "function") {
    const NativeWeakMap = WeakMap;
    const weakMapProto = NativeWeakMap.prototype;
    const WeakMapWrapper = function WeakMap(iterable) {
        if (new.target === undefined) throw new TypeErrorCtor("Constructor WeakMap requires 'new'");
        const obj = new NativeWeakMap();
        if (new.target !== WeakMapWrapper) objectSetPrototypeOf(obj, protoFor(new.target, weakMapProto));
        if (iterable === undefined || iterable === null) return obj;
        const adder = obj.set;
        if (!isCallable(adder)) throw new TypeErrorCtor("WeakMap.prototype.set is not a function");
        iterate(iterable, function (item) {
            if (!isObj(item)) throw new TypeErrorCtor("Iterator value is not an entry object");
            const k = item[0];
            rApply(adder, obj, [k, item[1]]);
        });
        return obj;
    };
    __vm__.setMeta(WeakMapWrapper, "WeakMap", 0, true);
    defineProperty(WeakMapWrapper, "prototype", { value: weakMapProto, writable: false, enumerable: false, configurable: false });
    defineProperty(weakMapProto, "constructor", { value: WeakMapWrapper, writable: true, enumerable: false, configurable: true });
    defineProperty(globalThis, "WeakMap", { value: WeakMapWrapper, writable: true, enumerable: false, configurable: true });

    const wmGet = weakMapProto.get;
    const wmSet = weakMapProto.set;
    const wmHas = weakMapProto.has;
    def(weakMapProto, "getOrInsert", function getOrInsert(key, value) {
        if (rApply(wmHas, this, [key])) return rApply(wmGet, this, [key]);
        rApply(wmSet, this, [key, value]);
        return value;
    }, 2);
    def(weakMapProto, "getOrInsertComputed", function getOrInsertComputed(key, callbackfn) {
        const found = rApply(wmHas, this, [key]);
        if (!canBeHeldWeakly(key)) throw new TypeErrorCtor("Invalid value used as weak map key");
        if (!isCallable(callbackfn)) throw new TypeErrorCtor("callbackfn is not a function");
        if (found) return rApply(wmGet, this, [key]);
        const value = callbackfn(key);
        rApply(wmSet, this, [key, value]);
        return value;
    }, 2);
}

if (typeof WeakSet === "function") {
    const NativeWeakSet = WeakSet;
    const weakSetProto = NativeWeakSet.prototype;
    const WeakSetWrapper = function WeakSet(iterable) {
        if (new.target === undefined) throw new TypeErrorCtor("Constructor WeakSet requires 'new'");
        const obj = new NativeWeakSet();
        if (new.target !== WeakSetWrapper) objectSetPrototypeOf(obj, protoFor(new.target, weakSetProto));
        if (iterable === undefined || iterable === null) return obj;
        const adder = obj.add;
        if (!isCallable(adder)) throw new TypeErrorCtor("WeakSet.prototype.add is not a function");
        iterate(iterable, function (item) {
            rApply(adder, obj, [item]);
        });
        return obj;
    };
    __vm__.setMeta(WeakSetWrapper, "WeakSet", 0, true);
    defineProperty(WeakSetWrapper, "prototype", { value: weakSetProto, writable: false, enumerable: false, configurable: false });
    defineProperty(weakSetProto, "constructor", { value: WeakSetWrapper, writable: true, enumerable: false, configurable: true });
    defineProperty(globalThis, "WeakSet", { value: WeakSetWrapper, writable: true, enumerable: false, configurable: true });
}
