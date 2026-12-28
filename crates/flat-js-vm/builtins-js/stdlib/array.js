// `Array`

// --- Array.prototype.sort & toSorted ---
def(arrProto, "sort", function sort(comparefn) {
    if (comparefn !== undefined && !isCallable(comparefn)) {
        throw new TypeErrorCtor("The comparison function must be either a function or undefined");
    }
    const obj = toObj(this);
    const len = toLength(obj.length);
    const list = sortedValues(obj, len, comparefn, true);
    const n = list.length;
    if (n === len && vmSortCopy(list, obj, SORT_SET)) return obj;
    for (let i = 0; i < n; i++) obj[i] = list[i];
    for (let i = n; i < len; i++) delete obj[i];
    return obj;
});

def(arrProto, "toSorted", function toSorted(comparefn) {
    if (comparefn !== undefined && !isCallable(comparefn)) {
        throw new TypeErrorCtor("The comparison function must be either a function or undefined");
    }
    const obj = toObj(this);
    const len = toLength(obj.length);
    const out = arrayCreate(len);
    const list = sortedValues(obj, len, comparefn, false);
    if (vmSortCopy(list, out, SORT_CREATE)) return out;
    let i = 0;
    for (; i < len; i++) {
        if (!vmCreateData(out, i, list[i])) defineData(out, i, list[i]);
    }
    return out;
});

// --- Array.prototype.reduceRight ---
def(arrProto, "reduceRight", function reduceRight(callbackfn) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const obj = ObjectCtor(this);
    const len = toLength(obj.length);
    if (!isCallable(callbackfn)) throw new TypeErrorCtor("Callback is not a function");
    let k = len - 1;
    let acc;
    if (arguments.length >= 2) {
        acc = arguments[1];
    } else {
        let found = false;
        while (k >= 0) {
            k = vmPrevPresentIndex(obj, k);
            if (k < 0) break;
            if (k in obj) {
                acc = obj[k];
                found = true;
                k--;
                break;
            }
            k--;
        }
        if (!found) throw new TypeErrorCtor("Reduce of empty array with no initial value");
    }
    while (k >= 0) {
        k = vmPrevPresentIndex(obj, k);
        if (k < 0) break;
        if (k in obj) {
            acc = callbackfn(acc, obj[k], k, obj);
        }
        k--;
    }
    return acc;
});

// --- Array.prototype.flatMap ---
function flattenInto(target, start, source, len, depth, mapper, thisArg) {
    for (let i = 0; i < len; i++) {
        if (!(i in source)) continue;
        let el = source[i];
        if (mapper !== undefined) el = rApply(mapper, thisArg, [el, i, source]);
        if (depth > 0 && isArrayFn(el)) start = flattenInto(target, start, el, toLength(el.length), depth - 1);
        else createData(target, start++, el);
    }
    return start;
}
def(arrProto, "flatMap", function flatMap(mapperFunction, thisArg) {
    const O = toObj(this);
    const len = toLength(O.length);
    if (!isCallable(mapperFunction)) throw new TypeErrorCtor("Callback is not a function");
    const A = arraySpeciesCreate(O, 0);
    flattenInto(A, 0, O, len, 1, mapperFunction, thisArg);
    return A;
}, 1);

// --- Array.prototype.findLast & findLastIndex ---
def(arrProto, "findLast", function findLast(predicate) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const obj = ObjectCtor(this);
    const len = toLength(obj.length);
    if (!isCallable(predicate)) throw new TypeErrorCtor("Predicate is not a function");
    const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
    for (let k = len - 1; k >= 0; k--) {
        const v = obj[k];
        if (vmCall(predicate, thisArg, v, k, obj)) return v;
    }
    return undefined;
});

def(arrProto, "findLastIndex", function findLastIndex(predicate) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const obj = ObjectCtor(this);
    const len = toLength(obj.length);
    if (!isCallable(predicate)) throw new TypeErrorCtor("Predicate is not a function");
    const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
    for (let k = len - 1; k >= 0; k--) {
        const v = obj[k];
        if (vmCall(predicate, thisArg, v, k, obj)) return k;
    }
    return -1;
});

