// Build-time precompiled JS builtins (Section 5.2 / Section 11.4 of rust-linear-vm-proposal.md).
// Compiled by `scripts/build-vm-builtins.cjs` into `crates/flat-js-vm/src/precompiled_builtins.rs`
// and executed once at realm initialization in `Vm::new()`.
(function () {
    "use strict";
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

    function isObjVal(v) {
        return v !== null && (typeof v === "object" || typeof v === "function");
    }

    function def(obj, name, fn, len) {
        vmDefineBuiltin(obj, name, fn, len, false);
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
    const vmTaInfo = __vm__.taInfo;
    const taKindGetter = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), Symbol.toStringTag).get;
    // "Int8Array" etc., or undefined for anything but a typed array
    function taKind(v) {
        return vmCall(taKindGetter, v);
    }
    const realmProto = __vm__.realmProto;
    const isConstructor = __vm__.isConstructor;
    const symToPrimitive = Symbol.toPrimitive;
    // Proxy-aware versions of the Object functions, filled in once they are defined
    const full = { __proto__: null, defineProperty, keys: Object.keys, proxyInfo: __vm__.proxyInfo };
    function isObj(v) {
        return v !== null && (typeof v === "object" || typeof v === "function");
    }
    function toPrim(v, hint) {
        if (!isObj(v)) return v;
        const exotic = v[symToPrimitive];
        if (exotic !== undefined && exotic !== null) {
            if (typeof exotic !== "function") throw new TypeErrorCtor("Symbol.toPrimitive is not a function");
            const res = rApply(exotic, v, [hint]);
            if (!isObj(res)) return res;
        } else {
            for (let i = 0; i < 2; i++) {
                const m = (hint === "string") === (i === 0) ? v.toString : v.valueOf;
                if (typeof m === "function") {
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
        if (typeof method !== "function") throw new TypeErrorCtor("Object is not iterable");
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
    __vm__.lib = { __proto__: null, isObj, toPrim, toStr, toObj, createData, protoFor, iterate, speciesConstructor };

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
        const list = mergeSort(items, n, isDefault ? defaultCompare : (a, b) => +comparefn(a, b));
        for (let i = 0; i < undefCount; i++) list[n++] = undefined;
        list.length = n;
        return list;
    }

    function defaultCompare(a, b) {
        const sa = toStr(a);
        const sb = toStr(b);
        return sa < sb ? -1 : sa > sb ? 1 : 0;
    }

    // --- Array.prototype.sort & toSorted ---
    def(arrProto, "sort", function sort(comparefn) {
        if (comparefn !== undefined && typeof comparefn !== "function") {
            throw new TypeErrorCtor("The comparison function must be either a function or undefined");
        }
        const obj = toObj(this);
        const len = toLength(obj.length);
        const list = sortedValues(obj, len, comparefn, true);
        const n = list.length;
        for (let i = 0; i < n; i++) obj[i] = list[i];
        for (let i = n; i < len; i++) delete obj[i];
        return obj;
    });

    def(arrProto, "toSorted", function toSorted(comparefn) {
        if (comparefn !== undefined && typeof comparefn !== "function") {
            throw new TypeErrorCtor("The comparison function must be either a function or undefined");
        }
        const obj = toObj(this);
        const len = toLength(obj.length);
        const out = arrayCreate(len);
        const list = sortedValues(obj, len, comparefn, false);
        for (let i = 0; i < len; i++) createData(out, i, list[i]);
        return out;
    });

    // --- Array.prototype.reduceRight ---
    def(arrProto, "reduceRight", function reduceRight(callbackfn) {
        if (this == null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const obj = ObjectCtor(this);
        const len = toLength(obj.length);
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("Callback is not a function");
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
        if (typeof mapperFunction !== "function") throw new TypeErrorCtor("Callback is not a function");
        const A = arraySpeciesCreate(O, 0);
        flattenInto(A, 0, O, len, 1, mapperFunction, thisArg);
        return A;
    }, 1);

    // --- Array.prototype.findLast & findLastIndex ---
    def(arrProto, "findLast", function findLast(predicate) {
        if (this == null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const obj = ObjectCtor(this);
        const len = toLength(obj.length);
        if (typeof predicate !== "function") throw new TypeErrorCtor("Predicate is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let k = len - 1; k >= 0; k--) {
            const v = obj[k];
            if (vmCall(predicate, thisArg, v, k, obj)) return v;
        }
        return undefined;
    });

    def(arrProto, "findLastIndex", function findLastIndex(predicate) {
        if (this == null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const obj = ObjectCtor(this);
        const len = toLength(obj.length);
        if (typeof predicate !== "function") throw new TypeErrorCtor("Predicate is not a function");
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
    async function fromAsyncImpl(C, asyncItems, mapfn, thisArg) {
        const mapping = mapfn !== undefined;
        if (mapping && typeof mapfn !== "function") throw new TypeErrorCtor("mapfn is not a function");
        const asyncMethod = asyncItems[symAsyncIterator];
        const isAsync = asyncMethod !== undefined && asyncMethod !== null;
        const method = isAsync ? asyncMethod : asyncItems[symIterator];
        if (method !== undefined && method !== null) {
            if (typeof method !== "function") throw new TypeErrorCtor("Object is not iterable");
            const A = isConstructor(C) ? new C() : [];
            const rec = openIterator(asyncItems, method);
            for (let k = 0; ; k++) {
                let step = rApply(rec.next, rec.iter, []);
                if (isAsync) step = await step;
                if (!isObj(step)) throw new TypeErrorCtor("Iterator result is not an object");
                if (step.done) {
                    // The sync iterator is wrapped in an async one, which waits for this value too
                    if (!isAsync) await step.value;
                    A.length = k;
                    return A;
                }
                let value = step.value;
                try {
                    if (!isAsync) value = await value;
                    if (mapping) value = await vmCall(mapfn, thisArg, value, k);
                    createData(A, k, value);
                } catch (e) {
                    try {
                        const ret = rec.iter.return;
                        if (ret !== undefined && ret !== null) {
                            const last = rApply(ret, rec.iter, []);
                            if (isAsync) await last;
                            else if (isObj(last)) {
                                last.done;
                                await last.value;
                            }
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

    // --- Object.groupBy & Map.groupBy ---
    function groupInto(items, callbackfn, addTo) {
        if (items === undefined || items === null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("callbackfn is not a function");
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
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("callbackfn is not a function");
        while (true) {
            const step = rApply(mapIterNext, it, []);
            if (step.done) return;
            const entry = step.value;
            rApply(callbackfn, thisArg, [entry[1], entry[0], this]);
        }
    }, 1);
    def(setProto, "forEach", function forEach(callbackfn, thisArg) {
        if (typeof callbackfn !== "function") {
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

    // --- String.raw ---
    def(String, "raw", function raw(template) {
        const cooked = toObj(template);
        const rawArr = toObj(cooked.raw);
        const literalSegments = toLength(rawArr.length);
        if (literalSegments <= 0) return "";
        let out = "";
        const subCount = arguments.length - 1;
        for (let i = 0; i < literalSegments; i++) {
            out += toStr(rawArr[i]);
            if (i + 1 === literalSegments) return out;
            if (i < subCount) {
                out += toStr(arguments[i + 1]);
            }
        }
        return out;
    });

    // --- ES2025/2026 Iterator & Iterator.prototype Helpers ---
    if (iterProto) {
        const closeIter = closeNormally;
        // One `next` call; the method was looked up before and may not even be callable
        function step1(next, iter) {
            const step = vmCall(next, iter);
            if (!isObj(step)) throw new TypeErrorCtor("Iterator result is not an object");
            return step;
        }
        const finished = () => ({ value: undefined, done: true });

        // GetIteratorFlattenable
        function flattenable(obj, allowString) {
            if (!isObj(obj) && !(allowString && typeof obj === "string")) throw new TypeErrorCtor("Value is not an iterator or iterable");
            const method = obj[symIterator];
            if (method === undefined || method === null) {
                return { __proto__: null, iter: obj, next: obj.next };
            }
            return openIterator(obj, method);
        }

        const IteratorCtor = Iterator;
        __vm__.setFallback(IteratorCtor, function () {
            if (new.target === undefined || new.target === IteratorCtor) throw new TypeErrorCtor("Iterator is not directly constructable");
            return objectCreate(protoFor(new.target, iterProto));
        }, 2 | 256);

        const wrapProto = Object.create(iterProto);
        const wrapState = new WeakMap();
        const wmGet = WeakMap.prototype.get;
        const wmSet = WeakMap.prototype.set;
        const wrapped = (v) => {
            const rec = isObj(v) ? rApply(wmGet, wrapState, [v]) : undefined;
            if (rec === undefined) throw new TypeErrorCtor("Receiver was not created by Iterator.from");
            return rec;
        };
        def(wrapProto, "next", function next() {
            const rec = wrapped(this);
            return vmCall(rec.next, rec.iter);
        }, 0);
        def(wrapProto, "return", function () {
            const { iter } = wrapped(this);
            const ret = iter.return;
            return ret === undefined || ret === null ? finished() : vmCall(ret, iter);
        }, 0);
        def(Iterator, "from", function from(O) {
            const rec = flattenable(O, true);
            if (vmCall(objIsPrototypeOf, iterProto, rec.iter)) return rec.iter;
            const wrapper = objectCreate(wrapProto);
            rApply(wmSet, wrapState, [wrapper, rec]);
            return wrapper;
        }, 1);

        // Close in reverse order. An error from `return` only counts when there is none yet.
        function closeAllQuietly(iters) {
            for (let i = iters.length - 1; i >= 0; i--) closeQuietly(iters[i]);
        }
        function closeAll(iters) {
            for (let i = iters.length - 1; i >= 0; i--) {
                try {
                    closeNormally(iters[i]);
                } catch (e) {
                    iters.length = i;
                    closeAllQuietly(iters);
                    throw e;
                }
            }
        }
        function zipOptions(iterables, options) {
            if (!isObj(iterables)) throw new TypeErrorCtor("Iterator.zip requires an object");
            if (options === undefined) return { mode: "shortest", padding: undefined };
            if (!isObj(options)) throw new TypeErrorCtor("options must be an object");
            let mode = options.mode;
            if (mode === undefined) mode = "shortest";
            if (mode !== "shortest" && mode !== "longest" && mode !== "strict") throw new TypeErrorCtor("Invalid zip mode");
            const padding = mode === "longest" ? options.padding : undefined;
            if (padding !== undefined && !isObj(padding)) throw new TypeErrorCtor("padding must be an object");
            return { mode, padding };
        }
        // recs: iterator records; finish(values) makes the result of one step
        function zipIterators(recs, mode, padding, finish) {
            const open = [];
            for (let i = 0; i < recs.length; i++) createData(open, i, recs[i].iter);
            const drop = (iter) => {
                let n = 0;
                let found = false;
                for (let i = 0; i < open.length; i++) {
                    if (!found && open[i] === iter) found = true;
                    else createData(open, n++, open[i]);
                }
                open.length = n;
            };
            // stepValue that closes the other iterators when this one fails
            const advance = (rec, wantValue) => {
                try {
                    const step = step1(rec.next, rec.iter);
                    if (step.done) {
                        drop(rec.iter);
                        return DONE;
                    }
                    return wantValue ? step.value : undefined;
                } catch (e) {
                    drop(rec.iter);
                    closeAllQuietly(open);
                    throw e;
                }
            };
            const mismatch = () => {
                closeAllQuietly(open);
                throw new TypeErrorCtor("Iterators have different lengths");
            };
            return makeIterHelper((st) => {
                const values = [];
                if (recs.length === 0) {
                    st.done = true;
                    return finished();
                }
                for (let i = 0; i < recs.length; i++) {
                    let value;
                    if (recs[i] === null) {
                        value = padding[i];
                    } else {
                        value = advance(recs[i], true);
                        if (value === DONE) {
                            if (mode === "shortest") {
                                st.done = true;
                                closeAll(open);
                                return finished();
                            }
                            if (mode === "strict") {
                                if (i !== 0) mismatch();
                                for (let k = 1; k < recs.length; k++) {
                                    if (advance(recs[k], false) !== DONE) mismatch();
                                }
                                st.done = true;
                                return finished();
                            }
                            if (open.length === 0) {
                                st.done = true;
                                return finished();
                            }
                            recs[i] = null;
                            value = padding[i];
                        }
                    }
                    createData(values, i, value);
                }
                return { value: finish(values), done: false };
            }, () => closeAll(open));
        }
        const itersOf = (recs) => {
            const out = [];
            for (let i = 0; i < recs.length; i++) createData(out, i, recs[i].iter);
            return out;
        };
        def(Iterator, "zip", function zip(iterables, options) {
            const { mode, padding } = zipOptions(iterables, options);
            const recs = [];
            const input = openIterator(iterables, iterables[symIterator]);
            while (true) {
                let value;
                try {
                    value = stepValue(input);
                } catch (e) {
                    closeAllQuietly(itersOf(recs));
                    throw e;
                }
                if (value === DONE) break;
                try {
                    createData(recs, recs.length, flattenable(value, false));
                } catch (e) {
                    closeAllQuietly(itersOf(recs));
                    closeQuietly(input.iter);
                    throw e;
                }
            }
            const pad = [];
            if (mode === "longest") {
                try {
                    let source = padding === undefined ? undefined : openIterator(padding, padding[symIterator]);
                    for (let i = 0; i < recs.length; i++) {
                        let value = source === undefined ? DONE : stepValue(source);
                        if (value === DONE) source = value = undefined;
                        createData(pad, i, value);
                    }
                    if (source !== undefined) closeNormally(source.iter);
                } catch (e) {
                    closeAllQuietly(itersOf(recs));
                    throw e;
                }
            }
            return zipIterators(recs, mode, pad, (values) => values);
        }, 1);
        def(Iterator, "zipKeyed", function zipKeyed(iterables, options) {
            const { mode, padding } = zipOptions(iterables, options);
            const recs = [];
            const keys = [];
            const allKeys = full.ownKeys(iterables);
            const pad = [];
            try {
                for (let i = 0; i < allKeys.length; i++) {
                    const desc = full.getOwnDesc(iterables, allKeys[i]);
                    if (desc === undefined || !desc.enumerable) continue;
                    const value = iterables[allKeys[i]];
                    if (value === undefined) continue;
                    createData(keys, keys.length, allKeys[i]);
                    createData(recs, recs.length, flattenable(value, false));
                }
                if (mode === "longest") {
                    for (let i = 0; i < keys.length; i++) createData(pad, i, padding === undefined ? undefined : padding[keys[i]]);
                }
            } catch (e) {
                closeAllQuietly(itersOf(recs));
                throw e;
            }
            return zipIterators(recs, mode, pad, (values) => {
                const out = objectCreate(null);
                for (let i = 0; i < keys.length; i++) createData(out, keys[i], values[i]);
                return out;
            });
        }, 1);

        def(Iterator, "concat", function concat() {
            const items = [];
            for (let i = 0; i < arguments.length; i++) {
                const item = arguments[i];
                if (!isObj(item)) throw new TypeErrorCtor("Iterator.concat requires objects");
                const method = item[symIterator];
                if (typeof method !== "function") throw new TypeErrorCtor("Iterator.concat argument is not iterable");
                createData(items, i, [item, method]);
            }
            let at = 0;
            let cur;
            return makeIterHelper((st) => {
                while (true) {
                    if (cur === undefined) {
                        if (at === items.length) {
                            st.done = true;
                            return finished();
                        }
                        const pair = items[at++];
                        cur = openIterator(pair[0], pair[1]);
                    }
                    const step = step1(cur.next, cur.iter);
                    if (!step.done) return { value: step.value, done: false };
                    cur = undefined;
                }
            }, () => { if (cur !== undefined) closeNormally(cur.iter); });
        }, 0);

        // Iterator.prototype[Symbol.dispose]
        if (typeof Symbol.dispose !== "undefined") {
            def(iterProto, Symbol.dispose, function dispose() {
                const ret = this.return;
                if (ret !== undefined && ret !== null) {
                    vmCall(ret, this);
                }
            });
        }

        const iterHelperProto = Object.create(iterProto);
        defineProperty(iterHelperProto, Symbol.toStringTag, {
            value: "Iterator Helper",
            writable: false,
            enumerable: false,
            configurable: true,
        });
        const helperState = new WeakMap();
        def(iterHelperProto, "next", function next() {
            const st = isObjVal(this) ? vmCall(weakGet, helperState, this) : undefined;
            if (!st) throw new TypeErrorCtor("Iterator Helper.prototype.next called on incompatible receiver");
            if (st.executing) throw new TypeErrorCtor("Iterator helper is already executing");
            if (st.done) return { value: undefined, done: true };
            st.started = true;
            st.executing = true;
            try {
                return vmCall(st.step, st);
            } catch (e) {
                st.done = true;
                throw e;
            } finally {
                st.executing = false;
            }
        }, 0);
        def(iterHelperProto, "return", function returnMethod() {
            const st = isObjVal(this) ? vmCall(weakGet, helperState, this) : undefined;
            if (!st) throw new TypeErrorCtor("Iterator Helper.prototype.return called on incompatible receiver");
            if (st.executing) throw new TypeErrorCtor("Iterator helper is already executing");
            if (st.done) return { value: undefined, done: true };
            st.done = true;
            st.executing = st.started;
            try {
                if (st.onReturn) vmCall(st.onReturn, st);
            } finally {
                st.executing = false;
            }
            return { value: undefined, done: true };
        }, 0);
        function makeIterHelper(stepFn, onReturnFn) {
            const h = objectCreate(iterHelperProto);
            const st = { done: false, started: false, executing: false, step: null, onReturn: onReturnFn };
            st.step = function () { return stepFn(st); };
            vmCall(weakSet, helperState, h, st);
            return h;
        }

        def(iterProto, "map", function map(mapper) {
            if (!isObj(this)) throw new TypeErrorCtor("Iterator.prototype.map requires an object receiver");
            const iter = this;
            if (typeof mapper !== "function") {
                closeQuietly(iter);
                throw new TypeErrorCtor("mapper is not a function");
            }
            const next = iter.next;
            let i = 0;
            return makeIterHelper(function (st) {
                const step = step1(next, iter);
                if (step.done) { st.done = true; return { value: undefined, done: true }; }
                const v = step.value;
                let mapped;
                try {
                    mapped = mapper(v, i++);
                } catch (e) {
                    closeQuietly(iter);
                    throw e;
                }
                return { value: mapped, done: false };
            }, function () { closeIter(iter); });
        }, 1);

        def(iterProto, "filter", function filter(predicate) {
            if (!isObj(this)) throw new TypeErrorCtor("Iterator.prototype.filter requires an object receiver");
            const iter = this;
            if (typeof predicate !== "function") {
                closeQuietly(iter);
                throw new TypeErrorCtor("predicate is not a function");
            }
            const next = iter.next;
            let i = 0;
            return makeIterHelper(function (st) {
                while (true) {
                    const step = step1(next, iter);
                    if (step.done) { st.done = true; return { value: undefined, done: true }; }
                    const v = step.value;
                    let ok;
                    try {
                        ok = predicate(v, i++);
                    } catch (e) {
                        closeQuietly(iter);
                        throw e;
                    }
                    if (ok) return { value: v, done: false };
                }
            }, function () { closeIter(iter); });
        }, 1);

        def(iterProto, "take", function take(limit) {
            if (!isObj(this)) throw new TypeErrorCtor("Iterator.prototype.take requires an object receiver");
            const iter = this;
            let intLimit;
            try {
                const n = NumberCtor(limit);
                if (n !== n) throw new RangeErrorCtor("limit must not be NaN");
                intLimit = n === Infinity || n === -Infinity ? n : (n - (n % 1));
                if (intLimit < 0) throw new RangeErrorCtor("limit must be a non-negative number");
            } catch (e) {
                closeQuietly(iter);
                throw e;
            }
            const next = iter.next;
            let remaining = intLimit;
            return makeIterHelper(function (st) {
                if (remaining === 0) {
                    st.done = true;
                    closeIter(iter);
                    return { value: undefined, done: true };
                }
                if (remaining !== Infinity) remaining--;
                const step = step1(next, iter);
                if (step.done) { st.done = true; return { value: undefined, done: true }; }
                return { value: step.value, done: false };
            }, function () { closeIter(iter); });
        }, 1);

        def(iterProto, "drop", function drop(limit) {
            if (!isObj(this)) throw new TypeErrorCtor("Iterator.prototype.drop requires an object receiver");
            const iter = this;
            let intLimit;
            try {
                const n = NumberCtor(limit);
                if (n !== n) throw new RangeErrorCtor("limit must not be NaN");
                intLimit = n === Infinity || n === -Infinity ? n : (n - (n % 1));
                if (intLimit < 0) throw new RangeErrorCtor("limit must be a non-negative number");
            } catch (e) {
                closeQuietly(iter);
                throw e;
            }
            const next = iter.next;
            let remaining = intLimit;
            return makeIterHelper(function (st) {
                while (remaining > 0) {
                    if (remaining !== Infinity) remaining--;
                    const step = step1(next, iter);
                    if (step.done) { st.done = true; return { value: undefined, done: true }; }
                }
                const step = step1(next, iter);
                if (step.done) { st.done = true; return { value: undefined, done: true }; }
                return { value: step.value, done: false };
            }, function () { closeIter(iter); });
        }, 1);

        def(iterProto, "flatMap", function flatMap(mapper) {
            if (!isObj(this)) throw new TypeErrorCtor("Iterator.prototype.flatMap requires an object receiver");
            const iter = this;
            if (typeof mapper !== "function") {
                closeQuietly(iter);
                throw new TypeErrorCtor("mapper is not a function");
            }
            const next = iter.next;
            let i = 0;
            let innerIter = null;
            let innerNext = null;
            return makeIterHelper(function (st) {
                while (true) {
                    if (innerIter !== null) {
                        try {
                            const innerStep = step1(innerNext, innerIter);
                            if (!innerStep.done) return { value: innerStep.value, done: false };
                        } catch (e) {
                            closeQuietly(iter);
                            throw e;
                        }
                        innerIter = null;
                        innerNext = null;
                    }
                    const step = step1(next, iter);
                    if (step.done) { st.done = true; return { value: undefined, done: true }; }
                    const v = step.value;
                    try {
                        const mapped = mapper(v, i++);
                        if (!isObjVal(mapped)) {
                            throw new TypeErrorCtor("Iterator.prototype.flatMap mapper must return an iterable");
                        }
                        const symIt = mapped[symIterator];
                        const inner = symIt !== undefined && symIt !== null
                            ? openIterator(mapped, symIt)
                            : { iter: mapped, next: mapped.next };
                        innerIter = inner.iter;
                        innerNext = inner.next;
                    } catch (e) {
                        innerIter = null;
                        innerNext = null;
                        closeQuietly(iter);
                        throw e;
                    }
                }
            }, function () {
                if (innerIter !== null) {
                    const ii = innerIter;
                    innerIter = null;
                    innerNext = null;
                    try { closeIter(ii); } catch (e) { closeQuietly(iter); throw e; }
                }
                closeIter(iter);
            });
        }, 1);

        def(iterProto, "reduce", function reduce(reducer) {
            if (!isObj(this)) throw new TypeErrorCtor("Iterator.prototype.reduce requires an object receiver");
            if (typeof reducer !== "function") {
                closeQuietly(this);
                throw new TypeErrorCtor("reducer is not a function");
            }
            const next = this.next;
            let acc;
            let i = 0;
            if (arguments.length >= 2) {
                acc = arguments[1];
            } else {
                const first = step1(next, this);
                if (first.done) throw new TypeErrorCtor("Reduce of empty iterator with no initial value");
                acc = first.value;
                i = 1;
            }
            while (true) {
                const step = step1(next, this);
                if (step.done) return acc;
                const v = step.value;
                try {
                    acc = reducer(acc, v, i++);
                } catch (e) {
                    closeQuietly(this);
                    throw e;
                }
            }
        }, 1);

        def(iterProto, "forEach", function forEach(fn) {
            if (!isObj(this)) throw new TypeErrorCtor("Iterator.prototype.forEach requires an object receiver");
            if (typeof fn !== "function") {
                closeQuietly(this);
                throw new TypeErrorCtor("fn is not a function");
            }
            const next = this.next;
            let i = 0;
            while (true) {
                const step = step1(next, this);
                if (step.done) return undefined;
                const v = step.value;
                try {
                    fn(v, i++);
                } catch (e) {
                    closeQuietly(this);
                    throw e;
                }
            }
        }, 1);

        def(iterProto, "some", function some(predicate) {
            if (!isObj(this)) throw new TypeErrorCtor("Iterator.prototype.some requires an object receiver");
            if (typeof predicate !== "function") {
                closeQuietly(this);
                throw new TypeErrorCtor("predicate is not a function");
            }
            const next = this.next;
            let i = 0;
            while (true) {
                const step = step1(next, this);
                if (step.done) return false;
                const v = step.value;
                let ok;
                try {
                    ok = predicate(v, i++);
                } catch (e) {
                    closeQuietly(this);
                    throw e;
                }
                if (ok) {
                    closeIter(this);
                    return true;
                }
            }
        }, 1);

        def(iterProto, "every", function every(predicate) {
            if (!isObj(this)) throw new TypeErrorCtor("Iterator.prototype.every requires an object receiver");
            if (typeof predicate !== "function") {
                closeQuietly(this);
                throw new TypeErrorCtor("predicate is not a function");
            }
            const next = this.next;
            let i = 0;
            while (true) {
                const step = step1(next, this);
                if (step.done) return true;
                const v = step.value;
                let ok;
                try {
                    ok = predicate(v, i++);
                } catch (e) {
                    closeQuietly(this);
                    throw e;
                }
                if (!ok) {
                    closeIter(this);
                    return false;
                }
            }
        }, 1);

        def(iterProto, "find", function find(predicate) {
            if (!isObj(this)) throw new TypeErrorCtor("Iterator.prototype.find requires an object receiver");
            if (typeof predicate !== "function") {
                closeQuietly(this);
                throw new TypeErrorCtor("predicate is not a function");
            }
            const next = this.next;
            let i = 0;
            while (true) {
                const step = step1(next, this);
                if (step.done) return undefined;
                const v = step.value;
                let ok;
                try {
                    ok = predicate(v, i++);
                } catch (e) {
                    closeQuietly(this);
                    throw e;
                }
                if (ok) {
                    closeIter(this);
                    return v;
                }
            }
        }, 1);

        def(iterProto, "toArray", function toArray() {
            if (!isObj(this)) throw new TypeErrorCtor("Iterator.prototype.toArray requires an object receiver");
            const next = this.next;
            const out = [];
            while (true) {
                const step = step1(next, this);
                if (step.done) return out;
                vmCall(arrPush, out, step.value);
            }
        });
    }

    // --- TypedArray.prototype callback & ES2023 methods ---
    const taProtoParent = Object.getPrototypeOf(Uint8Array.prototype);
    const taProto = (taProtoParent && taProtoParent !== Object.prototype) ? taProtoParent : Uint8Array.prototype;
    if (taProto && taProto !== Object.prototype) {
        const validateTypedArray = __vm__.validateTA;
        const taInfo = __vm__.taInfo;
        const holdsBigInt = (ta) => taInfo(ta, 3);
        const toElement = (ta, v) => taInfo(ta, 3) ? toBigInt(v) : +v;
        // Current length, 0 when the buffer is gone
        const liveLength = (ta) => {
            const n = taInfo(ta, 0);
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
        // A step of an array iterator that reads a getter or a proxy. The VM ended the iterator, in case this throws.
        __vm__.defineRootHook("[arrayStep]", (iter, O, index, kind) => {
            if (index >= toLength(O.length)) return { value: undefined, done: true };
            const value = kind === 1 ? index : O[index];
            moveArrayIterator(iter, index + 1);
            return { value: kind === 2 ? [index, value] : value, done: false };
        });
        function valuesOf(obj, method) {
            const list = rawList();
            let n = 0;
            if (method === arrayValues && isArrayFn(obj) && peek(arrayIterProto, "next") === arrayIterNext) {
                // The same as `n < toLength(obj.length)`: a proxy may have a length like 2.5
                for (; n + 1 <= obj.length; n++) list[n] = obj[n];
                return list;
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
                if (C === null || (typeof C !== "object" && typeof C !== "function")) {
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
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            for (let i = 0; i < len; i++) vmCall(cb, thisArg, this[i], i, this);
        }, 1);
        def(taProto, "map", function map(cb) {
            const len = validateTypedArray(this);
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            const out = taSpeciesCreate(this, len);
            for (let i = 0; i < len; i++) out[i] = vmCall(cb, thisArg, this[i], i, this);
            return out;
        }, 1);
        def(taProto, "filter", function filter(cb) {
            const len = validateTypedArray(this);
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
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
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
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
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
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
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            for (let i = 0; i < len; i++) if (vmCall(cb, thisArg, this[i], i, this)) return true;
            return false;
        }, 1);
        def(taProto, "every", function every(cb) {
            const len = validateTypedArray(this);
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            for (let i = 0; i < len; i++) if (!vmCall(cb, thisArg, this[i], i, this)) return false;
            return true;
        }, 1);
        def(taProto, "find", function find(cb) {
            const len = validateTypedArray(this);
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            for (let i = 0; i < len; i++) {
                const v = this[i];
                if (vmCall(cb, thisArg, v, i, this)) return v;
            }
            return undefined;
        }, 1);
        def(taProto, "findIndex", function findIndex(cb) {
            const len = validateTypedArray(this);
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            for (let i = 0; i < len; i++) if (vmCall(cb, thisArg, this[i], i, this)) return i;
            return -1;
        }, 1);
        def(taProto, "findLast", function findLast(cb) {
            const len = validateTypedArray(this);
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            for (let i = len - 1; i >= 0; i--) {
                const v = this[i];
                if (vmCall(cb, thisArg, v, i, this)) return v;
            }
            return undefined;
        }, 1);
        def(taProto, "findLastIndex", function findLastIndex(cb) {
            const len = validateTypedArray(this);
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            for (let i = len - 1; i >= 0; i--) if (vmCall(cb, thisArg, this[i], i, this)) return i;
            return -1;
        }, 1);
        def(taProto, "sort", function sort(comparefn) {
            if (comparefn !== undefined && typeof comparefn !== "function") {
                throw new TypeErrorCtor("The comparison function must be either a function or undefined");
            }
            const len = validateTypedArray(this, true);
            let items = rawList();
            for (let i = 0; i < len; i++) items[i] = this[i];
            const cmp = comparefn !== undefined
                ? function (a, b) { return +comparefn(a, b); }
                : function (a, b) {
                    if (a !== a && b !== b) return 0;
                    if (a !== a) return 1;
                    if (b !== b) return -1;
                    if (a < b) return -1;
                    if (a > b) return 1;
                    if (a === 0 && b === 0) {
                        const aNeg = 1 / a === -Infinity;
                        const bNeg = 1 / b === -Infinity;
                        if (aNeg && !bNeg) return -1;
                        if (!aNeg && bNeg) return 1;
                    }
                    return 0;
                };
            items = mergeSort(items, len, cmp);
            for (let i = 0; i < len; i++) this[i] = items[i];
            return this;
        }, 1);
        function taDefaultCtor(exemplar) {
            return taCtorByTag[taKind(exemplar)];
        }
        def(taProto, "toSorted", function toSorted(comparefn) {
            if (comparefn !== undefined && typeof comparefn !== "function") {
                throw new TypeErrorCtor("The comparison function must be either a function or undefined");
            }
            const len = validateTypedArray(this);
            const C = taDefaultCtor(this);
            const copy = new C(len);
            for (let i = 0; i < len; i++) copy[i] = this[i];
            return vmCall(taSort, copy, comparefn);
        }, 1);
        def(taProto, "toReversed", function toReversed() {
            const len = validateTypedArray(this);
            const C = taDefaultCtor(this);
            const copy = new C(len);
            for (let i = 0; i < len; i++) copy[i] = this[len - 1 - i];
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
            for (let i = 0; i < len; i++) out[i] = i === k ? val : this[i];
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
            for (; k < end; k++) if (this[k] === searchElement) return k;
            return -1;
        }, 1);
        def(taProto, "lastIndexOf", function lastIndexOf(searchElement, fromIndex) {
            const len = validateTypedArray(this);
            if (len === 0) return -1;
            const n = arguments.length >= 2 ? toIntOrInf(fromIndex) : len - 1;
            let k = mathMin(n >= 0 ? (n < len - 1 ? n : len - 1) : len + n, liveLength(this) - 1);
            for (; k >= 0; k--) if (this[k] === searchElement) return k;
            return -1;
        }, 1);
        def(taProto, "includes", function includes(searchElement, fromIndex) {
            const len = validateTypedArray(this);
            if (len === 0) return false;
            const n = arguments.length >= 2 ? toIntOrInf(fromIndex) : 0;
            if (n >= len) return false;
            let k = n >= 0 ? n : len + n;
            if (k < 0) k = 0;
            for (; k < len; k++) {
                const v = this[k];
                if (v === searchElement || (v !== v && searchElement !== searchElement)) return true;
            }
            return false;
        }, 1);
        def(taProto, "join", function join(separator) {
            const len = validateTypedArray(this);
            const sep = separator === undefined ? "," : toStr(separator);
            let out = "";
            for (let i = 0; i < len; i++) {
                if (i > 0) out += sep;
                const el = this[i];
                if (el !== undefined) out += "" + el;
            }
            return out;
        }, 1);
        def(taProto, "reverse", function reverse() {
            const len = validateTypedArray(this, true);
            const mid = (len / 2) | 0;
            for (let i = 0; i < mid; i++) {
                const j = len - 1 - i;
                const tmp = this[i];
                this[i] = this[j];
                this[j] = tmp;
            }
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
            for (; k < fin; k++) this[k] = val;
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
                if (count > 0) {
                    const tmp = rawList();
                    for (let i = 0; i < count; i++) tmp[i] = this[from + i];
                    for (let i = 0; i < count; i++) this[to + i] = tmp[i];
                }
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
            const args = [buffer, taInfo(this, 1) + k * bpe];
            if (!taInfo(this, 2) || end !== undefined) createData(args, 2, fin > k ? fin - k : 0);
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
                for (let i = 0; i < count && k + i < curLen; i++) {
                    out[i] = this[k + i];
                }
            }
            return out;
        }, 2);
        def(taProto, "set", function set(source, offset) {
            if (slotOf(this) !== "TypedArray") throw new TypeErrorCtor("TypedArray.prototype.set called on incompatible receiver");
            if (taInfo(this, 4)) throw new TypeErrorCtor("Cannot write to an immutable ArrayBuffer");
            const targetOffset = toIntOrInf(offset);
            if (targetOffset < 0) throw new RangeErrorCtor("offset is out of bounds");
            const targetLen = validateTypedArray(this);
            if (slotOf(source) === "TypedArray") {
                const srcLen = validateTypedArray(source);
                if (holdsBigInt(this) !== holdsBigInt(source)) throw new TypeErrorCtor("Cannot mix BigInt and other types");
                if (srcLen + targetOffset > targetLen) throw new RangeErrorCtor("Source is too large");
                // Read everything first, the two may share memory
                const tmp = rawList();
                for (let i = 0; i < srcLen; i++) tmp[i] = source[i];
                for (let i = 0; i < srcLen; i++) this[targetOffset + i] = tmp[i];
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
                if (mapfn !== undefined && typeof mapfn !== "function") throw new TypeErrorCtor("mapfn must be a function");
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

            // Wrap all 11 concrete TypedArray constructors so `new TA(arrayLike)` & `new TA(iterable)` work!
            const taNames = [
                "Int8Array", "Uint8Array", "Uint8ClampedArray",
                "Int16Array", "Uint16Array", "Int32Array", "Uint32Array",
                "Float32Array", "Float64Array", "BigInt64Array", "BigUint64Array",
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
                    if (!new.target) throw new TypeErrorCtor("Constructor " + taName + " requires 'new'");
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

    // --- Dynamic import hooks: [import], [import.source], [import.defer] ---
    const vmModInfo = __vm__.modInfo;
    const vmModSetStatus = __vm__.modSetStatus;
    const vmModSetDeferredNs = __vm__.modSetDeferredNs;
    const vmExecModBody = __vm__.execModBody;
    const modEvalPromises = Object.create(null);
    const modCycleRoots = Object.create(null);

    // Rejects as soon as one of the promises does
    function waitForAll(promises) {
        return new PromiseCtor((resolve, reject) => {
            let remaining = promises.length;
            for (let i = 0; i < promises.length; i++) promiseThen(promises[i], () => { if (--remaining === 0) resolve(undefined); }, reject);
        });
    }
    // Does not return promises from handlers: resolving with a promise calls its public `then`
    function execAfter(promises, mid) {
        return new PromiseCtor((resolve, reject) => {
            promiseThen(waitForAll(promises), () => {
                try {
                    const job = vmExecModBody(mid);
                    if (slotOf(job) === "Promise") promiseThen(job, resolve, reject);
                    else resolve(undefined);
                } catch (e) {
                    reject(e);
                }
            }, reject);
        });
    }
    function readyForSyncExecution(mid, seen) {
        if (mid in seen) return true;
        seen[mid] = true;
        const info = vmModInfo(mid);
        if (info[0] >= 2) return true; // MOD_EVALUATED, MOD_FAILED
        if (info[0] === 1 || info[1]) return false;
        const deps = info[2];
        for (let i = 0; i < deps.length; i++) if (!readyForSyncExecution(deps[i], seen)) return false;
        return true;
    }
    // Evaluates a module that was imported with `import defer`, when its namespace is used
    function evaluateDeferred(mid) {
        const status = vmModInfo(mid)[0];
        if (status === 2) return;
        if (!readyForSyncExecution(mid, objectCreate(null))) {
            throw new TypeErrorCtor("Cannot evaluate a deferred module that is still evaluating or has top-level await");
        }
        evaluateVmModuleGraph(mid);
    }
    // Evaluates a module, or what can not be deferred of it, and settles with its namespace
    function importNamespace(kind, mid, resolve, reject) {
        try {
            const info = vmModInfo(mid);
            const waiting = [];
            if (kind === "defer") {
                for (let i = 0; i < info[6].length; i++) {
                    const job = evaluateVmModuleGraph(info[6][i]);
                    if (job !== undefined) vmCall(arrPush, waiting, job);
                }
            } else {
                const job = evaluateVmModuleGraph(mid);
                if (job !== undefined) vmCall(arrPush, waiting, job);
            }
            const ns = kind === "defer" ? deferredNs(mid) : info[3];
            if (waiting.length === 0) resolve(ns);
            else promiseThen(waitForAll(waiting), () => resolve(ns), reject);
        } catch (e) {
            reject(e);
        }
    }
    function evaluateVmModuleGraph(rootId) {
        const stack = [];
        let nextIndex = 0;
        const low = objectCreate(null);
        function visit(mid) {
            if (mid in modCycleRoots) mid = modCycleRoots[mid];
            const info = vmModInfo(mid);
            if (!info) return undefined;
            const status = info[0];
            if (status === 3) throw info[5]; // MOD_FAILED
            if (status === 2) return undefined; // MOD_EVALUATED
            if (status === 1) return modEvalPromises[mid]; // MOD_EVALUATING
            vmModSetStatus(mid, 1, undefined);
            const start = nextIndex++;
            low[mid] = start;
            vmCall(arrPush, stack, mid);
            const deps = info[2];
            const waiting = [];
            for (let i = 0; i < deps.length; i++) {
                const depId = deps[i];
                const job = visit(depId);
                if (depId in low && low[depId] < low[mid]) low[mid] = low[depId];
                if (job !== undefined && vmCall(arrIndexOf, waiting, job) === -1) vmCall(arrPush, waiting, job);
            }
            const job = waiting.length > 0 ? execAfter(waiting, mid) : vmExecModBody(mid);
            if (slotOf(job) === "Promise") {
                modEvalPromises[mid] = promiseThen(job, function () {
                    vmModSetStatus(mid, 2, undefined);
                }, function (err) {
                    vmModSetStatus(mid, 3, err);
                    throw err;
                });
            } else {
                vmModSetStatus(mid, 2, undefined);
            }
            if (low[mid] === start) {
                let member;
                do {
                    member = vmCall(arrPop, stack);
                    delete low[member];
                    modCycleRoots[member] = mid;
                } while (member !== mid);
            }
            return modEvalPromises[mid];
        }
        try {
            return visit(rootId);
        } catch (err) {
            for (let i = 0; i < stack.length; i++) {
                vmModSetStatus(stack[i], 3, err);
            }
            throw err;
        }
    }

    // The module loader of the Test262 runner. Only a VM without a host loader looks at it.
    function testLoaderOf() {
        if (__vm__.hostImport !== undefined) return undefined;
        const desc = full.getOwnDesc(realmGlobal, "__t262_import");
        return desc === undefined ? undefined : desc.value;
    }
    function makeDynamicImport(kind) {
        return function dynamicImport(specifier, options) {
            return importModule(kind, __vm__.callerName(), specifier, options, testLoaderOf());
        };
    }
    function importModule(kind, referrer, specifier, options, testLoader) {
        return new PromiseCtor(function (resolve, reject) {
            let spec;
            try {
                spec = toStr(specifier);
            } catch (e) {
                reject(e);
                return;
            }
            let attrType = undefined;
            if (options !== undefined) {
                if (options == null || (typeof options !== "object" && typeof options !== "function")) {
                    reject(new TypeErrorCtor("Import options must be an object"));
                    return;
                }
                const attrs = options.with;
                if (attrs !== undefined) {
                    if (attrs == null || (typeof attrs !== "object" && typeof attrs !== "function")) {
                        reject(new TypeErrorCtor("Import attributes must be an object"));
                        return;
                    }
                    const keys = reflectOwnKeys(attrs);
                    let valid = true;
                    for (let i = 0; i < keys.length; i++) {
                        const k = keys[i];
                        if (typeof k !== "string") continue;
                        const desc = reflectGetOwnPropertyDescriptor(attrs, k);
                        if (desc === undefined || !desc.enumerable) continue;
                        const v = attrs[k];
                        if (typeof v !== "string") valid = false;
                        else if (k === "type") attrType = v;
                    }
                    if (!valid) {
                        reject(new TypeErrorCtor("Import attribute value must be a string"));
                        return;
                    }
                }
            }
            if (kind === "source") {
                reject(new SyntaxErrorCtor("import.source is not supported for specifier: " + spec));
                return;
            }
            const load = __vm__.hostImport;
            if (load !== undefined) {
                promiseThen(load(spec, attrType, referrer, __vm__.realmId), (mid) => importNamespace(kind, mid, resolve, reject), reject);
                return;
            }
            if (typeof testLoader === "function") {
                promiseThen(vmCall(resolvePromise, PromiseCtor, undefined), () => {
                    let mid;
                    try {
                        mid = testLoader(spec, kind, attrType).__vmModId;
                    } catch (e) {
                        reject(e);
                        return;
                    }
                    importNamespace(kind, mid, resolve, reject);
                });
                return;
            }
            const ns = objectCreate(null);
            defineProperty(ns, symToStringTag, { __proto__: null, value: "Module", writable: false, enumerable: false, configurable: false });
            resolve(ns);
        });
    }
    __vm__.defineRootHook("[import]", makeDynamicImport("eval"));
    __vm__.defineRootHook("[import.source]", makeDynamicImport("source"));
    __vm__.defineRootHook("[import.defer]", makeDynamicImport("defer"));
    __vm__.defineRootHook("[deferredNs]", deferredNs);
    function deferredNs(mid) {
        const info = vmModInfo(mid);
        if (info[4] !== undefined) return info[4];
        const ns = info[3];
        const trigger = () => evaluateDeferred(mid);
        const target = objectCreate(null);
        const keys = objectGetOwnPropertyNames(ns);
        for (let i = 0; i < keys.length; i++) {
            defineProperty(target, keys[i], { __proto__: null, value: undefined, writable: true, enumerable: true, configurable: false });
        }
        defineProperty(target, symToStringTag, { __proto__: null, value: "Deferred Module", writable: false, enumerable: false, configurable: false });
        objectPreventExtensions(target);
        function isSymLike(k) {
            return typeof k === "symbol" || k === "then";
        }
        const deferred = new ProxyCtor(target, {
            __proto__: null,
            ownKeys() {
                trigger();
                return reflectOwnKeys(target);
            },
            has(t, k) {
                if (!isSymLike(k)) trigger();
                return reflectHas(t, k);
            },
            deleteProperty(t, k) {
                if (!isSymLike(k)) trigger();
                return reflectDeleteProperty(t, k);
            },
            get(t, k, r) {
                if (isSymLike(k)) return reflectGet(t, k, r);
                trigger();
                return reflectGet(ns, k, ns);
            },
            getOwnPropertyDescriptor(t, k) {
                if (isSymLike(k)) return reflectGetOwnPropertyDescriptor(t, k);
                trigger();
                return reflectGetOwnPropertyDescriptor(ns, k);
            },
            defineProperty(t, k, desc) {
                rawSetProto(desc, null);
                if (isSymLike(k)) return reflectDefineProperty(t, k, desc);
                trigger();
                const cur = reflectGetOwnPropertyDescriptor(ns, k);
                if (!cur) return false;
                if (desc.configurable) return false;
                if (desc.enumerable === false) return false;
                if (desc.writable === false) return false;
                if ("get" in desc || "set" in desc) return false;
                if ("value" in desc && !objectIs(cur.value, desc.value)) return false;
                return true;
            },
            set() {
                return false;
            },
        });
        vmModSetDeferredNs(mid, deferred);
        return deferred;
    }
    __vm__.defineRootHook("[copyDataProps]", function copyDataProperties(target, source) {
        if (source === null || source === undefined) return target;
        const from = ObjectCtor(source);
        const keys = reflectOwnKeys(from);
        for (let i = 0; i < keys.length; i++) {
            const key = keys[i];
            const desc = objectGetOwnPropertyDescriptor(from, key);
            if (desc !== undefined && desc.enumerable) {
                const val = from[key];
                defineProperty(target, key, { __proto__: null, value: val, writable: true, enumerable: true, configurable: true });
            }
        }
        return target;
    });

    // The constructor would iterate `errors`, which a program can observe
    function allRejected(errors) {
        const err = rawSetProto(new ErrorCtor("All promises were rejected"), AggregateErrorCtor.prototype);
        defineProperty(err, "errors", { __proto__: null, value: errors, writable: true, enumerable: false, configurable: true });
        return err;
    }

    // --- Promise.try, Promise.resolve/reject, Promise.prototype.catch/finally, Promise.all/race/allSettled/any ---
    function newPromiseCapability(C) {
        if (typeof C !== "function") {
            throw new TypeErrorCtor("Promise constructor must be a function");
        }
        let resFn, rejFn;
        const execFn = (resolve, reject) => {
            if (resFn !== undefined || rejFn !== undefined) {
                throw new TypeErrorCtor("Promise executor already invoked with resolve/reject");
            }
            resFn = resolve;
            rejFn = reject;
        };
        __vm__.setMeta(execFn, "", 2, false);
        const promise = new C(execFn);
        if (typeof resFn !== "function" || typeof rejFn !== "function") {
            throw new TypeErrorCtor("Promise resolve or reject function is not callable");
        }
        return { promise: promise, resolve: resFn, reject: rejFn };
    }

    def(PromiseCtor, "try", function tryFn(callbackfn) {
        if (this == null || typeof this !== "object" && typeof this !== "function") {
            throw new TypeErrorCtor("Promise.try requires a constructor receiver");
        }
        const cap = newPromiseCapability(this);
        const args = [];
        for (let i = 1; i < arguments.length; i++) vmCall(arrPush, args, arguments[i]);
        try {
            const val = rApply(callbackfn, undefined, args);
            rApply(cap.resolve, undefined, [val]);
        } catch (e) {
            rApply(cap.reject, undefined, [e]);
        }
        return cap.promise;
    });

    def(PromiseCtor, "resolve", function resolve(x) {
        if (this == null || (typeof this !== "object" && typeof this !== "function")) {
            throw new TypeErrorCtor("Promise.resolve requires an object receiver");
        }
        if (slotOf(x) === "Promise" && x.constructor === this) {
            return x;
        }
        const cap = newPromiseCapability(this);
        rApply(cap.resolve, undefined, [x]);
        return cap.promise;
    });

    const promiseResolveFn = PromiseCtor.resolve;
    // AsyncGenerator.prototype.return at a `yield`, with a promise whose `constructor` may be anything
    const { return: asyncGenReturn, throw: asyncGenThrow } = Object.getPrototypeOf((async function* () {}).prototype);
    __vm__.defineRootHook("[returnToYield]", function returnToYield(value) {
        let p;
        try {
            p = rApply(promiseResolveFn, PromiseCtor, [value]);
        } catch (e) {
            return rApply(asyncGenThrow, this, [e]);
        }
        return rApply(asyncGenReturn, this, [p, returnToYield]);
    });

    def(PromiseCtor, "withResolvers", function withResolvers() {
        const cap = newPromiseCapability(this);
        return { promise: cap.promise, resolve: cap.resolve, reject: cap.reject };
    }, 0);

    // PromiseResolve and PerformPromiseThen, with an error from the former as a rejection
    function settleWith(resolve, reject, value, onFulfilled, onError) {
        let p;
        try {
            p = rApply(promiseResolveFn, PromiseCtor, [value]);
        } catch (e) {
            if (onError !== undefined) onError();
            reject(e);
            return;
        }
        vmThen(p, (v) => resolve(onFulfilled(v)), (e) => {
            if (onError !== undefined) onError();
            reject(e);
        });
    }
    __vm__.defineRootHook("[awaitReturn]", (value) => new PromiseCtor((resolve, reject) => {
        settleWith(resolve, reject, value, (v) => ({ value: v, done: true }));
    }));
    // %AsyncFromSyncIteratorPrototype%
    function asyncFromSync(rec) {
        const { iter } = rec;
        const perform = (fn) => new PromiseCtor((resolve, reject) => {
            // step(result, closeOnRejection)
            fn((result, close) => {
                if (!isObj(result)) throw new TypeErrorCtor("Iterator result is not an object");
                const done = !!result.done;
                const value = result.value;
                settleWith(resolve, reject, value, (v) => ({ value: v, done }), close && !done ? () => closeQuietly(iter) : undefined);
            }, resolve);
        });
        return {
            __proto__: null,
            next() {
                const args = arguments;
                return perform((step) => step(rApply(rec.next, iter, args), true));
            },
            return(value) {
                const args = arguments;
                return perform((step, resolve) => {
                    const method = iter.return;
                    if (method === undefined || method === null) resolve({ value, done: true });
                    else step(rApply(method, iter, args), false);
                });
            },
            throw() {
                const args = arguments;
                return perform((step) => {
                    const method = iter.throw;
                    if (method === undefined || method === null) {
                        closeNormally(iter);
                        throw new TypeErrorCtor("The iterator does not provide a 'throw' method");
                    }
                    step(rApply(method, iter, args), true);
                });
            },
        };
    }
    // GetIterator(iterable, async)
    __vm__.defineRootHook("[asyncIteratorOf]", function () {
        if (this === undefined || this === null) throw new TypeErrorCtor("Value is not async iterable");
        const method = this[symAsyncIterator];
        if (method === undefined || method === null) return asyncFromSync(openIterator(this, this[symIterator]));
        if (typeof method !== "function") throw new TypeErrorCtor("Value is not async iterable");
        const iter = rApply(method, this, []);
        if (!isObj(iter)) throw new TypeErrorCtor("Async iterator is not an object");
        return iter;
    });

    __vm__.defineRootHook("[asyncIteratorReturn]", function () {
        const method = this.return;
        if (method === undefined || method === null) return undefined;
        return { __proto__: null, value: rApply(method, this, []) };
    });

    // The native `then` always creates an intrinsic promise; this is for the other species
    const vmThen = __vm__.promiseThen;
    const FB_SPECIES = 2048;
    __vm__.setFallback(PromiseCtor.prototype.then, function then(onFulfilled, onRejected) {
        const C = speciesConstructor(this, PromiseCtor);
        if (C === PromiseCtor) return vmThen(this, onFulfilled, onRejected);
        const cap = newPromiseCapability(C);
        const { resolve, reject } = cap;
        const reaction = (handler, settle) => (value) => {
            let result = value;
            if (typeof handler === "function") {
                try {
                    result = rApply(handler, undefined, [value]);
                } catch (e) {
                    rApply(reject, undefined, [e]);
                    return;
                }
                settle = resolve;
            }
            rApply(settle, undefined, [result]);
        };
        vmThen(this, reaction(onFulfilled, resolve), reaction(onRejected, reject));
        return cap.promise;
    }, FB_SPECIES);

    def(PromiseCtor, "reject", function reject(r) {
        if (this == null || (typeof this !== "object" && typeof this !== "function")) {
            throw new TypeErrorCtor("Promise.reject requires an object receiver");
        }
        const cap = newPromiseCapability(this);
        rApply(cap.reject, undefined, [r]);
        return cap.promise;
    });

    def(PromiseCtor.prototype, "catch", function catchFn(onRejected) {
        return this.then(undefined, onRejected); // observable
    });

    def(PromiseCtor.prototype, "finally", function finallyFn(onFinally) {
        const promise = this;
        if (promise == null || (typeof promise !== "object" && typeof promise !== "function")) {
            throw new TypeErrorCtor("Promise.prototype.finally requires an object receiver");
        }
        const C = speciesConstructor(promise, PromiseCtor);
        if (typeof onFinally !== "function") {
            return promise.then(onFinally, onFinally); // observable
        }
        const thenFinally = (value) => {
            const valThunk = () => value;
            __vm__.setMeta(valThunk, "", 0, false);
            return rApply(promiseResolveFn, C, [onFinally()]).then(valThunk); // observable
        };
        const catchFinally = (reason) => {
            const thrower = () => { throw reason; };
            __vm__.setMeta(thrower, "", 0, false);
            return rApply(promiseResolveFn, C, [onFinally()]).then(thrower); // observable
        };
        __vm__.setMeta(thenFinally, "", 1, false);
        __vm__.setMeta(catchFinally, "", 1, false);
        return promise.then(thenFinally, catchFinally); // observable
    });

    def(PromiseCtor, "all", function all(iterable) {
        const C = this;
        const cap = newPromiseCapability(C);
        let promiseResolve;
        try {
            promiseResolve = C.resolve;
            if (typeof promiseResolve !== "function") {
                throw new TypeErrorCtor("Promise.resolve is not a function");
            }
            const values = [];
            let remaining = 1;
            let index = 0;
            iterate(iterable, function (nextValue) {
                const curIdx = index++;
                defineProperty(values, curIdx, { __proto__: null, value: undefined, writable: true, enumerable: true, configurable: true });
                remaining++;
                const nextPromise = vmCall(promiseResolve, C, nextValue);
                let alreadyCalled = false;
                const onFulfilled = (x) => {
                    if (alreadyCalled) return;
                    alreadyCalled = true;
                    defineProperty(values, curIdx, { __proto__: null, value: x, writable: true, enumerable: true, configurable: true });
                    remaining--;
                    if (remaining === 0) rApply(cap.resolve, undefined, [values]);
                };
                __vm__.setMeta(onFulfilled, "", 1, false);
                nextPromise.then(onFulfilled, cap.reject); // observable
            });
            remaining--;
            if (remaining === 0) rApply(cap.resolve, undefined, [values]);
        } catch (e) {
            rApply(cap.reject, undefined, [e]);
        }
        return cap.promise;
    });

    def(PromiseCtor, "race", function race(iterable) {
        const C = this;
        const cap = newPromiseCapability(C);
        try {
            const promiseResolve = C.resolve;
            if (typeof promiseResolve !== "function") {
                throw new TypeErrorCtor("Promise.resolve is not a function");
            }
            iterate(iterable, function (nextValue) {
                const nextPromise = vmCall(promiseResolve, C, nextValue);
                nextPromise.then(cap.resolve, cap.reject); // observable
            });
        } catch (e) {
            rApply(cap.reject, undefined, [e]);
        }
        return cap.promise;
    });

    def(PromiseCtor, "allSettled", function allSettled(iterable) {
        const C = this;
        const cap = newPromiseCapability(C);
        try {
            const promiseResolve = C.resolve;
            if (typeof promiseResolve !== "function") {
                throw new TypeErrorCtor("Promise.resolve is not a function");
            }
            const values = [];
            let remaining = 1;
            let index = 0;
            iterate(iterable, function (nextValue) {
                const curIdx = index++;
                defineProperty(values, curIdx, { __proto__: null, value: undefined, writable: true, enumerable: true, configurable: true });
                remaining++;
                const nextPromise = vmCall(promiseResolve, C, nextValue);
                let alreadyCalled = false;
                const onFulfilled = (x) => {
                    if (alreadyCalled) return;
                    alreadyCalled = true;
                    defineProperty(values, curIdx, { __proto__: null, value: { status: "fulfilled", value: x }, writable: true, enumerable: true, configurable: true });
                    remaining--;
                    if (remaining === 0) rApply(cap.resolve, undefined, [values]);
                };
                const onRejected = (r) => {
                    if (alreadyCalled) return;
                    alreadyCalled = true;
                    defineProperty(values, curIdx, { __proto__: null, value: { status: "rejected", reason: r }, writable: true, enumerable: true, configurable: true });
                    remaining--;
                    if (remaining === 0) rApply(cap.resolve, undefined, [values]);
                };
                __vm__.setMeta(onFulfilled, "", 1, false);
                __vm__.setMeta(onRejected, "", 1, false);
                nextPromise.then(onFulfilled, onRejected); // observable
            });
            remaining--;
            if (remaining === 0) rApply(cap.resolve, undefined, [values]);
        } catch (e) {
            rApply(cap.reject, undefined, [e]);
        }
        return cap.promise;
    });

    def(PromiseCtor, "any", function any(iterable) {
        const C = this;
        const cap = newPromiseCapability(C);
        try {
            const promiseResolve = C.resolve;
            if (typeof promiseResolve !== "function") {
                throw new TypeErrorCtor("Promise.resolve is not a function");
            }
            const errors = [];
            let remaining = 1;
            let index = 0;
            iterate(iterable, function (nextValue) {
                const curIdx = index++;
                defineProperty(errors, curIdx, { __proto__: null, value: undefined, writable: true, enumerable: true, configurable: true });
                remaining++;
                const nextPromise = vmCall(promiseResolve, C, nextValue);
                let alreadyCalled = false;
                const onRejected = (r) => {
                    if (alreadyCalled) return;
                    alreadyCalled = true;
                    defineProperty(errors, curIdx, { __proto__: null, value: r, writable: true, enumerable: true, configurable: true });
                    remaining--;
                    if (remaining === 0) rApply(cap.reject, undefined, [allRejected(errors)]);
                };
                __vm__.setMeta(onRejected, "", 1, false);
                nextPromise.then(cap.resolve, onRejected); // observable
            });
            remaining--;
            if (remaining === 0) rApply(cap.reject, undefined, [allRejected(errors)]);
        } catch (e) {
            rApply(cap.reject, undefined, [e]);
        }
        return cap.promise;
    });

    // --- JSON.rawJSON / JSON.isRawJSON / JSON.parse(reviver) / JSON.stringify(replacer, space) ---
    const rawJsonSet = new WeakMap();
    const nativeJsonParse = JSON.parse;
    const nativeJsonStringify = JSON.stringify;

    def(JSON, "rawJSON", function rawJSON(text) {
        const jsonString = toStr(text);
        if (jsonString.length === 0) throw new SyntaxErrorCtor("JSON.rawJSON cannot be empty");
        const first = vmCall(strCharCodeAt, jsonString, 0);
        const last = vmCall(strCharCodeAt, jsonString, jsonString.length - 1);
        if (first === 0x20 || first === 0x09 || first === 0x0A || first === 0x0D ||
            last === 0x20 || last === 0x09 || last === 0x0A || last === 0x0D ||
            first === 0x7B || first === 0x5B) {
            throw new SyntaxErrorCtor("Invalid rawJSON value");
        }
        nativeJsonParse(jsonString);
        const obj = objectCreate(null);
        defineProperty(obj, "rawJSON", { __proto__: null, value: jsonString, writable: false, enumerable: true, configurable: false });
        objectFreeze(obj);
        vmCall(weakSet, rawJsonSet, obj, true);
        return obj;
    });

    def(JSON, "isRawJSON", function isRawJSON(O) {
        return O !== null && typeof O === "object" && vmCall(weakHas, rawJsonSet, O);
    });

    // `node` is [value, source text or child nodes] from the parser, or undefined
    function internalize(holder, name, reviver, node) {
        const val = holder[name];
        const matches = node !== undefined && objectIs(node[0], val);
        const context = {};
        if (isObj(val)) {
            const isArr = isArrayFn(val);
            const children = matches ? node[1] : undefined;
            const keys = isArr ? undefined : full.keys(val);
            const len = isArr ? toLength(val.length) : keys.length;
            for (let i = 0; i < len; i++) {
                const key = isArr ? StringCtor(i) : keys[i];
                const child = children === undefined || (isArr && i >= children.length) ? undefined : children[key];
                const el = internalize(val, key, reviver, child);
                if (el === undefined) reflectDeleteProperty(val, key);
                else reflectDefineProperty(val, key, { __proto__: null, value: el, writable: true, enumerable: true, configurable: true });
            }
        } else if (matches) {
            createData(context, "source", node[1]);
        }
        return rApply(reviver, holder, [name, val, context]);
    }
    def(JSON, "parse", function parse(text, reviver) {
        const source = toStr(text);
        if (typeof reviver !== "function") return nativeJsonParse(source);
        const node = nativeJsonParse(source, true);
        return internalize({ "": node[0] }, "", reviver, node);
    }, 2);

    const booleanValueOf = Boolean.prototype.valueOf;
    const bigintValueOf = BigInt.prototype.valueOf;
    def(JSON, "stringify", function stringify(value, replacer, space) {
        if (replacer === undefined && space === undefined && !(value !== null && typeof value === "object" && vmCall(weakHas, rawJsonSet, value))) {
            // Fast path when no replacer/space and no toJSON/rawJSON on top-level
            if (value === null || (!isObj(value) && typeof value !== "bigint")) return nativeJsonStringify(value);
        }
        const replacerFn = typeof replacer === "function" ? replacer : null;
        let propList = null;
        if (isArrayFn(replacer)) {
            propList = [];
            const len = toLength(replacer.length);
            for (let i = 0; i < len; i++) {
                const item = replacer[i];
                let s = null;
                if (typeof item === "string") s = item;
                else if (typeof item === "number") s = toStr(item);
                else if (slotOf(item) === "String" || slotOf(item) === "Number") s = toStr(item);
                if (s !== null && vmCall(arrIndexOf, propList, s) === -1) vmCall(arrPush, propList, s);
            }
        }
        let gap = "";
        if (typeof space === "number" || slotOf(space) === "Number") {
            const n = mathMin(10, toIntOrInf(space));
            for (let i = 0; i < n; i++) gap += " ";
        } else if (typeof space === "string" || slotOf(space) === "String") {
            gap = vmCall(strSlice, toStr(space), 0, 10);
        }
        const stack = [];
        function ser(holder, key, indent) {
            let val = holder[key];
            if (isObj(val) || typeof val === "bigint") {
                const toJSON = val.toJSON;
                if (typeof toJSON === "function") val = vmCall(toJSON, val, key);
            }
            if (replacerFn !== null) val = vmCall(replacerFn, holder, key, val);
            if (val !== null && typeof val === "object") {
                if (vmCall(weakHas, rawJsonSet, val)) return val.rawJSON;
                const slot = slotOf(val);
                if (slot === "Number") val = +val;
                else if (slot === "String") val = toStr(val);
                else if (slot === "Boolean") val = rApply(booleanValueOf, val, []);
                else if (slot === "BigInt") val = rApply(bigintValueOf, val, []);
            }
            if (val === null) return "null";
            if (val === true) return "true";
            if (val === false) return "false";
            if (typeof val === "string") return nativeJsonStringify(val);
            if (typeof val === "number") return isFiniteFn(val) ? StringCtor(val) : "null";
            if (typeof val === "bigint") throw new TypeErrorCtor("Do not know how to serialize a BigInt");
            if (typeof val !== "object") return undefined;
            for (let i = 0; i < stack.length; i++) {
                if (stack[i] === val) throw new TypeErrorCtor("Converting circular structure to JSON");
            }
            vmCall(arrPush, stack, val);
            const stepback = indent;
            const nextIndent = indent + gap;
            let out;
            if (isArrayFn(val)) {
                const parts = [];
                const len = toLength(val.length);
                for (let i = 0; i < len; i++) {
                    const p = ser(val, StringCtor(i), nextIndent);
                    vmCall(arrPush, parts, p === undefined ? "null" : p);
                }
                if (parts.length === 0) out = "[]";
                else if (gap === "") out = "[" + vmCall(arrJoin, parts, ",") + "]";
                else out = "[\n" + nextIndent + vmCall(arrJoin, parts, ",\n" + nextIndent) + "\n" + stepback + "]";
            } else {
                const keys = propList !== null ? propList : full.keys(val);
                const parts = [];
                for (let i = 0; i < keys.length; i++) {
                    const k = keys[i];
                    const p = ser(val, k, nextIndent);
                    if (p !== undefined) {
                        vmCall(arrPush, parts, nativeJsonStringify(k) + (gap === "" ? ":" : ": ") + p);
                    }
                }
                if (parts.length === 0) out = "{}";
                else if (gap === "") out = "{" + vmCall(arrJoin, parts, ",") + "}";
                else out = "{\n" + nextIndent + vmCall(arrJoin, parts, ",\n" + nextIndent) + "\n" + stepback + "}";
            }
            vmCall(arrPop, stack);
            return out;
        }
        return ser({ "": value }, "", "");
    });

    // --- legacy __defineGetter__/__defineSetter__/__lookupGetter__/__lookupSetter__ ---

    def(Object.prototype, "__defineGetter__", function __defineGetter__(P, getter) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        if (typeof getter !== "function") throw new TypeErrorCtor("Getter must be a function");
        full.defineProperty(ObjectCtor(this), toKey(P), { __proto__: null, get: getter, enumerable: true, configurable: true });
    });

    def(Object.prototype, "__defineSetter__", function __defineSetter__(P, setter) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        if (typeof setter !== "function") throw new TypeErrorCtor("Setter must be a function");
        full.defineProperty(ObjectCtor(this), toKey(P), { __proto__: null, set: setter, enumerable: true, configurable: true });
    });

    def(Object.prototype, "__lookupGetter__", function __lookupGetter__(P) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        let cur = ObjectCtor(this);
        const key = toKey(P);
        while (cur !== null) {
            const d = objectGetOwnPropertyDescriptor(cur, key);
            if (d !== undefined) return "value" in d ? undefined : d.get;
            cur = objectGetPrototypeOf(cur);
        }
        return undefined;
    });

    def(Object.prototype, "__lookupSetter__", function __lookupSetter__(P) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        let cur = ObjectCtor(this);
        const key = toKey(P);
        while (cur !== null) {
            const d = objectGetOwnPropertyDescriptor(cur, key);
            if (d !== undefined) return "value" in d ? undefined : d.set;
            cur = objectGetPrototypeOf(cur);
        }
        return undefined;
    });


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

    // --- String.prototype.isWellFormed & toWellFormed ---
    def(strProto, "isWellFormed", function isWellFormed() {
        if (this === null || this === undefined) throw new TypeErrorCtor("String.prototype.isWellFormed called on null or undefined");
        const s = toStr(this);
        const len = s.length;
        for (let i = 0; i < len; i++) {
            const c = vmCall(strCharCodeAt, s, i);
            if (c >= 0xD800 && c <= 0xDBFF) {
                if (i + 1 >= len) return false;
                const c2 = vmCall(strCharCodeAt, s, i + 1);
                if (c2 < 0xDC00 || c2 > 0xDFFF) return false;
                i++;
            } else if (c >= 0xDC00 && c <= 0xDFFF) {
                return false;
            }
        }
        return true;
    }, 0);

    def(strProto, "toWellFormed", function toWellFormed() {
        if (this === null || this === undefined) throw new TypeErrorCtor("String.prototype.toWellFormed called on null or undefined");
        const s = toStr(this);
        const len = s.length;
        let out = "";
        for (let i = 0; i < len; i++) {
            const c = vmCall(strCharCodeAt, s, i);
            if (c >= 0xD800 && c <= 0xDBFF) {
                if (i + 1 < len) {
                    const c2 = vmCall(strCharCodeAt, s, i + 1);
                    if (c2 >= 0xDC00 && c2 <= 0xDFFF) {
                        out += vmCall(strCharAt, s, i) + vmCall(strCharAt, s, i + 1);
                        i++;
                        continue;
                    }
                }
                out += "\uFFFD";
            } else if (c >= 0xDC00 && c <= 0xDFFF) {
                out += "\uFFFD";
            } else {
                out += vmCall(strCharAt, s, i);
            }
        }
        return out;
    }, 0);

    // --- ES2025 Set.prototype set-algebra methods (GetSetRecord for any Set-like) ---
    function getSetRecord(obj) {
        if (obj === null || (typeof obj !== "object" && typeof obj !== "function")) {
            throw new TypeErrorCtor("Set method argument must be an object");
        }
        const rawSize = obj.size;
        const numSize = +rawSize;
        if (numSize !== numSize) throw new TypeErrorCtor("Set-like size is NaN");
        const intSize = numSize === Infinity ? Infinity : numSize === -Infinity ? -Infinity : numSize - (numSize % 1);
        if (intSize < 0) throw new RangeErrorCtor("Set-like size must be non-negative");
        const has = obj.has;
        if (typeof has !== "function") throw new TypeErrorCtor("Set-like object must have a callable has method");
        const keys = obj.keys;
        if (typeof keys !== "function") throw new TypeErrorCtor("Set-like object must have a callable keys method");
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

    def(setProto, "union", function union(other) {
        sizeOf(this);
        const keys = keysOf(getSetRecord(other));
        const out = copySet(this);
        eachKey(keys, function (v) { rApply(setAdd, out, [v]); });
        return out;
    }, 1);

    def(setProto, "intersection", function intersection(other) {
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
    }, 1);

    def(setProto, "difference", function difference(other) {
        const O = this;
        sizeOf(O);
        const rec = getSetRecord(other);
        const out = copySet(O);
        if (sizeOf(O) <= rec.size) {
            eachInSet(O, function (v) {
                if (rApply(rec.has, rec.set, [v])) rApply(setDelete, out, [v]);
            });
        } else {
            eachKey(keysOf(rec), function (v) { rApply(setDelete, out, [v]); });
        }
        return out;
    }, 1);

    def(setProto, "symmetricDifference", function symmetricDifference(other) {
        const O = this;
        sizeOf(O);
        const keys = keysOf(getSetRecord(other));
        const out = copySet(O);
        eachKey(keys, function (v) {
            rApply(rApply(setHas, O, [v]) ? setDelete : setAdd, out, [v]);
        });
        return out;
    }, 1);

    def(setProto, "isSubsetOf", function isSubsetOf(other) {
        sizeOf(this);
        const rec = getSetRecord(other);
        if (sizeOf(this) > rec.size) return false;
        return !eachInSet(this, function (v) { return !rApply(rec.has, rec.set, [v]); });
    }, 1);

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

    def(setProto, "isSupersetOf", function isSupersetOf(other) {
        sizeOf(this);
        const rec = getSetRecord(other);
        return sizeOf(this) >= rec.size && !someKey(rec, this, false);
    }, 1);

    def(setProto, "isDisjointFrom", function isDisjointFrom(other) {
        sizeOf(this);
        const rec = getSetRecord(other);
        if (sizeOf(this) > rec.size) return !someKey(rec, this, true);
        return !eachInSet(this, function (v) { return !!rApply(rec.has, rec.set, [v]); });
    }, 1);

    // --- Generic ES2023+ Array.prototype methods (ToObject, ToLength, ToIntegerOrInfinity, Proxy-safe) ---
    function toIntOrInf(v) {
        const n = +v;
        if (n !== n || n === 0) return 0;
        if (n === Infinity || n === -Infinity) return n;
        return n - (n % 1);
    }

    def(arrProto, "copyWithin", function copyWithin(target, start, end) {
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
    }, 2);

    def(arrProto, "with", function withMethod(index, value) {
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
    }, 2);

    def(arrProto, "toReversed", function toReversed() {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = ObjectCtor(this);
        const len = toLength(O.length);
        const A = new ArrayCtor(len);
        for (let k = 0; k < len; k++) createData(A, k, O[len - 1 - k]);
        return A;
    }, 0);

    def(arrProto, "toSpliced", function toSpliced(start, skipCount) {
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
        const newLen = len + insertCount - actualSkip;
        if (newLen > 9007199254740991) throw new TypeErrorCtor("Invalid array length");
        const A = new ArrayCtor(newLen);
        let i = 0;
        for (; i < actualStart; i++) createData(A, i, O[i]);
        for (let j = 0; j < insertCount; j++) createData(A, i++, arguments[2 + j]);
        for (let r = actualStart + actualSkip; r < len; r++) createData(A, i++, O[r]);
        return A;
    }, 2);

    def(arrProto, "at", function at(index) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = ObjectCtor(this);
        const len = toLength(O.length);
        const rel = toIntOrInf(index);
        const k = rel >= 0 ? rel : len + rel;
        if (k < 0 || k >= len) return undefined;
        return O[k];
    }, 1);

    def(arrProto, "fill", function fill(value, start, end) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = ObjectCtor(this);
        const len = toLength(O.length);
        const relStart = toIntOrInf(start);
        let k = relStart === -Infinity ? 0 : relStart < 0 ? mathMax(len + relStart, 0) : mathMin(relStart, len);
        const relEnd = end === undefined ? len : toIntOrInf(end);
        const fin = relEnd === -Infinity ? 0 : relEnd < 0 ? mathMax(len + relEnd, 0) : mathMin(relEnd, len);
        for (; k < fin; k++) O[k] = value;
        return O;
    }, 1);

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

    def(arrProto, "lastIndexOf", function lastIndexOf(searchElement, fromIndex) {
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
    }, 1);

    def(arrProto, "includes", function includes(searchElement, fromIndex) {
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
    }, 1);

    // --- Generic ES2023+ Array.prototype callback methods & flat ---
    def(arrProto, "forEach", function forEach(callbackfn) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = ObjectCtor(this);
        const len = toLength(O.length);
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let k = 0; k < len; k++) {
            k = vmNextPresentIndex(O, k, len);
            if (k >= len) break;
            if (k in O) vmCall(callbackfn, thisArg, O[k], k, O);
        }
    }, 1);

    function arrayCreate(len) {
        if (len > 4294967295) throw new RangeErrorCtor("Invalid array length");
        return new ArrayCtor(len);
    }
    function arraySpeciesCreate(O, len) {
        if (!isArrayFn(O)) return arrayCreate(len);
        let C = O.constructor;
        if (C === ArrayCtor || C === undefined) {
            if (C === undefined) return arrayCreate(len);
        } else if (isConstructor(C) && full.proxyInfo(C) === undefined) {
            // The Array constructor of another realm counts as this realm's
            const otherProto = realmProto(C, arrProto);
            if (otherProto !== arrProto && __vm__.peek(C, "prototype") === otherProto) return arrayCreate(len);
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
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        const A = arraySpeciesCreate(O, len);
        for (let k = 0; k < len; k++) {
            k = vmNextPresentIndex(O, k, len);
            if (k >= len) break;
            if (k in O) {
                const v = vmCall(callbackfn, thisArg, O[k], k, O);
                createData(A, k, v);
            }
        }
        return A;
    }, 1);

    def(arrProto, "filter", function filter(callbackfn) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = ObjectCtor(this);
        const len = toLength(O.length);
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        const A = arraySpeciesCreate(O, 0);
        let to = 0;
        for (let k = 0; k < len; k++) {
            k = vmNextPresentIndex(O, k, len);
            if (k >= len) break;
            if (k in O) {
                const v = O[k];
                if (vmCall(callbackfn, thisArg, v, k, O)) {
                    createData(A, to, v);
                    to++;
                }
            }
        }
        return A;
    }, 1);

    def(arrProto, "every", function every(callbackfn) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = ObjectCtor(this);
        const len = toLength(O.length);
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let k = 0; k < len; k++) {
            k = vmNextPresentIndex(O, k, len);
            if (k >= len) break;
            if (k in O && !vmCall(callbackfn, thisArg, O[k], k, O)) return false;
        }
        return true;
    }, 1);

    def(arrProto, "some", function some(callbackfn) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = ObjectCtor(this);
        const len = toLength(O.length);
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let k = 0; k < len; k++) {
            k = vmNextPresentIndex(O, k, len);
            if (k >= len) break;
            if (k in O && vmCall(callbackfn, thisArg, O[k], k, O)) return true;
        }
        return false;
    }, 1);

    def(arrProto, "find", function find(predicate) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = ObjectCtor(this);
        const len = toLength(O.length);
        if (typeof predicate !== "function") throw new TypeErrorCtor("Predicate is not a function");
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
        if (typeof predicate !== "function") throw new TypeErrorCtor("Predicate is not a function");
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
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("Callback is not a function");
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
            k = vmNextPresentIndex(O, k, len);
            if (k >= len) break;
            if (k in O) acc = callbackfn(acc, O[k], k, O);
        }
        return acc;
    }, 1);

    def(arrProto, "flat", function flat(depth) {
        const O = toObj(this);
        const len = toLength(O.length);
        const d = depth === undefined ? 1 : toIntOrInf(depth);
        const A = arraySpeciesCreate(O, 0);
        flattenInto(A, 0, O, len, d);
        return A;
    }, 0);

    def(arrProto, "slice", function slice(start, end) {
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
    }, 2);

    def(arrProto, "splice", function splice(start, deleteCount) {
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
        if (len + insertCount - actualDeleteCount > 9007199254740991) {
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
    }, 2);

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
        if (!isObjVal(O)) return false;
        const spreadable = O[symIsConcatSpreadable];
        if (spreadable !== undefined) return !!spreadable;
        return isArrayFn(O);
    }

    def(arrProto, "concat", function concat() {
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
    }, 1);

    def(ArrayCtor, "from", function from(items, mapfn, thisArg) {
        const C = this;
        const mapping = mapfn !== undefined;
        if (mapping && typeof mapfn !== "function") throw new TypeErrorCtor("mapfn must be a function");
        if (items === null || items === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const usingIterator = items[symIterator];
        if (usingIterator !== undefined && usingIterator !== null) {
            if (typeof usingIterator !== "function") throw new TypeErrorCtor("Symbol.iterator is not a function");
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
    }, 1);

    // --- Function.prototype[Symbol.hasInstance] (ES262 20.2.3.6) ---
    if (typeof Symbol.hasInstance !== "undefined") {
        const vmBoundTarget = __vm__.boundTarget;
        const hasInstFn = __vm__.setMeta(function (V) {
            const F = this;
            if (typeof F !== "function") return false;
            const bound = vmBoundTarget(F);
            if (bound !== undefined) return V instanceof bound;
            if (!isObjVal(V)) return false;
            const P = F.prototype;
            if (!isObjVal(P)) {
                throw new TypeErrorCtor("Function has non-object prototype in instanceof check");
            }
            let O = V;
            while (true) {
                O = objectGetPrototypeOf(O);
                if (O === null) return false;
                if (P === O) return true;
            }
        }, "[Symbol.hasInstance]", 1, false);
        defineProperty(Function.prototype, Symbol.hasInstance, {
            value: hasInstFn,
            writable: false,
            enumerable: false,
            configurable: false,
        });
    }

    // --- %IteratorPrototype%[@@dispose] & %AsyncIteratorPrototype%[@@asyncDispose] ---
    if (typeof Symbol.dispose !== "undefined") {
        def(Iterator.prototype, Symbol.dispose, function dispose() {
            const ret = this.return;
            if (ret !== undefined && ret !== null) {
                if (typeof ret !== "function") throw new TypeErrorCtor("return is not a function");
                vmCall(ret, this);
            }
        }, 0);
    }
    if (typeof Symbol.asyncDispose !== "undefined") {
        const asyncGenProto = Object.getPrototypeOf((async function* () {}).prototype);
        const AsyncIteratorPrototype = Object.getPrototypeOf(asyncGenProto);
        if (AsyncIteratorPrototype && AsyncIteratorPrototype !== Object.prototype) {
            def(AsyncIteratorPrototype, Symbol.asyncDispose, function asyncDispose() {
                const O = this;
                return new PromiseCtor(function (resolve, reject) {
                    let ret;
                    try {
                        ret = O.return;
                    } catch (e) {
                        reject(e);
                        return;
                    }
                    if (ret === undefined || ret === null) {
                        resolve(undefined);
                        return;
                    }
                    if (typeof ret !== "function") {
                        reject(new TypeErrorCtor("return is not a function"));
                        return;
                    }
                    let result;
                    try {
                        result = vmCall(ret, O);
                    } catch (e) {
                        reject(e);
                        return;
                    }
                    promiseThen(vmCall(resolvePromise, PromiseCtor, result), function () { resolve(undefined); }, reject);
                });
            }, 0);
        }
    }

    // --- Error.isError (ES2026) ---
    if (typeof Error === "function") {
        const vmIsError = __vm__.isError;
        def(Error, "isError", function isError(arg) {
            return vmIsError(arg);
        }, 1);
    }

    // Keep trimLeft/trimRight aliases pointing to the exact same function object as trimStart/trimEnd
    defineProperty(strProto, "trimLeft", { value: strProto.trimStart, writable: true, enumerable: false, configurable: true });
    defineProperty(strProto, "trimRight", { value: strProto.trimEnd, writable: true, enumerable: false, configurable: true });

    // --- Date.prototype setters, [Symbol.toPrimitive], toJSON, toDateString, toTimeString ---
    const dateProto = Date.prototype;

    function dateToPrimitive(hint) {
        if (this === null || (typeof this !== "object" && typeof this !== "function")) {
            throw new TypeErrorCtor("Date.prototype[Symbol.toPrimitive] called on non-object");
        }
        let tryFirst;
        if (hint === "string" || hint === "default") tryFirst = "string";
        else if (hint === "number") tryFirst = "number";
        else throw new TypeErrorCtor("Invalid hint" + (typeof hint === "string" ? ": " + hint : ""));
        const order = tryFirst === "string" ? ["toString", "valueOf"] : ["valueOf", "toString"];
        for (let i = 0; i < 2; i++) {
            const m = this[order[i]];
            if (typeof m === "function") {
                const res = vmCall(m, this);
                if (res === null || (typeof res !== "object" && typeof res !== "function")) return res;
            }
        }
        throw new TypeErrorCtor("Cannot convert object to primitive value");
    }
    if (typeof Symbol.toPrimitive !== "undefined") {
        __vm__.setMeta(dateToPrimitive, Symbol.toPrimitive, 1, false);
        defineProperty(dateProto, Symbol.toPrimitive, {
            value: dateToPrimitive,
            writable: false,
            enumerable: false,
            configurable: true,
        });
    }

    // --- ShadowRealm ---
    // Each realm has its own copy of this code, and its hooks make objects and errors of that realm.
    const realmHook = __vm__.realmHook;
    // What the message of a TypeError tells about an error of the other realm. Runs no user code.
    function describeForeign(e) {
        if (!isObj(e)) return ": " + StringCtor(e);
        if (!__vm__.isError(e)) return "";
        const desc = objectGetOwnPropertyDescriptor(e, "message");
        return desc !== undefined && typeof desc.value === "string" ? ": " + desc.value : "";
    }
    // GetWrappedValue. The wrapped function belongs to this realm.
    function wrapValue(v) {
        if (!isObj(v)) return v;
        if (typeof v !== "function") throw new TypeErrorCtor("Only primitive values and functions can leave their ShadowRealm");
        const wrapped = {
            call(...args) {
                let result;
                try {
                    const toTarget = realmHook(v, "[wrapValue]");
                    for (let i = 0; i < args.length; i++) args[i] = toTarget(args[i]);
                    result = rApply(v, toTarget(this), args);
                } catch (e) {
                    throw new TypeErrorCtor("Error in a function of another ShadowRealm" + describeForeign(e));
                }
                return wrapValue(result);
            },
        }.call;
        let length = 0;
        let name;
        try {
            if (full.getOwnDesc(v, "length") !== undefined) {
                const n = v.length;
                if (typeof n === "number") length = mathMax(toIntOrInf(n), 0);
            }
            name = v.name;
        } catch (e) {
            throw new TypeErrorCtor("Cannot wrap a function of another ShadowRealm" + describeForeign(e));
        }
        if (typeof name !== "string") name = "";
        defineProperty(wrapped, "length", { __proto__: null, value: length, writable: false, enumerable: false, configurable: true });
        defineProperty(wrapped, "name", { __proto__: null, value: name, writable: false, enumerable: false, configurable: true });
        return wrapped;
    }
    __vm__.defineRootHook("[wrapValue]", wrapValue);
    __vm__.defineRootHook("[importValue]", (specifier, name, referrer, load) =>
        promiseThen(importModule("eval", referrer, specifier, undefined, load), (ns) => {
            if (full.getOwnDesc(ns, name) === undefined) throw new TypeErrorCtor("The module does not export '" + name + "'");
            return ns[name];
        }));
    {
        const newRealm = __vm__.newRealm;
        const compileInfo = __vm__.compileInfo;
        // The `eval` of the realm of each ShadowRealm. All realms share it.
        const evals = __vm__.shadowRealms || (__vm__.shadowRealms = new WeakMap());
        const evalOf = (shadow) => {
            const found = vmCall(weakGet, evals, shadow);
            if (found === undefined) throw new TypeErrorCtor("Receiver is not a ShadowRealm");
            return found;
        };
        const ShadowRealmCtor = function ShadowRealm() {
            if (new.target === undefined) throw new TypeErrorCtor("Constructor ShadowRealm requires 'new'");
            const obj = objectCreate(protoFor(new.target, shadowProto));
            vmCall(weakSet, evals, obj, newRealm().eval);
            return obj;
        };
        const shadowProto = ShadowRealmCtor.prototype;
        __vm__.setMeta(ShadowRealmCtor, "ShadowRealm", 0, true);
        defineProperty(shadowProto, symToStringTag, { __proto__: null, value: "ShadowRealm", writable: false, enumerable: false, configurable: true });
        def(shadowProto, "evaluate", function evaluate(sourceText) {
            const innerEval = evalOf(this);
            if (typeof sourceText !== "string") throw new TypeErrorCtor("ShadowRealm.prototype.evaluate requires a string");
            const compiled = compileInfo(0);
            let result;
            try {
                result = vmCall(innerEval, undefined, sourceText);
            } catch (e) {
                // Only an error in this source is a SyntaxError here
                if (compileInfo(1) === compiled + 1) throw new SyntaxErrorCtor(e.message);
                throw new TypeErrorCtor("Error in ShadowRealm.prototype.evaluate" + describeForeign(e));
            }
            return wrapValue(result);
        }, 1);
        def(shadowProto, "importValue", function importValue(specifier, exportName) {
            const innerEval = evalOf(this);
            const spec = `${specifier}`;
            if (typeof exportName !== "string") throw new TypeErrorCtor("ShadowRealm.prototype.importValue requires the name of an export");
            const value = realmHook(innerEval, "[importValue]")(spec, exportName, __vm__.callerName(), testLoaderOf());
            return new PromiseCtor((resolve, reject) => {
                promiseThen(promiseThen(value, wrapValue), resolve, (e) => {
                    reject(new TypeErrorCtor("Cannot import '" + exportName + "' from " + spec + describeForeign(e)));
                });
            });
        }, 2);
        defineProperty(globalThis, "ShadowRealm", { __proto__: null, value: ShadowRealmCtor, writable: true, enumerable: false, configurable: true });
    }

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
            if (out === this) throw new TypeErrorCtor("Species constructor returned the same buffer");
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
            if (!new.target) {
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
            if (!new.target) {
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
            def(sabProto, "grow", function grow(newLength) {
                const n = toIndex(newLength);
                return vmCall(nativeSABGrow, this, n);
            }, 1);
        }
    }

    // --- Atomics ES262 ValidateIntegerTypedArray + ValidateAtomicAccess + waitAsync ---
    if (typeof Atomics === "object" && Atomics !== null) {
        const isValidAtomicTA = function (ta, waitableOnly) {
            if (ta === null || typeof ta !== "object") return false;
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
            if (writes && vmTaInfo(ta, 4)) throw new TypeErrorCtor("Cannot write to an immutable ArrayBuffer");
            const len = vmTaInfo(ta, 0);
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
            const len = vmTaInfo(ta, 0);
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
            return vmTaInfo(ta, 1) + i * (isBigIntTA(ta) ? 8 : 4);
        };
        const { atomicsWait, atomicsWaitAsync, atomicsNotify } = __vm__;
        const dateNow = Date.now;
        // Returns "not-equal", "timed-out", or where the caller has to wait
        const startWait = function (ta, index, value, timeout) {
            if (!isValidAtomicTA(ta, true)) {
                throw new TypeErrorCtor("Atomics.wait requires an Int32Array or BigInt64Array");
            }
            const buffer = vmCall(taBufferOf, ta);
            if (slotOf(buffer) !== "SharedArrayBuffer") throw new TypeErrorCtor("Atomics.wait requires a shared typed array");
            const i = validateAtomic(ta, index, true);
            const v = isBigIntTA(ta) ? toBigInt(value) : value | 0;
            const t = +timeout;
            // Reading the clock can stop this agent, so that comes before looking at the value
            const deadline = t > 0 && t < Infinity ? dateNow() + t : Infinity;
            if (ta[i] !== (typeof v === "bigint" ? bigIntAsIntN(64, v) : v)) return "not-equal";
            return t <= 0 ? "timed-out" : { __proto__: null, buffer, at: byteOffsetOf(ta, i), deadline, v };
        };
        def(Atomics, "wait", function wait(typedArray, index, value, timeout) {
            const res = startWait(typedArray, index, value, timeout);
            return typeof res === "string" ? res : atomicsWait(res.buffer, res.at, res.deadline, res.v);
        }, 4);
        def(Atomics, "waitAsync", function waitAsync(typedArray, index, value, timeout) {
            const res = startWait(typedArray, index, value, timeout);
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

    // --- Object.values & Object.entries with ES262 EnumerableOwnPropertyNames (getters + dynamic enumerability) ---
    const objCtorSaved = Object;
    const objGetOwnPropNames = Object.getOwnPropertyNames;
    const objGetOwnPropDesc = Object.getOwnPropertyDescriptor;
    def(objCtorSaved, "values", function values(O) {
        if (O === null || O === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const obj = objCtorSaved(O);
        const names = objGetOwnPropNames(obj);
        const out = [];
        for (let i = 0; i < names.length; i++) {
            const k = names[i];
            const desc = objGetOwnPropDesc(obj, k);
            if (desc !== undefined && desc.enumerable) {
                vmCall(arrPush, out, obj[k]);
            }
        }
        return out;
    }, 1);
    def(objCtorSaved, "entries", function entries(O) {
        if (O === null || O === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const obj = objCtorSaved(O);
        const names = objGetOwnPropNames(obj);
        const out = [];
        for (let i = 0; i < names.length; i++) {
            const k = names[i];
            const desc = objGetOwnPropDesc(obj, k);
            if (desc !== undefined && desc.enumerable) {
                vmCall(arrPush, out, [k, obj[k]]);
            }
        }
        return out;
    }, 1);

    // --- Promise.allKeyed & Promise.allSettledKeyed (TC39 await-dictionary) ---
    def(PromiseCtor, "allKeyed", function allKeyed(promises) {
        const C = this;
        const cap = newPromiseCapability(C);
        try {
            if (promises === null || (typeof promises !== "object" && typeof promises !== "function")) {
                throw new TypeErrorCtor("Promise.allKeyed requires an object");
            }
            const resolveMethod = C.resolve;
            if (typeof resolveMethod !== "function") throw new TypeErrorCtor("Promise.resolve is not a function");
            const ownKeys = reflectOwnKeys(promises);
            const entries = [];
            for (let i = 0; i < ownKeys.length; i++) {
                const k = ownKeys[i];
                const d = full.getOwnDesc(promises, k);
                if (d !== undefined && d.enumerable) {
                    vmCall(arrPush, entries, [k, promises[k]]);
                }
            }
            const result = objectCreate(null);
            let remaining = entries.length;
            if (remaining === 0) {
                rApply(cap.resolve, undefined, [result]);
                return cap.promise;
            }
            for (let i = 0; i < entries.length; i++) {
                const key = entries[i][0];
                defineProperty(result, key, { __proto__: null, value: undefined, writable: true, enumerable: true, configurable: true });
            }
            for (let i = 0; i < entries.length; i++) {
                const key = entries[i][0];
                const val = entries[i][1];
                const nextP = vmCall(resolveMethod, C, val);
                let alreadyCalled = false;
                const onFulfilled = function (v) {
                    if (alreadyCalled) return;
                    alreadyCalled = true;
                    result[key] = v;
                    remaining--;
                    if (remaining === 0) rApply(cap.resolve, undefined, [result]);
                };
                __vm__.setMeta(onFulfilled, "", 1, false);
                nextP.then(onFulfilled, cap.reject); // observable
            }
        } catch (e) {
            rApply(cap.reject, undefined, [e]);
        }
        return cap.promise;
    }, 1);

    def(PromiseCtor, "allSettledKeyed", function allSettledKeyed(promises) {
        const C = this;
        const cap = newPromiseCapability(C);
        try {
            if (promises === null || (typeof promises !== "object" && typeof promises !== "function")) {
                throw new TypeErrorCtor("Promise.allSettledKeyed requires an object");
            }
            const resolveMethod = C.resolve;
            if (typeof resolveMethod !== "function") throw new TypeErrorCtor("Promise.resolve is not a function");
            const ownKeys = reflectOwnKeys(promises);
            const entries = [];
            for (let i = 0; i < ownKeys.length; i++) {
                const k = ownKeys[i];
                const d = full.getOwnDesc(promises, k);
                if (d !== undefined && d.enumerable) {
                    vmCall(arrPush, entries, [k, promises[k]]);
                }
            }
            const result = objectCreate(null);
            let remaining = entries.length;
            if (remaining === 0) {
                rApply(cap.resolve, undefined, [result]);
                return cap.promise;
            }
            for (let i = 0; i < entries.length; i++) {
                const key = entries[i][0];
                defineProperty(result, key, { __proto__: null, value: undefined, writable: true, enumerable: true, configurable: true });
            }
            for (let i = 0; i < entries.length; i++) {
                const key = entries[i][0];
                const val = entries[i][1];
                const nextP = vmCall(resolveMethod, C, val);
                let alreadyCalled = false;
                const onFulfilled = function (v) {
                    if (alreadyCalled) return;
                    alreadyCalled = true;
                    result[key] = { status: "fulfilled", value: v };
                    remaining--;
                    if (remaining === 0) rApply(cap.resolve, undefined, [result]);
                };
                const onRejected = function (r) {
                    if (alreadyCalled) return;
                    alreadyCalled = true;
                    result[key] = { status: "rejected", reason: r };
                    remaining--;
                    if (remaining === 0) rApply(cap.resolve, undefined, [result]);
                };
                __vm__.setMeta(onFulfilled, "", 1, false);
                __vm__.setMeta(onRejected, "", 1, false);
                nextP.then(onFulfilled, onRejected); // observable
            }
        } catch (e) {
            rApply(cap.reject, undefined, [e]);
        }
        return cap.promise;
    }, 1);

    // --- Map & WeakMap.prototype.{getOrInsert, getOrInsertComputed} (TC39 upsert) ---
    def(mapProto, "getOrInsert", function getOrInsert(key, value) {
        if (rApply(mapHas, this, [key])) return rApply(mapGet, this, [key]);
        rApply(mapSet, this, [key, value]);
        return value;
    }, 2);
    def(mapProto, "getOrInsertComputed", function getOrInsertComputed(key, callbackfn) {
        const found = rApply(mapHas, this, [key]);
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("callbackfn is not a function");
        if (found) return rApply(mapGet, this, [key]);
        const value = callbackfn(key === 0 ? 0 : key);
        rApply(mapSet, this, [key, value]);
        return value;
    }, 2);
    function canBeHeldWeakly(key) {
        if (key !== null && (typeof key === "object" || typeof key === "function")) return true;
        if (typeof key === "symbol" && symbolKeyFor(key) === undefined) return true;
        return false;
    }

    if (typeof WeakMap === "function") {
        const NativeWeakMap = WeakMap;
        const weakMapProto = NativeWeakMap.prototype;
        const WeakMapWrapper = function WeakMap(iterable) {
            if (!new.target) throw new TypeErrorCtor("Constructor WeakMap requires 'new'");
            const obj = new NativeWeakMap();
            if (new.target !== WeakMapWrapper) objectSetPrototypeOf(obj, protoFor(new.target, weakMapProto));
            if (iterable === undefined || iterable === null) return obj;
            const adder = obj.set;
            if (typeof adder !== "function") throw new TypeErrorCtor("WeakMap.prototype.set is not a function");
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
            if (typeof callbackfn !== "function") throw new TypeErrorCtor("callbackfn is not a function");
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
            if (!new.target) throw new TypeErrorCtor("Constructor WeakSet requires 'new'");
            const obj = new NativeWeakSet();
            if (new.target !== WeakSetWrapper) objectSetPrototypeOf(obj, protoFor(new.target, weakSetProto));
            if (iterable === undefined || iterable === null) return obj;
            const adder = obj.add;
            if (typeof adder !== "function") throw new TypeErrorCtor("WeakSet.prototype.add is not a function");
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
            if (!new.target) throw new TypeErrorCtor("Constructor DataView requires 'new'");
            const isShared = slotOf(buffer) === "SharedArrayBuffer";
            if (!isShared && slotOf(buffer) !== "ArrayBuffer") {
                throw new TypeErrorCtor("First argument to DataView constructor must be an ArrayBuffer");
            }
            const offset = dvToIndex(byteOffset);
            const check = () => {
                if (!isShared && rApply(dvDetached, buffer, [])) throw new TypeErrorCtor("ArrayBuffer is detached");
                const size = rApply(isShared ? dvSharedLength : dvBufferLength, buffer, []);
                if (offset + (viewByteLength === undefined ? 0 : viewByteLength) > size) throw new RangeErrorCtor("Start offset is outside the bounds of the buffer");
            };
            let viewByteLength;
            const hasLen = byteLength !== undefined;
            check();
            if (hasLen) {
                viewByteLength = dvToIndex(byteLength);
                check();
            }
            const customProto = new.target === DataViewWrapper ? null : protoFor(new.target, dvProto);
            if (customProto !== null) check();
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
                if (vmTaInfo(this, 4)) throw new TypeErrorCtor("Cannot write to an immutable ArrayBuffer");
                const off = dvToIndex(byteOffset);
                const v = isBigInt ? toBigInt(value) : +value;
                return rApply(nativeFn, this, [off, v, !!littleEndian]);
            }, 2);
            __vm__.setMeta(dvProto[name], name, 2, false);
        }
    }

    // --- DisposableStack (ES2025 Explicit Resource Management, private WeakMap state) ---
    if (typeof DisposableStack === "function") {
        const dsState = new WeakMap();
        const dsProto = DisposableStack.prototype;
        const DisposableStackCtor = function DisposableStack() {
            if (!new.target) throw new TypeErrorCtor("Constructor DisposableStack requires 'new'");
            const obj = objectCreate(protoFor(new.target, dsProto));
            vmCall(weakSet, dsState, obj, { disposed: false, stack: [] });
            return obj;
        };
        __vm__.setMeta(DisposableStackCtor, "DisposableStack", 0, true);
        defineProperty(DisposableStackCtor, "prototype", { value: dsProto, writable: false, enumerable: false, configurable: false });
        defineProperty(dsProto, "constructor", { value: DisposableStackCtor, writable: true, enumerable: false, configurable: true });
        defineProperty(dsProto, Symbol.toStringTag, { value: "DisposableStack", writable: false, enumerable: false, configurable: true });

        function getDsState(self, name) {
            const st = isObjVal(self) ? vmCall(weakGet, dsState, self) : undefined;
            if (!st) throw new TypeErrorCtor("DisposableStack.prototype." + name + " called on incompatible receiver");
            return st;
        }

        __vm__.defineAccessor(dsProto, "disposed", function disposed() {
            return getDsState(this, "disposed").disposed;
        }, undefined);

        def(dsProto, "use", function use(value) {
            const st = getDsState(this, "use");
            if (st.disposed) throw new ReferenceErrorCtor("DisposableStack has already been disposed");
            if (value === null || value === undefined) return value;
            if (!isObjVal(value)) throw new TypeErrorCtor("DisposableStack.prototype.use requires an object or null/undefined");
            const method = value[symDispose];
            if (typeof method !== "function") throw new TypeErrorCtor("Object is not disposable");
            vmCall(arrPush, st.stack, { value: value, method: method });
            return value;
        }, 1);

        def(dsProto, "adopt", function adopt(value, onDispose) {
            const st = getDsState(this, "adopt");
            if (st.disposed) throw new ReferenceErrorCtor("DisposableStack has already been disposed");
            if (typeof onDispose !== "function") throw new TypeErrorCtor("onDispose is not a function");
            vmCall(arrPush, st.stack, { value: undefined, method: function () { return onDispose(value); } });
            return value;
        }, 2);

        def(dsProto, "defer", function defer(onDispose) {
            const st = getDsState(this, "defer");
            if (st.disposed) throw new ReferenceErrorCtor("DisposableStack has already been disposed");
            if (typeof onDispose !== "function") throw new TypeErrorCtor("onDispose is not a function");
            vmCall(arrPush, st.stack, { value: undefined, method: onDispose });
        }, 1);

        def(dsProto, "move", function move() {
            const st = getDsState(this, "move");
            if (st.disposed) throw new ReferenceErrorCtor("DisposableStack has already been disposed");
            const next = new DisposableStackCtor();
            const nextSt = vmCall(weakGet, dsState, next);
            nextSt.stack = st.stack;
            st.stack = [];
            st.disposed = true;
            return next;
        }, 0);

        def(dsProto, "dispose", function dispose() {
            const st = getDsState(this, "dispose");
            if (st.disposed) return undefined;
            st.disposed = true;
            const resources = st.stack;
            st.stack = [];
            let hasError = false;
            let err;
            for (let i = resources.length - 1; i >= 0; i--) {
                const res = resources[i];
                try {
                    vmCall(res.method, res.value);
                } catch (e) {
                    if (hasError) {
                        err = new SuppressedErrorCtor(e, err, "An error was suppressed during disposal.");
                    } else {
                        hasError = true;
                        err = e;
                    }
                }
            }
            if (hasError) throw err;
            return undefined;
        }, 0);

        defineProperty(dsProto, Symbol.dispose, {
            value: dsProto.dispose,
            writable: true,
            enumerable: false,
            configurable: true,
        });
        defineProperty(globalThis, "DisposableStack", {
            value: DisposableStackCtor,
            writable: true,
            enumerable: false,
            configurable: true,
        });
    }

    // --- AsyncDisposableStack (ES2025 Explicit Resource Management, private WeakMap state) ---
    if (typeof AsyncDisposableStack === "function") {
        const adsState = new WeakMap();
        const adsProto = AsyncDisposableStack.prototype;
        const AsyncDisposableStackCtor = function AsyncDisposableStack() {
            if (!new.target) throw new TypeErrorCtor("Constructor AsyncDisposableStack requires 'new'");
            const obj = objectCreate(protoFor(new.target, adsProto));
            vmCall(weakSet, adsState, obj, { disposed: false, stack: [] });
            return obj;
        };
        __vm__.setMeta(AsyncDisposableStackCtor, "AsyncDisposableStack", 0, true);
        defineProperty(AsyncDisposableStackCtor, "prototype", { value: adsProto, writable: false, enumerable: false, configurable: false });
        defineProperty(adsProto, "constructor", { value: AsyncDisposableStackCtor, writable: true, enumerable: false, configurable: true });
        defineProperty(adsProto, Symbol.toStringTag, { value: "AsyncDisposableStack", writable: false, enumerable: false, configurable: true });

        const getAdsState = function (recv, name) {
            const st = (recv !== null && (typeof recv === "object" || typeof recv === "function")) ? vmCall(weakGet, adsState, recv) : undefined;
            if (!st) throw new TypeErrorCtor("AsyncDisposableStack.prototype." + name + " called on incompatible receiver");
            return st;
        };
        const disposedGetter = function disposed() {
            return getAdsState(this, "disposed").disposed;
        };
        __vm__.setMeta(disposedGetter, "get disposed", 0, false);
        defineProperty(adsProto, "disposed", { get: disposedGetter, enumerable: false, configurable: true });

        def(adsProto, "use", function use(value) {
            const st = getAdsState(this, "use");
            if (st.disposed) throw new ReferenceErrorCtor("AsyncDisposableStack has already been disposed");
            if (value === null || value === undefined) {
                vmCall(arrPush, st.stack, { value: undefined, method: undefined, isSync: false });
                return value;
            }
            if (typeof value !== "object" && typeof value !== "function") {
                throw new TypeErrorCtor("AsyncDisposableStack.prototype.use requires an object or null/undefined");
            }
            let method = value[symAsyncDispose];
            let isSync = false;
            if (method === undefined || method === null) {
                method = value[symDispose];
                isSync = true;
            }
            if (typeof method !== "function") {
                throw new TypeErrorCtor("Object is not async disposable");
            }
            vmCall(arrPush, st.stack, { value: value, method: method, isSync: isSync });
            return value;
        }, 1);

        def(adsProto, "adopt", function adopt(value, onDisposeAsync) {
            const st = getAdsState(this, "adopt");
            if (st.disposed) throw new ReferenceErrorCtor("AsyncDisposableStack has already been disposed");
            if (typeof onDisposeAsync !== "function") {
                throw new TypeErrorCtor("onDisposeAsync must be a function");
            }
            vmCall(arrPush, st.stack, {
                value: undefined,
                method: function () { return onDisposeAsync(value); },
                isSync: false,
            });
            return value;
        }, 2);

        def(adsProto, "defer", function defer(onDisposeAsync) {
            const st = getAdsState(this, "defer");
            if (st.disposed) throw new ReferenceErrorCtor("AsyncDisposableStack has already been disposed");
            if (typeof onDisposeAsync !== "function") {
                throw new TypeErrorCtor("onDisposeAsync must be a function");
            }
            vmCall(arrPush, st.stack, { value: undefined, method: onDisposeAsync, isSync: false });
        }, 1);

        def(adsProto, "move", function move() {
            const st = getAdsState(this, "move");
            if (st.disposed) throw new ReferenceErrorCtor("AsyncDisposableStack has already been disposed");
            const next = new AsyncDisposableStackCtor();
            const nextSt = vmCall(weakGet, adsState, next);
            nextSt.stack = st.stack;
            st.stack = [];
            st.disposed = true;
            return next;
        }, 0);

        const disposeAsyncFn = function disposeAsync() {
            const recv = this;
            return new PromiseCtor(function (resolve, reject) {
                let st;
                try {
                    st = getAdsState(recv, "disposeAsync");
                } catch (e) {
                    reject(e);
                    return;
                }
                if (st.disposed) {
                    resolve(undefined);
                    return;
                }
                st.disposed = true;
                const items = st.stack;
                st.stack = [];
                let hasErr = false;
                let errVal;
                const recordErr = function (e) {
                    if (hasErr) errVal = new SuppressedErrorCtor(e, errVal, "An error was suppressed during disposal");
                    else { hasErr = true; errVal = e; }
                };
                let needsAwait = false;
                let hasAwaited = false;
                const step = function (i) {
                    // Resources of `use(null)` only make sure that there is one await
                    while (i >= 0 && items[i].method === undefined) {
                        needsAwait = true;
                        i--;
                    }
                    if (i < 0 && needsAwait && !hasAwaited) {
                        hasAwaited = true;
                        promiseThen(vmCall(resolvePromise, PromiseCtor, undefined), function () { step(-1); });
                        return;
                    }
                    if (i < 0) {
                        if (hasErr) reject(errVal);
                        else resolve(undefined);
                        return;
                    }
                    const item = items[i];
                    let res;
                    try {
                        res = vmCall(item.method, item.value);
                        if (item.isSync) res = undefined;
                        res = vmCall(resolvePromise, PromiseCtor, res);
                        hasAwaited = true;
                    } catch (e) {
                        recordErr(e);
                        step(i - 1);
                        return;
                    }
                    promiseThen(res, function () { step(i - 1); }, function (e) { recordErr(e); step(i - 1); });
                };
                step(items.length - 1);
            });
        };
        __vm__.setMeta(disposeAsyncFn, "disposeAsync", 0, false);
        defineProperty(adsProto, "disposeAsync", { value: disposeAsyncFn, writable: true, enumerable: false, configurable: true });
        defineProperty(adsProto, Symbol.asyncDispose, { value: disposeAsyncFn, writable: true, enumerable: false, configurable: true });
        defineProperty(globalThis, "AsyncDisposableStack", { value: AsyncDisposableStackCtor, writable: true, enumerable: false, configurable: true });
    }

    // --- SuppressedError spec wrapper (ToString(message) before error/suppressed, non-enumerable, new.target) ---
    if (typeof globalThis.SuppressedError === "function") {
        const OrigSupErr = globalThis.SuppressedError;
        const supErrProto = OrigSupErr.prototype;
        function SuppressedErrorWrapper(error, suppressed, message) {
            const nt = new.target;
            let proto = supErrProto;
            if (nt !== undefined && nt !== SuppressedErrorWrapper) {
                proto = protoFor(nt, supErrProto);
            }
            const obj = __vm__.markError(objectCreate(proto));
            if (message !== undefined) {
                const msgStr = toStr(message);
                defineProperty(obj, "message", { __proto__: null, value: msgStr, writable: true, enumerable: false, configurable: true });
            }
            defineProperty(obj, "error", { __proto__: null, value: error, writable: true, enumerable: false, configurable: true });
            defineProperty(obj, "suppressed", { __proto__: null, value: suppressed, writable: true, enumerable: false, configurable: true });
            return obj;
        }
        Object.setPrototypeOf(SuppressedErrorWrapper, Error);
        defineProperty(SuppressedErrorWrapper, "prototype", { value: supErrProto, writable: false, enumerable: false, configurable: false });
        defineProperty(supErrProto, "constructor", { value: SuppressedErrorWrapper, writable: true, enumerable: false, configurable: true });
        __vm__.setMeta(SuppressedErrorWrapper, "SuppressedError", 3, true);
        defineProperty(globalThis, "SuppressedError", { value: SuppressedErrorWrapper, writable: true, enumerable: false, configurable: true });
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
            if (vmTaInfo(ta, 4)) throw new TypeErrorCtor("Cannot write to an immutable ArrayBuffer");
            if (typeof string !== "string") throw new TypeErrorCtor("setFromBase64 requires a string");
            const opts = parseFromB64Opts(arguments.length >= 2 ? arguments[1] : undefined);
            // `length` is a getter that the program can replace
            return decodeB64Into(string, opts.alphabet, opts.lastChunkHandling, ta, validateTA(ta));
        }
        function setFromHex(string) {
            const ta = checkU8(this);
            if (vmTaInfo(ta, 4)) throw new TypeErrorCtor("Cannot write to an immutable ArrayBuffer");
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

    // --- Full ES262 Proxy trap dispatch for Object.* / Reflect.* / `in` ---
    {
        const proxyInfo = __vm__.proxyInfo;
        const vmIsModuleNs = __vm__.isModuleNs;
        const origDefProp = Object.defineProperty;
        const origGetOwnDesc = Object.getOwnPropertyDescriptor;
        const origReflDefProp = Reflect.defineProperty;
        const origReflGetOwnDesc = Reflect.getOwnPropertyDescriptor;
        const origReflOwnKeys = Reflect.ownKeys;
        const origReflHas = Reflect.has;
        const origReflDel = Reflect.deleteProperty;
        const origGetProto = Object.getPrototypeOf;
        const origSetProto = Object.setPrototypeOf;
        const origIsExt = Object.isExtensible;
        const origPrevExt = Object.preventExtensions;
        const origObjKeys = Object.keys;
        const origGetOwnNames = Object.getOwnPropertyNames;
        const origGetOwnSyms = Object.getOwnPropertySymbols;

        function getTrap(handler, trapName) {
            const trap = handler[trapName];
            if (trap === undefined || trap === null) return undefined;
            if (typeof trap !== "function") {
                throw new TypeErrorCtor("Proxy trap '" + trapName + "' is not a function");
            }
            return trap;
        }
        function isObjLike(v) {
            return v !== null && (typeof v === "object" || typeof v === "function");
        }
        function toPropKey(p) {
            if (typeof p === "string" || typeof p === "symbol") return p;
            if (!isObjLike(p)) return "" + p;
            const toPrim = p[symToPrimitive];
            if (toPrim !== undefined && toPrim !== null) {
                if (typeof toPrim !== "function") throw new TypeErrorCtor("@@toPrimitive is not a function");
                const res = vmCall(toPrim, p, "string");
                if (isObjLike(res)) throw new TypeErrorCtor("Cannot convert object to primitive value");
                return typeof res === "symbol" ? res : "" + res;
            }
            const ts = p.toString;
            if (typeof ts === "function") {
                const res = vmCall(ts, p);
                if (!isObjLike(res)) return typeof res === "symbol" ? res : "" + res;
            }
            const vo = p.valueOf;
            if (typeof vo === "function") {
                const res = vmCall(vo, p);
                if (!isObjLike(res)) return typeof res === "symbol" ? res : "" + res;
            }
            throw new TypeErrorCtor("Cannot convert object to primitive value");
        }
        const descFields = ["value", "writable", "get", "set", "enumerable", "configurable"];
        function isDataDesc(d) {
            return d !== undefined && ("value" in d || "writable" in d);
        }
        function isAccessorDesc(d) {
            return d !== undefined && ("get" in d || "set" in d);
        }
        function toPropDesc(Obj) {
            if (!isObjLike(Obj)) throw new TypeErrorCtor("Property description must be an object");
            const desc = { __proto__: null };
            if ("enumerable" in Obj) desc.enumerable = !!Obj.enumerable;
            if ("configurable" in Obj) desc.configurable = !!Obj.configurable;
            if ("value" in Obj) desc.value = Obj.value;
            if ("writable" in Obj) desc.writable = !!Obj.writable;
            if ("get" in Obj) {
                const g = Obj.get;
                if (g !== undefined && typeof g !== "function") throw new TypeErrorCtor("Getter must be a function");
                desc.get = g;
            }
            if ("set" in Obj) {
                const s = Obj.set;
                if (s !== undefined && typeof s !== "function") throw new TypeErrorCtor("Setter must be a function");
                desc.set = s;
            }
            if (("get" in desc || "set" in desc) && ("value" in desc || "writable" in desc)) {
                throw new TypeErrorCtor("Invalid property descriptor. Cannot both specify accessors and a value or writable attribute");
            }
            return desc;
        }
        function completePropDesc(desc) {
            if (isAccessorDesc(desc)) {
                if (!("get" in desc)) desc.get = undefined;
                if (!("set" in desc)) desc.set = undefined;
            } else {
                if (!("value" in desc)) desc.value = undefined;
                if (!("writable" in desc)) desc.writable = false;
            }
            if (!("enumerable" in desc)) desc.enumerable = false;
            if (!("configurable" in desc)) desc.configurable = false;
            return desc;
        }
        function fromPropDesc(desc) {
            if (desc === undefined) return undefined;
            const obj = {};
            for (let i = 0; i < descFields.length; i++) {
                const k = descFields[i];
                if (k in desc) createData(obj, k, desc[k]);
            }
            return obj;
        }
        function isCompatiblePropDesc(extensible, desc, current) {
            if (current === undefined) return extensible;
            if (!("value" in desc) && !("writable" in desc) && !("get" in desc) && !("set" in desc) && !("enumerable" in desc) && !("configurable" in desc)) {
                return true;
            }
            if (!current.configurable) {
                if ("configurable" in desc && desc.configurable) return false;
                if ("enumerable" in desc && !!desc.enumerable !== !!current.enumerable) return false;
                if (isDataDesc(desc) || isAccessorDesc(desc)) {
                    if (isDataDesc(current) !== isDataDesc(desc)) return false;
                    if (isDataDesc(current)) {
                        if (!current.writable) {
                            if ("writable" in desc && desc.writable) return false;
                            if ("value" in desc && !objectIs(desc.value, current.value)) return false;
                        }
                    } else {
                        if ("set" in desc && !objectIs(desc.set, current.set)) return false;
                        if ("get" in desc && !objectIs(desc.get, current.get)) return false;
                    }
                }
            }
            return true;
        }

        // User code that the native defineProperty would need: ToUint32 and ToNumber of an array length
        function convertLength(O, key, desc) {
            if (key === "length" && isObjLike(desc.value) && slotOf(O) === "Array") {
                const len = desc.value >>> 0;
                if (len !== +desc.value) throw new RangeErrorCtor("Invalid array length");
                desc.value = len;
            }
        }
        // Whether a typed array treats `key` as an element index (valid or not)
        function isElementKey(O, key) {
            if (typeof key !== "string" || slotOf(O) !== "TypedArray") return false;
            return key === "-0" || `${+key}` === key;
        }
        function getOwnDesc(O, key) {
            if (!isElementKey(O, key)) return origGetOwnDesc(O, key);
            if (!(key in O)) return undefined;
            const mutable = !vmTaInfo(O, 4);
            return fromPropDesc({ __proto__: null, value: O[key], writable: mutable, enumerable: true, configurable: mutable });
        }
        // [[DefineOwnProperty]] of a typed array element, or undefined when `key` is an ordinary key
        function defineElement(O, key, desc) {
            if (!isElementKey(O, key)) return undefined;
            if (!(key in O)) return false;
            if (vmTaInfo(O, 4)) return isCompatiblePropDesc(true, desc, internalDesc(O, key));
            if (desc.configurable === false || desc.enumerable === false || desc.writable === false || isAccessorDesc(desc)) return false;
            if ("value" in desc) O[key] = desc.value;
            return true;
        }

        function reflDefineProperty(O, P, Attributes) {
            if (!isObjLike(O)) throw new TypeErrorCtor("Reflect.defineProperty called on non-object");
            const key = toPropKey(P);
            const desc = toPropDesc(Attributes);
            const pi = proxyInfo(O);
            if (pi === null) throw new TypeErrorCtor("Cannot perform 'defineProperty' on a proxy that has been revoked");
            if (pi !== undefined) {
                const target = pi[0], handler = pi[1];
                const trap = getTrap(handler, "defineProperty");
                if (trap === undefined) return reflDefineProperty(target, key, desc);
                const descObj = fromPropDesc(desc);
                const ok = !!rApply(trap, handler, [target, key, descObj]);
                if (!ok) return false;
                const targetDesc = internalDesc(target, key);
                const ext = reflIsExtensible(target);
                const settingConfigFalse = ("configurable" in desc) && !desc.configurable;
                if (targetDesc === undefined) {
                    if (!ext || settingConfigFalse) {
                        throw new TypeErrorCtor("'defineProperty' on proxy: trap returned truish for defining non-configurable or non-extensible property");
                    }
                } else {
                    if (!isCompatiblePropDesc(ext, desc, targetDesc)) {
                        throw new TypeErrorCtor("'defineProperty' on proxy: trap returned truish for incompatible descriptor");
                    }
                    if (settingConfigFalse && targetDesc.configurable) {
                        throw new TypeErrorCtor("'defineProperty' on proxy: trap returned truish for defining non-configurable property that is configurable on target");
                    }
                    if (isDataDesc(targetDesc) && !targetDesc.configurable && targetDesc.writable && ("writable" in desc) && !desc.writable) {
                        throw new TypeErrorCtor("'defineProperty' on proxy: trap returned truish for defining non-writable property that is writable on target");
                    }
                }
                return true;
            }
            const element = defineElement(O, key, desc);
            if (element !== undefined) return element;
            convertLength(O, key, desc);
            if (key === "length" && desc.value !== undefined && desc.value >>> 0 !== +desc.value && slotOf(O) === "Array") {
                throw new RangeErrorCtor("Invalid array length");
            }
            try {
                origDefProp(O, key, desc);
                return true;
            } catch (e) {
                return false;
            }
        }

        function objDefineProperty(O, P, Attributes) {
            if (!isObjLike(O)) throw new TypeErrorCtor("Object.defineProperty called on non-object");
            const pi = proxyInfo(O);
            if (pi !== undefined) {
                const ok = reflDefineProperty(O, P, Attributes);
                if (!ok) throw new TypeErrorCtor("'defineProperty' on proxy: trap returned falsish");
                return O;
            }
            const key = toPropKey(P);
            const desc = toPropDesc(Attributes);
            const element = defineElement(O, key, desc);
            if (element === false) throw new TypeErrorCtor("Cannot redefine a typed array element");
            if (element) return O;
            convertLength(O, key, desc);
            return origDefProp(O, key, desc);
        }

        // A descriptor for the built-ins, which has nothing to do with what a program put on Object.prototype
        function internalDesc(O, P) {
            const desc = reflGetOwnPropDesc(O, P);
            return desc === undefined ? undefined : rawSetProto(desc, null);
        }
        function reflGetOwnPropDesc(O, P) {
            if (!isObjLike(O)) throw new TypeErrorCtor("Reflect.getOwnPropertyDescriptor called on non-object");
            const key = toPropKey(P);
            const pi = proxyInfo(O);
            if (pi === null) throw new TypeErrorCtor("Cannot perform 'getOwnPropertyDescriptor' on a proxy that has been revoked");
            if (pi !== undefined) {
                const target = pi[0], handler = pi[1];
                const trap = getTrap(handler, "getOwnPropertyDescriptor");
                if (trap === undefined) return reflGetOwnPropDesc(target, key);
                const res = rApply(trap, handler, [target, key]);
                if (res !== undefined && !isObjLike(res)) {
                    throw new TypeErrorCtor("'getOwnPropertyDescriptor' on proxy: trap returned neither object nor undefined");
                }
                const targetDesc = internalDesc(target, key);
                if (res === undefined) {
                    if (targetDesc !== undefined && (!targetDesc.configurable || !reflIsExtensible(target))) {
                        throw new TypeErrorCtor("'getOwnPropertyDescriptor' on proxy: trap returned undefined for non-configurable property");
                    }
                    return undefined;
                }
                const ext = reflIsExtensible(target);
                const resultDesc = completePropDesc(toPropDesc(res));
                if (!isCompatiblePropDesc(ext, resultDesc, targetDesc)) {
                    throw new TypeErrorCtor("'getOwnPropertyDescriptor' on proxy: trap returned incompatible descriptor");
                }
                if (!resultDesc.configurable) {
                    if (targetDesc === undefined || targetDesc.configurable) {
                        throw new TypeErrorCtor("'getOwnPropertyDescriptor' on proxy: trap reported non-configurability for configurable or non-existent property");
                    }
                    if ("writable" in resultDesc && !resultDesc.writable && targetDesc.writable) {
                        throw new TypeErrorCtor("'getOwnPropertyDescriptor' on proxy: trap reported non-writable for writable property");
                    }
                }
                return fromPropDesc(resultDesc);
            }
            return getOwnDesc(O, key);
        }

        function objGetOwnPropDesc(O, P) {
            if (O === null || O === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
            const obj = ObjectCtor(O);
            const key = toPropKey(P);
            const pi = proxyInfo(obj);
            if (pi !== undefined) return reflGetOwnPropDesc(obj, key);
            return getOwnDesc(obj, key);
        }

        def(Object, "hasOwn", function hasOwn(O, P) {
            if (O === null || O === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
            const obj = ObjectCtor(O);
            const key = toPropKey(P);
            return reflGetOwnPropDesc(obj, key) !== undefined;
        }, 2);

        def(Object.prototype, "hasOwnProperty", function hasOwnProperty(V) {
            const key = toPropKey(V);
            if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
            const obj = ObjectCtor(this);
            return reflGetOwnPropDesc(obj, key) !== undefined;
        }, 1);

        def(Object.prototype, "propertyIsEnumerable", function propertyIsEnumerable(V) {
            const key = toPropKey(V);
            if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
            const obj = ObjectCtor(this);
            const d = internalDesc(obj, key);
            return d !== undefined && !!d.enumerable;
        }, 1);

        def(Object.prototype, "isPrototypeOf", function isPrototypeOf(V) {
            if (!isObjLike(V)) return false;
            if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
            const O = ObjectCtor(this);
            let cur = V;
            while (true) {
                cur = objectGetPrototypeOf(cur);
                if (cur === null) return false;
                if (O === cur) return true;
            }
        }, 1);

        // ES2025 Iterator.prototype[Symbol.toStringTag] & Iterator.prototype.constructor accessors
        if (iterProto) {
            function setterIgnoringProto(thisVal, home, p, v) {
                if (!isObjLike(thisVal)) {
                    throw new TypeErrorCtor("Cannot set property on non-object");
                }
                if (thisVal === home) {
                    throw new TypeErrorCtor("Cannot set property directly on Iterator.prototype");
                }
                const desc = reflGetOwnPropDesc(thisVal, p);
                if (desc === undefined) {
                    full.defineProperty(thisVal, p, { __proto__: null, value: v, writable: true, enumerable: true, configurable: true });
                } else {
                    thisVal[p] = v;
                }
            }
            const tagGet = __vm__.setMeta(function () { return "Iterator"; }, "get [Symbol.toStringTag]", 0, false);
            const tagSet = __vm__.setMeta(function (v) { setterIgnoringProto(this, iterProto, symToStringTag, v); }, "set [Symbol.toStringTag]", 1, false);
            defineProperty(iterProto, Symbol.toStringTag, {
                get: tagGet,
                set: tagSet,
                enumerable: false,
                configurable: true,
            });
            const iterCtorVal = Iterator;
            const ctorGet = __vm__.setMeta(function () { return iterCtorVal; }, "get constructor", 0, false);
            const ctorSet = __vm__.setMeta(function (v) { setterIgnoringProto(this, iterProto, "constructor", v); }, "set constructor", 1, false);
            defineProperty(iterProto, "constructor", {
                get: ctorGet,
                set: ctorSet,
                enumerable: false,
                configurable: true,
            });
        }

        function reflOwnKeys(O) {
            if (!isObjLike(O)) throw new TypeErrorCtor("Reflect.ownKeys called on non-object");
            const pi = proxyInfo(O);
            if (pi === null) throw new TypeErrorCtor("Cannot perform 'ownKeys' on a proxy that has been revoked");
            if (pi !== undefined) {
                const target = pi[0], handler = pi[1];
                const trap = getTrap(handler, "ownKeys");
                if (trap === undefined) return reflOwnKeys(target);
                const list = rApply(trap, handler, [target]);
                if (!isObjLike(list)) throw new TypeErrorCtor("'ownKeys' on proxy: trap returned non-object");
                const len = toLength(list.length);
                const keys = [];
                for (let i = 0; i < len; i++) {
                    const k = list[i];
                    if (typeof k !== "string" && typeof k !== "symbol") {
                        throw new TypeErrorCtor("'ownKeys' on proxy: trap result must contain only strings and symbols");
                    }
                    vmCall(arrPush, keys, k);
                }
                const seen = new SetCtor();
                for (let i = 0; i < len; i++) {
                    if (vmCall(setHas, seen, keys[i])) throw new TypeErrorCtor("'ownKeys' on proxy: trap returned duplicate key");
                    vmCall(setAdd, seen, keys[i]);
                }
                const ext = reflIsExtensible(target);
                const targetKeys = reflOwnKeys(target);
                const targetNonCfg = [];
                const targetCfg = [];
                for (let i = 0; i < targetKeys.length; i++) {
                    const tk = targetKeys[i];
                    const td = internalDesc(target, tk);
                    if (td !== undefined && !td.configurable) vmCall(arrPush, targetNonCfg, tk);
                    else if (td !== undefined) vmCall(arrPush, targetCfg, tk);
                }
                if (ext && targetNonCfg.length === 0) return keys;
                const unchecked = new SetCtor();
                for (let i = 0; i < keys.length; i++) vmCall(setAdd, unchecked, keys[i]);
                for (let i = 0; i < targetNonCfg.length; i++) {
                    if (!vmCall(setHas, unchecked, targetNonCfg[i])) {
                        throw new TypeErrorCtor("'ownKeys' on proxy: trap result did not include non-configurable property");
                    }
                    vmCall(setDelete, unchecked, targetNonCfg[i]);
                }
                if (ext) return keys;
                for (let i = 0; i < targetCfg.length; i++) {
                    if (!vmCall(setHas, unchecked, targetCfg[i])) {
                        throw new TypeErrorCtor("'ownKeys' on proxy: trap result did not include property of non-extensible target");
                    }
                    vmCall(setDelete, unchecked, targetCfg[i]);
                }
                if (unchecked.size > 0) {
                    throw new TypeErrorCtor("'ownKeys' on proxy: trap returned extra keys for non-extensible target");
                }
                return keys;
            }
            return origReflOwnKeys(O);
        }

        function objGetOwnPropNames(O) {
            if (O === null || O === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
            const pi = proxyInfo(O);
            if (pi !== undefined) {
                const all = reflOwnKeys(O);
                const out = [];
                for (let i = 0; i < all.length; i++) if (typeof all[i] === "string") vmCall(arrPush, out, all[i]);
                return out;
            }
            return origGetOwnNames(O);
        }

        function objGetOwnPropSyms(O) {
            if (O === null || O === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
            const pi = proxyInfo(O);
            if (pi !== undefined) {
                const all = reflOwnKeys(O);
                const out = [];
                for (let i = 0; i < all.length; i++) if (typeof all[i] === "symbol") vmCall(arrPush, out, all[i]);
                return out;
            }
            return origGetOwnSyms(O);
        }

        function objKeys(O) {
            if (O === null || O === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
            const pi = proxyInfo(O);
            if (pi !== undefined) {
                const all = reflOwnKeys(O);
                const out = [];
                for (let i = 0; i < all.length; i++) {
                    if (typeof all[i] === "string") {
                        const d = internalDesc(O, all[i]);
                        if (d !== undefined && d.enumerable) vmCall(arrPush, out, all[i]);
                    }
                }
                return out;
            }
            return origObjKeys(O);
        }

        function reflHas(O, P) {
            if (!isObjLike(O)) throw new TypeErrorCtor("Reflect.has called on non-object");
            const key = toPropKey(P);
            const pi = proxyInfo(O);
            if (pi === null) throw new TypeErrorCtor("Cannot perform 'has' on a proxy that has been revoked");
            if (pi !== undefined) {
                const target = pi[0], handler = pi[1];
                const trap = getTrap(handler, "has");
                if (trap === undefined) return reflHas(target, key);
                const ok = !!rApply(trap, handler, [target, key]);
                if (!ok) {
                    const td = internalDesc(target, key);
                    if (td !== undefined && (!td.configurable || !reflIsExtensible(target))) {
                        throw new TypeErrorCtor("'has' on proxy: trap returned falsish for non-configurable or non-extensible property");
                    }
                }
                return ok;
            }
            return key in O;
        }

        function reflDeleteProperty(O, P) {
            if (!isObjLike(O)) throw new TypeErrorCtor("Reflect.deleteProperty called on non-object");
            const key = toPropKey(P);
            const pi = proxyInfo(O);
            if (pi === null) throw new TypeErrorCtor("Cannot perform 'deleteProperty' on a proxy that has been revoked");
            if (pi !== undefined) {
                const target = pi[0], handler = pi[1];
                const trap = getTrap(handler, "deleteProperty");
                if (trap === undefined) return reflDeleteProperty(target, key);
                const ok = !!rApply(trap, handler, [target, key]);
                if (!ok) return false;
                const td = internalDesc(target, key);
                if (td !== undefined && (!td.configurable || !reflIsExtensible(target))) {
                    throw new TypeErrorCtor("'deleteProperty' on proxy: trap returned truish for non-configurable property");
                }
                return true;
            }
            return isElementKey(O, key) ? !(key in O) : origReflDel(O, key);
        }

        function reflGetProto(O) {
            if (!isObjLike(O)) throw new TypeErrorCtor("Reflect.getPrototypeOf called on non-object");
            const pi = proxyInfo(O);
            if (pi === null) throw new TypeErrorCtor("Cannot perform 'getPrototypeOf' on a proxy that has been revoked");
            if (pi !== undefined) {
                const target = pi[0], handler = pi[1];
                const trap = getTrap(handler, "getPrototypeOf");
                if (trap === undefined) return reflGetProto(target);
                const res = rApply(trap, handler, [target]);
                if (res !== null && !isObjLike(res)) {
                    throw new TypeErrorCtor("'getPrototypeOf' on proxy: trap returned neither object nor null");
                }
                if (!reflIsExtensible(target) && res !== reflGetProto(target)) {
                    throw new TypeErrorCtor("'getPrototypeOf' on proxy: trap returned different prototype for non-extensible target");
                }
                return res;
            }
            return origGetProto(O);
        }

        function objGetProto(O) {
            if (O === null || O === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
            const pi = proxyInfo(O);
            if (pi !== undefined) return reflGetProto(O);
            return origGetProto(O);
        }

        function reflSetProto(O, proto) {
            if (!isObjLike(O)) throw new TypeErrorCtor("Reflect.setPrototypeOf called on non-object");
            if (proto !== null && !isObjLike(proto)) throw new TypeErrorCtor("Object prototype may only be an Object or null");
            const pi = proxyInfo(O);
            if (pi === null) throw new TypeErrorCtor("Cannot perform 'setPrototypeOf' on a proxy that has been revoked");
            if (pi !== undefined) {
                const target = pi[0], handler = pi[1];
                const trap = getTrap(handler, "setPrototypeOf");
                if (trap === undefined) return reflSetProto(target, proto);
                const ok = !!rApply(trap, handler, [target, proto]);
                if (!ok) return false;
                if (!reflIsExtensible(target) && proto !== reflGetProto(target)) {
                    throw new TypeErrorCtor("'setPrototypeOf' on proxy: trap returned truish for non-extensible target");
                }
                return true;
            }
            const cur = origGetProto(O);
            if (cur === proto) return true;
            if (!origIsExt(O)) return false;
            // Cycle check
            let p = proto;
            while (p !== null) {
                if (p === O) return false;
                if (proxyInfo(p) !== undefined) break;
                p = origGetProto(p);
            }
            try {
                origSetProto(O, proto);
                return true;
            } catch (_) {
                return false;
            }
        }

        function objSetProto(O, proto) {
            if (O === null || O === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
            const pi = proxyInfo(O);
            if (pi !== undefined) {
                if (!reflSetProto(O, proto)) throw new TypeErrorCtor("'setPrototypeOf' on proxy: trap returned falsish");
                return O;
            }
            return origSetProto(O, proto);
        }

        function reflIsExtensible(O) {
            if (!isObjLike(O)) throw new TypeErrorCtor("Reflect.isExtensible called on non-object");
            const pi = proxyInfo(O);
            if (pi === null) throw new TypeErrorCtor("Cannot perform 'isExtensible' on a proxy that has been revoked");
            if (pi !== undefined) {
                const target = pi[0], handler = pi[1];
                const trap = getTrap(handler, "isExtensible");
                if (trap === undefined) return reflIsExtensible(target);
                const res = !!rApply(trap, handler, [target]);
                if (res !== reflIsExtensible(target)) {
                    throw new TypeErrorCtor("'isExtensible' on proxy: trap result does not reflect extensibility of proxy target");
                }
                return res;
            }
            return origIsExt(O);
        }

        function objIsExtensible(O) {
            if (!isObjLike(O)) return false;
            const pi = proxyInfo(O);
            if (pi !== undefined) return reflIsExtensible(O);
            return origIsExt(O);
        }

        const vmPreventExtensions = Reflect.preventExtensions;
        function reflPreventExtensions(O) {
            if (!isObjLike(O)) throw new TypeErrorCtor("Reflect.preventExtensions called on non-object");
            const pi = proxyInfo(O);
            if (pi === null) throw new TypeErrorCtor("Cannot perform 'preventExtensions' on a proxy that has been revoked");
            if (pi !== undefined) {
                const target = pi[0], handler = pi[1];
                const trap = getTrap(handler, "preventExtensions");
                if (trap === undefined) return reflPreventExtensions(target);
                const ok = !!rApply(trap, handler, [target]);
                if (ok && reflIsExtensible(target)) {
                    throw new TypeErrorCtor("'preventExtensions' on proxy: trap returned truish but target is extensible");
                }
                return ok;
            }
            return vmPreventExtensions(O);
        }

        function objPreventExtensions(O) {
            if (!isObjLike(O)) return O;
            const pi = proxyInfo(O);
            if (pi !== undefined) {
                if (!reflPreventExtensions(O)) throw new TypeErrorCtor("'preventExtensions' on proxy: trap returned falsish");
                return O;
            }
            return origPrevExt(O);
        }

        full.ownKeys = reflOwnKeys;
        full.getOwnDesc = internalDesc;
        full.defineProperty = objDefineProperty;
        full.keys = objKeys;
        const Reflect_construct = Reflect.construct;
        const origReflGet = Reflect.get;
        const origReflSet = Reflect.set;

        function reflGet(O, P, Receiver) {
            if (!isObjLike(O)) throw new TypeErrorCtor("Reflect.get called on non-object");
            const key = toPropKey(P);
            const recv = arguments.length >= 3 ? Receiver : O;
            const pi = proxyInfo(O);
            if (pi === null) throw new TypeErrorCtor("Cannot perform 'get' on a proxy that has been revoked");
            if (pi !== undefined) {
                const target = pi[0], handler = pi[1];
                const trap = getTrap(handler, "get");
                if (trap === undefined) return reflGet(target, key, recv);
                const res = rApply(trap, handler, [target, key, recv]);
                const td = internalDesc(target, key);
                if (td !== undefined && !td.configurable) {
                    if (isDataDesc(td) && !td.writable && !objectIs(res, td.value)) {
                        throw new TypeErrorCtor("'get' on proxy: property is read-only and non-configurable but trap did not return its actual value");
                    }
                    if (isAccessorDesc(td) && td.get === undefined && res !== undefined) {
                        throw new TypeErrorCtor("'get' on proxy: property is non-configurable getter-less accessor but trap did not return undefined");
                    }
                }
                return res;
            }
            return isElementKey(O, key) ? O[key] : origReflGet(O, key, recv);
        }

        function ordinarySetWithOwnDesc(O, P, V, Receiver, ownDesc) {
            if (ownDesc === undefined) {
                const parent = reflGetProto(O);
                if (parent !== null) {
                    return reflSet(parent, P, V, Receiver);
                }
                ownDesc = { __proto__: null, value: undefined, writable: true, enumerable: true, configurable: true };
            }
            if (isDataDesc(ownDesc)) {
                if (!ownDesc.writable) return false;
                if (!isObjLike(Receiver)) return false;
                const existing = internalDesc(Receiver, P);
                if (existing !== undefined) {
                    if (isAccessorDesc(existing)) return false;
                    if (!existing.writable) return false;
                    return reflDefineProperty(Receiver, P, { __proto__: null, value: V });
                }
                return reflDefineProperty(Receiver, P, { __proto__: null, value: V, writable: true, enumerable: true, configurable: true });
            }
            const setter = ownDesc.set;
            if (setter === undefined) return false;
            vmCall(setter, Receiver, V);
            return true;
        }

        function reflSet(O, P, V, Receiver) {
            if (!isObjLike(O)) throw new TypeErrorCtor("Reflect.set called on non-object");
            const key = toPropKey(P);
            const recv = arguments.length >= 4 ? Receiver : O;
            const pi = proxyInfo(O);
            if (pi === null) throw new TypeErrorCtor("Cannot perform 'set' on a proxy that has been revoked");
            if (pi !== undefined) {
                const target = pi[0], handler = pi[1];
                const trap = getTrap(handler, "set");
                if (trap === undefined) return reflSet(target, key, V, recv);
                const ok = !!rApply(trap, handler, [target, key, V, recv]);
                if (!ok) return false;
                const td = internalDesc(target, key);
                if (td !== undefined && !td.configurable) {
                    if (isDataDesc(td) && !td.writable && !objectIs(V, td.value)) {
                        throw new TypeErrorCtor("'set' on proxy: trap returned truish for read-only non-configurable property with different value");
                    }
                    if (isAccessorDesc(td) && td.set === undefined) {
                        throw new TypeErrorCtor("'set' on proxy: trap returned truish for setter-less non-configurable property");
                    }
                }
                return true;
            }
            if (vmIsModuleNs(O)) return false;
            if (isElementKey(O, key)) {
                if (O === recv) {
                    if (vmTaInfo(O, 4)) return false;
                    O[key] = V;
                    return true;
                }
                if (!(key in O)) return true;
            }
            const ownDesc = internalDesc(O, key);
            return ordinarySetWithOwnDesc(O, key, V, recv, ownDesc);
        }

        function proxySetStrict(O, P, V, strict) {
            const ok = reflSet(O, P, V, O);
            if (!ok && strict) throw new TypeErrorCtor("'set' on proxy: trap returned falsish");
            return V;
        }

        function proxyDeleteStrict(O, P, strict) {
            const ok = reflDeleteProperty(O, P);
            if (!ok && strict) throw new TypeErrorCtor("'deleteProperty' on proxy: trap returned falsish");
            return ok;
        }

        __vm__.defineRootHook("[proxyHas]", reflHas);
        __vm__.defineRootHook("[proxySet]", proxySetStrict);
        __vm__.defineRootHook("[superSetSloppy]", reflSet);
        __vm__.defineRootHook("[superSetStrict]", (O, P, V, receiver) => {
            if (!reflSet(O, P, V, receiver)) throw new TypeErrorCtor("Cannot assign to a read only property");
        });
        __vm__.defineRootHook("[proxyDelete]", proxyDeleteStrict);
        const keysIterator = __vm__.keysIterator;
        __vm__.defineRootHook("[forInKeys]", (O) => {
            const keys = [];
            const seen = { __proto__: null };
            let n = 0;
            for (let cur = O; cur !== null; cur = reflGetProto(cur)) {
                const own = reflOwnKeys(cur);
                for (let i = 0; i < own.length; i++) {
                    const k = own[i];
                    if (typeof k !== "string" || k in seen) continue;
                    const d = internalDesc(cur, k);
                    if (d === undefined) continue;
                    seen[k] = true;
                    if (d.enumerable) createData(keys, n++, k);
                }
            }
            return keysIterator(keys);
        });
        // `new` when reading `newTarget.prototype` runs user code: a function in JS, or a native constructor
        const constructWith = __vm__.constructWith;
        __vm__.defineRootHook("[constructScript]", (F, args, newTarget) =>
            constructWith(F, args, newTarget, protoFor(newTarget, ObjectCtor.prototype)));
        __vm__.defineRootHook("[constructExotic]", (Ctor, args, newTarget) => {
            if (Ctor === PromiseCtor && (args.length === 0 || typeof args[0] !== "function")) throw new TypeErrorCtor("Promise resolver is not a function");
            const defaultProto = Ctor.prototype;
            const proto = protoFor(newTarget, defaultProto);
            const obj = Reflect_construct(Ctor, args);
            origSetProto(obj, proto);
            return obj;
        });
        __vm__.defineRootHook("[proxyGet]", (O, P, receiver) => reflGet(O, P, receiver));
        __vm__.defineRootHook("[proxySetSloppy]", (O, P, V, receiver) => reflSet(O, P, V, receiver));
        __vm__.defineRootHook("[proxySetStrict]", (O, P, V, receiver) => {
            if (!reflSet(O, P, V, receiver)) throw new TypeErrorCtor("'set' on proxy: trap returned falsish");
        });
        __vm__.defineRootHook("[setLengthStrict]", function (value) {
            if (!reflDefineProperty(this, "length", { __proto__: null, value })) throw new TypeErrorCtor("Cannot assign to read only property 'length'");
        });
        __vm__.defineRootHook("[setLengthSloppy]", function (value) { reflDefineProperty(this, "length", { __proto__: null, value }); });
        __vm__.defineRootHook("[defineField]", function (obj, key, val) {
            defineProperty(obj, key, { __proto__: null, value: val, writable: true, enumerable: true, configurable: true });
        });

        const origFreeze = Object.freeze;
        const origSeal = Object.seal;
        const origIsFrozen = Object.isFrozen;
        const origIsSealed = Object.isSealed;

        function setIntegrityLevel(O, level) {
            if (!reflPreventExtensions(O)) return false;
            const keys = reflOwnKeys(O);
            if (level === "sealed") {
                for (let i = 0; i < keys.length; i++) {
                    if (!reflDefineProperty(O, keys[i], { __proto__: null, configurable: false })) {
                        throw new TypeErrorCtor("Cannot redefine property");
                    }
                }
            } else {
                for (let i = 0; i < keys.length; i++) {
                    const k = keys[i];
                    const cur = internalDesc(O, k);
                    if (cur !== undefined) {
                        const desc = isAccessorDesc(cur) ? { __proto__: null, configurable: false } : { __proto__: null, configurable: false, writable: false };
                        if (!reflDefineProperty(O, k, desc)) {
                            throw new TypeErrorCtor("Cannot redefine property");
                        }
                    }
                }
            }
            return true;
        }

        function testIntegrityLevel(O, level) {
            if (reflIsExtensible(O)) return false;
            const keys = reflOwnKeys(O);
            for (let i = 0; i < keys.length; i++) {
                const d = internalDesc(O, keys[i]);
                if (d !== undefined) {
                    if (d.configurable) return false;
                    if (level === "frozen" && isDataDesc(d) && d.writable) return false;
                }
            }
            return true;
        }

        function objFreeze(O) {
            if (!isObjLike(O)) return O;
            // Elements of a typed array can not be frozen, unless they already are
            if (slotOf(O) === "TypedArray" && (!vmPreventExtensions(O) || 0 in O && !vmTaInfo(O, 4))) throw new TypeErrorCtor("Cannot freeze array buffer views with elements");
            if (proxyInfo(O) !== undefined || origFreeze(O) === undefined) {
                if (!setIntegrityLevel(O, "frozen")) throw new TypeErrorCtor("Cannot freeze object");
            }
            return O;
        }

        function objSeal(O) {
            if (!isObjLike(O)) return O;
            if (proxyInfo(O) !== undefined || origSeal(O) === undefined) {
                if (!setIntegrityLevel(O, "sealed")) throw new TypeErrorCtor("Cannot seal object");
            }
            return O;
        }

        function objIsFrozen(O) {
            if (!isObjLike(O)) return true;
            const res = proxyInfo(O) !== undefined ? undefined : origIsFrozen(O);
            return res !== undefined ? res : testIntegrityLevel(O, "frozen");
        }

        function objIsSealed(O) {
            if (!isObjLike(O)) return true;
            const res = proxyInfo(O) !== undefined ? undefined : origIsSealed(O);
            return res !== undefined ? res : testIntegrityLevel(O, "sealed");
        }

        function objDefineProperties(O, Properties) {
            if (!isObjLike(O)) throw new TypeErrorCtor("Object.defineProperties called on non-object");
            const props = toObj(Properties);
            const keys = reflOwnKeys(props);
            const list = [];
            let n = 0;
            for (let i = 0; i < keys.length; i++) {
                const d = internalDesc(props, keys[i]);
                if (d !== undefined && d.enumerable) createData(list, n++, [keys[i], toPropDesc(props[keys[i]])]);
            }
            for (let i = 0; i < n; i++) objDefineProperty(O, list[i][0], list[i][1]);
            return O;
        }
        const origObjCreate = Object.create;
        function objCreate(O, Properties) {
            if (O !== null && !isObjLike(O)) throw new TypeErrorCtor("Object prototype may only be an Object or null");
            const obj = origObjCreate(O);
            return Properties === undefined ? obj : objDefineProperties(obj, Properties);
        }
        const origIsEnumerable = nativeIsEnumerable;
        // Call fn(key) for each own enumerable property that still exists when its turn comes
        function eachEnumerable(from, symbols, fn) {
            const plain = proxyInfo(from) === undefined;
            const keys = plain && !symbols ? origObjKeys(from) : reflOwnKeys(from);
            for (let i = 0; i < keys.length; i++) {
                const k = keys[i];
                if (!symbols && typeof k !== "string") continue;
                if (plain) {
                    if (!rApply(origIsEnumerable, from, [k])) continue;
                } else {
                    const d = internalDesc(from, k);
                    if (d === undefined || !d.enumerable) continue;
                }
                fn(k);
            }
        }
        function objAssign(target) {
            const to = toObj(target);
            for (let i = 1; i < arguments.length; i++) {
                if (arguments[i] === null || arguments[i] === undefined) continue;
                const from = ObjectCtor(arguments[i]);
                eachEnumerable(from, true, (k) => { to[k] = from[k]; });
            }
            return to;
        }
        const origObjValues = Object.values;
        const origObjEntries = Object.entries;
        function objValues(O) {
            const obj = toObj(O);
            const fast = proxyInfo(obj) === undefined ? origObjValues(obj) : undefined;
            if (fast !== undefined) return fast;
            const out = [];
            let n = 0;
            eachEnumerable(obj, false, (k) => createData(out, n++, obj[k]));
            return out;
        }
        function objEntries(O) {
            const obj = toObj(O);
            const fast = proxyInfo(obj) === undefined ? origObjEntries(obj) : undefined;
            if (fast !== undefined) return fast;
            const out = [];
            let n = 0;
            eachEnumerable(obj, false, (k) => createData(out, n++, [k, obj[k]]));
            return out;
        }
        function objFromEntries(iterable) {
            const obj = {};
            iterate(iterable, (entry) => {
                if (!isObjLike(entry)) throw new TypeErrorCtor("Iterator value is not an entry object");
                const k = entry[0];
                const v = entry[1];
                createData(obj, toPropKey(k), v);
            });
            return obj;
        }
        function objGetOwnPropDescs(O) {
            const obj = toObj(O);
            const keys = reflOwnKeys(obj);
            const out = {};
            for (let i = 0; i < keys.length; i++) {
                const d = reflGetOwnPropDesc(obj, keys[i]);
                if (d !== undefined) createData(out, keys[i], d);
            }
            return out;
        }

        const origProxyRevocable = Proxy.revocable;
        function proxyRevocable(target, handler) {
            const r = origProxyRevocable(target, handler);
            const nativeRevoke = r.revoke;
            const revoke = () => { nativeRevoke(); };
            __vm__.setMeta(revoke, "", 0, false);
            return { proxy: r.proxy, revoke };
        }

        const wrapMeta = [
            [Object, "defineProperties", objDefineProperties, 2],
            [Object, "create", objCreate, 2],
            [Object, "assign", objAssign, 2],
            [Object, "values", objValues, 1],
            [Object, "entries", objEntries, 1],
            [Object, "fromEntries", objFromEntries, 1],
            [Object, "getOwnPropertyDescriptors", objGetOwnPropDescs, 1],
            [Proxy, "revocable", proxyRevocable, 2],
            [Reflect, "get", reflGet, 2],
            [Reflect, "set", reflSet, 3],
            [Object, "defineProperty", objDefineProperty, 3],
            [Reflect, "defineProperty", reflDefineProperty, 3],
            [Object, "getOwnPropertyDescriptor", objGetOwnPropDesc, 2],
            [Reflect, "getOwnPropertyDescriptor", reflGetOwnPropDesc, 2],
            [Reflect, "ownKeys", reflOwnKeys, 1],
            [Object, "getOwnPropertyNames", objGetOwnPropNames, 1],
            [Object, "getOwnPropertySymbols", objGetOwnPropSyms, 1],
            [Object, "keys", objKeys, 1],
            [Reflect, "has", reflHas, 2],
            [Reflect, "deleteProperty", reflDeleteProperty, 2],
            [Object, "getPrototypeOf", objGetProto, 1],
            [Reflect, "getPrototypeOf", reflGetProto, 1],
            [Object, "setPrototypeOf", objSetProto, 2],
            [Reflect, "setPrototypeOf", reflSetProto, 2],
            [Object, "isExtensible", objIsExtensible, 1],
            [Reflect, "isExtensible", reflIsExtensible, 1],
            [Object, "preventExtensions", objPreventExtensions, 1],
            [Reflect, "preventExtensions", reflPreventExtensions, 1],
            [Object, "freeze", objFreeze, 1],
            [Object, "seal", objSeal, 1],
            [Object, "isFrozen", objIsFrozen, 1],
            [Object, "isSealed", objIsSealed, 1],
        ];
        for (let i = 0; i < wrapMeta.length; i++) {
            const [obj, name, fn, len] = wrapMeta[i];
            __vm__.setMeta(fn, name, len, false);
            origDefProp(obj, name, { value: fn, writable: true, enumerable: false, configurable: true });
        }
    }

    // Some of these were defined or replaced above
    AggregateErrorCtor = AggregateError;
    SuppressedErrorCtor = SuppressedError;
    objIsPrototypeOf = Object.prototype.isPrototypeOf;
    objectCreate = Object.create;
    objectFreeze = Object.freeze;
    objectGetOwnPropertyDescriptor = full.getOwnDesc;
    objectGetOwnPropertyNames = Object.getOwnPropertyNames;
    objectGetPrototypeOf = Object.getPrototypeOf;
    objectIs = Object.is;
    objectKeys = Object.keys;
    objectPreventExtensions = Object.preventExtensions;
    objectSetPrototypeOf = Object.setPrototypeOf;
    reflectDefineProperty = Reflect.defineProperty;
    reflectDeleteProperty = Reflect.deleteProperty;
    reflectGet = Reflect.get;
    reflectGetOwnPropertyDescriptor = full.getOwnDesc;
    reflectHas = Reflect.has;
    reflectOwnKeys = Reflect.ownKeys;
    rejectPromise = Promise.reject;
    resolvePromise = Promise.resolve;
    taSort = Object.getPrototypeOf(Uint8Array.prototype).sort;
})();
