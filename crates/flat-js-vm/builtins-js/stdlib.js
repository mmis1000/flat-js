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
    const symSpecies = Symbol.species;
    const fnCall = Function.prototype.call;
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
            out += "" + rawArr[i];
            if (i + 1 === literalSegments) return out;
            if (i < subCount) {
                out += "" + arguments[i + 1];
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

        // Iterator.zip (iterables, options) & Iterator.zipKeyed (iterables, options)
        const getZipMode = function (options) {
            if (options === undefined) return "shortest";
            if (options === null || (typeof options !== "object" && typeof options !== "function")) {
                throw new TypeErrorCtor("options must be an object");
            }
            const mode = options.mode;
            if (mode === undefined) return "shortest";
            if (mode !== "shortest" && mode !== "longest" && mode !== "strict") {
                throw new TypeErrorCtor("Invalid zip mode: " + mode);
            }
            return mode;
        };
        def(Iterator, "zip", function zip(iterables, options) {
            if (iterables === null || (typeof iterables !== "object" && typeof iterables !== "function")) {
                throw new TypeErrorCtor("Iterator.zip requires an iterable object");
            }
            const mode = getZipMode(options);
            const iters = [];
            for (const it of iterables) {
                iters.push(Iterator.from(it));
            }
            const padding = [];
            if (mode === "longest" && options && options.padding !== undefined) {
                for (const p of options.padding) padding.push(p);
            }
            return (function* () {
                if (iters.length === 0) return;
                const doneFlags = [];
                for (let i = 0; i < iters.length; i++) doneFlags.push(false);
                while (true) {
                    const row = [];
                    let anyDone = false;
                    let allDone = true;
                    for (let i = 0; i < iters.length; i++) {
                        if (doneFlags[i]) {
                            anyDone = true;
                            row.push(i < padding.length ? padding[i] : undefined);
                        } else {
                            const step = iters[i].next();
                            if (step.done) {
                                doneFlags[i] = true;
                                anyDone = true;
                                row.push(i < padding.length ? padding[i] : undefined);
                            } else {
                                allDone = false;
                                row.push(step.value);
                            }
                        }
                    }
                    if (allDone) return;
                    if (mode === "shortest" && anyDone) return;
                    if (mode === "strict" && anyDone) throw new TypeErrorCtor("Iterators have different lengths");
                    yield row;
                }
            })();
        }, 1);
        def(Iterator, "zipKeyed", function zipKeyed(iterables, options) {
            if (iterables === null || (typeof iterables !== "object" && typeof iterables !== "function")) {
                throw new TypeErrorCtor("Iterator.zipKeyed requires an object");
            }
            const mode = getZipMode(options);
            const keys = Object.keys(iterables);
            const iters = [];
            for (let i = 0; i < keys.length; i++) {
                const v = iterables[keys[i]];
                if (v !== undefined) iters.push([keys[i], Iterator.from(v)]);
            }
            const padObj = (mode === "longest" && options && options.padding !== undefined) ? options.padding : null;
            return (function* () {
                if (iters.length === 0) return;
                const doneFlags = [];
                for (let i = 0; i < iters.length; i++) doneFlags.push(false);
                while (true) {
                    const row = Object.create(null);
                    let anyDone = false;
                    let allDone = true;
                    for (let i = 0; i < iters.length; i++) {
                        const k = iters[i][0];
                        if (doneFlags[i]) {
                            anyDone = true;
                            row[k] = padObj ? padObj[k] : undefined;
                        } else {
                            const step = iters[i][1].next();
                            if (step.done) {
                                doneFlags[i] = true;
                                anyDone = true;
                                row[k] = padObj ? padObj[k] : undefined;
                            } else {
                                allDone = false;
                                row[k] = step.value;
                            }
                        }
                    }
                    if (allDone) return;
                    if (mode === "shortest" && anyDone) return;
                    if (mode === "strict" && anyDone) throw new TypeErrorCtor("Iterators have different lengths");
                    yield row;
                }
            })();
        }, 1);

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

        const iterHelperProto = Object.create(iterProto);
        defineProperty(iterHelperProto, Symbol.toStringTag, {
            value: "Iterator Helper",
            writable: false,
            enumerable: false,
            configurable: true,
        });
        const helperState = new WeakMap();
        def(iterHelperProto, "next", function next() {
            const st = isObjVal(this) ? helperState.get(this) : undefined;
            if (!st) throw new TypeErrorCtor("Iterator Helper.prototype.next called on incompatible receiver");
            if (st.executing) throw new TypeErrorCtor("Iterator helper is already executing");
            if (st.done) return { value: undefined, done: true };
            st.executing = true;
            try {
                return st.step();
            } catch (e) {
                st.done = true;
                throw e;
            } finally {
                st.executing = false;
            }
        }, 0);
        def(iterHelperProto, "return", function returnMethod() {
            const st = isObjVal(this) ? helperState.get(this) : undefined;
            if (!st) throw new TypeErrorCtor("Iterator Helper.prototype.return called on incompatible receiver");
            if (st.executing) throw new TypeErrorCtor("Iterator helper is already executing");
            if (st.done) return { value: undefined, done: true };
            st.done = true;
            st.executing = true;
            try {
                if (st.onReturn) st.onReturn();
            } finally {
                st.executing = false;
            }
            return { value: undefined, done: true };
        }, 0);
        function makeIterHelper(stepFn, onReturnFn) {
            const h = Object.create(iterHelperProto);
            const st = { done: false, executing: false, step: null, onReturn: onReturnFn };
            st.step = function () { return stepFn(st); };
            helperState.set(h, st);
            return h;
        }

        def(iterProto, "map", function map(mapper) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.map requires an object receiver");
            const iter = this;
            if (typeof mapper !== "function") {
                closeIter(iter);
                throw new TypeErrorCtor("mapper is not a function");
            }
            const next = getNextMethod(iter);
            let i = 0;
            return makeIterHelper(function (st) {
                const step = fnCall.call(next, iter);
                if (step.done) { st.done = true; return { value: undefined, done: true }; }
                const v = step.value;
                let mapped;
                try {
                    mapped = mapper(v, i++);
                } catch (e) {
                    closeIter(iter);
                    throw e;
                }
                return { value: mapped, done: false };
            }, function () { closeIter(iter); });
        }, 1);

        def(iterProto, "filter", function filter(predicate) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.filter requires an object receiver");
            const iter = this;
            if (typeof predicate !== "function") {
                closeIter(iter);
                throw new TypeErrorCtor("predicate is not a function");
            }
            const next = getNextMethod(iter);
            let i = 0;
            return makeIterHelper(function (st) {
                while (true) {
                    const step = fnCall.call(next, iter);
                    if (step.done) { st.done = true; return { value: undefined, done: true }; }
                    const v = step.value;
                    let ok;
                    try {
                        ok = predicate(v, i++);
                    } catch (e) {
                        closeIter(iter);
                        throw e;
                    }
                    if (ok) return { value: v, done: false };
                }
            }, function () { closeIter(iter); });
        }, 1);

        def(iterProto, "take", function take(limit) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.take requires an object receiver");
            const iter = this;
            let intLimit;
            try {
                const n = Number(limit);
                if (n !== n) throw new RangeErrorCtor("limit must not be NaN");
                intLimit = n === Infinity || n === -Infinity ? n : (n - (n % 1));
                if (intLimit < 0) throw new RangeErrorCtor("limit must be a non-negative number");
            } catch (e) {
                closeIter(iter);
                throw e;
            }
            const next = getNextMethod(iter);
            let remaining = intLimit;
            return makeIterHelper(function (st) {
                if (remaining === 0) {
                    st.done = true;
                    closeIter(iter);
                    return { value: undefined, done: true };
                }
                if (remaining !== Infinity) remaining--;
                const step = fnCall.call(next, iter);
                if (step.done) { st.done = true; return { value: undefined, done: true }; }
                return { value: step.value, done: false };
            }, function () { closeIter(iter); });
        }, 1);

        def(iterProto, "drop", function drop(limit) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.drop requires an object receiver");
            const iter = this;
            let intLimit;
            try {
                const n = Number(limit);
                if (n !== n) throw new RangeErrorCtor("limit must not be NaN");
                intLimit = n === Infinity || n === -Infinity ? n : (n - (n % 1));
                if (intLimit < 0) throw new RangeErrorCtor("limit must be a non-negative number");
            } catch (e) {
                closeIter(iter);
                throw e;
            }
            const next = getNextMethod(iter);
            let remaining = intLimit;
            return makeIterHelper(function (st) {
                while (remaining > 0) {
                    if (remaining !== Infinity) remaining--;
                    const step = fnCall.call(next, iter);
                    if (step.done) { st.done = true; return { value: undefined, done: true }; }
                }
                const step = fnCall.call(next, iter);
                if (step.done) { st.done = true; return { value: undefined, done: true }; }
                return { value: step.value, done: false };
            }, function () { closeIter(iter); });
        }, 1);

        def(iterProto, "flatMap", function flatMap(mapper) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.flatMap requires an object receiver");
            const iter = this;
            if (typeof mapper !== "function") {
                closeIter(iter);
                throw new TypeErrorCtor("mapper is not a function");
            }
            const next = getNextMethod(iter);
            let i = 0;
            let innerIter = null;
            let innerNext = null;
            return makeIterHelper(function (st) {
                while (true) {
                    if (innerIter !== null) {
                        const innerStep = fnCall.call(innerNext, innerIter);
                        if (!innerStep.done) return { value: innerStep.value, done: false };
                        innerIter = null;
                        innerNext = null;
                    }
                    const step = fnCall.call(next, iter);
                    if (step.done) { st.done = true; return { value: undefined, done: true }; }
                    const v = step.value;
                    try {
                        const mapped = mapper(v, i++);
                        if (!isObjVal(mapped)) {
                            throw new TypeErrorCtor("Iterator.prototype.flatMap mapper must return an iterable");
                        }
                        const symIt = mapped[symIterator];
                        if (symIt !== undefined && symIt !== null) {
                            if (typeof symIt !== "function") throw new TypeErrorCtor("Symbol.iterator is not a function");
                            innerIter = fnCall.call(symIt, mapped);
                        } else {
                            innerIter = mapped;
                        }
                        if (!isObjVal(innerIter)) throw new TypeErrorCtor("Iterator is not an object");
                        innerNext = getNextMethod(innerIter);
                    } catch (e) {
                        innerIter = null;
                        innerNext = null;
                        closeIter(iter);
                        throw e;
                    }
                }
            }, function () {
                if (innerIter !== null) {
                    const ii = innerIter;
                    innerIter = null;
                    innerNext = null;
                    try { closeIter(ii); } catch (e) { closeIter(iter); throw e; }
                }
                closeIter(iter);
            });
        }, 1);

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
                const v = step.value;
                try {
                    acc = reducer(acc, v, i++);
                } catch (e) {
                    closeIter(this);
                    throw e;
                }
            }
        }, 1);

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
                const v = step.value;
                try {
                    fn(v, i++);
                } catch (e) {
                    closeIter(this);
                    throw e;
                }
            }
        }, 1);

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
                const v = step.value;
                let ok;
                try {
                    ok = predicate(v, i++);
                } catch (e) {
                    closeIter(this);
                    throw e;
                }
                if (ok) {
                    closeIter(this);
                    return true;
                }
            }
        }, 1);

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
                const v = step.value;
                let ok;
                try {
                    ok = predicate(v, i++);
                } catch (e) {
                    closeIter(this);
                    throw e;
                }
                if (!ok) {
                    closeIter(this);
                    return false;
                }
            }
        }, 1);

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
                const v = step.value;
                let ok;
                try {
                    ok = predicate(v, i++);
                } catch (e) {
                    closeIter(this);
                    throw e;
                }
                if (ok) {
                    closeIter(this);
                    return v;
                }
            }
        }, 1);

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
        const vmValidateTA = __vm__.validateTA;
        function validateTypedArray(O) {
            return vmValidateTA(O);
        }
        const taCtorByTag = Object.create(null);
        function taSpeciesCreateArgs(exemplar, argsList) {
            const tag = exemplar[Symbol.toStringTag];
            const defaultCtor = (tag && taCtorByTag[tag]) ? taCtorByTag[tag] : Uint8Array;
            const C = exemplar.constructor;
            let ctor;
            if (C === undefined) {
                ctor = defaultCtor;
            } else {
                if (C === null || (typeof C !== "object" && typeof C !== "function")) {
                    throw new TypeErrorCtor("TypedArray constructor is not an object");
                }
                const S = C[Symbol.species];
                if (S === undefined || S === null) {
                    ctor = defaultCtor;
                } else {
                    if (typeof S !== "function") throw new TypeErrorCtor("Species is not a constructor");
                    ctor = S;
                }
            }
            const out = argsList.length === 1
                ? new ctor(argsList[0])
                : (argsList.length === 2 ? new ctor(argsList[0], argsList[1]) : new ctor(argsList[0], argsList[1], argsList[2]));
            const outLen = validateTypedArray(out);
            if (argsList.length === 1 && outLen < argsList[0]) {
                throw new TypeErrorCtor("Derived TypedArray constructor created too small array");
            }
            return out;
        }
        function taSpeciesCreate(exemplar, len) {
            return taSpeciesCreateArgs(exemplar, [len]);
        }
        def(taProto, "forEach", function forEach(cb) {
            const len = validateTypedArray(this);
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            for (let i = 0; i < len; i++) fnCall.call(cb, thisArg, this[i], i, this);
        }, 1);
        def(taProto, "map", function map(cb) {
            const len = validateTypedArray(this);
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            const out = taSpeciesCreate(this, len);
            for (let i = 0; i < len; i++) out[i] = fnCall.call(cb, thisArg, this[i], i, this);
            return out;
        }, 1);
        def(taProto, "filter", function filter(cb) {
            const len = validateTypedArray(this);
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            const kept = [];
            for (let i = 0; i < len; i++) {
                const v = this[i];
                if (fnCall.call(cb, thisArg, v, i, this)) kept.push(v);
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
            for (let i = 0; i < len; i++) if (fnCall.call(cb, thisArg, this[i], i, this)) return true;
            return false;
        }, 1);
        def(taProto, "every", function every(cb) {
            const len = validateTypedArray(this);
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            for (let i = 0; i < len; i++) if (!fnCall.call(cb, thisArg, this[i], i, this)) return false;
            return true;
        }, 1);
        def(taProto, "find", function find(cb) {
            const len = validateTypedArray(this);
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            for (let i = 0; i < len; i++) {
                const v = this[i];
                if (fnCall.call(cb, thisArg, v, i, this)) return v;
            }
            return undefined;
        }, 1);
        def(taProto, "findIndex", function findIndex(cb) {
            const len = validateTypedArray(this);
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            for (let i = 0; i < len; i++) if (fnCall.call(cb, thisArg, this[i], i, this)) return i;
            return -1;
        }, 1);
        def(taProto, "findLast", function findLast(cb) {
            const len = validateTypedArray(this);
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            for (let i = len - 1; i >= 0; i--) {
                const v = this[i];
                if (fnCall.call(cb, thisArg, v, i, this)) return v;
            }
            return undefined;
        }, 1);
        def(taProto, "findLastIndex", function findLastIndex(cb) {
            const len = validateTypedArray(this);
            if (typeof cb !== "function") throw new TypeErrorCtor("Callback is not a function");
            const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
            for (let i = len - 1; i >= 0; i--) if (fnCall.call(cb, thisArg, this[i], i, this)) return i;
            return -1;
        }, 1);
        def(taProto, "sort", function sort(comparefn) {
            if (comparefn !== undefined && typeof comparefn !== "function") {
                throw new TypeErrorCtor("The comparison function must be either a function or undefined");
            }
            const len = validateTypedArray(this);
            const items = new ArrayCtor(len);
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
            mergeSort(items, cmp);
            for (let i = 0; i < len; i++) this[i] = items[i];
            return this;
        }, 1);
        function taDefaultCtor(exemplar) {
            const tag = exemplar[Symbol.toStringTag];
            return (tag && taCtorByTag[tag]) ? taCtorByTag[tag] : Uint8Array;
        }
        def(taProto, "toSorted", function toSorted(comparefn) {
            if (comparefn !== undefined && typeof comparefn !== "function") {
                throw new TypeErrorCtor("The comparison function must be either a function or undefined");
            }
            const len = validateTypedArray(this);
            const C = taDefaultCtor(this);
            const copy = new C(len);
            for (let i = 0; i < len; i++) copy[i] = this[i];
            return copy.sort(comparefn);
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
            const isBI = (typeof BigInt64Array === "function" && this instanceof BigInt64Array)
                || (typeof BigUint64Array === "function" && this instanceof BigUint64Array);
            const val = isBI ? BigInt(value) : +value;
            const curLen = validateTypedArray(this);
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
            for (; k < len; k++) if (this[k] === searchElement) return k;
            return -1;
        }, 1);
        def(taProto, "lastIndexOf", function lastIndexOf(searchElement, fromIndex) {
            const len = validateTypedArray(this);
            if (len === 0) return -1;
            const n = arguments.length >= 2 ? toIntOrInf(fromIndex) : len - 1;
            let k = n >= 0 ? (n < len - 1 ? n : len - 1) : len + n;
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
            const sep = separator === undefined ? "," : "" + separator;
            let out = "";
            for (let i = 0; i < len; i++) {
                if (i > 0) out += sep;
                const el = this[i];
                if (el !== undefined) out += "" + el;
            }
            return out;
        }, 1);
        def(taProto, "reverse", function reverse() {
            const len = validateTypedArray(this);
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
            const len = validateTypedArray(this);
            const isBI = (typeof BigInt64Array === "function" && this instanceof BigInt64Array)
                || (typeof BigUint64Array === "function" && this instanceof BigUint64Array);
            const val = isBI ? BigInt(value) : +value;
            let k = start === undefined ? 0 : toIntOrInf(start);
            k = k < 0 ? Math.max(len + k, 0) : Math.min(k, len);
            let fin = end === undefined ? len : toIntOrInf(end);
            fin = fin < 0 ? Math.max(len + fin, 0) : Math.min(fin, len);
            const curLen = validateTypedArray(this);
            if (fin > curLen) fin = curLen;
            for (; k < fin; k++) this[k] = val;
            return this;
        }, 1);
        def(taProto, "copyWithin", function copyWithin(target, start, end) {
            const len = validateTypedArray(this);
            let to = toIntOrInf(target);
            to = to < 0 ? Math.max(len + to, 0) : Math.min(to, len);
            let from = toIntOrInf(start);
            from = from < 0 ? Math.max(len + from, 0) : Math.min(from, len);
            let fin = end === undefined ? len : toIntOrInf(end);
            fin = fin < 0 ? Math.max(len + fin, 0) : Math.min(fin, len);
            let count = Math.min(fin - from, len - to);
            if (count > 0) {
                const curLen = validateTypedArray(this);
                if (from + count > curLen) count = curLen - from;
                if (to + count > curLen) count = curLen - to;
                if (count > 0) {
                    const tmp = new ArrayCtor(count);
                    for (let i = 0; i < count; i++) tmp[i] = this[from + i];
                    for (let i = 0; i < count; i++) this[to + i] = tmp[i];
                }
            }
            return this;
        }, 2);
        def(taProto, "subarray", function subarray(begin, end) {
            const srcLen = validateTypedArray(this);
            const buffer = this.buffer;
            const srcByteOffset = this.byteOffset;
            const bpe = this.BYTES_PER_ELEMENT;
            let k = begin === undefined ? 0 : toIntOrInf(begin);
            k = k < 0 ? Math.max(srcLen + k, 0) : Math.min(k, srcLen);
            const beginByteOffset = srcByteOffset + k * bpe;
            if (end === undefined) {
                return taSpeciesCreateArgs(this, [buffer, beginByteOffset]);
            }
            let fin = toIntOrInf(end);
            fin = fin < 0 ? Math.max(srcLen + fin, 0) : Math.min(fin, srcLen);
            const newLen = Math.max(fin - k, 0);
            return taSpeciesCreateArgs(this, [buffer, beginByteOffset, newLen]);
        }, 2);
        def(taProto, "slice", function slice(start, end) {
            const len = validateTypedArray(this);
            let k = start === undefined ? 0 : toIntOrInf(start);
            k = k < 0 ? Math.max(len + k, 0) : Math.min(k, len);
            let fin = end === undefined ? len : toIntOrInf(end);
            fin = fin < 0 ? Math.max(len + fin, 0) : Math.min(fin, len);
            const count = Math.max(fin - k, 0);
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
            validateTypedArray(this);
            const targetOffset = offset === undefined ? 0 : toIntOrInf(offset);
            if (targetOffset < 0) throw new RangeErrorCtor("offset is out of bounds");
            const targetLen = validateTypedArray(this);
            const isBI = (typeof BigInt64Array === "function" && this instanceof BigInt64Array)
                || (typeof BigUint64Array === "function" && this instanceof BigUint64Array);
            if (source !== null && typeof source === "object" && ArrayBuffer.isView(source) && !(source instanceof DataView)) {
                const srcLen = validateTypedArray(source);
                if (srcLen + targetOffset > targetLen) throw new RangeErrorCtor("Source is too large");
                const tmp = new ArrayCtor(srcLen);
                for (let i = 0; i < srcLen; i++) tmp[i] = source[i];
                for (let i = 0; i < srcLen; i++) this[targetOffset + i] = isBI ? BigInt(tmp[i]) : +tmp[i];
            } else {
                if (source === null || source === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
                const src = Object(source);
                const srcLen = toLength(src.length);
                if (srcLen + targetOffset > targetLen) throw new RangeErrorCtor("Source is too large");
                for (let i = 0; i < srcLen; i++) {
                    const v = isBI ? BigInt(src[i]) : +src[i];
                    const curLen = validateTypedArray(this);
                    if (targetOffset + i < curLen) this[targetOffset + i] = v;
                }
            }
        }, 1);
        def(taProto, "toLocaleString", function toLocaleString(locales, options) {
            const len = validateTypedArray(this);
            let out = "";
            for (let i = 0; i < len; i++) {
                if (i > 0) out += ",";
                const el = this[i];
                if (el !== undefined && el !== null) {
                    out += "" + el.toLocaleString(locales, options);
                }
            }
            return out;
        }, 0);
        const arrKeysFn = arrProto.keys;
        const arrValuesFn = arrProto.values;
        const arrEntriesFn = arrProto.entries;
        def(taProto, "keys", function keys() {
            validateTypedArray(this);
            return fnCall.call(arrKeysFn, this);
        }, 0);
        def(taProto, "values", function values() {
            validateTypedArray(this);
            return fnCall.call(arrValuesFn, this);
        }, 0);
        def(taProto, "entries", function entries() {
            validateTypedArray(this);
            return fnCall.call(arrEntriesFn, this);
        }, 0);
        defineProperty(taProto, symIterator, { value: taProto.values, writable: true, enumerable: false, configurable: true });
        defineProperty(taProto, "toString", { value: arrProto.toString, writable: true, enumerable: false, configurable: true });
        const taCtor = taProto.constructor;
        if (taCtor && taCtor !== Object) {
            def(taCtor, "of", function of() {
                const len = arguments.length;
                const out = new this(len);
                for (let i = 0; i < len; i++) out[i] = arguments[i];
                return out;
            }, 0);
            def(taCtor, "from", function from(source, mapfn, thisArg) {
                if (typeof this !== "function") throw new TypeErrorCtor("TypedArray.from requires a constructor");
                if (mapfn !== undefined && typeof mapfn !== "function") throw new TypeErrorCtor("mapfn must be a function");
                if (source === null || source === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
                const items = [];
                const usingIterator = source[symIterator];
                if (usingIterator !== undefined && usingIterator !== null) {
                    if (typeof usingIterator !== "function") throw new TypeErrorCtor("Symbol.iterator is not a function");
                    const it = fnCall.call(usingIterator, source);
                    while (true) {
                        const step = it.next();
                        if (step.done) break;
                        items.push(step.value);
                    }
                } else {
                    const obj = Object(source);
                    const len = toLength(obj.length);
                    for (let i = 0; i < len; i++) items.push(obj[i]);
                }
                const out = new this(items.length);
                const outLen = validateTypedArray(out);
                if (outLen < items.length) {
                    throw new TypeErrorCtor("Derived TypedArray constructor created too small array");
                }
                for (let i = 0; i < items.length; i++) {
                    out[i] = mapfn !== undefined ? fnCall.call(mapfn, thisArg, items[i], i) : items[i];
                }
                return out;
            }, 1);

            // Wrap all 11 concrete TypedArray constructors so `new TA(arrayLike)` & `new TA(iterable)` work!
            const taNames = [
                "Int8Array", "Uint8Array", "Uint8ClampedArray",
                "Int16Array", "Uint16Array", "Int32Array", "Uint32Array",
                "Float32Array", "Float64Array", "BigInt64Array", "BigUint64Array",
            ];
            for (let t = 0; t < taNames.length; t++) {
                const taName = taNames[t];
                const NativeTA = globalThis[taName];
                if (typeof NativeTA !== "function") continue;
                const concreteProto = NativeTA.prototype;
                const bpe = NativeTA.BYTES_PER_ELEMENT;
                const isBI = taName === "BigInt64Array" || taName === "BigUint64Array";
                const WrappedTA = function (arg0, arg1, arg2) {
                    if (!new.target) throw new TypeErrorCtor("Constructor " + taName + " requires 'new'");
                    let inst;
                    if (arguments.length === 0 || arg0 === null || typeof arg0 !== "object") {
                        const len = toIndex(arg0);
                        inst = new NativeTA(len);
                    } else if (arg0 instanceof ArrayBuffer || arg0 instanceof SharedArrayBuffer) {
                        const bo = arg1 === undefined ? 0 : toIndex(arg1);
                        if (bo % bpe !== 0) throw new RangeErrorCtor("byteOffset must be a multiple of BYTES_PER_ELEMENT");
                        if (arg2 === undefined) {
                            inst = new NativeTA(arg0, bo);
                        } else {
                            const len = toIndex(arg2);
                            inst = new NativeTA(arg0, bo, len);
                        }
                    } else if (ArrayBuffer.isView(arg0) && !(arg0 instanceof DataView)) {
                        inst = new NativeTA(arg0);
                    } else {
                        const usingIter = arg0[symIterator];
                        if (usingIter !== undefined && usingIter !== null) {
                            if (typeof usingIter !== "function") throw new TypeErrorCtor("Symbol.iterator is not a function");
                            const items = [];
                            const it = fnCall.call(usingIter, arg0);
                            while (true) {
                                const step = it.next();
                                if (step.done) break;
                                items.push(step.value);
                            }
                            inst = new NativeTA(items.length);
                            for (let i = 0; i < items.length; i++) inst[i] = isBI ? BigInt(items[i]) : +items[i];
                        } else {
                            const len = toLength(arg0.length);
                            inst = new NativeTA(len);
                            for (let i = 0; i < len; i++) inst[i] = isBI ? BigInt(arg0[i]) : +arg0[i];
                        }
                    }
                    if (new.target !== WrappedTA && new.target.prototype && typeof new.target.prototype === "object") {
                        Object.setPrototypeOf(inst, new.target.prototype);
                    }
                    return inst;
                };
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
    const vmModInfo = __vm__.modInfo;
    const vmModSetStatus = __vm__.modSetStatus;
    const vmExecModBody = __vm__.execModBody;
    const modEvalPromises = Object.create(null);
    const modCycleRoots = Object.create(null);

    function evaluateVmModuleGraph(rootId) {
        const stack = [];
        let nextIndex = 0;
        const low = Object.create(null);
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
            stack.push(mid);
            const deps = info[2];
            const waiting = [];
            for (let i = 0; i < deps.length; i++) {
                const depId = deps[i];
                const job = visit(depId);
                if (depId in low && low[depId] < low[mid]) low[mid] = low[depId];
                if (job !== undefined && waiting.indexOf(job) === -1) waiting.push(job);
            }
            const job = waiting.length > 0
                ? PromiseCtor.all(waiting).then(function () { return vmExecModBody(mid); })
                : vmExecModBody(mid);
            if (job !== undefined && job !== null && typeof job.then === "function") {
                modEvalPromises[mid] = job.then(function () {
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
                    member = stack.pop();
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
                        const keys = Object.keys(attrs);
                        for (let i = 0; i < keys.length; i++) {
                            const k = keys[i];
                            const v = attrs[k];
                            if (typeof v !== "string") {
                                reject(new TypeErrorCtor("Import attribute value must be a string"));
                                return;
                            }
                            if (k === "type") attrType = v;
                        }
                    }
                }
                if (kind === "source") {
                    reject(new SyntaxError("import.source is not supported for specifier: " + spec));
                    return;
                }
                if (typeof globalThis.__t262_import === "function") {
                    PromiseCtor.resolve().then(function () {
                        const res = globalThis.__t262_import(spec, kind, attrType);
                        if (res !== null && typeof res === "object" && typeof res.__vmModId === "number") {
                            const mid = res.__vmModId;
                            const evalJob = evaluateVmModuleGraph(mid);
                            const info = vmModInfo(mid);
                            const ns = kind === "defer" && info && info[4] !== undefined ? info[4] : (info ? info[3] : undefined);
                            if (evalJob !== undefined && evalJob !== null && typeof evalJob.then === "function") {
                                return evalJob.then(function () { return ns; });
                            }
                            return ns;
                        }
                        return res;
                    }).then(resolve, reject);
                    return;
                }
                const ns = Object.create(null);
                defineProperty(ns, Symbol.toStringTag, { value: "Module", writable: false, enumerable: false, configurable: false });
                resolve(ns);
            });
        };
    }
    __vm__.defineRootHook("[import]", makeDynamicImport("eval"));
    __vm__.defineRootHook("[import.source]", makeDynamicImport("source"));
    __vm__.defineRootHook("[import.defer]", makeDynamicImport("defer"));
    __vm__.defineRootHook("[makeDeferredNs]", function makeDeferredNs(ns, trigger) {
        const target = Object.create(null);
        const keys = Object.getOwnPropertyNames(ns);
        for (let i = 0; i < keys.length; i++) {
            defineProperty(target, keys[i], { value: undefined, writable: true, enumerable: true, configurable: false });
        }
        defineProperty(target, Symbol.toStringTag, { value: "Deferred Module", writable: false, enumerable: false, configurable: false });
        Object.preventExtensions(target);
        function isSymLike(k) {
            return typeof k === "symbol" || k === "then";
        }
        return new Proxy(target, {
            ownKeys() {
                trigger();
                return Reflect.ownKeys(target);
            },
            has(t, k) {
                if (!isSymLike(k)) trigger();
                return Reflect.has(t, k);
            },
            deleteProperty(t, k) {
                if (!isSymLike(k)) trigger();
                return Reflect.deleteProperty(t, k);
            },
            get(t, k, r) {
                if (isSymLike(k)) return Reflect.get(t, k, r);
                trigger();
                return Reflect.get(ns, k, ns);
            },
            getOwnPropertyDescriptor(t, k) {
                if (isSymLike(k)) return Reflect.getOwnPropertyDescriptor(t, k);
                trigger();
                return Reflect.getOwnPropertyDescriptor(ns, k);
            },
            defineProperty(t, k, desc) {
                if (isSymLike(k)) return Reflect.defineProperty(t, k, desc);
                trigger();
                const cur = Reflect.getOwnPropertyDescriptor(ns, k);
                if (!cur) return false;
                if (desc.configurable) return false;
                if (desc.enumerable === false) return false;
                if (desc.writable === false) return false;
                if ("get" in desc || "set" in desc) return false;
                if ("value" in desc && !Object.is(cur.value, desc.value)) return false;
                return true;
            },
            set() {
                return false;
            },
        });
    });
    __vm__.defineRootHook("[copyDataProps]", function copyDataProperties(target, source) {
        if (source === null || source === undefined) return target;
        const from = Object(source);
        const keys = Reflect.ownKeys(from);
        for (let i = 0; i < keys.length; i++) {
            const key = keys[i];
            const desc = Object.getOwnPropertyDescriptor(from, key);
            if (desc !== undefined && desc.enumerable) {
                const val = from[key];
                defineProperty(target, key, { value: val, writable: true, enumerable: true, configurable: true });
            }
        }
        return target;
    });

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
        for (let i = 1; i < arguments.length; i++) args.push(arguments[i]);
        try {
            const val = callbackfn.apply(undefined, args);
            cap.resolve(val);
        } catch (e) {
            cap.reject(e);
        }
        return cap.promise;
    });

    def(PromiseCtor, "resolve", function resolve(x) {
        if (this == null || (typeof this !== "object" && typeof this !== "function")) {
            throw new TypeErrorCtor("Promise.resolve requires an object receiver");
        }
        if (x instanceof PromiseCtor && x.constructor === this) {
            return x;
        }
        const cap = newPromiseCapability(this);
        cap.resolve(x);
        return cap.promise;
    });

    def(PromiseCtor, "reject", function reject(r) {
        if (this == null || (typeof this !== "object" && typeof this !== "function")) {
            throw new TypeErrorCtor("Promise.reject requires an object receiver");
        }
        const cap = newPromiseCapability(this);
        cap.reject(r);
        return cap.promise;
    });

    def(PromiseCtor.prototype, "catch", function catchFn(onRejected) {
        return this.then(undefined, onRejected);
    });

    def(PromiseCtor.prototype, "finally", function finallyFn(onFinally) {
        const promise = this;
        if (promise == null || (typeof promise !== "object" && typeof promise !== "function")) {
            throw new TypeErrorCtor("Promise.prototype.finally requires an object receiver");
        }
        const C = (promise.constructor !== undefined && promise.constructor[Symbol.species] !== undefined && promise.constructor[Symbol.species] !== null)
            ? promise.constructor[Symbol.species]
            : (typeof promise.constructor === "function" ? promise.constructor : PromiseCtor);
        if (typeof onFinally !== "function") {
            return promise.then(onFinally, onFinally);
        }
        const thenFinally = (value) => {
            const valThunk = () => value;
            __vm__.setMeta(valThunk, "", 0, false);
            return PromiseCtor.resolve.call(C, onFinally()).then(valThunk);
        };
        const catchFinally = (reason) => {
            const thrower = () => { throw reason; };
            __vm__.setMeta(thrower, "", 0, false);
            return PromiseCtor.resolve.call(C, onFinally()).then(thrower);
        };
        __vm__.setMeta(thenFinally, "", 1, false);
        __vm__.setMeta(catchFinally, "", 1, false);
        return promise.then(thenFinally, catchFinally);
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
            for (const nextValue of iterable) {
                const curIdx = index++;
                defineProperty(values, curIdx, { value: undefined, writable: true, enumerable: true, configurable: true });
                remaining++;
                const nextPromise = fnCall.call(promiseResolve, C, nextValue);
                let alreadyCalled = false;
                const onFulfilled = (x) => {
                    if (alreadyCalled) return;
                    alreadyCalled = true;
                    defineProperty(values, curIdx, { value: x, writable: true, enumerable: true, configurable: true });
                    remaining--;
                    if (remaining === 0) cap.resolve(values);
                };
                __vm__.setMeta(onFulfilled, "", 1, false);
                nextPromise.then(onFulfilled, cap.reject);
            }
            remaining--;
            if (remaining === 0) cap.resolve(values);
        } catch (e) {
            cap.reject(e);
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
            for (const nextValue of iterable) {
                const nextPromise = fnCall.call(promiseResolve, C, nextValue);
                nextPromise.then(cap.resolve, cap.reject);
            }
        } catch (e) {
            cap.reject(e);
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
            for (const nextValue of iterable) {
                const curIdx = index++;
                defineProperty(values, curIdx, { value: undefined, writable: true, enumerable: true, configurable: true });
                remaining++;
                const nextPromise = fnCall.call(promiseResolve, C, nextValue);
                let alreadyCalled = false;
                const onFulfilled = (x) => {
                    if (alreadyCalled) return;
                    alreadyCalled = true;
                    defineProperty(values, curIdx, { value: { status: "fulfilled", value: x }, writable: true, enumerable: true, configurable: true });
                    remaining--;
                    if (remaining === 0) cap.resolve(values);
                };
                const onRejected = (r) => {
                    if (alreadyCalled) return;
                    alreadyCalled = true;
                    defineProperty(values, curIdx, { value: { status: "rejected", reason: r }, writable: true, enumerable: true, configurable: true });
                    remaining--;
                    if (remaining === 0) cap.resolve(values);
                };
                __vm__.setMeta(onFulfilled, "", 1, false);
                __vm__.setMeta(onRejected, "", 1, false);
                nextPromise.then(onFulfilled, onRejected);
            }
            remaining--;
            if (remaining === 0) cap.resolve(values);
        } catch (e) {
            cap.reject(e);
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
            for (const nextValue of iterable) {
                const curIdx = index++;
                defineProperty(errors, curIdx, { value: undefined, writable: true, enumerable: true, configurable: true });
                remaining++;
                const nextPromise = fnCall.call(promiseResolve, C, nextValue);
                let alreadyCalled = false;
                const onRejected = (r) => {
                    if (alreadyCalled) return;
                    alreadyCalled = true;
                    defineProperty(errors, curIdx, { value: r, writable: true, enumerable: true, configurable: true });
                    remaining--;
                    if (remaining === 0) cap.reject(new AggregateError(errors, "All promises were rejected"));
                };
                __vm__.setMeta(onRejected, "", 1, false);
                nextPromise.then(cap.resolve, onRejected);
            }
            remaining--;
            if (remaining === 0) cap.reject(new AggregateError(errors, "All promises were rejected"));
        } catch (e) {
            cap.reject(e);
        }
        return cap.promise;
    });

    // --- JSON.rawJSON / JSON.isRawJSON / JSON.parse(reviver) / JSON.stringify(replacer, space) ---
    const rawJsonSet = new WeakMap();
    const nativeJsonParse = JSON.parse;
    const nativeJsonStringify = JSON.stringify;

    def(JSON, "rawJSON", function rawJSON(text) {
        const jsonString = String(text);
        if (jsonString.length === 0) throw new SyntaxError("JSON.rawJSON cannot be empty");
        const first = jsonString.charCodeAt(0);
        const last = jsonString.charCodeAt(jsonString.length - 1);
        if (first === 0x20 || first === 0x09 || first === 0x0A || first === 0x0D ||
            last === 0x20 || last === 0x09 || last === 0x0A || last === 0x0D ||
            first === 0x7B || first === 0x5B) {
            throw new SyntaxError("Invalid rawJSON value");
        }
        nativeJsonParse(jsonString);
        const obj = Object.create(null);
        defineProperty(obj, "rawJSON", { value: jsonString, writable: false, enumerable: true, configurable: false });
        Object.freeze(obj);
        rawJsonSet.set(obj, true);
        return obj;
    });

    def(JSON, "isRawJSON", function isRawJSON(O) {
        return O !== null && typeof O === "object" && rawJsonSet.has(O);
    });

    def(JSON, "parse", function parse(text, reviver) {
        const jsonStr = String(text);
        const root = nativeJsonParse(jsonStr);
        if (typeof reviver !== "function") return root;
        function walk(holder, name) {
            const val = holder[name];
            const context = {};
            if (val !== null && typeof val === "object") {
                if (ArrayCtor.isArray(val)) {
                    const len = val.length;
                    for (let i = 0; i < len; i++) {
                        const key = String(i);
                        const newEl = walk(val, key);
                        if (newEl === undefined) Reflect.deleteProperty(val, key);
                        else Reflect.defineProperty(val, key, { value: newEl, writable: true, enumerable: true, configurable: true });
                    }
                } else {
                    const keys = Object.keys(val);
                    for (let i = 0; i < keys.length; i++) {
                        const key = keys[i];
                        const newEl = walk(val, key);
                        if (newEl === undefined) Reflect.deleteProperty(val, key);
                        else Reflect.defineProperty(val, key, { value: newEl, writable: true, enumerable: true, configurable: true });
                    }
                }
            } else {
                context.source = nativeJsonStringify(val);
            }
            return fnCall.call(reviver, holder, name, val, context);
        }
        const wrapper = { "": root };
        return walk(wrapper, "");
    }, 2);

    def(JSON, "stringify", function stringify(value, replacer, space) {
        if (replacer === undefined && space === undefined && !(value !== null && typeof value === "object" && rawJsonSet.has(value))) {
            // Fast path when no replacer/space and no toJSON/rawJSON on top-level
            if (value === null || typeof value !== "object") {
                if (typeof value === "bigint") throw new TypeErrorCtor("Do not know how to serialize a BigInt");
                return nativeJsonStringify(value);
            }
        }
        const replacerFn = typeof replacer === "function" ? replacer : null;
        let propList = null;
        if (ArrayCtor.isArray(replacer)) {
            propList = [];
            for (let i = 0; i < replacer.length; i++) {
                const item = replacer[i];
                let s = null;
                if (typeof item === "string") s = item;
                else if (typeof item === "number") s = String(item);
                else if (item instanceof String || item instanceof Number) s = String(item);
                if (s !== null && propList.indexOf(s) === -1) propList.push(s);
            }
        }
        let gap = "";
        if (typeof space === "number" || space instanceof Number) {
            const n = Math.min(10, Math.max(0, Math.floor(Number(space))));
            for (let i = 0; i < n; i++) gap += " ";
        } else if (typeof space === "string" || space instanceof String) {
            gap = String(space).slice(0, 10);
        }
        const stack = [];
        function ser(holder, key, indent) {
            let val = holder[key];
            if (val !== null && (typeof val === "object" || typeof val === "bigint")) {
                const toJSON = val.toJSON;
                if (typeof toJSON === "function") val = fnCall.call(toJSON, val, key);
            }
            if (replacerFn !== null) val = fnCall.call(replacerFn, holder, key, val);
            if (val !== null && typeof val === "object") {
                if (rawJsonSet.has(val)) return val.rawJSON;
                if (val instanceof Number) val = Number(val);
                else if (val instanceof String) val = String(val);
                else if (val instanceof Boolean) val = val.valueOf();
            }
            if (val === null) return "null";
            if (val === true) return "true";
            if (val === false) return "false";
            if (typeof val === "string") return nativeJsonStringify(val);
            if (typeof val === "number") return isFinite(val) ? String(val) : "null";
            if (typeof val === "bigint") throw new TypeErrorCtor("Do not know how to serialize a BigInt");
            if (typeof val !== "object") return undefined;
            for (let i = 0; i < stack.length; i++) {
                if (stack[i] === val) throw new TypeErrorCtor("Converting circular structure to JSON");
            }
            stack.push(val);
            const stepback = indent;
            const nextIndent = indent + gap;
            let out;
            if (ArrayCtor.isArray(val)) {
                const parts = [];
                for (let i = 0; i < val.length; i++) {
                    const p = ser(val, String(i), nextIndent);
                    parts.push(p === undefined ? "null" : p);
                }
                if (parts.length === 0) out = "[]";
                else if (gap === "") out = "[" + parts.join(",") + "]";
                else out = "[\n" + nextIndent + parts.join(",\n" + nextIndent) + "\n" + stepback + "]";
            } else {
                const keys = propList !== null ? propList : Object.keys(val);
                const parts = [];
                for (let i = 0; i < keys.length; i++) {
                    const k = keys[i];
                    const p = ser(val, k, nextIndent);
                    if (p !== undefined) {
                        parts.push(nativeJsonStringify(k) + (gap === "" ? ":" : ": ") + p);
                    }
                }
                if (parts.length === 0) out = "{}";
                else if (gap === "") out = "{" + parts.join(",") + "}";
                else out = "{\n" + nextIndent + parts.join(",\n" + nextIndent) + "\n" + stepback + "}";
            }
            stack.pop();
            return out;
        }
        return ser({ "": value }, "", "");
    });

    // --- RegExp.escape (ES2025) & RegExp.prototype[@@match / @@search] ---
    def(RegExp, "escape", function escape(S) {
        if (typeof S !== "string") throw new TypeErrorCtor("RegExp.escape requires a string argument");
        const syntax = "^$\\.*+?()[]{}|/";
        let out = "";
        for (let i = 0; i < S.length; i++) {
            const ch = S[i];
            if (syntax.indexOf(ch) !== -1) out += "\\" + ch;
            else out += ch;
        }
        return out;
    });

    if (typeof Symbol.match !== "undefined") {
        def(RegExp.prototype, Symbol.match, function matchSym(string) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("RegExp.prototype[@@match] requires an object");
            const S = String(string);
            if (!this.global) return this.exec(S);
            this.lastIndex = 0;
            const res = [];
            while (true) {
                const m = this.exec(S);
                if (m === null) return res.length === 0 ? null : res;
                const matchStr = String(m[0]);
                res.push(matchStr);
                if (matchStr === "") this.lastIndex++;
            }
        });
    }

    if (typeof Symbol.search !== "undefined") {
        def(RegExp.prototype, Symbol.search, function searchSym(string) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("RegExp.prototype[@@search] requires an object");
            const S = String(string);
            const prev = this.lastIndex;
            this.lastIndex = 0;
            const m = this.exec(S);
            this.lastIndex = prev;
            return m === null ? -1 : m.index;
        });
    }

    // --- Object.create(proto, props), Object.defineProperties, Object.assign, legacy __defineGetter__/__defineSetter__/__lookupGetter__/__lookupSetter__ ---
    const nativeObjectCreate = Object.create;
    const nativeGetOwnPropDesc = Object.getOwnPropertyDescriptor;
    const nativeGetOwnPropNames = Object.getOwnPropertyNames;
    const nativeGetOwnPropSyms = Object.getOwnPropertySymbols;

    def(Object, "defineProperties", function defineProperties(O, Properties) {
        if (O === null || (typeof O !== "object" && typeof O !== "function")) {
            throw new TypeErrorCtor("Object.defineProperties called on non-object");
        }
        if (Properties === null || Properties === undefined) {
            throw new TypeErrorCtor("Cannot convert undefined or null to object");
        }
        const props = Object(Properties);
        const names = nativeGetOwnPropNames(props);
        const syms = nativeGetOwnPropSyms(props);
        const descriptors = [];
        for (let i = 0; i < names.length; i++) {
            const k = names[i];
            const d = nativeGetOwnPropDesc(props, k);
            if (d !== undefined && d.enumerable) {
                descriptors.push([k, props[k]]);
            }
        }
        for (let i = 0; i < syms.length; i++) {
            const k = syms[i];
            const d = nativeGetOwnPropDesc(props, k);
            if (d !== undefined && d.enumerable) {
                descriptors.push([k, props[k]]);
            }
        }
        for (let i = 0; i < descriptors.length; i++) {
            defineProperty(O, descriptors[i][0], descriptors[i][1]);
        }
        return O;
    });

    def(Object, "create", function create(O, Properties) {
        if (O !== null && typeof O !== "object" && typeof O !== "function") {
            throw new TypeErrorCtor("Object prototype may only be an Object or null");
        }
        const obj = nativeObjectCreate(O);
        if (Properties !== undefined) {
            return Object.defineProperties(obj, Properties);
        }
        return obj;
    });

    def(Object, "assign", function assign(target, source) {
        if (target === null || target === undefined) {
            throw new TypeErrorCtor("Cannot convert undefined or null to object");
        }
        const to = Object(target);
        for (let i = 1; i < arguments.length; i++) {
            const nextSource = arguments[i];
            if (nextSource === null || nextSource === undefined) continue;
            const from = Object(nextSource);
            const keys = Reflect.ownKeys(from);
            for (let j = 0; j < keys.length; j++) {
                const k = keys[j];
                const d = Object.getOwnPropertyDescriptor(from, k);
                if (d !== undefined && d.enumerable) {
                    to[k] = from[k];
                }
            }
        }
        return to;
    }, 2);

    def(Object.prototype, "__defineGetter__", function __defineGetter__(P, getter) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        if (typeof getter !== "function") throw new TypeErrorCtor("Getter must be a function");
        defineProperty(Object(this), P, { get: getter, enumerable: true, configurable: true });
    });

    def(Object.prototype, "__defineSetter__", function __defineSetter__(P, setter) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        if (typeof setter !== "function") throw new TypeErrorCtor("Setter must be a function");
        defineProperty(Object(this), P, { set: setter, enumerable: true, configurable: true });
    });

    def(Object.prototype, "__lookupGetter__", function __lookupGetter__(P) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        let cur = Object(this);
        while (cur !== null) {
            const d = nativeGetOwnPropDesc(cur, P);
            if (d !== undefined) return d.get;
            cur = Object.getPrototypeOf(cur);
        }
        return undefined;
    });

    def(Object.prototype, "__lookupSetter__", function __lookupSetter__(P) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        let cur = Object(this);
        while (cur !== null) {
            const d = nativeGetOwnPropDesc(cur, P);
            if (d !== undefined) return d.set;
            cur = Object.getPrototypeOf(cur);
        }
        return undefined;
    });

    // --- Atomics.waitAsync ---
    if (typeof Atomics !== "undefined") {
        def(Atomics, "waitAsync", function waitAsync(typedArray, index, value, timeout) {
            if (!(typedArray instanceof Int32Array) && !(typedArray instanceof BigInt64Array)) {
                throw new TypeErrorCtor("Atomics.waitAsync requires Int32Array or BigInt64Array");
            }
            const idx = Number(index);
            if (!(idx >= 0 && idx < typedArray.length) || idx !== Math.trunc(idx)) {
                throw new RangeErrorCtor("Index out of range");
            }
            if (typedArray[idx] !== value) {
                return { async: false, value: "not-equal" };
            }
            if (timeout !== undefined && Number(timeout) <= 0) {
                return { async: false, value: "timed-out" };
            }
            return { async: true, value: PromiseCtor.resolve("timed-out") };
        });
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

    // --- String.prototype.isWellFormed & toWellFormed ---
    def(strProto, "isWellFormed", function isWellFormed() {
        if (this === null || this === undefined) throw new TypeErrorCtor("String.prototype.isWellFormed called on null or undefined");
        const s = "" + this;
        const len = s.length;
        for (let i = 0; i < len; i++) {
            const c = s.charCodeAt(i);
            if (c >= 0xD800 && c <= 0xDBFF) {
                if (i + 1 >= len) return false;
                const c2 = s.charCodeAt(i + 1);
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
        const s = "" + this;
        const len = s.length;
        let out = "";
        for (let i = 0; i < len; i++) {
            const c = s.charCodeAt(i);
            if (c >= 0xD800 && c <= 0xDBFF) {
                if (i + 1 < len) {
                    const c2 = s.charCodeAt(i + 1);
                    if (c2 >= 0xDC00 && c2 <= 0xDFFF) {
                        out += s.charAt(i) + s.charAt(i + 1);
                        i++;
                        continue;
                    }
                }
                out += "\uFFFD";
            } else if (c >= 0xDC00 && c <= 0xDFFF) {
                out += "\uFFFD";
            } else {
                out += s.charAt(i);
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

    function requireSet(o) {
        if (!(o instanceof SetCtor)) throw new TypeErrorCtor("Method Set.prototype called on incompatible receiver");
        return o;
    }

    def(setProto, "union", function union(other) {
        const O = requireSet(this);
        const rec = getSetRecord(other);
        const it = fnCall.call(rec.keys, rec.set);
        const out = new SetCtor();
        for (const v of O) out.add(v);
        while (true) {
            const step = it.next();
            if (step.done) break;
            out.add(step.value);
        }
        return out;
    }, 1);

    def(setProto, "intersection", function intersection(other) {
        const O = requireSet(this);
        const rec = getSetRecord(other);
        const out = new SetCtor();
        if (O.size <= rec.size) {
            for (const v of O) {
                if (fnCall.call(rec.has, rec.set, v)) out.add(v);
            }
        } else {
            const it = fnCall.call(rec.keys, rec.set);
            while (true) {
                const step = it.next();
                if (step.done) break;
                if (O.has(step.value)) out.add(step.value);
            }
        }
        return out;
    }, 1);

    def(setProto, "difference", function difference(other) {
        const O = requireSet(this);
        const rec = getSetRecord(other);
        const out = new SetCtor();
        for (const v of O) out.add(v);
        if (O.size <= rec.size) {
            for (const v of out) {
                if (fnCall.call(rec.has, rec.set, v)) out.delete(v);
            }
        } else {
            const it = fnCall.call(rec.keys, rec.set);
            while (true) {
                const step = it.next();
                if (step.done) break;
                out.delete(step.value);
            }
        }
        return out;
    }, 1);

    def(setProto, "symmetricDifference", function symmetricDifference(other) {
        const O = requireSet(this);
        const rec = getSetRecord(other);
        const it = fnCall.call(rec.keys, rec.set);
        const out = new SetCtor();
        for (const v of O) out.add(v);
        while (true) {
            const step = it.next();
            if (step.done) break;
            const e = step.value;
            if (O.has(e)) out.delete(e);
            else out.add(e);
        }
        return out;
    }, 1);

    def(setProto, "isSubsetOf", function isSubsetOf(other) {
        const O = requireSet(this);
        const rec = getSetRecord(other);
        if (O.size > rec.size) return false;
        for (const v of O) {
            if (!fnCall.call(rec.has, rec.set, v)) return false;
        }
        return true;
    }, 1);

    def(setProto, "isSupersetOf", function isSupersetOf(other) {
        const O = requireSet(this);
        const rec = getSetRecord(other);
        if (O.size < rec.size) return false;
        const it = fnCall.call(rec.keys, rec.set);
        while (true) {
            const step = it.next();
            if (step.done) break;
            if (!O.has(step.value)) return false;
        }
        return true;
    }, 1);

    def(setProto, "isDisjointFrom", function isDisjointFrom(other) {
        const O = requireSet(this);
        const rec = getSetRecord(other);
        if (O.size <= rec.size) {
            for (const v of O) {
                if (fnCall.call(rec.has, rec.set, v)) return false;
            }
        } else {
            const it = fnCall.call(rec.keys, rec.set);
            while (true) {
                const step = it.next();
                if (step.done) break;
                if (O.has(step.value)) return false;
            }
        }
        return true;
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
        const O = Object(this);
        const len = toLength(O.length);
        const relTarget = toIntOrInf(target);
        let to = relTarget === -Infinity ? 0 : relTarget < 0 ? Math.max(len + relTarget, 0) : Math.min(relTarget, len);
        const relStart = toIntOrInf(start);
        let from = relStart === -Infinity ? 0 : relStart < 0 ? Math.max(len + relStart, 0) : Math.min(relStart, len);
        const relEnd = end === undefined ? len : toIntOrInf(end);
        const fin = relEnd === -Infinity ? 0 : relEnd < 0 ? Math.max(len + relEnd, 0) : Math.min(relEnd, len);
        let count = Math.min(fin - from, len - to);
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
        const O = Object(this);
        const len = toLength(O.length);
        const rel = toIntOrInf(index);
        const actual = rel >= 0 ? rel : len + rel;
        if (actual < 0 || actual >= len) throw new RangeErrorCtor("Invalid index");
        const A = new ArrayCtor(len);
        for (let k = 0; k < len; k++) {
            A[k] = k === actual ? value : O[k];
        }
        return A;
    }, 2);

    def(arrProto, "toReversed", function toReversed() {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
        const len = toLength(O.length);
        const A = new ArrayCtor(len);
        for (let k = 0; k < len; k++) A[k] = O[len - 1 - k];
        return A;
    }, 0);

    def(arrProto, "toSpliced", function toSpliced(start, skipCount) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
        const len = toLength(O.length);
        const relStart = toIntOrInf(start);
        const actualStart = relStart === -Infinity ? 0 : relStart < 0 ? Math.max(len + relStart, 0) : Math.min(relStart, len);
        const insertCount = arguments.length > 2 ? arguments.length - 2 : 0;
        let actualSkip;
        if (arguments.length === 0) actualSkip = 0;
        else if (arguments.length === 1) actualSkip = len - actualStart;
        else actualSkip = Math.min(Math.max(toIntOrInf(skipCount), 0), len - actualStart);
        const newLen = len + insertCount - actualSkip;
        if (newLen > 9007199254740991) throw new TypeErrorCtor("Invalid array length");
        const A = new ArrayCtor(newLen);
        let i = 0;
        for (; i < actualStart; i++) A[i] = O[i];
        for (let j = 0; j < insertCount; j++) A[i++] = arguments[2 + j];
        for (let r = actualStart + actualSkip; r < len; r++) A[i++] = O[r];
        return A;
    }, 2);

    def(arrProto, "at", function at(index) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
        const len = toLength(O.length);
        const rel = toIntOrInf(index);
        const k = rel >= 0 ? rel : len + rel;
        if (k < 0 || k >= len) return undefined;
        return O[k];
    }, 1);

    def(arrProto, "fill", function fill(value, start, end) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
        const len = toLength(O.length);
        const relStart = toIntOrInf(start);
        let k = relStart === -Infinity ? 0 : relStart < 0 ? Math.max(len + relStart, 0) : Math.min(relStart, len);
        const relEnd = end === undefined ? len : toIntOrInf(end);
        const fin = relEnd === -Infinity ? 0 : relEnd < 0 ? Math.max(len + relEnd, 0) : Math.min(relEnd, len);
        for (; k < fin; k++) O[k] = value;
        return O;
    }, 1);

    const nativeArrIndexOf = arrProto.indexOf;
    const arrIsArray = Array.isArray;
    def(arrProto, "indexOf", function indexOf(searchElement, fromIndex) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        if (arguments.length <= 1 && arrIsArray(this)) {
            const idx = fnCall.call(nativeArrIndexOf, this, searchElement);
            if (idx !== -2) return idx;
        }
        const O = Object(this);
        const len = toLength(O.length);
        if (len === 0) return -1;
        const n = arguments.length >= 2 ? toIntOrInf(fromIndex) : 0;
        if (n >= len) return -1;
        let k = n >= 0 ? n : len + n;
        if (k < 0) k = 0;
        for (; k < len; k++) {
            if (k in O && O[k] === searchElement) return k;
        }
        return -1;
    }, 1);

    def(arrProto, "lastIndexOf", function lastIndexOf(searchElement, fromIndex) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
        const len = toLength(O.length);
        if (len === 0) return -1;
        const n = arguments.length >= 2 ? toIntOrInf(fromIndex) : len - 1;
        let k = n >= 0 ? Math.min(n, len - 1) : len + n;
        for (; k >= 0; k--) {
            if (k in O && O[k] === searchElement) return k;
        }
        return -1;
    }, 1);

    def(arrProto, "includes", function includes(searchElement, fromIndex) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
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
        const O = Object(this);
        const len = toLength(O.length);
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let k = 0; k < len; k++) {
            k = vmNextPresentIndex(O, k, len);
            if (k >= len) break;
            if (k in O) fnCall.call(callbackfn, thisArg, O[k], k, O);
        }
    }, 1);

    function arraySpeciesCreate(O, len) {
        if (!ArrayCtor.isArray(O)) return new ArrayCtor(len);
        let C = O.constructor;
        if (C === undefined) return new ArrayCtor(len);
        if (C === null || (typeof C !== "object" && typeof C !== "function")) {
            throw new TypeErrorCtor("Invalid constructor");
        }
        C = C[symSpecies];
        if (C === undefined || C === null) return new ArrayCtor(len);
        if (typeof C !== "function") throw new TypeErrorCtor("Species is not a constructor");
        return new C(len);
    }

    def(arrProto, "map", function map(callbackfn) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
        const len = toLength(O.length);
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        const A = arraySpeciesCreate(O, len);
        for (let k = 0; k < len; k++) {
            k = vmNextPresentIndex(O, k, len);
            if (k >= len) break;
            if (k in O) {
                const v = fnCall.call(callbackfn, thisArg, O[k], k, O);
                defineProperty(A, k, { value: v, writable: true, enumerable: true, configurable: true });
            }
        }
        return A;
    }, 1);

    def(arrProto, "filter", function filter(callbackfn) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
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
                if (fnCall.call(callbackfn, thisArg, v, k, O)) {
                    defineProperty(A, to, { value: v, writable: true, enumerable: true, configurable: true });
                    to++;
                }
            }
        }
        return A;
    }, 1);

    def(arrProto, "every", function every(callbackfn) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
        const len = toLength(O.length);
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let k = 0; k < len; k++) {
            k = vmNextPresentIndex(O, k, len);
            if (k >= len) break;
            if (k in O && !fnCall.call(callbackfn, thisArg, O[k], k, O)) return false;
        }
        return true;
    }, 1);

    def(arrProto, "some", function some(callbackfn) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
        const len = toLength(O.length);
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("Callback is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let k = 0; k < len; k++) {
            k = vmNextPresentIndex(O, k, len);
            if (k >= len) break;
            if (k in O && fnCall.call(callbackfn, thisArg, O[k], k, O)) return true;
        }
        return false;
    }, 1);

    def(arrProto, "find", function find(predicate) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
        const len = toLength(O.length);
        if (typeof predicate !== "function") throw new TypeErrorCtor("Predicate is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let k = 0; k < len; k++) {
            const v = O[k];
            if (fnCall.call(predicate, thisArg, v, k, O)) return v;
        }
        return undefined;
    }, 1);

    def(arrProto, "findIndex", function findIndex(predicate) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
        const len = toLength(O.length);
        if (typeof predicate !== "function") throw new TypeErrorCtor("Predicate is not a function");
        const thisArg = arguments.length >= 2 ? arguments[1] : undefined;
        for (let k = 0; k < len; k++) {
            if (fnCall.call(predicate, thisArg, O[k], k, O)) return k;
        }
        return -1;
    }, 1);

    def(arrProto, "reduce", function reduce(callbackfn) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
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
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
        const len = toLength(O.length);
        const d = depth === undefined ? 1 : toIntOrInf(depth);
        const out = [];
        function flatten(src, srcLen, curDepth) {
            for (let i = 0; i < srcLen; i++) {
                if (i in src) {
                    const el = src[i];
                    if (curDepth > 0 && ArrayCtor.isArray(el)) {
                        flatten(el, toLength(el.length), curDepth - 1);
                    } else {
                        out.push(el);
                    }
                }
            }
        }
        flatten(O, len, d);
        return out;
    }, 0);

    def(arrProto, "slice", function slice(start, end) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
        const len = toLength(O.length);
        const relStart = toIntOrInf(start);
        let k = relStart === -Infinity ? 0 : relStart < 0 ? Math.max(len + relStart, 0) : Math.min(relStart, len);
        const relEnd = end === undefined ? len : toIntOrInf(end);
        const fin = relEnd === -Infinity ? 0 : relEnd < 0 ? Math.max(len + relEnd, 0) : Math.min(relEnd, len);
        const count = Math.max(fin - k, 0);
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
                defineProperty(A, n, { value: O[k], writable: true, enumerable: true, configurable: true });
            }
            k++;
            n++;
        }
        A.length = n;
        return A;
    }, 2);

    def(arrProto, "splice", function splice(start, deleteCount) {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
        const len = toLength(O.length);
        const relStart = toIntOrInf(start);
        const actualStart = relStart === -Infinity ? 0 : relStart < 0 ? Math.max(len + relStart, 0) : Math.min(relStart, len);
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
            actualDeleteCount = Math.min(Math.max(dc, 0), len - actualStart);
        }
        if (len + insertCount - actualDeleteCount > 9007199254740991) {
            throw new TypeErrorCtor("Invalid array length");
        }
        const A = arraySpeciesCreate(O, actualDeleteCount);
        for (let k = 0; k < actualDeleteCount; k++) {
            const from = actualStart + k;
            if (from in O) {
                defineProperty(A, k, { value: O[from], writable: true, enumerable: true, configurable: true });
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
        let A;
        if (typeof C === "function") {
            A = new C(len);
        } else {
            A = new ArrayCtor(len);
        }
        for (let k = 0; k < len; k++) {
            defineProperty(A, k, { value: arguments[k], writable: true, enumerable: true, configurable: true });
        }
        A.length = len;
        return A;
    }, 0);

    const symIsConcatSpreadable = Symbol.isConcatSpreadable;
    function isConcatSpreadable(O) {
        if (!isObjVal(O)) return false;
        const spreadable = O[symIsConcatSpreadable];
        if (spreadable !== undefined) return !!spreadable;
        return ArrayCtor.isArray(O);
    }

    def(arrProto, "concat", function concat() {
        if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
        const O = Object(this);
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
                        defineProperty(A, n, { value: E[k], writable: true, enumerable: true, configurable: true });
                    }
                    n++;
                    k++;
                }
            } else {
                if (n >= 9007199254740991) throw new TypeErrorCtor("Invalid array length");
                defineProperty(A, n, { value: E, writable: true, enumerable: true, configurable: true });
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
            const A = typeof C === "function" ? new C() : [];
            const it = fnCall.call(usingIterator, items);
            let k = 0;
            while (true) {
                const step = it.next();
                if (step.done) {
                    A.length = k;
                    return A;
                }
                const mapped = mapping ? fnCall.call(mapfn, thisArg, step.value, k) : step.value;
                defineProperty(A, k, { value: mapped, writable: true, enumerable: true, configurable: true });
                k++;
            }
        }
        const arrayLike = Object(items);
        const len = toLength(arrayLike.length);
        const A = typeof C === "function" ? new C(len) : new ArrayCtor(len);
        for (let k = 0; k < len; k++) {
            const kValue = arrayLike[k];
            const mapped = mapping ? fnCall.call(mapfn, thisArg, kValue, k) : kValue;
            defineProperty(A, k, { value: mapped, writable: true, enumerable: true, configurable: true });
        }
        A.length = len;
        return A;
    }, 1);

    // --- Map.prototype.{keys, values, entries} & Set.prototype.{keys, values, entries} ---
    def(mapProto, "keys", function* keys() {
        for (const pair of this) yield pair[0];
    }, 0);
    def(mapProto, "values", function* values() {
        for (const pair of this) yield pair[1];
    }, 0);
    if (typeof mapProto[symIterator] === "function") {
        defineProperty(mapProto, "entries", { value: mapProto[symIterator], writable: true, enumerable: false, configurable: true });
    }
    if (typeof setProto[symIterator] === "function") {
        defineProperty(setProto, "values", { value: setProto[symIterator], writable: true, enumerable: false, configurable: true });
        defineProperty(setProto, "keys", { value: setProto[symIterator], writable: true, enumerable: false, configurable: true });
    }
    def(setProto, "entries", function* entries() {
        for (const v of this) yield [v, v];
    }, 0);

    // --- RegExp.prototype[@@split] & [@@replace] + String.prototype.{split, replace, match, search} dispatch ---
    const symSplit = Symbol.split;
    const symReplace = Symbol.replace;
    const symMatch = Symbol.match;
    const symSearch = Symbol.search;
    const nativeStrSplit = strProto.split;
    const nativeStrReplace = strProto.replace;

    function getSubstitution(matched, str, pos, captures, repl) {
        let out = "";
        const len = repl.length;
        for (let i = 0; i < len; i++) {
            const ch = repl.charAt(i);
            if (ch === "$" && i + 1 < len) {
                const next = repl.charAt(i + 1);
                if (next === "$") { out += "$"; i++; continue; }
                if (next === "&") { out += matched; i++; continue; }
                if (next === "`") { out += str.slice(0, pos); i++; continue; }
                if (next === "'") { out += str.slice(pos + matched.length); i++; continue; }
                if (next >= "0" && next <= "9") {
                    let n = Number(next);
                    let consumed = 1;
                    if (i + 2 < len) {
                        const d2 = repl.charAt(i + 2);
                        if (d2 >= "0" && d2 <= "9") {
                            const nn = n * 10 + Number(d2);
                            if (nn > 0 && nn <= captures.length) {
                                n = nn;
                                consumed = 2;
                            }
                        }
                    }
                    if (n > 0 && n <= captures.length) {
                        const cap = captures[n - 1];
                        if (cap !== undefined) out += cap;
                        i += consumed;
                        continue;
                    }
                }
            }
            out += ch;
        }
        return out;
    }

    // --- Function.prototype[Symbol.hasInstance] (ES262 20.2.3.6) ---
    if (typeof Symbol.hasInstance !== "undefined") {
        const vmBoundTarget = __vm__.boundTarget;
        const hasInstFn = __vm__.setMeta(function (V) {
            let F = this;
            if (typeof F !== "function") return false;
            while (true) {
                const bt = vmBoundTarget(F);
                if (bt === undefined) break;
                F = bt;
            }
            if (!isObjVal(V)) return false;
            const P = F.prototype;
            if (!isObjVal(P)) {
                throw new TypeErrorCtor("Function has non-object prototype in instanceof check");
            }
            let O = V;
            while (true) {
                O = Object.getPrototypeOf(O);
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

    // --- RegExp.prototype.exec & test (JS ToString coercion + ES262 22.2.5.15) ---
    const nativeRegExpExec = RegExp.prototype.exec;
    def(RegExp.prototype, "exec", function exec(string) {
        if (!isObjVal(this)) throw new TypeErrorCtor("RegExp.prototype.exec requires a RegExp");
        const S = "" + string;
        return fnCall.call(nativeRegExpExec, this, S);
    }, 1);
    def(RegExp.prototype, "test", function test(S) {
        if (!isObjVal(this)) throw new TypeErrorCtor("RegExp.prototype.test requires an object");
        const str = "" + S;
        const execFn = this.exec;
        if (typeof execFn === "function") {
            const res = fnCall.call(execFn, this, str);
            if (res !== null && !isObjVal(res)) {
                throw new TypeErrorCtor("RegExp exec method returned something other than an Object or null");
            }
            return res !== null;
        }
        return fnCall.call(nativeRegExpExec, this, str) !== null;
    }, 1);

    if (typeof symSplit !== "undefined") {
        def(RegExp.prototype, symSplit, function splitSym(string, limit) {
            if (!isObjVal(this)) throw new TypeErrorCtor("RegExp.prototype[@@split] requires an object");
            const S = "" + string;
            let C = this.constructor;
            if (C === undefined) {
                C = RegExp;
            } else if (!isObjVal(C)) {
                throw new TypeErrorCtor("Invalid constructor");
            } else {
                C = C[symSpecies];
                if (C === undefined || C === null) C = RegExp;
                else if (typeof C !== "function") throw new TypeErrorCtor("Species is not a constructor");
            }
            const rawFlags = this.flags;
            if (rawFlags === undefined || rawFlags === null) {
                throw new TypeErrorCtor("RegExp.prototype[@@split] flags is null or undefined");
            }
            const flags = "" + rawFlags;
            const unicodeMatching = flags.indexOf("u") >= 0 || flags.indexOf("v") >= 0;
            const newFlags = flags.indexOf("y") >= 0 ? flags : flags + "y";
            const splitter = new C(this, newFlags);
            const A = [];
            let lengthA = 0;
            const lim = limit === undefined ? 4294967295 : (limit >>> 0);
            if (lim === 0) return A;
            const size = S.length;
            if (size === 0) {
                const z = splitter.exec(S);
                if (z !== null) return A;
                defineProperty(A, 0, { value: S, writable: true, enumerable: true, configurable: true });
                return A;
            }
            let p = 0;
            let q = 0;
            while (q < size) {
                splitter.lastIndex = q;
                const z = splitter.exec(S);
                if (z === null) {
                    q = unicodeMatching && q + 1 < size && S.charCodeAt(q) >= 0xD800 && S.charCodeAt(q) <= 0xDBFF && S.charCodeAt(q + 1) >= 0xDC00 && S.charCodeAt(q + 1) <= 0xDFFF ? q + 2 : q + 1;
                } else {
                    const e = Math.min(toLength(splitter.lastIndex), size);
                    if (e === p) {
                        q = unicodeMatching && q + 1 < size && S.charCodeAt(q) >= 0xD800 && S.charCodeAt(q) <= 0xDBFF && S.charCodeAt(q + 1) >= 0xDC00 && S.charCodeAt(q + 1) <= 0xDFFF ? q + 2 : q + 1;
                    } else {
                        defineProperty(A, lengthA, { value: S.slice(p, q), writable: true, enumerable: true, configurable: true });
                        lengthA++;
                        if (lengthA === lim) return A;
                        p = e;
                        const numCaps = Math.max(toLength(z.length) - 1, 0);
                        for (let i = 1; i <= numCaps; i++) {
                            defineProperty(A, lengthA, { value: z[i], writable: true, enumerable: true, configurable: true });
                            lengthA++;
                            if (lengthA === lim) return A;
                        }
                        q = p;
                    }
                }
            }
            defineProperty(A, lengthA, { value: S.slice(p, size), writable: true, enumerable: true, configurable: true });
            return A;
        }, 2);
    }

    const defaultRegExpExec = RegExp.prototype.exec;
    let defaultRegExpReplace = null;
    if (typeof symReplace !== "undefined") {
        defaultRegExpReplace = function replaceSym(string, replaceValue) {
            if (this === null || typeof this !== "object") throw new TypeErrorCtor("RegExp.prototype[@@replace] requires an object");
            const S = "" + string;
            const functional = typeof replaceValue === "function";
            const replStr = functional ? "" : "" + replaceValue;
            if (!functional && this instanceof RegExp && this.exec === defaultRegExpExec && replStr.indexOf("$") === -1) {
                return nativeStrReplace.call(S, this, replStr);
            }
            const global = !!this.global;
            if (global) this.lastIndex = 0;
            const results = [];
            while (true) {
                const m = this.exec(S);
                if (m === null) break;
                results.push(m);
                if (!global) break;
                if (String(m[0]) === "") this.lastIndex++;
            }
            let out = "";
            let nextSrcPos = 0;
            for (let i = 0; i < results.length; i++) {
                const m = results[i];
                const matched = String(m[0]);
                const pos = Math.max(Math.min(m.index, S.length), 0);
                const captures = [];
                for (let n = 1; n < m.length; n++) {
                    captures.push(m[n] === undefined ? undefined : String(m[n]));
                }
                let replacement;
                if (functional) {
                    const args = [matched];
                    for (let n = 0; n < captures.length; n++) args.push(captures[n]);
                    args.push(pos, S);
                    replacement = "" + replaceValue.apply(undefined, args);
                } else {
                    replacement = getSubstitution(matched, S, pos, captures, replStr);
                }
                if (pos >= nextSrcPos) {
                    out += S.slice(nextSrcPos, pos) + replacement;
                    nextSrcPos = pos + matched.length;
                }
            }
            if (nextSrcPos < S.length) out += S.slice(nextSrcPos);
            return out;
        };
        def(RegExp.prototype, symReplace, defaultRegExpReplace, 2);
    }

    if (typeof Symbol.matchAll !== "undefined") {
        const rxIterState = new WeakMap();
        const RegExpStringIteratorPrototype = Object.create(Iterator.prototype);
        defineProperty(RegExpStringIteratorPrototype, Symbol.toStringTag, {
            value: "RegExp String Iterator",
            writable: false,
            enumerable: false,
            configurable: true,
        });
        def(RegExpStringIteratorPrototype, "next", function next() {
            const st = (this !== null && typeof this === "object") ? rxIterState.get(this) : undefined;
            if (!st) {
                throw new TypeErrorCtor("RegExp String Iterator.prototype.next called on incompatible receiver");
            }
            if (st.done) return { value: undefined, done: true };
            const match = st.matcher.exec(st.str);
            if (match === null) {
                st.done = true;
                return { value: undefined, done: true };
            }
            if (st.global) {
                if ("" + match[0] === "") {
                    const thisIndex = toLength(st.matcher.lastIndex);
                    st.matcher.lastIndex = thisIndex + 1;
                }
            } else {
                st.done = true;
            }
            return { value: match, done: false };
        }, 0);

        def(RegExp.prototype, Symbol.matchAll, function matchAllSym(string) {
            if (this === null || typeof this !== "object") {
                throw new TypeErrorCtor("RegExp.prototype[@@matchAll] requires an object");
            }
            const S = "" + string;
            const C = this.constructor === undefined ? RegExp : (this.constructor[Symbol.species] || this.constructor);
            const flags = "" + this.flags;
            const matcher = new C(this, flags);
            matcher.lastIndex = toLength(this.lastIndex);
            const global = flags.indexOf("g") >= 0;
            const iter = Object.create(RegExpStringIteratorPrototype);
            rxIterState.set(iter, { matcher: matcher, str: S, global: global, done: false });
            return iter;
        }, 1);

        def(strProto, "matchAll", function matchAll(regexp) {
            if (this === null || this === undefined) {
                throw new TypeErrorCtor("String.prototype.matchAll called on null or undefined");
            }
            if (isObjVal(regexp)) {
                const isRe = regexp[symMatch];
                if (isRe !== undefined ? !!isRe : (regexp instanceof RegExp)) {
                    const flags = regexp.flags;
                    if (flags === undefined || flags === null) {
                        throw new TypeErrorCtor("String.prototype.matchAll called with a non-global RegExp argument");
                    }
                    if (("" + flags).indexOf("g") === -1) {
                        throw new TypeErrorCtor("String.prototype.matchAll called with a non-global RegExp argument");
                    }
                }
                const matcher = regexp[Symbol.matchAll];
                if (matcher !== undefined && matcher !== null) {
                    return fnCall.call(matcher, regexp, this);
                }
            }
            const S = "" + this;
            const rx = new RegExp(regexp, "g");
            return rx[Symbol.matchAll](S);
        }, 1);
    }

    // --- %IteratorPrototype%[@@dispose] & %AsyncIteratorPrototype%[@@asyncDispose] ---
    if (typeof Symbol.dispose !== "undefined") {
        def(Iterator.prototype, Symbol.dispose, function dispose() {
            const ret = this.return;
            if (ret !== undefined && ret !== null) {
                if (typeof ret !== "function") throw new TypeErrorCtor("return is not a function");
                fnCall.call(ret, this);
            }
        }, 0);
    }
    if (typeof Symbol.asyncDispose !== "undefined") {
        const asyncGenProto = Object.getPrototypeOf((async function* () {}).prototype);
        const AsyncIteratorPrototype = Object.getPrototypeOf(asyncGenProto);
        if (AsyncIteratorPrototype && AsyncIteratorPrototype !== Object.prototype) {
            def(AsyncIteratorPrototype, Symbol.asyncDispose, function asyncDispose() {
                const O = this;
                return new Promise(function (resolve, reject) {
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
                        result = fnCall.call(ret, O);
                    } catch (e) {
                        reject(e);
                        return;
                    }
                    Promise.resolve(result).then(function () { resolve(undefined); }, reject);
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

    def(strProto, "split", function split(separator, limit) {
        if (this === null || this === undefined) throw new TypeErrorCtor("String.prototype.split called on null or undefined");
        if (isObjVal(separator)) {
            const splitter = separator[symSplit];
            if (splitter !== undefined && splitter !== null) {
                return fnCall.call(splitter, separator, this, limit);
            }
        }
        const S = "" + this;
        const lim = limit === undefined ? 4294967295 : (limit >>> 0);
        if (lim === 0) return [];
        if (separator === undefined) return [S];
        const R = "" + separator;
        const res = nativeStrSplit.call(S, R);
        if (res.length > lim) res.length = lim;
        return res;
    }, 2);

    def(strProto, "replace", function replace(searchValue, replaceValue) {
        if (this === null || this === undefined) throw new TypeErrorCtor("String.prototype.replace called on null or undefined");
        if (isObjVal(searchValue)) {
            const replacer = searchValue[symReplace];
            if (replacer !== undefined && replacer !== null) {
                return fnCall.call(replacer, searchValue, this, replaceValue);
            }
        }
        const S = "" + this;
        const searchStr = "" + searchValue;
        const functional = typeof replaceValue === "function";
        const replStr = functional ? "" : "" + replaceValue;
        const pos = S.indexOf(searchStr);
        if (pos < 0) return S;
        const replacement = functional
            ? "" + replaceValue(searchStr, pos, S)
            : getSubstitution(searchStr, S, pos, [], replStr);
        return S.slice(0, pos) + replacement + S.slice(pos + searchStr.length);
    }, 2);

    def(strProto, "replaceAll", function replaceAll(searchValue, replaceValue) {
        if (this === null || this === undefined) throw new TypeErrorCtor("String.prototype.replaceAll called on null or undefined");
        if (isObjVal(searchValue)) {
            const isRe = searchValue[symMatch];
            if (isRe !== undefined ? !!isRe : (searchValue instanceof RegExp)) {
                const flags = searchValue.flags;
                if (flags === undefined || flags === null) {
                    throw new TypeErrorCtor("String.prototype.replaceAll called with a non-global RegExp argument");
                }
                if (("" + flags).indexOf("g") === -1) {
                    throw new TypeErrorCtor("String.prototype.replaceAll called with a non-global RegExp argument");
                }
            }
            const replacer = searchValue[symReplace];
            if (replacer !== undefined && replacer !== null) {
                return fnCall.call(replacer, searchValue, this, replaceValue);
            }
        }
        const S = "" + this;
        const searchStr = "" + searchValue;
        const functional = typeof replaceValue === "function";
        const replStr = functional ? "" : "" + replaceValue;
        const searchLen = searchStr.length;
        const advanceBy = searchLen > 0 ? searchLen : 1;
        const matchPositions = [];
        let pos = S.indexOf(searchStr, 0);
        while (pos !== -1) {
            matchPositions.push(pos);
            if (pos + advanceBy > S.length) break;
            pos = S.indexOf(searchStr, pos + advanceBy);
        }
        let endOfLastMatch = 0;
        let result = "";
        for (let i = 0; i < matchPositions.length; i++) {
            const p = matchPositions[i];
            const preserved = S.slice(endOfLastMatch, p);
            const replacement = functional
                ? "" + replaceValue(searchStr, p, S)
                : getSubstitution(searchStr, S, p, [], replStr);
            result += preserved + replacement;
            endOfLastMatch = p + searchLen;
        }
        if (endOfLastMatch < S.length) result += S.slice(endOfLastMatch);
        return result;
    }, 2);

    def(strProto, "match", function match(regexp) {
        if (this === null || this === undefined) throw new TypeErrorCtor("String.prototype.match called on null or undefined");
        if (isObjVal(regexp)) {
            const matcher = regexp[symMatch];
            if (matcher !== undefined && matcher !== null) {
                return fnCall.call(matcher, regexp, this);
            }
        }
        const S = "" + this;
        const rx = new RegExp(regexp, undefined);
        return rx[symMatch](S);
    }, 1);

    def(strProto, "search", function search(regexp) {
        if (this === null || this === undefined) throw new TypeErrorCtor("String.prototype.search called on null or undefined");
        if (isObjVal(regexp)) {
            const searcher = regexp[symSearch];
            if (searcher !== undefined && searcher !== null) {
                return fnCall.call(searcher, regexp, this);
            }
        }
        const S = "" + this;
        const rx = new RegExp(regexp, undefined);
        return rx[symSearch](S);
    }, 1);

    // Ensure String.prototype methods perform full JS ToString(RequireObjectCoercible(this))
    const nativeStrIter = strProto[symIterator];
    if (typeof nativeStrIter === "function") {
        def(strProto, symIterator, function () {
            if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
            return fnCall.call(nativeStrIter, "" + this);
        }, 0);
    }
    const strCoerceMethods = ["trim", "trimStart", "trimEnd", "toLowerCase", "toUpperCase", "toLocaleLowerCase", "toLocaleUpperCase"];
    for (let i = 0; i < strCoerceMethods.length; i++) {
        const mName = strCoerceMethods[i];
        const origM = strProto[mName];
        if (typeof origM === "function") {
            def(strProto, mName, function () {
                if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
                return fnCall.call(origM, "" + this);
            }, 0);
        }
    }
    // Keep trimLeft/trimRight aliases pointing to the exact same function object as trimStart/trimEnd
    defineProperty(strProto, "trimLeft", { value: strProto.trimStart, writable: true, enumerable: false, configurable: true });
    defineProperty(strProto, "trimRight", { value: strProto.trimEnd, writable: true, enumerable: false, configurable: true });

    // --- Date.prototype setters, [Symbol.toPrimitive], toJSON, toDateString, toTimeString ---
    const dateProto = Date.prototype;
    const origSetTime = dateProto.setTime;
    const origGetTime = dateProto.getTime;

    function dateToPrimitive(hint) {
        if (this === null || (typeof this !== "object" && typeof this !== "function")) {
            throw new TypeErrorCtor("Date.prototype[Symbol.toPrimitive] called on non-object");
        }
        let tryFirst;
        if (hint === "string" || hint === "default") tryFirst = "string";
        else if (hint === "number") tryFirst = "number";
        else throw new TypeErrorCtor("Invalid hint: " + hint);
        const order = tryFirst === "string" ? ["toString", "valueOf"] : ["valueOf", "toString"];
        for (let i = 0; i < 2; i++) {
            const m = this[order[i]];
            if (typeof m === "function") {
                const res = fnCall.call(m, this);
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

    def(dateProto, "toJSON", function toJSON(key) {
        const O = Object(this);
        const tv = +O;
        if (typeof tv === "number" && !isFinite(tv)) return null;
        return O.toISOString();
    }, 1);

    def(dateProto, "toDateString", function toDateString() {
        const ms = fnCall.call(origGetTime, this);
        if (ms !== ms) return "Invalid Date";
        const days = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
        const months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        const y = this.getUTCFullYear();
        const m = this.getUTCMonth();
        const d = this.getUTCDate();
        const dow = this.getUTCDay();
        const ds = d < 10 ? "0" + d : "" + d;
        const ys = y < 0 ? "-" + String(-y).padStart(4, "0") : String(y).padStart(4, "0");
        return days[dow] + " " + months[m] + " " + ds + " " + ys;
    }, 0);

    def(dateProto, "toTimeString", function toTimeString() {
        const ms = fnCall.call(origGetTime, this);
        if (ms !== ms) return "Invalid Date";
        const hh = String(this.getUTCHours()).padStart(2, "0");
        const mm = String(this.getUTCMinutes()).padStart(2, "0");
        const ss = String(this.getUTCSeconds()).padStart(2, "0");
        return hh + ":" + mm + ":" + ss + " GMT+0000 (Coordinated Universal Time)";
    }, 0);

    function setDateHelper(d, yr, mo, dt, hr, mn, sc, ms) {
        const t = Date.UTC(yr, mo, dt, hr, mn, sc, ms);
        return fnCall.call(origSetTime, d, t);
    }

    function setMsImpl(msArg) {
        const t = fnCall.call(origGetTime, this);
        const ms = +msArg;
        if (t !== t) return NaN;
        if (ms !== ms || !isFinite(ms)) return fnCall.call(origSetTime, this, NaN);
        return setDateHelper(this, this.getUTCFullYear(), this.getUTCMonth(), this.getUTCDate(), this.getUTCHours(), this.getUTCMinutes(), this.getUTCSeconds(), ms);
    }
    def(dateProto, "setMilliseconds", setMsImpl, 1);
    def(dateProto, "setUTCMilliseconds", function setUTCMilliseconds(ms) { return fnCall.call(setMsImpl, this, ms); }, 1);

    function setSecImpl(s, ms) {
        const t = fnCall.call(origGetTime, this);
        const sv = +s;
        const msv = arguments.length >= 2 ? +ms : (t === t ? this.getUTCMilliseconds() : NaN);
        if (t !== t) return NaN;
        return setDateHelper(this, this.getUTCFullYear(), this.getUTCMonth(), this.getUTCDate(), this.getUTCHours(), this.getUTCMinutes(), sv, msv);
    }
    def(dateProto, "setSeconds", setSecImpl, 2);
    def(dateProto, "setUTCSeconds", function setUTCSeconds(s, ms) {
        return arguments.length >= 2 ? fnCall.call(setSecImpl, this, s, ms) : fnCall.call(setSecImpl, this, s);
    }, 2);

    function setMinImpl(m, s, ms) {
        const t = fnCall.call(origGetTime, this);
        const mv = +m;
        const sv = arguments.length >= 2 ? +s : (t === t ? this.getUTCSeconds() : NaN);
        const msv = arguments.length >= 3 ? +ms : (t === t ? this.getUTCMilliseconds() : NaN);
        if (t !== t) return NaN;
        return setDateHelper(this, this.getUTCFullYear(), this.getUTCMonth(), this.getUTCDate(), this.getUTCHours(), mv, sv, msv);
    }
    def(dateProto, "setMinutes", setMinImpl, 3);
    def(dateProto, "setUTCMinutes", function setUTCMinutes(m, s, ms) {
        return setMinImpl.apply(this, arguments);
    }, 3);

    function setHrImpl(h, m, s, ms) {
        const t = fnCall.call(origGetTime, this);
        const hv = +h;
        const mv = arguments.length >= 2 ? +m : (t === t ? this.getUTCMinutes() : NaN);
        const sv = arguments.length >= 3 ? +s : (t === t ? this.getUTCSeconds() : NaN);
        const msv = arguments.length >= 4 ? +ms : (t === t ? this.getUTCMilliseconds() : NaN);
        if (t !== t) return NaN;
        return setDateHelper(this, this.getUTCFullYear(), this.getUTCMonth(), this.getUTCDate(), hv, mv, sv, msv);
    }
    def(dateProto, "setHours", setHrImpl, 4);
    def(dateProto, "setUTCHours", function setUTCHours(h, m, s, ms) {
        return setHrImpl.apply(this, arguments);
    }, 4);

    function setDateImpl(dt) {
        const t = fnCall.call(origGetTime, this);
        const dv = +dt;
        if (t !== t) return NaN;
        return setDateHelper(this, this.getUTCFullYear(), this.getUTCMonth(), dv, this.getUTCHours(), this.getUTCMinutes(), this.getUTCSeconds(), this.getUTCMilliseconds());
    }
    def(dateProto, "setDate", setDateImpl, 1);
    def(dateProto, "setUTCDate", function setUTCDate(dt) { return fnCall.call(setDateImpl, this, dt); }, 1);

    function setMonthImpl(mo, dt) {
        const t = fnCall.call(origGetTime, this);
        const mv = +mo;
        const dv = arguments.length >= 2 ? +dt : (t === t ? this.getUTCDate() : NaN);
        if (t !== t) return NaN;
        return setDateHelper(this, this.getUTCFullYear(), mv, dv, this.getUTCHours(), this.getUTCMinutes(), this.getUTCSeconds(), this.getUTCMilliseconds());
    }
    def(dateProto, "setMonth", setMonthImpl, 2);
    def(dateProto, "setUTCMonth", function setUTCMonth(mo, dt) {
        return setMonthImpl.apply(this, arguments);
    }, 2);

    function setFullYearImpl(yr, mo, dt) {
        let t = fnCall.call(origGetTime, this);
        const yv = +yr;
        const mv = arguments.length >= 2 ? +mo : (t === t ? this.getUTCMonth() : 0);
        const dv = arguments.length >= 3 ? +dt : (t === t ? this.getUTCDate() : 1);
        const hr = t === t ? this.getUTCHours() : 0;
        const mn = t === t ? this.getUTCMinutes() : 0;
        const sc = t === t ? this.getUTCSeconds() : 0;
        const ms = t === t ? this.getUTCMilliseconds() : 0;
        return setDateHelper(this, yv, mv, dv, hr, mn, sc, ms);
    }
    def(dateProto, "setFullYear", setFullYearImpl, 3);
    def(dateProto, "setUTCFullYear", function setUTCFullYear(yr, mo, dt) {
        return setFullYearImpl.apply(this, arguments);
    }, 3);

    // --- ShadowRealm (basic TC39 ShadowRealm constructor & prototype) ---
    if (typeof ShadowRealm === "undefined") {
        const ShadowRealmCtor = function ShadowRealm() {
            if (new.target === undefined) {
                throw new TypeErrorCtor("Constructor ShadowRealm requires 'new'");
            }
        };
        __vm__.setMeta(ShadowRealmCtor, "ShadowRealm", 0, true);
        if (typeof Symbol.toStringTag !== "undefined") {
            defineProperty(ShadowRealmCtor.prototype, Symbol.toStringTag, {
                value: "ShadowRealm",
                writable: false,
                enumerable: false,
                configurable: true,
            });
        }
        def(ShadowRealmCtor.prototype, "evaluate", function evaluate(sourceText) {
            if (!(this instanceof ShadowRealmCtor)) {
                throw new TypeErrorCtor("ShadowRealm.prototype.evaluate requires a ShadowRealm");
            }
            if (typeof sourceText !== "string") {
                throw new TypeErrorCtor("sourceText must be a string");
            }
            const res = (0, eval)(sourceText);
            if (res !== null && typeof res === "object") {
                throw new TypeErrorCtor("ShadowRealm.prototype.evaluate cannot return an object");
            }
            return res;
        }, 1);
        def(ShadowRealmCtor.prototype, "importValue", function importValue(specifier, exportName) {
            if (!(this instanceof ShadowRealmCtor)) {
                return PromiseCtor.reject(new TypeErrorCtor("ShadowRealm.prototype.importValue requires a ShadowRealm"));
            }
            const spec = "" + specifier;
            if (typeof exportName !== "string") {
                return PromiseCtor.reject(new TypeErrorCtor("exportName must be a string"));
            }
            return PromiseCtor.reject(new TypeErrorCtor("Cannot import " + exportName + " from " + spec));
        }, 2);
        defineProperty(globalThis, "ShadowRealm", {
            value: ShadowRealmCtor,
            writable: true,
            enumerable: false,
            configurable: true,
        });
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
            if (options !== null && typeof options === "object") {
                const rawMax = options.maxByteLength;
                if (rawMax !== undefined) {
                    maxByteLength = toIndex(rawMax);
                    if (maxByteLength < byteLength) {
                        throw new RangeErrorCtor("maxByteLength must be >= byteLength");
                    }
                    hasMax = true;
                }
            }
            const inst = hasMax
                ? new nativeAB(byteLength, { maxByteLength: maxByteLength })
                : new nativeAB(byteLength);
            if (new.target !== WrappedAB && new.target.prototype && typeof new.target.prototype === "object") {
                Object.setPrototypeOf(inst, new.target.prototype);
            }
            return inst;
        };
        __vm__.setMeta(WrappedAB, "ArrayBuffer", 1, true);
        defineProperty(WrappedAB, "prototype", { value: abProto, writable: false, enumerable: false, configurable: false });
        defineProperty(abProto, "constructor", { value: WrappedAB, writable: true, enumerable: false, configurable: true });
        defineProperty(WrappedAB, "isView", { value: abIsView, writable: true, enumerable: false, configurable: true });
        if (abSpeciesDesc) defineProperty(WrappedAB, Symbol.species, abSpeciesDesc);
        defineProperty(globalThis, "ArrayBuffer", { value: WrappedAB, writable: true, enumerable: false, configurable: true });

        if (typeof nativeABResize === "function") {
            def(abProto, "resize", function resize(newLength) {
                const n = toIndex(newLength);
                return fnCall.call(nativeABResize, this, n);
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
            if (options !== null && typeof options === "object") {
                const rawMax = options.maxByteLength;
                if (rawMax !== undefined) {
                    maxByteLength = toIndex(rawMax);
                    if (maxByteLength < byteLength) {
                        throw new RangeErrorCtor("maxByteLength must be >= byteLength");
                    }
                    hasMax = true;
                }
            }
            const inst = hasMax
                ? new nativeSAB(byteLength, { maxByteLength: maxByteLength })
                : new nativeSAB(byteLength);
            if (new.target !== WrappedSAB && new.target.prototype && typeof new.target.prototype === "object") {
                Object.setPrototypeOf(inst, new.target.prototype);
            }
            return inst;
        };
        __vm__.setMeta(WrappedSAB, "SharedArrayBuffer", 1, true);
        defineProperty(WrappedSAB, "prototype", { value: sabProto, writable: false, enumerable: false, configurable: false });
        defineProperty(sabProto, "constructor", { value: WrappedSAB, writable: true, enumerable: false, configurable: true });
        if (sabSpeciesDesc) defineProperty(WrappedSAB, Symbol.species, sabSpeciesDesc);
        defineProperty(globalThis, "SharedArrayBuffer", { value: WrappedSAB, writable: true, enumerable: false, configurable: true });

        if (typeof nativeSABGrow === "function") {
            def(sabProto, "grow", function grow(newLength) {
                const n = toIndex(newLength);
                return fnCall.call(nativeSABGrow, this, n);
            }, 1);
        }
    }

    // --- Atomics ES262 ValidateIntegerTypedArray + ValidateAtomicAccess + waitAsync ---
    if (typeof Atomics === "object" && Atomics !== null) {
        const isValidAtomicTA = function (ta, waitableOnly) {
            if (ta === null || typeof ta !== "object") return false;
            if (waitableOnly) {
                return (ta instanceof Int32Array) || (typeof BigInt64Array === "function" && ta instanceof BigInt64Array);
            }
            return (ta instanceof Int8Array)
                || (ta instanceof Uint8Array)
                || (ta instanceof Int16Array)
                || (ta instanceof Uint16Array)
                || (ta instanceof Int32Array)
                || (ta instanceof Uint32Array)
                || (typeof BigInt64Array === "function" && ta instanceof BigInt64Array)
                || (typeof BigUint64Array === "function" && ta instanceof BigUint64Array);
        };
        const isBigIntTA = function (ta) {
            return (typeof BigInt64Array === "function" && ta instanceof BigInt64Array)
                || (typeof BigUint64Array === "function" && ta instanceof BigUint64Array);
        };
        const validateAtomic = function (ta, index, waitableOnly) {
            if (!isValidAtomicTA(ta, waitableOnly)) {
                throw new TypeErrorCtor("Atomics operation requires an integer TypedArray");
            }
            if (ta.buffer && ta.buffer.detached) {
                throw new TypeErrorCtor("TypedArray buffer is detached");
            }
            const len = ta.length;
            const i = toIndex(index);
            if (i >= len) {
                throw new RangeErrorCtor("Atomics index out of range");
            }
            return i;
        };

        const natLoad = Atomics.load;
        const natStore = Atomics.store;
        const natAdd = Atomics.add;
        const natSub = Atomics.sub;
        const natAnd = Atomics.and;
        const natOr = Atomics.or;
        const natXor = Atomics.xor;
        const natExch = Atomics.exchange;
        const natCmpExch = Atomics.compareExchange;

        def(Atomics, "load", function load(typedArray, index) {
            const i = validateAtomic(typedArray, index, false);
            return fnCall.call(natLoad, Atomics, typedArray, i);
        }, 2);
        def(Atomics, "store", function store(typedArray, index, value) {
            const i = validateAtomic(typedArray, index, false);
            const v = isBigIntTA(typedArray) ? BigInt(value) : toIntOrInf(value);
            return fnCall.call(natStore, Atomics, typedArray, i, v);
        }, 3);
        const wrapAtomicOp = function (name, natFn) {
            def(Atomics, name, function (typedArray, index, value) {
                const i = validateAtomic(typedArray, index, false);
                const v = isBigIntTA(typedArray) ? BigInt(value) : toIntOrInf(value);
                return fnCall.call(natFn, Atomics, typedArray, i, v);
            }, 3);
            __vm__.setMeta(Atomics[name], name, 3, false);
        };
        wrapAtomicOp("add", natAdd);
        wrapAtomicOp("sub", natSub);
        wrapAtomicOp("and", natAnd);
        wrapAtomicOp("or", natOr);
        wrapAtomicOp("xor", natXor);
        wrapAtomicOp("exchange", natExch);
        def(Atomics, "compareExchange", function compareExchange(typedArray, index, expectedValue, replacementValue) {
            const i = validateAtomic(typedArray, index, false);
            const bi = isBigIntTA(typedArray);
            const expV = bi ? BigInt(expectedValue) : toIntOrInf(expectedValue);
            const repV = bi ? BigInt(replacementValue) : toIntOrInf(replacementValue);
            return fnCall.call(natCmpExch, Atomics, typedArray, i, expV, repV);
        }, 4);
        def(Atomics, "wait", function wait(typedArray, index, value, timeout) {
            const i = validateAtomic(typedArray, index, true);
            const bi = isBigIntTA(typedArray);
            const v = bi ? BigInt(value) : (toIntOrInf(value) | 0);
            const t = timeout === undefined ? Infinity : +timeout;
            const cur = typedArray[i];
            if (cur !== v) return "not-equal";
            if (t !== t || t <= 0) return "timed-out";
            return "timed-out";
        }, 4);
        def(Atomics, "waitAsync", function waitAsync(typedArray, index, value, timeout) {
            const i = validateAtomic(typedArray, index, true);
            const bi = isBigIntTA(typedArray);
            const v = bi ? BigInt(value) : (toIntOrInf(value) | 0);
            const t = timeout === undefined ? Infinity : +timeout;
            const cur = typedArray[i];
            if (cur !== v) return { async: false, value: "not-equal" };
            if (t !== t || t <= 0) return { async: false, value: "timed-out" };
            return { async: true, value: new PromiseCtor(function () {}) };
        }, 4);
        def(Atomics, "notify", function notify(typedArray, index, count) {
            validateAtomic(typedArray, index, true);
            if (count !== undefined) {
                const c = toIntOrInf(count);
                if (c <= 0) return 0;
            }
            return 0;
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
                out.push(obj[k]);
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
                out.push([k, obj[k]]);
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
            const ownKeys = Reflect.ownKeys(promises);
            const entries = [];
            for (let i = 0; i < ownKeys.length; i++) {
                const k = ownKeys[i];
                const d = objGetOwnPropDesc(promises, k);
                if (d !== undefined && d.enumerable) {
                    entries.push([k, promises[k]]);
                }
            }
            const result = Object.create(null);
            let remaining = entries.length;
            if (remaining === 0) {
                cap.resolve(result);
                return cap.promise;
            }
            for (let i = 0; i < entries.length; i++) {
                const key = entries[i][0];
                defineProperty(result, key, { value: undefined, writable: true, enumerable: true, configurable: true });
            }
            for (let i = 0; i < entries.length; i++) {
                const key = entries[i][0];
                const val = entries[i][1];
                const nextP = fnCall.call(resolveMethod, C, val);
                let alreadyCalled = false;
                const onFulfilled = function (v) {
                    if (alreadyCalled) return;
                    alreadyCalled = true;
                    result[key] = v;
                    remaining--;
                    if (remaining === 0) cap.resolve(result);
                };
                __vm__.setMeta(onFulfilled, "", 1, false);
                nextP.then(onFulfilled, cap.reject);
            }
        } catch (e) {
            cap.reject(e);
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
            const ownKeys = Reflect.ownKeys(promises);
            const entries = [];
            for (let i = 0; i < ownKeys.length; i++) {
                const k = ownKeys[i];
                const d = objGetOwnPropDesc(promises, k);
                if (d !== undefined && d.enumerable) {
                    entries.push([k, promises[k]]);
                }
            }
            const result = Object.create(null);
            let remaining = entries.length;
            if (remaining === 0) {
                cap.resolve(result);
                return cap.promise;
            }
            for (let i = 0; i < entries.length; i++) {
                const key = entries[i][0];
                defineProperty(result, key, { value: undefined, writable: true, enumerable: true, configurable: true });
            }
            for (let i = 0; i < entries.length; i++) {
                const key = entries[i][0];
                const val = entries[i][1];
                const nextP = fnCall.call(resolveMethod, C, val);
                let alreadyCalled = false;
                const onFulfilled = function (v) {
                    if (alreadyCalled) return;
                    alreadyCalled = true;
                    result[key] = { status: "fulfilled", value: v };
                    remaining--;
                    if (remaining === 0) cap.resolve(result);
                };
                const onRejected = function (r) {
                    if (alreadyCalled) return;
                    alreadyCalled = true;
                    result[key] = { status: "rejected", reason: r };
                    remaining--;
                    if (remaining === 0) cap.resolve(result);
                };
                __vm__.setMeta(onFulfilled, "", 1, false);
                __vm__.setMeta(onRejected, "", 1, false);
                nextP.then(onFulfilled, onRejected);
            }
        } catch (e) {
            cap.reject(e);
        }
        return cap.promise;
    }, 1);

    // --- Map & WeakMap.prototype.{getOrInsert, getOrInsertComputed} (TC39 upsert) ---
    def(mapProto, "getOrInsert", function getOrInsert(key, value) {
        if (!(this instanceof Map)) throw new TypeErrorCtor("Map.prototype.getOrInsert requires a Map");
        if (this.has(key)) return this.get(key);
        this.set(key, value);
        return value;
    }, 2);
    def(mapProto, "getOrInsertComputed", function getOrInsertComputed(key, callbackfn) {
        if (!(this instanceof Map)) throw new TypeErrorCtor("Map.prototype.getOrInsertComputed requires a Map");
        if (typeof callbackfn !== "function") throw new TypeErrorCtor("callbackfn is not a function");
        if (this.has(key)) return this.get(key);
        const value = callbackfn(key);
        this.set(key, value);
        return value;
    }, 2);
    function canBeHeldWeakly(key) {
        if (key !== null && (typeof key === "object" || typeof key === "function")) return true;
        if (typeof key === "symbol" && Symbol.keyFor(key) === undefined) return true;
        return false;
    }

    if (typeof WeakMap === "function") {
        const NativeWeakMap = WeakMap;
        const weakMapProto = NativeWeakMap.prototype;
        const WeakMapWrapper = function WeakMap(iterable) {
            if (!new.target) throw new TypeErrorCtor("Constructor WeakMap requires 'new'");
            const obj = new NativeWeakMap();
            if (new.target !== WeakMapWrapper) {
                const ntProto = new.target.prototype;
                if (ntProto !== null && (typeof ntProto === "object" || typeof ntProto === "function")) {
                    Object.setPrototypeOf(obj, ntProto);
                }
            }
            if (iterable === undefined || iterable === null) return obj;
            const adder = obj.set;
            if (typeof adder !== "function") throw new TypeErrorCtor("WeakMap.prototype.set is not a function");
            const iterFn = iterable[symIterator];
            if (typeof iterFn !== "function") throw new TypeErrorCtor("object is not iterable");
            const iter = fnCall.call(iterFn, iterable);
            if (iter === null || (typeof iter !== "object" && typeof iter !== "function")) {
                throw new TypeErrorCtor("Iterator must be an object");
            }
            const nextMethod = iter.next;
            while (true) {
                const step = fnCall.call(nextMethod, iter);
                if (step === null || (typeof step !== "object" && typeof step !== "function")) {
                    throw new TypeErrorCtor("Iterator result is not an object");
                }
                if (step.done) break;
                const nextItem = step.value;
                if (nextItem === null || (typeof nextItem !== "object" && typeof nextItem !== "function")) {
                    try {
                        const ret = iter.return;
                        if (ret !== undefined && ret !== null) fnCall.call(ret, iter);
                    } catch (_) {}
                    throw new TypeErrorCtor("Iterator value is not an entry object");
                }
                try {
                    const k = nextItem[0];
                    const v = nextItem[1];
                    fnCall.call(adder, obj, k, v);
                } catch (e) {
                    try {
                        const ret = iter.return;
                        if (ret !== undefined && ret !== null) fnCall.call(ret, iter);
                    } catch (_) {}
                    throw e;
                }
            }
            return obj;
        };
        __vm__.setMeta(WeakMapWrapper, "WeakMap", 0, true);
        defineProperty(WeakMapWrapper, "prototype", { value: weakMapProto, writable: false, enumerable: false, configurable: false });
        defineProperty(weakMapProto, "constructor", { value: WeakMapWrapper, writable: true, enumerable: false, configurable: true });
        defineProperty(globalThis, "WeakMap", { value: WeakMapWrapper, writable: true, enumerable: false, configurable: true });

        def(weakMapProto, "getOrInsert", function getOrInsert(key, value) {
            if (!(this instanceof WeakMapWrapper)) throw new TypeErrorCtor("WeakMap.prototype.getOrInsert requires a WeakMap");
            if (!canBeHeldWeakly(key)) {
                throw new TypeErrorCtor("Invalid value used as weak map key");
            }
            if (this.has(key)) return this.get(key);
            this.set(key, value);
            return value;
        }, 2);
        def(weakMapProto, "getOrInsertComputed", function getOrInsertComputed(key, callbackfn) {
            if (!(this instanceof WeakMapWrapper)) throw new TypeErrorCtor("WeakMap.prototype.getOrInsertComputed requires a WeakMap");
            if (typeof callbackfn !== "function") throw new TypeErrorCtor("callbackfn is not a function");
            if (!canBeHeldWeakly(key)) {
                throw new TypeErrorCtor("Invalid value used as weak map key");
            }
            if (this.has(key)) return this.get(key);
            const value = callbackfn(key);
            this.set(key, value);
            return value;
        }, 2);
    }

    if (typeof WeakSet === "function") {
        const NativeWeakSet = WeakSet;
        const weakSetProto = NativeWeakSet.prototype;
        const WeakSetWrapper = function WeakSet(iterable) {
            if (!new.target) throw new TypeErrorCtor("Constructor WeakSet requires 'new'");
            const obj = new NativeWeakSet();
            if (new.target !== WeakSetWrapper) {
                const ntProto = new.target.prototype;
                if (ntProto !== null && (typeof ntProto === "object" || typeof ntProto === "function")) {
                    Object.setPrototypeOf(obj, ntProto);
                }
            }
            if (iterable === undefined || iterable === null) return obj;
            const adder = obj.add;
            if (typeof adder !== "function") throw new TypeErrorCtor("WeakSet.prototype.add is not a function");
            const iterFn = iterable[symIterator];
            if (typeof iterFn !== "function") throw new TypeErrorCtor("object is not iterable");
            const iter = fnCall.call(iterFn, iterable);
            if (iter === null || (typeof iter !== "object" && typeof iter !== "function")) {
                throw new TypeErrorCtor("Iterator must be an object");
            }
            const nextMethod = iter.next;
            while (true) {
                const step = fnCall.call(nextMethod, iter);
                if (step === null || (typeof step !== "object" && typeof step !== "function")) {
                    throw new TypeErrorCtor("Iterator result is not an object");
                }
                if (step.done) break;
                try {
                    fnCall.call(adder, obj, step.value);
                } catch (e) {
                    try {
                        const ret = iter.return;
                        if (ret !== undefined && ret !== null) fnCall.call(ret, iter);
                    } catch (_) {}
                    throw e;
                }
            }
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
        const dvProto = NativeDataView.prototype;
        const dvToIndex = function (v) {
            if (v === undefined) return 0;
            const n = Number(v);
            const i = n !== n || n === 0 ? 0 : (n > 0 ? Math.floor(n) : Math.ceil(n));
            if (i < 0 || i > 9007199254740991) throw new RangeErrorCtor("Invalid DataView offset or length");
            return i;
        };
        const DataViewWrapper = function DataView(buffer, byteOffset, byteLength) {
            if (!new.target) throw new TypeErrorCtor("Constructor DataView requires 'new'");
            if (buffer === null || typeof buffer !== "object") {
                throw new TypeErrorCtor("First argument to DataView constructor must be an ArrayBuffer");
            }
            const offset = dvToIndex(byteOffset);
            const hasLen = byteLength !== undefined;
            const viewByteLength = hasLen ? dvToIndex(byteLength) : undefined;
            let customProto = null;
            if (new.target !== DataViewWrapper) {
                const ntProto = new.target.prototype;
                if (ntProto !== null && (typeof ntProto === "object" || typeof ntProto === "function")) {
                    customProto = ntProto;
                }
            }
            const dv = hasLen ? new NativeDataView(buffer, offset, viewByteLength) : new NativeDataView(buffer, offset);
            if (customProto !== null) Object.setPrototypeOf(dv, customProto);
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
                if (!(this instanceof DataViewWrapper)) {
                    throw new TypeErrorCtor("DataView.prototype." + name + " called on incompatible receiver");
                }
                const off = dvToIndex(byteOffset);
                const le = Boolean(littleEndian);
                return fnCall.call(nativeFn, this, off, le);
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
                if (!(this instanceof DataViewWrapper)) {
                    throw new TypeErrorCtor("DataView.prototype." + name + " called on incompatible receiver");
                }
                const off = dvToIndex(byteOffset);
                const v = isBigInt ? BigInt(value) : Number(value);
                const le = Boolean(littleEndian);
                return fnCall.call(nativeFn, this, off, v, le);
            }, 2);
            __vm__.setMeta(dvProto[name], name, 2, false);
        }
    }

    // --- RegExp constructor & RegExp.prototype.flags getter (ES262 22.2.3.1 & 22.2.6.4) ---
    if (typeof RegExp === "function") {
        const NativeRegExp = RegExp;
        const reProto = NativeRegExp.prototype;
        const symMatch = Symbol.match;
        const isRegExp = function (arg) {
            if (arg === null || (typeof arg !== "object" && typeof arg !== "function")) return false;
            const matcher = arg[symMatch];
            if (matcher !== undefined) return Boolean(matcher);
            return arg instanceof NativeRegExp;
        };
        const flagsGetter = function flags() {
            const R = this;
            if (R === null || (typeof R !== "object" && typeof R !== "function")) {
                throw new TypeErrorCtor("RegExp.prototype.flags getter called on non-object");
            }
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

        const RegExpWrapper = function RegExp(pattern, flags) {
            const patternIsRegExp = isRegExp(pattern);
            const newTarget = new.target !== undefined ? new.target : RegExpWrapper;
            if (new.target === undefined && patternIsRegExp && flags === undefined) {
                const patternCtor = pattern.constructor;
                if (patternCtor === newTarget) return pattern;
            }
            let P;
            let F;
            if (pattern instanceof NativeRegExp) {
                P = pattern.source;
                F = flags === undefined ? pattern.flags : flags;
            } else if (patternIsRegExp) {
                P = pattern.source;
                F = flags === undefined ? pattern.flags : flags;
            } else {
                P = pattern;
                F = flags;
            }
            const pStr = P === undefined ? "" : String(P);
            const fStr = F === undefined ? "" : String(F);
            const re = new NativeRegExp(pStr, fStr);
            if (newTarget !== RegExpWrapper) {
                const ntProto = newTarget.prototype;
                if (ntProto !== null && (typeof ntProto === "object" || typeof ntProto === "function")) {
                    Object.setPrototypeOf(re, ntProto);
                }
            }
            return re;
        };
        __vm__.setMeta(RegExpWrapper, "RegExp", 2, true);
        defineProperty(RegExpWrapper, "prototype", { value: reProto, writable: false, enumerable: false, configurable: false });
        defineProperty(reProto, "constructor", { value: RegExpWrapper, writable: true, enumerable: false, configurable: true });
        if (typeof NativeRegExp.escape === "function") {
            defineProperty(RegExpWrapper, "escape", { value: NativeRegExp.escape, writable: true, enumerable: false, configurable: true });
        }
        const reSpeciesDesc = objGetOwnPropDesc(NativeRegExp, symSpecies);
        if (reSpeciesDesc) defineProperty(RegExpWrapper, symSpecies, reSpeciesDesc);
        defineProperty(globalThis, "RegExp", { value: RegExpWrapper, writable: true, enumerable: false, configurable: true });
    }

    // --- DisposableStack (ES2025 Explicit Resource Management, private WeakMap state) ---
    if (typeof DisposableStack === "function") {
        const dsState = new WeakMap();
        const dsProto = DisposableStack.prototype;
        const DisposableStackCtor = function DisposableStack() {
            if (!new.target) throw new TypeErrorCtor("Constructor DisposableStack requires 'new'");
            const proto =
                new.target !== DisposableStackCtor && new.target.prototype && typeof new.target.prototype === "object"
                    ? new.target.prototype
                    : dsProto;
            const obj = Object.create(proto);
            dsState.set(obj, { disposed: false, stack: [] });
            return obj;
        };
        __vm__.setMeta(DisposableStackCtor, "DisposableStack", 0, true);
        defineProperty(DisposableStackCtor, "prototype", { value: dsProto, writable: false, enumerable: false, configurable: false });
        defineProperty(dsProto, "constructor", { value: DisposableStackCtor, writable: true, enumerable: false, configurable: true });
        defineProperty(dsProto, Symbol.toStringTag, { value: "DisposableStack", writable: false, enumerable: false, configurable: true });

        function getDsState(self, name) {
            const st = isObjVal(self) ? dsState.get(self) : undefined;
            if (!st) throw new TypeErrorCtor("DisposableStack.prototype." + name + " called on incompatible receiver");
            return st;
        }

        __vm__.defineAccessor(dsProto, "disposed", function disposed() {
            return getDsState(this, "disposed").disposed;
        }, undefined);

        def(dsProto, "use", function use(value) {
            const st = getDsState(this, "use");
            if (st.disposed) throw new ReferenceError("DisposableStack has already been disposed");
            if (value === null || value === undefined) return value;
            if (!isObjVal(value)) throw new TypeErrorCtor("DisposableStack.prototype.use requires an object or null/undefined");
            const method = value[Symbol.dispose];
            if (typeof method !== "function") throw new TypeErrorCtor("Object is not disposable");
            st.stack.push({ value: value, method: method });
            return value;
        }, 1);

        def(dsProto, "adopt", function adopt(value, onDispose) {
            const st = getDsState(this, "adopt");
            if (st.disposed) throw new ReferenceError("DisposableStack has already been disposed");
            if (typeof onDispose !== "function") throw new TypeErrorCtor("onDispose is not a function");
            st.stack.push({ value: undefined, method: function () { return onDispose(value); } });
            return value;
        }, 2);

        def(dsProto, "defer", function defer(onDispose) {
            const st = getDsState(this, "defer");
            if (st.disposed) throw new ReferenceError("DisposableStack has already been disposed");
            if (typeof onDispose !== "function") throw new TypeErrorCtor("onDispose is not a function");
            st.stack.push({ value: undefined, method: onDispose });
        }, 1);

        def(dsProto, "move", function move() {
            const st = getDsState(this, "move");
            if (st.disposed) throw new ReferenceError("DisposableStack has already been disposed");
            const next = new DisposableStackCtor();
            const nextSt = dsState.get(next);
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
                    fnCall.call(res.method, res.value);
                } catch (e) {
                    if (hasError) {
                        err = new SuppressedError(e, err, "An error was suppressed during disposal.");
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
        const adsProto = Object.create(Object.prototype);
        const AsyncDisposableStackCtor = function AsyncDisposableStack() {
            if (!new.target) throw new TypeErrorCtor("Constructor AsyncDisposableStack requires 'new'");
            const obj = Object.create(
                new.target !== AsyncDisposableStackCtor && new.target.prototype && typeof new.target.prototype === "object"
                    ? new.target.prototype
                    : adsProto
            );
            adsState.set(obj, { disposed: false, stack: [] });
            return obj;
        };
        __vm__.setMeta(AsyncDisposableStackCtor, "AsyncDisposableStack", 0, true);
        defineProperty(AsyncDisposableStackCtor, "prototype", { value: adsProto, writable: false, enumerable: false, configurable: false });
        defineProperty(adsProto, "constructor", { value: AsyncDisposableStackCtor, writable: true, enumerable: false, configurable: true });
        defineProperty(adsProto, Symbol.toStringTag, { value: "AsyncDisposableStack", writable: false, enumerable: false, configurable: true });

        const getAdsState = function (recv, name) {
            const st = (recv !== null && (typeof recv === "object" || typeof recv === "function")) ? adsState.get(recv) : undefined;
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
            if (st.disposed) throw new ReferenceError("AsyncDisposableStack has already been disposed");
            if (value === null || value === undefined) return value;
            if (typeof value !== "object" && typeof value !== "function") {
                throw new TypeErrorCtor("AsyncDisposableStack.prototype.use requires an object or null/undefined");
            }
            let method = value[Symbol.asyncDispose];
            let isSync = false;
            if (method === undefined || method === null) {
                method = value[Symbol.dispose];
                isSync = true;
            }
            if (typeof method !== "function") {
                throw new TypeErrorCtor("Object is not async disposable");
            }
            st.stack.push({ value: value, method: method, isSync: isSync });
            return value;
        }, 1);

        def(adsProto, "adopt", function adopt(value, onDisposeAsync) {
            const st = getAdsState(this, "adopt");
            if (st.disposed) throw new ReferenceError("AsyncDisposableStack has already been disposed");
            if (typeof onDisposeAsync !== "function") {
                throw new TypeErrorCtor("onDisposeAsync must be a function");
            }
            st.stack.push({
                value: undefined,
                method: function () { return onDisposeAsync(value); },
                isSync: false,
            });
            return value;
        }, 2);

        def(adsProto, "defer", function defer(onDisposeAsync) {
            const st = getAdsState(this, "defer");
            if (st.disposed) throw new ReferenceError("AsyncDisposableStack has already been disposed");
            if (typeof onDisposeAsync !== "function") {
                throw new TypeErrorCtor("onDisposeAsync must be a function");
            }
            st.stack.push({ value: undefined, method: onDisposeAsync, isSync: false });
        }, 1);

        def(adsProto, "move", function move() {
            const st = getAdsState(this, "move");
            if (st.disposed) throw new ReferenceError("AsyncDisposableStack has already been disposed");
            const next = new AsyncDisposableStackCtor();
            const nextSt = adsState.get(next);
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
                    if (hasErr) errVal = new SuppressedError(e, errVal, "An error was suppressed during disposal");
                    else { hasErr = true; errVal = e; }
                };
                const step = function (i) {
                    if (i < 0) {
                        if (hasErr) reject(errVal);
                        else resolve(undefined);
                        return;
                    }
                    const item = items[i];
                    let res;
                    try {
                        res = fnCall.call(item.method, item.value);
                    } catch (e) {
                        recordErr(e);
                        step(i - 1);
                        return;
                    }
                    PromiseCtor.resolve(res).then(
                        function () { step(i - 1); },
                        function (e) { recordErr(e); step(i - 1); }
                    );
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
                const p = nt.prototype;
                if (p !== null && (typeof p === "object" || typeof p === "function")) {
                    proto = p;
                }
            }
            const obj = __vm__.markError(Object.create(proto));
            if (message !== undefined) {
                const msgStr = `${message}`;
                defineProperty(obj, "message", { value: msgStr, writable: true, enumerable: false, configurable: true });
            }
            defineProperty(obj, "error", { value: error, writable: true, enumerable: false, configurable: true });
            defineProperty(obj, "suppressed", { value: suppressed, writable: true, enumerable: false, configurable: true });
            return obj;
        }
        Object.setPrototypeOf(SuppressedErrorWrapper, Error);
        defineProperty(SuppressedErrorWrapper, "prototype", { value: supErrProto, writable: false, enumerable: false, configurable: false });
        defineProperty(supErrProto, "constructor", { value: SuppressedErrorWrapper, writable: true, enumerable: false, configurable: true });
        __vm__.setMeta(SuppressedErrorWrapper, "SuppressedError", 3, true);
        defineProperty(globalThis, "SuppressedError", { value: SuppressedErrorWrapper, writable: true, enumerable: false, configurable: true });
    }

    // --- Object.defineProperty & Object.defineProperties ES262 ToPropertyDescriptor wrapper ---
    {
        const origDefineProperty = defineProperty;
        const getOwnPropDesc = Object.getOwnPropertyDescriptor;
        function toPlainDescriptor(descObj) {
            if (descObj === null || (typeof descObj !== "object" && typeof descObj !== "function")) {
                throw new TypeErrorCtor("Property description must be an object");
            }
            const out = Object.create(null);
            if ("enumerable" in descObj) out.enumerable = Boolean(descObj.enumerable);
            if ("configurable" in descObj) out.configurable = Boolean(descObj.configurable);
            if ("value" in descObj) out.value = descObj.value;
            if ("writable" in descObj) out.writable = Boolean(descObj.writable);
            if ("get" in descObj) {
                const g = descObj.get;
                if (g !== undefined && typeof g !== "function") {
                    throw new TypeErrorCtor("Getter must be a function");
                }
                out.get = g;
            }
            if ("set" in descObj) {
                const s = descObj.set;
                if (s !== undefined && typeof s !== "function") {
                    throw new TypeErrorCtor("Setter must be a function");
                }
                out.set = s;
            }
            if (("get" in out || "set" in out) && ("value" in out || "writable" in out)) {
                throw new TypeErrorCtor("Invalid property descriptor. Cannot both specify accessors and a value or writable attribute");
            }
            return out;
        }
        function definePropertyWrapper(O, P, Attributes) {
            if (O === null || (typeof O !== "object" && typeof O !== "function")) {
                throw new TypeErrorCtor("Object.defineProperty called on non-object");
            }
            const key = typeof P === "symbol" ? P : `${P}`;
            const plain = toPlainDescriptor(Attributes);
            return origDefineProperty(O, key, plain);
        }
        function definePropertiesWrapper(O, Properties) {
            if (O === null || (typeof O !== "object" && typeof O !== "function")) {
                throw new TypeErrorCtor("Object.defineProperties called on non-object");
            }
            if (Properties === null || Properties === undefined) {
                throw new TypeErrorCtor("Cannot convert undefined or null to object");
            }
            const props = Object(Properties);
            const keys = Reflect.ownKeys(props);
            const descriptors = [];
            for (let i = 0; i < keys.length; i++) {
                const k = keys[i];
                const d = getOwnPropDesc(props, k);
                if (d !== undefined && d.enumerable) {
                    const descObj = props[k];
                    descriptors.push([k, toPlainDescriptor(descObj)]);
                }
            }
            for (let i = 0; i < descriptors.length; i++) {
                origDefineProperty(O, descriptors[i][0], descriptors[i][1]);
            }
            return O;
        }
        __vm__.setMeta(definePropertyWrapper, "defineProperty", 3, false);
        __vm__.setMeta(definePropertiesWrapper, "defineProperties", 2, false);
        origDefineProperty(Object, "defineProperty", { value: definePropertyWrapper, writable: true, enumerable: false, configurable: true });
        origDefineProperty(Object, "defineProperties", { value: definePropertiesWrapper, writable: true, enumerable: false, configurable: true });
    }

    // --- ES2026 Uint8Array Base64 & Hex methods ---
    if (typeof Uint8Array === "function") {
        const SyntaxErrorCtor = SyntaxError;
        const B64_STD = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        const B64_URL = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        const HEX_CHARS = "0123456789abcdef";
        const validateTA = __vm__.validateTA;
        const U8Proto = Uint8Array.prototype;
        function checkU8(self) {
            if (!(self instanceof Uint8Array) || Object.getPrototypeOf(self) !== U8Proto) {
                // Allow subclasses of Uint8Array, reject other TypedArrays
                if (!(self instanceof Uint8Array)) {
                    throw new TypeErrorCtor("Receiver must be a Uint8Array");
                }
            }
            validateTA(self);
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
            const chunk = [0, 0, 0, 0];
            let chunkLen = 0;
            let chunkStart = 0;
            while (i < len) {
                const cc = str.charCodeAt(i);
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
                        while (i < len && isAsciiWs(str.charCodeAt(i))) i++;
                        if (i >= len || str.charCodeAt(i) !== 61) {
                            throw new SyntaxErrorCtor("Missing second '=' padding in base64");
                        }
                        i++;
                    }
                    while (i < len && isAsciiWs(str.charCodeAt(i))) i++;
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
            if (options === null || typeof options !== "object") {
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
            const tmp = [];
            decodeB64Into(string, opts.alphabet, opts.lastChunkHandling, tmp, -1);
            const res = new Uint8Array(tmp.length);
            for (let i = 0; i < tmp.length; i++) res[i] = tmp[i];
            return res;
        }
        function fromHex(string) {
            if (typeof string !== "string") throw new TypeErrorCtor("Uint8Array.fromHex requires a string");
            if ((string.length & 1) !== 0) throw new SyntaxErrorCtor("Hex string must have even length");
            const outLen = string.length >> 1;
            const res = new Uint8Array(outLen);
            for (let i = 0; i < outLen; i++) {
                const hi = hexVal(string.charCodeAt(i * 2));
                const lo = hexVal(string.charCodeAt(i * 2 + 1));
                if (hi === -1 || lo === -1) throw new SyntaxErrorCtor("Invalid hex character");
                res[i] = (hi << 4) | lo;
            }
            return res;
        }
        function setFromBase64(string) {
            const ta = checkU8(this);
            if (typeof string !== "string") throw new TypeErrorCtor("setFromBase64 requires a string");
            const opts = parseFromB64Opts(arguments.length >= 2 ? arguments[1] : undefined);
            validateTA(ta);
            return decodeB64Into(string, opts.alphabet, opts.lastChunkHandling, ta, ta.length);
        }
        function setFromHex(string) {
            const ta = checkU8(this);
            if (typeof string !== "string") throw new TypeErrorCtor("setFromHex requires a string");
            if ((string.length & 1) !== 0) throw new SyntaxErrorCtor("Hex string must have even length");
            const maxPairs = Math.min(ta.length, string.length >> 1);
            let written = 0;
            for (let i = 0; i < maxPairs; i++) {
                const hi = hexVal(string.charCodeAt(i * 2));
                const lo = hexVal(string.charCodeAt(i * 2 + 1));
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
                if (options === null || typeof options !== "object") {
                    throw new TypeErrorCtor("options must be an object");
                }
                const rawAlpha = options.alphabet;
                if (rawAlpha !== undefined) {
                    if (rawAlpha !== "base64" && rawAlpha !== "base64url") {
                        throw new TypeErrorCtor("Invalid base64 alphabet");
                    }
                    alphabet = rawAlpha;
                }
                omitPadding = Boolean(options.omitPadding);
            }
            validateTA(ta);
            const chars = alphabet === "base64url" ? B64_URL : B64_STD;
            const len = ta.length;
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
            const len = ta.length;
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
            const toPrim = p[Symbol.toPrimitive];
            if (toPrim !== undefined && toPrim !== null) {
                if (typeof toPrim !== "function") throw new TypeErrorCtor("@@toPrimitive is not a function");
                const res = fnCall.call(toPrim, p, "string");
                if (isObjLike(res)) throw new TypeErrorCtor("Cannot convert object to primitive value");
                return typeof res === "symbol" ? res : "" + res;
            }
            const ts = p.toString;
            if (typeof ts === "function") {
                const res = fnCall.call(ts, p);
                if (!isObjLike(res)) return typeof res === "symbol" ? res : "" + res;
            }
            const vo = p.valueOf;
            if (typeof vo === "function") {
                const res = fnCall.call(vo, p);
                if (!isObjLike(res)) return typeof res === "symbol" ? res : "" + res;
            }
            throw new TypeErrorCtor("Cannot convert object to primitive value");
        }
        function isDataDesc(d) {
            return d !== undefined && ("value" in d || "writable" in d);
        }
        function isAccessorDesc(d) {
            return d !== undefined && ("get" in d || "set" in d);
        }
        function toPropDesc(Obj) {
            if (!isObjLike(Obj)) throw new TypeErrorCtor("Property description must be an object");
            const desc = {};
            if ("enumerable" in Obj) desc.enumerable = Boolean(Obj.enumerable);
            if ("configurable" in Obj) desc.configurable = Boolean(Obj.configurable);
            if ("value" in Obj) desc.value = Obj.value;
            if ("writable" in Obj) desc.writable = Boolean(Obj.writable);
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
            if ("value" in desc) obj.value = desc.value;
            if ("writable" in desc) obj.writable = desc.writable;
            if ("get" in desc) obj.get = desc.get;
            if ("set" in desc) obj.set = desc.set;
            if ("enumerable" in desc) obj.enumerable = desc.enumerable;
            if ("configurable" in desc) obj.configurable = desc.configurable;
            return obj;
        }
        function isCompatiblePropDesc(extensible, desc, current) {
            if (current === undefined) return extensible;
            if (!("value" in desc) && !("writable" in desc) && !("get" in desc) && !("set" in desc) && !("enumerable" in desc) && !("configurable" in desc)) {
                return true;
            }
            if (!current.configurable) {
                if ("configurable" in desc && desc.configurable) return false;
                if ("enumerable" in desc && Boolean(desc.enumerable) !== Boolean(current.enumerable)) return false;
                if (isDataDesc(desc) || isAccessorDesc(desc)) {
                    if (isDataDesc(current) !== isDataDesc(desc)) return false;
                    if (isDataDesc(current)) {
                        if (!current.writable) {
                            if ("writable" in desc && desc.writable) return false;
                            if ("value" in desc && !Object.is(desc.value, current.value)) return false;
                        }
                    } else {
                        if ("set" in desc && !Object.is(desc.set, current.set)) return false;
                        if ("get" in desc && !Object.is(desc.get, current.get)) return false;
                    }
                }
            }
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
                const ok = Boolean(trap.call(handler, target, key, descObj));
                if (!ok) return false;
                const targetDesc = reflGetOwnPropDesc(target, key);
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
            return origDefProp(O, P, Attributes);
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
                const res = trap.call(handler, target, key);
                if (res !== undefined && !isObjLike(res)) {
                    throw new TypeErrorCtor("'getOwnPropertyDescriptor' on proxy: trap returned neither object nor undefined");
                }
                const targetDesc = reflGetOwnPropDesc(target, key);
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
            return origGetOwnDesc(O, key);
        }

        function objGetOwnPropDesc(O, P) {
            if (O === null || O === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
            const obj = Object(O);
            const key = toPropKey(P);
            const pi = proxyInfo(obj);
            if (pi !== undefined) return reflGetOwnPropDesc(obj, key);
            return origGetOwnDesc(obj, key);
        }

        def(Object, "hasOwn", function hasOwn(O, P) {
            if (O === null || O === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
            const obj = Object(O);
            const key = toPropKey(P);
            return reflGetOwnPropDesc(obj, key) !== undefined;
        }, 2);

        def(Object.prototype, "hasOwnProperty", function hasOwnProperty(V) {
            const key = toPropKey(V);
            if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
            const obj = Object(this);
            return reflGetOwnPropDesc(obj, key) !== undefined;
        }, 1);

        def(Object.prototype, "propertyIsEnumerable", function propertyIsEnumerable(V) {
            const key = toPropKey(V);
            if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
            const obj = Object(this);
            const d = reflGetOwnPropDesc(obj, key);
            return d !== undefined && !!d.enumerable;
        }, 1);

        def(Object.prototype, "isPrototypeOf", function isPrototypeOf(V) {
            if (!isObjLike(V)) return false;
            if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
            const O = Object(this);
            let cur = V;
            while (true) {
                cur = Object.getPrototypeOf(cur);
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
                    defineProperty(thisVal, p, { value: v, writable: true, enumerable: true, configurable: true });
                } else {
                    thisVal[p] = v;
                }
            }
            const tagGet = __vm__.setMeta(function () { return "Iterator"; }, "get [Symbol.toStringTag]", 0, false);
            const tagSet = __vm__.setMeta(function (v) { setterIgnoringProto(this, iterProto, Symbol.toStringTag, v); }, "set [Symbol.toStringTag]", 1, false);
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
                const list = trap.call(handler, target);
                if (!isObjLike(list)) throw new TypeErrorCtor("'ownKeys' on proxy: trap returned non-object");
                const len = Number(list.length) || 0;
                const keys = [];
                const seen = new Set();
                for (let i = 0; i < len; i++) {
                    const k = list[i];
                    if (typeof k !== "string" && typeof k !== "symbol") {
                        throw new TypeErrorCtor("'ownKeys' on proxy: trap result must contain only strings and symbols");
                    }
                    if (seen.has(k)) {
                        throw new TypeErrorCtor("'ownKeys' on proxy: trap returned duplicate key");
                    }
                    seen.add(k);
                    keys.push(k);
                }
                const ext = reflIsExtensible(target);
                const targetKeys = reflOwnKeys(target);
                const targetNonCfg = [];
                const targetCfg = [];
                for (let i = 0; i < targetKeys.length; i++) {
                    const tk = targetKeys[i];
                    const td = reflGetOwnPropDesc(target, tk);
                    if (td !== undefined && !td.configurable) targetNonCfg.push(tk);
                    else if (td !== undefined) targetCfg.push(tk);
                }
                if (ext && targetNonCfg.length === 0) return keys;
                const unchecked = new Set(keys);
                for (let i = 0; i < targetNonCfg.length; i++) {
                    if (!unchecked.has(targetNonCfg[i])) {
                        throw new TypeErrorCtor("'ownKeys' on proxy: trap result did not include non-configurable property");
                    }
                    unchecked.delete(targetNonCfg[i]);
                }
                if (ext) return keys;
                for (let i = 0; i < targetCfg.length; i++) {
                    if (!unchecked.has(targetCfg[i])) {
                        throw new TypeErrorCtor("'ownKeys' on proxy: trap result did not include property of non-extensible target");
                    }
                    unchecked.delete(targetCfg[i]);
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
                for (let i = 0; i < all.length; i++) if (typeof all[i] === "string") out.push(all[i]);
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
                for (let i = 0; i < all.length; i++) if (typeof all[i] === "symbol") out.push(all[i]);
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
                        const d = reflGetOwnPropDesc(O, all[i]);
                        if (d !== undefined && d.enumerable) out.push(all[i]);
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
                const ok = Boolean(trap.call(handler, target, key));
                if (!ok) {
                    const td = reflGetOwnPropDesc(target, key);
                    if (td !== undefined && (!td.configurable || !reflIsExtensible(target))) {
                        throw new TypeErrorCtor("'has' on proxy: trap returned falsish for non-configurable or non-extensible property");
                    }
                }
                return ok;
            }
            return origReflHas(O, key);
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
                const ok = Boolean(trap.call(handler, target, key));
                if (!ok) return false;
                const td = reflGetOwnPropDesc(target, key);
                if (td !== undefined && (!td.configurable || !reflIsExtensible(target))) {
                    throw new TypeErrorCtor("'deleteProperty' on proxy: trap returned truish for non-configurable property");
                }
                return true;
            }
            return origReflDel(O, key);
        }

        function reflGetProto(O) {
            if (!isObjLike(O)) throw new TypeErrorCtor("Reflect.getPrototypeOf called on non-object");
            const pi = proxyInfo(O);
            if (pi === null) throw new TypeErrorCtor("Cannot perform 'getPrototypeOf' on a proxy that has been revoked");
            if (pi !== undefined) {
                const target = pi[0], handler = pi[1];
                const trap = getTrap(handler, "getPrototypeOf");
                if (trap === undefined) return reflGetProto(target);
                const res = trap.call(handler, target);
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
                const ok = Boolean(trap.call(handler, target, proto));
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
                const res = Boolean(trap.call(handler, target));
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

        function reflPreventExtensions(O) {
            if (!isObjLike(O)) throw new TypeErrorCtor("Reflect.preventExtensions called on non-object");
            const pi = proxyInfo(O);
            if (pi === null) throw new TypeErrorCtor("Cannot perform 'preventExtensions' on a proxy that has been revoked");
            if (pi !== undefined) {
                const target = pi[0], handler = pi[1];
                const trap = getTrap(handler, "preventExtensions");
                if (trap === undefined) return reflPreventExtensions(target);
                const ok = Boolean(trap.call(handler, target));
                if (ok && reflIsExtensible(target)) {
                    throw new TypeErrorCtor("'preventExtensions' on proxy: trap returned truish but target is extensible");
                }
                return ok;
            }
            origPrevExt(O);
            return true;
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
                const res = trap.call(handler, target, key, recv);
                const td = reflGetOwnPropDesc(target, key);
                if (td !== undefined && !td.configurable) {
                    if (isDataDesc(td) && !td.writable && !Object.is(res, td.value)) {
                        throw new TypeErrorCtor("'get' on proxy: property is read-only and non-configurable but trap did not return its actual value");
                    }
                    if (isAccessorDesc(td) && td.get === undefined && res !== undefined) {
                        throw new TypeErrorCtor("'get' on proxy: property is non-configurable getter-less accessor but trap did not return undefined");
                    }
                }
                return res;
            }
            return origReflGet(O, key, recv);
        }

        function ordinarySetWithOwnDesc(O, P, V, Receiver, ownDesc) {
            if (ownDesc === undefined) {
                const parent = reflGetProto(O);
                if (parent !== null) {
                    return reflSet(parent, P, V, Receiver);
                }
                ownDesc = { value: undefined, writable: true, enumerable: true, configurable: true };
            }
            if (isDataDesc(ownDesc)) {
                if (!ownDesc.writable) return false;
                if (!isObjLike(Receiver)) return false;
                const existing = reflGetOwnPropDesc(Receiver, P);
                if (existing !== undefined) {
                    if (isAccessorDesc(existing)) return false;
                    if (!existing.writable) return false;
                    return reflDefineProperty(Receiver, P, { value: V });
                }
                return reflDefineProperty(Receiver, P, { value: V, writable: true, enumerable: true, configurable: true });
            }
            const setter = ownDesc.set;
            if (setter === undefined) return false;
            setter.call(Receiver, V);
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
                const ok = Boolean(trap.call(handler, target, key, V, recv));
                if (!ok) return false;
                const td = reflGetOwnPropDesc(target, key);
                if (td !== undefined && !td.configurable) {
                    if (isDataDesc(td) && !td.writable && !Object.is(V, td.value)) {
                        throw new TypeErrorCtor("'set' on proxy: trap returned truish for read-only non-configurable property with different value");
                    }
                    if (isAccessorDesc(td) && td.set === undefined) {
                        throw new TypeErrorCtor("'set' on proxy: trap returned truish for setter-less non-configurable property");
                    }
                }
                return true;
            }
            if (vmIsModuleNs(O)) return false;
            const ownDesc = origGetOwnDesc(O, key);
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
        __vm__.defineRootHook("[proxyDelete]", proxyDeleteStrict);
        __vm__.defineRootHook("[defineField]", function (obj, key, val) {
            defineProperty(obj, key, { value: val, writable: true, enumerable: true, configurable: true });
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
                    if (!reflDefineProperty(O, keys[i], { configurable: false })) {
                        throw new TypeErrorCtor("Cannot redefine property");
                    }
                }
            } else {
                for (let i = 0; i < keys.length; i++) {
                    const k = keys[i];
                    const cur = reflGetOwnPropDesc(O, k);
                    if (cur !== undefined) {
                        const desc = isAccessorDesc(cur) ? { configurable: false } : { configurable: false, writable: false };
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
                const d = reflGetOwnPropDesc(O, keys[i]);
                if (d !== undefined) {
                    if (d.configurable) return false;
                    if (level === "frozen" && isDataDesc(d) && d.writable) return false;
                }
            }
            return true;
        }

        function objFreeze(O) {
            if (!isObjLike(O)) return O;
            if (proxyInfo(O) !== undefined) {
                if (!setIntegrityLevel(O, "frozen")) throw new TypeErrorCtor("Cannot freeze proxy");
                return O;
            }
            return origFreeze(O);
        }

        function objSeal(O) {
            if (!isObjLike(O)) return O;
            if (proxyInfo(O) !== undefined) {
                if (!setIntegrityLevel(O, "sealed")) throw new TypeErrorCtor("Cannot seal proxy");
                return O;
            }
            return origSeal(O);
        }

        function objIsFrozen(O) {
            if (!isObjLike(O)) return true;
            if (proxyInfo(O) !== undefined) return testIntegrityLevel(O, "frozen");
            return origIsFrozen(O);
        }

        function objIsSealed(O) {
            if (!isObjLike(O)) return true;
            if (proxyInfo(O) !== undefined) return testIntegrityLevel(O, "sealed");
            return origIsSealed(O);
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
})();