// --- Array.fromAsync ---
def(ArrayCtor, "fromAsync", function fromAsync(asyncItems, mapfn, thisArg) {
    return fromAsyncImpl(this, asyncItems, mapfn, thisArg);
}, 1);
// `next` and `return` of the async iterator that wraps a sync one
async function syncStep(rec) {
    const step = rApply(rec.next, rec.iter, []);
    if (!isObj(step)) throw new TypeErrorCtor("Iterator result is not an object");
    const done = !!step.done;
    const value = step.value;
    try {
        return { value: await value, done };
    } catch (e) {
        if (!done) closeQuietly(rec.iter);
        throw e;
    }
}
async function syncReturn(rec) {
    const ret = rec.iter.return;
    if (ret === undefined || ret === null) return { value: undefined, done: true };
    const last = rApply(ret, rec.iter, []);
    if (!isObj(last)) throw new TypeErrorCtor("Iterator result is not an object");
    const done = !!last.done;
    return { value: await last.value, done };
}
async function fromAsyncImpl(C, asyncItems, mapfn, thisArg) {
    const mapping = mapfn !== undefined;
    if (mapping && !isCallable(mapfn)) throw new TypeErrorCtor("mapfn is not a function");
    const asyncMethod = asyncItems[symAsyncIterator];
    const isAsync = asyncMethod !== undefined && asyncMethod !== null;
    const method = isAsync ? asyncMethod : asyncItems[symIterator];
    if (method !== undefined && method !== null) {
        if (!isCallable(method)) throw new TypeErrorCtor("Object is not iterable");
        const rec = openIterator(asyncItems, method);
        const A = isConstructor(C) ? new C() : [];
        for (let k = 0; ; k++) {
            const step = await (isAsync ? rApply(rec.next, rec.iter, []) : syncStep(rec));
            if (!isObj(step)) throw new TypeErrorCtor("Iterator result is not an object");
            if (step.done) {
                A.length = k;
                return A;
            }
            let value = step.value;
            try {
                if (mapping) value = await vmCall(mapfn, thisArg, value, k);
                createData(A, k, value);
            } catch (e) {
                try {
                    if (isAsync) {
                        const ret = rec.iter.return;
                        if (ret !== undefined && ret !== null) await rApply(ret, rec.iter, []);
                    } else {
                        await syncReturn(rec);
                    }
                } catch (_) {}
                throw e;
            }
        }
    }
    const obj = ObjectCtor(asyncItems);
    const len = toLength(obj.length);
    const A = isConstructor(C) ? new C(len) : arrayCreate(len);
    for (let k = 0; k < len; k++) {
        let value = await obj[k];
        if (mapping) value = await vmCall(mapfn, thisArg, value, k);
        createData(A, k, value);
    }
    A.length = len;
    return A;
}

// --- Array.prototype[Symbol.unscopables] & [Symbol.iterator] === values ---
if (typeof Symbol.unscopables !== "undefined") {
    const unscopables = Object.create(null);
    const uKeys = [
        "at", "copyWithin", "entries", "fill", "find", "findIndex",
        "findLast", "findLastIndex", "flat", "flatMap", "includes",
        "keys", "toReversed", "toSorted", "toSpliced", "values",
    ];
    for (let i = 0; i < uKeys.length; i++) unscopables[uKeys[i]] = true;
    defineProperty(arrProto, Symbol.unscopables, {
        value: unscopables,
        writable: false,
        enumerable: false,
        configurable: true,
    });
}
if (typeof arrProto.values === "function") {
    defineProperty(arrProto, symIterator, {
        value: arrProto.values,
        writable: true,
        enumerable: false,
        configurable: true,
    });
}

// --- Generic ES2023+ Array.prototype methods (ToObject, ToLength, ToIntegerOrInfinity, Proxy-safe) ---
function toIntOrInf(v) {
    const n = +v;
    if (n !== n || n === 0) return 0;
    if (n === Infinity || n === -Infinity) return n;
    return n - (n % 1);
}

