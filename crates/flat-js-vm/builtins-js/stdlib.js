// Build-time precompiled JS builtins (Section 5.2 / Section 11.4 of rust-linear-vm-proposal.md).
// Compiled by `scripts/build-vm-builtins.cjs` into `crates/flat-js-vm/src/precompiled_builtins.rs`
// and executed once at realm initialization in `Vm::new()`.
(function () {
    "use strict";
    const defineProperty = Object.defineProperty;
    const TypeErrorCtor = TypeError;
    const RangeErrorCtor = RangeError;
    const ArrayCtor = Array;
    const MapCtor = Map;
    const SetCtor = Set;
    const PromiseCtor = Promise;
    const symIterator = Symbol.iterator;
    const symAsyncIterator = Symbol.asyncIterator;
    const fnCall = Function.prototype.call;
    const strProto = String.prototype;
    const arrProto = Array.prototype;
    const mapProto = Map.prototype;
    const setProto = Set.prototype;
    const iterProto = typeof Iterator !== "undefined" ? Iterator.prototype : null;

    function def(obj, name, fn) {
        defineProperty(obj, name, {
            value: fn,
            writable: true,
            enumerable: false,
            configurable: true,
        });
    }

    function toLength(v) {
        const n = Number(v);
        if (!(n > 0)) return 0;
        if (n >= 9007199254740991) return 9007199254740991;
        return n - (n % 1);
    }

    function mergeSort(arr, cmp) {
        const n = arr.length;
        if (n <= 1) return arr;
        const aux = new ArrayCtor(n);
        for (let width = 1; width < n; width *= 2) {
            for (let left = 0; left < n; left += 2 * width) {
                const mid = left + width < n ? left + width : n;
                const right = left + 2 * width < n ? left + 2 * width : n;
                let i = left;
                let j = mid;
                let k = left;
                while (i < mid && j < right) {
                    const c = cmp(arr[i], arr[j]);
                    if (c > 0) {
                        aux[k++] = arr[j++];
                    } else {
                        aux[k++] = arr[i++];
                    }
                }
                while (i < mid) aux[k++] = arr[i++];
                while (j < right) aux[k++] = arr[j++];
                for (let p = left; p < right; p++) arr[p] = aux[p];
            }
        }
        return arr;
    }

    function defaultCompare(a, b) {
        const sa = String(a);
        const sb = String(b);
        return sa < sb ? -1 : sa > sb ? 1 : 0;
    }

    // --- Array.prototype.sort & toSorted ---
    def(arrProto, "sort", function sort(comparefn) {
        if (comparefn !== undefined && typeof comparefn !== "function") {
            throw new TypeErrorCtor("The comparison function must be either a function or undefined");
        }
        if (this == null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const obj = Object(this);
        const len = toLength(obj.length);
        const items = [];
        let undefCount = 0;
        for (let i = 0; i < len; i++) {
            if (i in obj) {
                const v = obj[i];
                if (v === undefined) undefCount++;
                else items.push(v);
            }
        }
        const cmp = comparefn !== undefined
            ? function (a, b) { return Number(comparefn(a, b)); }
            : defaultCompare;
        mergeSort(items, cmp);
        let pos = 0;
        for (let i = 0; i < items.length; i++) obj[pos++] = items[i];
        for (let i = 0; i < undefCount; i++) obj[pos++] = undefined;
        for (let i = pos; i < len; i++) delete obj[i];
        return obj;
    });

    def(arrProto, "toSorted", function toSorted(comparefn) {
        if (comparefn !== undefined && typeof comparefn !== "function") {
            throw new TypeErrorCtor("The comparison function must be either a function or undefined");
        }
        if (this == null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const obj = Object(this);
        const len = toLength(obj.length);
        const items = [];
        let undefCount = 0;
        for (let i = 0; i < len; i++) {
            const v = obj[i];
            if (v === undefined) undefCount++;
            else items.push(v);
        }
        const cmp = comparefn !== undefined
            ? function (a, b) { return Number(comparefn(a, b)); }
            : defaultCompare;
        mergeSort(items, cmp);
        const out = new ArrayCtor(len);
        let pos = 0;
        for (let i = 0; i < items.length; i++) out[pos++] = items[i];
        for (let i = 0; i < undefCount; i++) out[pos++] = undefined;
        return out;
    });

    // --- Array.prototype.reduceRight ---
    def(arrProto, "reduceRight", function reduceRight(callbackfn) {
        if (this == null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const obj = Object(this);
        const len = toLength(obj.length);
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("Callback is not a function");
        let k = len - 1;
        let acc;
        if (arguments.length >= 2) {
            acc = arguments[1];
        } else {
            let found = false;
            while (k >= 0) {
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
            if (k in obj) {
                acc = callbackfn(acc, obj[k], k, obj);
            }
            k--;
        }
        return acc;
    });

    // --- Array.prototype.flatMap ---
    def(arrProto, "flatMap", function flatMap(mapperFunction) {
        if (this == null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const obj = Object(this);
        const len = toLength(obj.length);
        if (typeof mapperFunction !== "function") throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        const out = [];
        for (let i = 0; i < len; i++) {
            if (i in obj) {
                const mapped = fnCall.call(mapperFunction, thisArg, obj[i], i, obj);
                if (ArrayCtor.isArray(mapped)) {
                    for (let j = 0; j < mapped.length; j++) {
                        if (j in mapped) out.push(mapped[j]);
                    }
                } else {
                    out.push(mapped);
                }
            }
        }
        return out;
    });

    // --- Array.prototype.findLast & findLastIndex ---
    def(arrProto, "findLast", function findLast(predicate) {
        if (this == null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const obj = Object(this);
        const len = toLength(obj.length);
        if (typeof predicate !== "function") throw new TypeErrorCtor("Predicate is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let k = len - 1; k >= 0; k--) {
            const v = obj[k];
            if (fnCall.call(predicate, thisArg, v, k, obj)) return v;
        }
        return undefined;
    });

    def(arrProto, "findLastIndex", function findLastIndex(predicate) {
        if (this == null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const obj = Object(this);
        const len = toLength(obj.length);
        if (typeof predicate !== "function") throw new TypeErrorCtor("Predicate is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let k = len - 1; k >= 0; k--) {
            const v = obj[k];
            if (fnCall.call(predicate, thisArg, v, k, obj)) return k;
        }
        return -1;
    });

    // --- Array.fromAsync ---
    def(ArrayCtor, "fromAsync", async function fromAsync(asyncItems, mapfn, thisArg) {
        if (mapfn !== undefined && typeof mapfn !== "function") {
            throw new TypeErrorCtor("mapfn is not a function");
        }
        if (asyncItems == null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const out = [];
        const hasAsync = asyncItems[symAsyncIterator] != null;
        const hasSync = asyncItems[symIterator] != null;
        let k = 0;
        if (hasAsync || hasSync) {
            for await (const item of asyncItems) {
                const v = mapfn !== undefined ? await fnCall.call(mapfn, thisArg, item, k) : item;
                out.push(v);
                k++;
            }
        } else {
            const obj = Object(asyncItems);
            const len = toLength(obj.length);
            for (let i = 0; i < len; i++) {
                const raw = await obj[i];
                const v = mapfn !== undefined ? await fnCall.call(mapfn, thisArg, raw, i) : raw;
                out.push(v);
            }
        }
        return out;
    });

    // --- Object.groupBy & Map.groupBy ---
    def(Object, "groupBy", function groupBy(items, callbackfn) {
        if (items == null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("callbackfn is not a function");
        const out = Object.create(null);
        let k = 0;
        for (const item of items) {
            const key = callbackfn(item, k++);
            const propKey = typeof key === "symbol" ? key : String(key);
            if (out[propKey] === undefined) {
                out[propKey] = [item];
            } else {
                out[propKey].push(item);
            }
        }
        return out;
    });

    def(MapCtor, "groupBy", function groupBy(items, callbackfn) {
        if (items == null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("callbackfn is not a function");
        const out = new MapCtor();
        let k = 0;
        for (const item of items) {
            const key = callbackfn(item, k++);
            const normKey = key === 0 ? 0 : key;
            const list = out.get(normKey);
            if (list === undefined) {
                out.set(normKey, [item]);
            } else {
                list.push(item);
            }
        }
        return out;
    });

    // --- Map.prototype.forEach & Set.prototype.forEach ---
    def(mapProto, "forEach", function forEach(callbackfn) {
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("callbackfn is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (const entry of this) {
            fnCall.call(callbackfn, thisArg, entry[1], entry[0], this);
        }
    });

    def(setProto, "forEach", function forEach(callbackfn) {
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("callbackfn is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (const val of this) {
            fnCall.call(callbackfn, thisArg, val, val, this);
        }
    });

    // --- String.raw ---
    def(String, "raw", function raw(template) {
        if (template == null) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const cooked = Object(template);
        const rawArr = Object(cooked.raw);
        const literalSegments = toLength(rawArr.length);
        if (literalSegments <= 0) return "";
        let out = "";
        const subCount = arguments.length - 1;
        for (let i = 0; i < literalSegments; i++) {
            out += String(rawArr[i]);
            if (i + 1 === literalSegments) return out;
            if (i < subCount) {
                out += String(arguments[i + 1]);
            }
        }
        return out;
    });

    // --- ES2025/2026 Iterator & Iterator.prototype Helpers ---
    if (iterProto) {
        function closeIter(iter) {
            if (iter != null && typeof iter === "object") {
                const ret = iter.return;
                if (ret !== undefined && ret !== null) {
                    if (typeof ret !== "function") throw new TypeErrorCtor("iterator.return is not a function");
                    fnCall.call(ret, iter);
                }
            }
        }

        function getNextMethod(iter) {
            if (iter == null || typeof iter !== "object") {
                throw new TypeErrorCtor("Iterator helper requires an object receiver");
            }
            const next = iter.next;
            if (typeof next !== "function") {
                throw new TypeErrorCtor("Iterator next is not a function");
            }
            return next;
        }

        // Iterator.from (handles strings/primitives, iterables, and plain iterator objects)
        def(Iterator, "from", function from(O) {
            if (O == null) throw new TypeErrorCtor("Iterator.from requires an object or string");
            const obj = typeof O === "string" ? Object(O) : O;
            if (typeof obj !== "object" && typeof obj !== "function") {
                throw new TypeErrorCtor("Iterator.from requires an object or string");
            }
            const symMethod = obj[symIterator];
            let iter;
            if (symMethod !== undefined && symMethod !== null) {
                if (typeof symMethod !== "function") throw new TypeErrorCtor("@@iterator is not a function");
                iter = fnCall.call(symMethod, obj);
                if (iter == null || typeof iter !== "object") throw new TypeErrorCtor("Iterator is not an object");
            } else {
                iter = obj;
            }
            const next = getNextMethod(iter);
            if (iter instanceof Iterator) return iter;
            const wrapper = Object.create(iterProto);
            def(wrapper, "next", function nextWrap() {
                return fnCall.call(next, iter);
            });
            def(wrapper, "return", function returnWrap() {
                const ret = iter.return;
                if (ret === undefined || ret === null) return { value: undefined, done: true };
                return fnCall.call(ret, iter);
            });
            return wrapper;
        });

        // Iterator.concat (...items)
        def(Iterator, "concat", function concat() {
            const openables = [];
            for (let i = 0; i < arguments.length; i++) {
                const item = arguments[i];
                if (item == null || typeof item !== "object") {
                    throw new TypeErrorCtor("Iterator.concat requires object iterables");
                }
                const method = item[symIterator];
                if (typeof method !== "function") {
                    throw new TypeErrorCtor("Iterator.concat argument is not iterable");
                }
                openables.push([item, method]);
            }
            return (function* () {
                for (let i = 0; i < openables.length; i++) {
                    const pair = openables[i];
                    const iter = fnCall.call(pair[1], pair[0]);
                    if (iter == null || typeof iter !== "object") {
                        throw new TypeErrorCtor("Iterator is not an object");
                    }
                    const next = getNextMethod(iter);
                    while (true) {
                        const step = fnCall.call(next, iter);
                        if (step == null || typeof step !== "object") {
                            throw new TypeErrorCtor("Iterator result is not an object");
                        }
                        if (step.done) break;
                        yield step.value;
                    }
                }
            })();
        });

        // Iterator.zip (iterables, options)
        def(Iterator, "zip", function zip(iterables, options) {
            if (iterables == null || typeof iterables !== "object") {
                throw new TypeErrorCtor("Iterator.zip requires an iterable of iterables");
            }
            let mode = "shortest";
            let padding = undefined;
            if (options !== undefined) {
                if (options == null || typeof options !== "object") {
                    throw new TypeErrorCtor("options must be an object");
                }
                if (options.mode !== undefined) {
                    mode = options.mode;
                    if (mode !== "shortest" && mode !== "longest" && mode !== "strict") {
                        throw new TypeErrorCtor("Invalid mode for Iterator.zip");
                    }
                }
                if (mode === "longest" && options.padding !== undefined) {
                    padding = options.padding;
                }
            }
            const iters = [];
            for (const item of iterables) {
                iters.push(Iterator.from(item));
            }
            const padValues = [];
            if (mode === "longest") {
                if (padding !== undefined) {
                    const pIter = Iterator.from(padding);
                    for (let i = 0; i < iters.length; i++) {
                        const s = pIter.next();
                        padValues.push(s.done ? undefined : s.value);
                    }
                } else {
                    for (let i = 0; i < iters.length; i++) padValues.push(undefined);
                }
            }
            return (function* () {
                if (iters.length === 0) return;
                const doneFlags = new ArrayCtor(iters.length);
                for (let i = 0; i < iters.length; i++) doneFlags[i] = false;
                while (true) {
                    const row = new ArrayCtor(iters.length);
                    let doneCount = 0;
                    for (let i = 0; i < iters.length; i++) {
                        if (doneFlags[i]) {
                            doneCount++;
                            row[i] = padValues[i];
                            continue;
                        }
                        const s = iters[i].next();
                        if (s.done) {
                            doneFlags[i] = true;
                            doneCount++;
                            if (mode === "shortest") {
                                for (let j = 0; j < iters.length; j++) if (!doneFlags[j]) closeIter(iters[j]);
                                return;
                            }
                            row[i] = padValues[i];
                        } else {
                            row[i] = s.value;
                        }
                    }
                    if (doneCount === iters.length) return;
                    if (mode === "strict" && doneCount > 0) {
                        for (let j = 0; j < iters.length; j++) if (!doneFlags[j]) closeIter(iters[j]);
                        throw new TypeErrorCtor("Iterator.zip strict mode length mismatch");
                    }
                    yield row;
                }
            })();
        });

        // Iterator.prototype[Symbol.dispose]
        if (typeof Symbol.dispose !== "undefined") {
            def(iterProto, Symbol.dispose, function dispose() {
                const ret = this.return;
                if (ret !== undefined && ret !== null) {
                    fnCall.call(ret, this);
                }
            });
        }

        def(iterProto, "map", function map(mapper) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.map requires an object receiver");
            const iter = this;
            if (typeof mapper !== "function") {
                closeIter(iter);
                throw new TypeErrorCtor("mapper is not a function");
            }
            const next = getNextMethod(iter);
            return (function* () {
                let i = 0;
                while (true) {
                    const step = fnCall.call(next, iter);
                    if (step.done) return;
                    let mapped;
                    try {
                        mapped = mapper(step.value, i++);
                    } catch (e) {
                        closeIter(iter);
                        throw e;
                    }
                    yield mapped;
                }
            })();
        });

        def(iterProto, "filter", function filter(predicate) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.filter requires an object receiver");
            const iter = this;
            if (typeof predicate !== "function") {
                closeIter(iter);
                throw new TypeErrorCtor("predicate is not a function");
            }
            const next = getNextMethod(iter);
            return (function* () {
                let i = 0;
                while (true) {
                    const step = fnCall.call(next, iter);
                    if (step.done) return;
                    let ok;
                    try {
                        ok = predicate(step.value, i++);
                    } catch (e) {
                        closeIter(iter);
                        throw e;
                    }
                    if (ok) yield step.value;
                }
            })();
        });

        def(iterProto, "take", function take(limit) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.take requires an object receiver");
            const iter = this;
            let n;
            try {
                n = Number(limit);
                if (n !== n || n < 0) throw new RangeErrorCtor("limit must be a non-negative number");
            } catch (e) {
                closeIter(iter);
                throw e;
            }
            const intLimit = n === Infinity ? Infinity : n - (n % 1);
            const next = getNextMethod(iter);
            return (function* () {
                let remaining = intLimit;
                while (remaining > 0) {
                    remaining--;
                    const step = fnCall.call(next, iter);
                    if (step.done) return;
                    yield step.value;
                }
                closeIter(iter);
            })();
        });

        def(iterProto, "drop", function drop(limit) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.drop requires an object receiver");
            const iter = this;
            let n;
            try {
                n = Number(limit);
                if (n !== n || n < 0) throw new RangeErrorCtor("limit must be a non-negative number");
            } catch (e) {
                closeIter(iter);
                throw e;
            }
            const intLimit = n === Infinity ? Infinity : n - (n % 1);
            const next = getNextMethod(iter);
            return (function* () {
                let remaining = intLimit;
                while (remaining > 0) {
                    remaining--;
                    const step = fnCall.call(next, iter);
                    if (step.done) return;
                }
                while (true) {
                    const step = fnCall.call(next, iter);
                    if (step.done) return;
                    yield step.value;
                }
            })();
        });

        def(iterProto, "flatMap", function flatMap(mapper) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.flatMap requires an object receiver");
            const iter = this;
            if (typeof mapper !== "function") {
                closeIter(iter);
                throw new TypeErrorCtor("mapper is not a function");
            }
            const next = getNextMethod(iter);
            return (function* () {
                let i = 0;
                while (true) {
                    const step = fnCall.call(next, iter);
                    if (step.done) return;
                    let mapped;
                    try {
                        mapped = mapper(step.value, i++);
                        if (mapped == null || typeof mapped !== "object") {
                            throw new TypeErrorCtor("Iterator.prototype.flatMap mapper must return an iterable");
                        }
                    } catch (e) {
                        closeIter(iter);
                        throw e;
                    }
                    yield* mapped;
                }
            })();
        });

        def(iterProto, "reduce", function reduce(reducer) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.reduce requires an object receiver");
            if (typeof reducer !== "function") {
                closeIter(this);
                throw new TypeErrorCtor("reducer is not a function");
            }
            const next = getNextMethod(this);
            let acc;
            let i = 0;
            if (arguments.length >= 2) {
                acc = arguments[1];
            } else {
                const first = fnCall.call(next, this);
                if (first.done) throw new TypeErrorCtor("Reduce of empty iterator with no initial value");
                acc = first.value;
                i = 1;
            }
            while (true) {
                const step = fnCall.call(next, this);
                if (step.done) return acc;
                try {
                    acc = reducer(acc, step.value, i++);
                } catch (e) {
                    closeIter(this);
                    throw e;
                }
            }
        });

        def(iterProto, "forEach", function forEach(fn) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.forEach requires an object receiver");
            if (typeof fn !== "function") {
                closeIter(this);
                throw new TypeErrorCtor("fn is not a function");
            }
            const next = getNextMethod(this);
            let i = 0;
            while (true) {
                const step = fnCall.call(next, this);
                if (step.done) return undefined;
                try {
                    fn(step.value, i++);
                } catch (e) {
                    closeIter(this);
                    throw e;
                }
            }
        });

        def(iterProto, "some", function some(predicate) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.some requires an object receiver");
            if (typeof predicate !== "function") {
                closeIter(this);
                throw new TypeErrorCtor("predicate is not a function");
            }
            const next = getNextMethod(this);
            let i = 0;
            while (true) {
                const step = fnCall.call(next, this);
                if (step.done) return false;
                let ok;
                try {
                    ok = predicate(step.value, i++);
                } catch (e) {
                    closeIter(this);
                    throw e;
                }
                if (ok) {
                    closeIter(this);
                    return true;
                }
            }
        });

        def(iterProto, "every", function every(predicate) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.every requires an object receiver");
            if (typeof predicate !== "function") {
                closeIter(this);
                throw new TypeErrorCtor("predicate is not a function");
            }
            const next = getNextMethod(this);
            let i = 0;
            while (true) {
                const step = fnCall.call(next, this);
                if (step.done) return true;
                let ok;
                try {
                    ok = predicate(step.value, i++);
                } catch (e) {
                    closeIter(this);
                    throw e;
                }
                if (!ok) {
                    closeIter(this);
                    return false;
                }
            }
        });

        def(iterProto, "find", function find(predicate) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.find requires an object receiver");
            if (typeof predicate !== "function") {
                closeIter(this);
                throw new TypeErrorCtor("predicate is not a function");
            }
            const next = getNextMethod(this);
            let i = 0;
            while (true) {
                const step = fnCall.call(next, this);
                if (step.done) return undefined;
                let ok;
                try {
                    ok = predicate(step.value, i++);
                } catch (e) {
                    closeIter(this);
                    throw e;
                }
                if (ok) {
                    closeIter(this);
                    return step.value;
                }
            }
        });

        def(iterProto, "toArray", function toArray() {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.toArray requires an object receiver");
            const next = getNextMethod(this);
            const out = [];
            while (true) {
                const step = fnCall.call(next, this);
                if (step.done) return out;
                out.push(step.value);
            }
        });
    }

    // --- TypedArray.prototype callback & ES2023 methods ---
    const taProtoParent = Object.getPrototypeOf(Uint8Array.prototype);
    const taProto = (taProtoParent && taProtoParent !== Object.prototype) ? taProtoParent : Uint8Array.prototype;
    if (taProto && taProto !== Object.prototype) {
        def(taProto, "forEach", function forEach(cb) {
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            const len = this.length;
            for (let i = 0; i < len; i++) fnCall.call(cb, thisArg, this[i], i, this);
        });
        def(taProto, "map", function map(cb) {
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            const len = this.length;
            const out = new this.constructor(len);
            for (let i = 0; i < len; i++) out[i] = fnCall.call(cb, thisArg, this[i], i, this);
            return out;
        });
        def(taProto, "filter", function filter(cb) {
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            const len = this.length;
            const kept = [];
            for (let i = 0; i < len; i++) {
                const v = this[i];
                if (fnCall.call(cb, thisArg, v, i, this)) kept.push(v);
            }
            const out = new this.constructor(kept.length);
            for (let i = 0; i < kept.length; i++) out[i] = kept[i];
            return out;
        });
        def(taProto, "reduce", function reduce(cb) {
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const len = this.length;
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
        });
        def(taProto, "reduceRight", function reduceRight(cb) {
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const len = this.length;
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
        });
        def(taProto, "some", function some(cb) {
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            const len = this.length;
            for (let i = 0; i < len; i++) if (fnCall.call(cb, thisArg, this[i], i, this)) return true;
            return false;
        });
        def(taProto, "every", function every(cb) {
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            const len = this.length;
            for (let i = 0; i < len; i++) if (!fnCall.call(cb, thisArg, this[i], i, this)) return false;
            return true;
        });
        def(taProto, "find", function find(cb) {
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            const len = this.length;
            for (let i = 0; i < len; i++) {
                const v = this[i];
                if (fnCall.call(cb, thisArg, v, i, this)) return v;
            }
            return undefined;
        });
        def(taProto, "findIndex", function findIndex(cb) {
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            const len = this.length;
            for (let i = 0; i < len; i++) if (fnCall.call(cb, thisArg, this[i], i, this)) return i;
            return -1;
        });
        def(taProto, "findLast", function findLast(cb) {
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            for (let i = this.length - 1; i >= 0; i--) {
                const v = this[i];
                if (fnCall.call(cb, thisArg, v, i, this)) return v;
            }
            return undefined;
        });
        def(taProto, "findLastIndex", function findLastIndex(cb) {
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            for (let i = this.length - 1; i >= 0; i--) if (fnCall.call(cb, thisArg, this[i], i, this)) return i;
            return -1;
        });
        def(taProto, "sort", function sort(comparefn) {
            if (comparefn !== undefined && typeof comparefn !== "function") {
                throw new TypeErrorCtor("The comparison function must be either a function or undefined");
            }
            const len = this.length;
            const items = new ArrayCtor(len);
            for (let i = 0; i < len; i++) items[i] = this[i];
            const cmp = comparefn !== undefined
                ? function (a, b) { return Number(comparefn(a, b)); }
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
            mergeSort(items, cmp);
            for (let i = 0; i < len; i++) this[i] = items[i];
            return this;
        });
        def(taProto, "toSorted", function toSorted(comparefn) {
            const copy = new this.constructor(this.length);
            for (let i = 0; i < this.length; i++) copy[i] = this[i];
            return copy.sort(comparefn);
        });
        def(taProto, "toReversed", function toReversed() {
            const len = this.length;
            const copy = new this.constructor(len);
            for (let i = 0; i < len; i++) copy[i] = this[len - 1 - i];
            return copy;
        });
        def(taProto, "at", function at(index) {
            const len = this.length;
            let k = Number(index);
            if (k !== k) k = 0;
            else k = k - (k % 1);
            if (k < 0) k += len;
            if (k < 0 || k >= len) return undefined;
            return this[k];
        });
    }

    // --- String.prototype.matchAll ---
    def(strProto, "matchAll", function matchAll(regexp) {
        if (this == null) throw new TypeErrorCtor("String.prototype.matchAll called on null or undefined");
        const s = String(this);
        if (regexp != null && typeof regexp === "object" && regexp instanceof RegExp) {
            if (!regexp.global) {
                throw new TypeErrorCtor("String.prototype.matchAll called with a non-global RegExp argument");
            }
        }
        const rx = regexp instanceof RegExp ? new RegExp(regexp.source, regexp.flags) : new RegExp(regexp === undefined ? "" : String(regexp), "g");
        if (regexp instanceof RegExp) rx.lastIndex = regexp.lastIndex;
        return (function* () {
            while (true) {
                const m = rx.exec(s);
                if (m === null) return;
                yield m;
                if (m[0] === "") rx.lastIndex++;
            }
        })();
    });

    // --- Dynamic import hooks: [import], [import.source], [import.defer] ---
    function makeDynamicImport(kind) {
        return function dynamicImport(specifier, options) {
            return new PromiseCtor(function (resolve, reject) {
                let spec;
                try {
                    spec = String(specifier);
                } catch (e) {
                    reject(e);
                    return;
                }
                if (options !== undefined) {
                    if (options == null || typeof options !== "object") {
                        reject(new TypeErrorCtor("Import options must be an object"));
                        return;
                    }
                    const attrs = options.with;
                    if (attrs !== undefined) {
                        if (attrs == null || typeof attrs !== "object") {
                            reject(new TypeErrorCtor("Import attributes must be an object"));
                            return;
                        }
                        const keys = Object.keys(attrs);
                        for (let i = 0; i < keys.length; i++) {
                            if (typeof attrs[keys[i]] !== "string") {
                                reject(new TypeErrorCtor("Import attribute value must be a string"));
                                return;
                            }
                        }
                    }
                }
                if (kind === "source") {
                    reject(new SyntaxError("import.source is not supported for specifier: " + spec));
                    return;
                }
                if (typeof globalThis.__t262_import === "function") {
                    try {
                        resolve(globalThis.__t262_import(spec, kind));
                    } catch (e) {
                        reject(e);
                    }
                    return;
                }
                const ns = Object.create(null);
                defineProperty(ns, Symbol.toStringTag, { value: "Module", writable: false, enumerable: false, configurable: false });
                resolve(ns);
            });
        };
    }
    def(globalThis, "[import]", makeDynamicImport("eval"));
    def(globalThis, "[import.source]", makeDynamicImport("source"));
    def(globalThis, "[import.defer]", makeDynamicImport("defer"));
})();