defFallback(arrProto, "copyWithin", function copyWithin(target, start, end) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    const relTarget = toIntOrInf(target);
    let to = relTarget === -Infinity ? 0 : relTarget < 0 ? mathMax(len + relTarget, 0) : mathMin(relTarget, len);
    const relStart = toIntOrInf(start);
    let from = relStart === -Infinity ? 0 : relStart < 0 ? mathMax(len + relStart, 0) : mathMin(relStart, len);
    const relEnd = end === undefined ? len : toIntOrInf(end);
    const fin = relEnd === -Infinity ? 0 : relEnd < 0 ? mathMax(len + relEnd, 0) : mathMin(relEnd, len);
    let count = mathMin(fin - from, len - to);
    let dir = 1;
    if (from < to && to < from + count) {
        dir = -1;
        from += count - 1;
        to += count - 1;
    }
    while (count > 0) {
        if (from in O) {
            O[to] = O[from];
        } else {
            delete O[to];
        }
        from += dir;
        to += dir;
        count--;
    }
    return O;
});

defFallback(arrProto, "with", function withMethod(index, value) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    const rel = toIntOrInf(index);
    const actual = rel >= 0 ? rel : len + rel;
    if (actual < 0 || actual >= len) throw new RangeErrorCtor("Invalid index");
    const A = new ArrayCtor(len);
    for (let k = 0; k < len; k++) {
        createData(A, k, k === actual ? value : O[k]);
    }
    return A;
});

defFallback(arrProto, "toReversed", function toReversed() {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    const A = new ArrayCtor(len);
    for (let k = 0; k < len; k++) createData(A, k, O[len - 1 - k]);
    return A;
});

defFallback(arrProto, "toSpliced", function toSpliced(start, skipCount) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    const relStart = toIntOrInf(start);
    const actualStart = relStart === -Infinity ? 0 : relStart < 0 ? mathMax(len + relStart, 0) : mathMin(relStart, len);
    const insertCount = arguments.length > 2 ? arguments.length - 2 : 0;
    let actualSkip;
    if (arguments.length === 0) actualSkip = 0;
    else if (arguments.length === 1) actualSkip = len - actualStart;
    else actualSkip = mathMin(mathMax(toIntOrInf(skipCount), 0), len - actualStart);
    // In this order, because the sum may be too large for an exact number
    const newLen = len + (insertCount - actualSkip);
    if (newLen > 9007199254740991) throw new TypeErrorCtor("Invalid array length");
    const A = new ArrayCtor(newLen);
    let i = 0;
    for (; i < actualStart; i++) createData(A, i, O[i]);
    for (let j = 0; j < insertCount; j++) createData(A, i++, arguments[2 + j]);
    for (let r = actualStart + actualSkip; r < len; r++) createData(A, i++, O[r]);
    return A;
});

defFallback(arrProto, "at", function at(index) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    const rel = toIntOrInf(index);
    const k = rel >= 0 ? rel : len + rel;
    if (k < 0 || k >= len) return undefined;
    return O[k];
});

defFallback(arrProto, "fill", function fill(value, start, end) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    const relStart = toIntOrInf(start);
    let k = relStart === -Infinity ? 0 : relStart < 0 ? mathMax(len + relStart, 0) : mathMin(relStart, len);
    const relEnd = end === undefined ? len : toIntOrInf(end);
    const fin = relEnd === -Infinity ? 0 : relEnd < 0 ? mathMax(len + relEnd, 0) : mathMin(relEnd, len);
    for (; k < fin; k++) O[k] = value;
    return O;
});

const nativeArrIndexOf = arrProto.indexOf;
const arrIsArray = Array.isArray;
def(arrProto, "indexOf", function indexOf(searchElement, fromIndex) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    if (arguments.length <= 1 && arrIsArray(this)) {
        const idx = vmCall(nativeArrIndexOf, this, searchElement);
        if (idx !== -2) return idx;
    }
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    if (len === 0) return -1;
    const n = arguments.length >= 2 ? toIntOrInf(fromIndex) : 0;
    if (n >= len) return -1;
    let k = n >= 0 ? n : len + n;
    if (k < 0) k = 0;
    for (; k < len; k++) {
        k = vmNextPresentIndex(O, k, len);
        if (k < len && k in O && O[k] === searchElement) return k;
    }
    return -1;
}, 1);

defFallback(arrProto, "lastIndexOf", function lastIndexOf(searchElement, fromIndex) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    if (len === 0) return -1;
    const n = arguments.length >= 2 ? toIntOrInf(fromIndex) : len - 1;
    let k = n >= 0 ? mathMin(n, len - 1) : len + n;
    for (; k >= 0; k--) {
        k = vmPrevPresentIndex(O, k);
        if (k >= 0 && k in O && O[k] === searchElement) return k;
    }
    return -1;
});

defFallback(arrProto, "includes", function includes(searchElement, fromIndex) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    if (len === 0) return false;
    const n = toIntOrInf(fromIndex);
    if (n === Infinity) return false;
    let k = n >= 0 ? n : len + n;
    if (k < 0) k = 0;
    for (; k < len; k++) {
        const v = O[k];
        if (v === searchElement || (v !== v && searchElement !== searchElement)) return true;
    }
    return false;
});

// --- Generic ES2023+ Array.prototype callback methods & flat ---
def(arrProto, "forEach", function forEach(callbackfn) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    if (!isCallable(callbackfn)) throw new TypeErrorCtor("Callback is not a function");
    const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
    let k = 0;
    for (; k < len; k++) {
        if (k in O) vmCall(callbackfn, thisArg, O[k], k, O);
        else k = vmNextPresentIndex(O, k + 1, len) - 1;
    }
}, 1);

function arrayCreate(len) {
    if (len > 4294967295) throw new RangeErrorCtor("Invalid array length");
    return new ArrayCtor(len);
}
// The Array constructors of all realms
const arrayCtors = __vm__.states.arrayCtors || (__vm__.states.arrayCtors = new WeakMap());
const hasArrayCtor = WeakMap.prototype.has;
rApply(WeakMap.prototype.set, arrayCtors, [ArrayCtor, true]);
function arraySpeciesCreate(O, len) {
    if (!isArrayFn(O)) return arrayCreate(len);
    let C = O.constructor;
    if (C === undefined) return arrayCreate(len);
    if (C !== ArrayCtor && isConstructor(C)) {
        // Throws for a revoked proxy
        realmProto(C, arrProto);
        // The Array constructor of another realm counts as this realm's
        if (rApply(hasArrayCtor, arrayCtors, [C])) return arrayCreate(len);
    }
    if (isObj(C)) {
        C = C[symSpecies];
        if (C === null) C = undefined;
    }
    if (C === undefined) return arrayCreate(len);
    if (!isConstructor(C)) throw new TypeErrorCtor("Species is not a constructor");
    return new C(len);
}

def(arrProto, "map", function map(callbackfn) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    if (!isCallable(callbackfn)) throw new TypeErrorCtor("Callback is not a function");
    const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
    const A = arraySpeciesCreate(O, len);
    // A callback can delete or replace any element. Check its presence on
    // each visit and only search for a run of holes after seeing the first.
    let k = 0, v;
    for (; k < len; k++) {
        if (k in O) {
            v = vmCall(callbackfn, thisArg, O[k], k, O);
            if (!vmCreateData(A, k, v)) defineData(A, k, v);
        } else k = vmNextPresentIndex(O, k + 1, len) - 1;
    }
    return A;
}, 1);

def(arrProto, "filter", function filter(callbackfn) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    if (!isCallable(callbackfn)) throw new TypeErrorCtor("Callback is not a function");
    const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
    const A = arraySpeciesCreate(O, 0);
    let to = 0, k = 0, v;
    for (; k < len; k++) {
        if (k in O) {
            v = O[k];
            if (vmCall(callbackfn, thisArg, v, k, O)) {
                if (!vmCreateData(A, to, v)) defineData(A, to, v);
                to++;
            }
        } else k = vmNextPresentIndex(O, k + 1, len) - 1;
    }
    return A;
}, 1);

def(arrProto, "every", function every(callbackfn) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    if (!isCallable(callbackfn)) throw new TypeErrorCtor("Callback is not a function");
    const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
    let k = 0;
    for (; k < len; k++) {
        if (!(k in O)) k = vmNextPresentIndex(O, k + 1, len) - 1;
        else if (!vmCall(callbackfn, thisArg, O[k], k, O)) return false;
    }
    return true;
}, 1);

def(arrProto, "some", function some(callbackfn) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    if (!isCallable(callbackfn)) throw new TypeErrorCtor("Callback is not a function");
    const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
    let k = 0;
    for (; k < len; k++) {
        if (!(k in O)) k = vmNextPresentIndex(O, k + 1, len) - 1;
        else if (vmCall(callbackfn, thisArg, O[k], k, O)) return true;
    }
    return false;
}, 1);

def(arrProto, "find", function find(predicate) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    if (!isCallable(predicate)) throw new TypeErrorCtor("Predicate is not a function");
    const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
    for (let k = 0; k < len; k++) {
        const v = O[k];
        if (vmCall(predicate, thisArg, v, k, O)) return v;
    }
    return undefined;
}, 1);

def(arrProto, "findIndex", function findIndex(predicate) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    if (!isCallable(predicate)) throw new TypeErrorCtor("Predicate is not a function");
    const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
    for (let k = 0; k < len; k++) {
        if (vmCall(predicate, thisArg, O[k], k, O)) return k;
    }
    return -1;
}, 1);

def(arrProto, "reduce", function reduce(callbackfn) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    if (!isCallable(callbackfn)) throw new TypeErrorCtor("Callback is not a function");
    let k = 0;
    let acc;
    if (arguments.length >= 2) {
        acc = arguments[1];
    } else {
        let found = false;
        while (k < len && !found) {
            k = vmNextPresentIndex(O, k, len);
            if (k >= len) break;
            if (k in O) { acc = O[k]; found = true; }
            k++;
        }
        if (!found) throw new TypeErrorCtor("Reduce of empty array with no initial value");
    }
    for (; k < len; k++) {
        if (k in O) acc = callbackfn(acc, O[k], k, O);
        else k = vmNextPresentIndex(O, k + 1, len) - 1;
    }
    return acc;
}, 1);

defFallback(arrProto, "flat", function flat(depth) {
    const O = toObj(this);
    const len = toLength(O.length);
    const d = depth === undefined ? 1 : toIntOrInf(depth);
    const A = arraySpeciesCreate(O, 0);
    flattenInto(A, 0, O, len, d);
    return A;
});

defFallback(arrProto, "slice", function slice(start, end) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    const relStart = toIntOrInf(start);
    let k = relStart === -Infinity ? 0 : relStart < 0 ? mathMax(len + relStart, 0) : mathMin(relStart, len);
    const relEnd = end === undefined ? len : toIntOrInf(end);
    const fin = relEnd === -Infinity ? 0 : relEnd < 0 ? mathMax(len + relEnd, 0) : mathMin(relEnd, len);
    const count = mathMax(fin - k, 0);
    const A = arraySpeciesCreate(O, count);
    let n = 0;
    while (k < fin) {
        const nk = vmNextPresentIndex(O, k, fin);
        if (nk > k) {
            n += nk - k;
            k = nk;
            if (k >= fin) break;
        }
        if (k in O) {
            createData(A, n, O[k]);
        }
        k++;
        n++;
    }
    A.length = n;
    return A;
});

defFallback(arrProto, "splice", function splice(start, deleteCount) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const len = toLength(O.length);
    const relStart = toIntOrInf(start);
    const actualStart = relStart === -Infinity ? 0 : relStart < 0 ? mathMax(len + relStart, 0) : mathMin(relStart, len);
    const argCount = arguments.length;
    let insertCount, actualDeleteCount;
    if (argCount === 0) {
        insertCount = 0;
        actualDeleteCount = 0;
    } else if (argCount === 1) {
        insertCount = 0;
        actualDeleteCount = len - actualStart;
    } else {
        insertCount = argCount - 2;
        const dc = toIntOrInf(deleteCount);
        actualDeleteCount = mathMin(mathMax(dc, 0), len - actualStart);
    }
    if (len + (insertCount - actualDeleteCount) > 9007199254740991) {
        throw new TypeErrorCtor("Invalid array length");
    }
    const A = arraySpeciesCreate(O, actualDeleteCount);
    for (let k = 0; k < actualDeleteCount; k++) {
        const from = actualStart + k;
        if (from in O) {
            createData(A, k, O[from]);
        }
    }
    A.length = actualDeleteCount;
    if (insertCount < actualDeleteCount) {
        for (let k = actualStart; k < len - actualDeleteCount; k++) {
            const from = k + actualDeleteCount;
            const to = k + insertCount;
            if (from in O) {
                O[to] = O[from];
            } else {
                delete O[to];
            }
        }
        for (let k = len; k > len - actualDeleteCount + insertCount; k--) {
            delete O[k - 1];
        }
    } else if (insertCount > actualDeleteCount) {
        for (let k = len - actualDeleteCount; k > actualStart; k--) {
            const from = k + actualDeleteCount - 1;
            const to = k + insertCount - 1;
            if (from in O) {
                O[to] = O[from];
            } else {
                delete O[to];
            }
        }
    }
    for (let i = 0; i < insertCount; i++) {
        O[actualStart + i] = arguments[2 + i];
    }
    O.length = len - actualDeleteCount + insertCount;
    return A;
});

def(ArrayCtor, "of", function of() {
    const len = arguments.length;
    const C = this;
    const A = isConstructor(C) ? new C(len) : arrayCreate(len);
    for (let k = 0; k < len; k++) createData(A, k, arguments[k]);
    A.length = len;
    return A;
}, 0);

const symIsConcatSpreadable = Symbol.isConcatSpreadable;
function isConcatSpreadable(O) {
    if (!isObj(O)) return false;
    const spreadable = O[symIsConcatSpreadable];
    if (spreadable !== undefined) return !!spreadable;
    return isArrayFn(O);
}

defFallback(arrProto, "concat", function concat() {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const O = ObjectCtor(this);
    const A = arraySpeciesCreate(O, 0);
    let n = 0;
    const totalItems = 1 + arguments.length;
    for (let idx = 0; idx < totalItems; idx++) {
        const E = idx === 0 ? O : arguments[idx - 1];
        if (isConcatSpreadable(E)) {
            const len = toLength(E.length);
            if (n + len > 9007199254740991) throw new TypeErrorCtor("Invalid array length");
            let k = 0;
            while (k < len) {
                const nk = vmNextPresentIndex(E, k, len);
                if (nk > k) {
                    n += nk - k;
                    k = nk;
                    if (k >= len) break;
                }
                if (k in E) {
                    createData(A, n, E[k]);
                }
                n++;
                k++;
            }
        } else {
            if (n >= 9007199254740991) throw new TypeErrorCtor("Invalid array length");
            createData(A, n, E);
            n++;
        }
    }
    A.length = n;
    return A;
});

defFallback(ArrayCtor, "from", function from(items, mapfn, thisArg) {
    const C = this;
    const mapping = mapfn !== undefined;
    if (mapping && !isCallable(mapfn)) throw new TypeErrorCtor("mapfn must be a function");
    if (items === null || items === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    const usingIterator = items[symIterator];
    if (usingIterator !== undefined && usingIterator !== null) {
        if (!isCallable(usingIterator)) throw new TypeErrorCtor("Symbol.iterator is not a function");
        const A = isConstructor(C) ? new C() : [];
        const rec = openIterator(items, usingIterator);
        for (let k = 0; ; k++) {
            const value = stepValue(rec);
            if (value === DONE) {
                A.length = k;
                return A;
            }
            try {
                createData(A, k, mapping ? vmCall(mapfn, thisArg, value, k) : value);
            } catch (e) {
                closeQuietly(rec.iter);
                throw e;
            }
        }
    }
    const arrayLike = ObjectCtor(items);
    const len = toLength(arrayLike.length);
    const A = isConstructor(C) ? new C(len) : arrayCreate(len);
    for (let k = 0; k < len; k++) {
        const value = arrayLike[k];
        createData(A, k, mapping ? vmCall(mapfn, thisArg, value, k) : value);
    }
    A.length = len;
    return A;
});
