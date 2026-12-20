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

    // --- ES2025 Iterator.prototype Helpers ---
    if (iterProto) {
        function makeIterHelper(gen) {
            return gen;
        }
        def(iterProto, "map", function map(mapper) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.map requires an object receiver");
            if (typeof mapper !== "function") throw new TypeErrorCtor("mapper is not a function");
            const iter = this;
            return makeIterHelper((function* () {
                let i = 0;
                while (true) {
                    const step = iter.next();
                    if (step.done) return;
                    yield mapper(step.value, i++);
                }
            })());
        });

        def(iterProto, "filter", function filter(predicate) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.filter requires an object receiver");
            if (typeof predicate !== "function") throw new TypeErrorCtor("predicate is not a function");
            const iter = this;
            return makeIterHelper((function* () {
                let i = 0;
                while (true) {
                    const step = iter.next();
                    if (step.done) return;
                    if (predicate(step.value, i++)) yield step.value;
                }
            })());
        });

        def(iterProto, "take", function take(limit) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.take requires an object receiver");
            const n = Number(limit);
            if (n !== n || n < 0) throw new RangeErrorCtor("limit must be a non-negative number");
            const intLimit = n === Infinity ? Infinity : n - (n % 1);
            const iter = this;
            return makeIterHelper((function* () {
                let remaining = intLimit;
                while (remaining > 0) {
                    remaining--;
                    const step = iter.next();
                    if (step.done) return;
                    yield step.value;
                }
            })());
        });

        def(iterProto, "drop", function drop(limit) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.drop requires an object receiver");
            const n = Number(limit);
            if (n !== n || n < 0) throw new RangeErrorCtor("limit must be a non-negative number");
            const intLimit = n === Infinity ? Infinity : n - (n % 1);
            const iter = this;
            return makeIterHelper((function* () {
                let remaining = intLimit;
                while (remaining > 0) {
                    remaining--;
                    const step = iter.next();
                    if (step.done) return;
                }
                while (true) {
                    const step = iter.next();
                    if (step.done) return;
                    yield step.value;
                }
            })());
        });

        def(iterProto, "flatMap", function flatMap(mapper) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.flatMap requires an object receiver");
            if (typeof mapper !== "function") throw new TypeErrorCtor("mapper is not a function");
            const iter = this;
            return makeIterHelper((function* () {
                let i = 0;
                while (true) {
                    const step = iter.next();
                    if (step.done) return;
                    const mapped = mapper(step.value, i++);
                    if (mapped == null || typeof mapped !== "object") {
                        throw new TypeErrorCtor("Iterator.prototype.flatMap mapper must return an iterable");
                    }
                    yield* mapped;
                }
            })());
        });

        def(iterProto, "reduce", function reduce(reducer) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.reduce requires an object receiver");
            if (typeof reducer !== "function") throw new TypeErrorCtor("reducer is not a function");
            let acc;
            let i = 0;
            if (arguments.length >= 2) {
                acc = arguments[1];
            } else {
                const first = this.next();
                if (first.done) throw new TypeErrorCtor("Reduce of empty iterator with no initial value");
                acc = first.value;
                i = 1;
            }
            while (true) {
                const step = this.next();
                if (step.done) return acc;
                acc = reducer(acc, step.value, i++);
            }
        });

        def(iterProto, "forEach", function forEach(fn) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.forEach requires an object receiver");
            if (typeof fn !== "function") throw new TypeErrorCtor("fn is not a function");
            let i = 0;
            while (true) {
                const step = this.next();
                if (step.done) return undefined;
                fn(step.value, i++);
            }
        });

        def(iterProto, "some", function some(predicate) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.some requires an object receiver");
            if (typeof predicate !== "function") throw new TypeErrorCtor("predicate is not a function");
            let i = 0;
            while (true) {
                const step = this.next();
                if (step.done) return false;
                if (predicate(step.value, i++)) return true;
            }
        });

        def(iterProto, "every", function every(predicate) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.every requires an object receiver");
            if (typeof predicate !== "function") throw new TypeErrorCtor("predicate is not a function");
            let i = 0;
            while (true) {
                const step = this.next();
                if (step.done) return true;
                if (!predicate(step.value, i++)) return false;
            }
        });

        def(iterProto, "find", function find(predicate) {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.find requires an object receiver");
            if (typeof predicate !== "function") throw new TypeErrorCtor("predicate is not a function");
            let i = 0;
            while (true) {
                const step = this.next();
                if (step.done) return undefined;
                if (predicate(step.value, i++)) return step.value;
            }
        });

        def(iterProto, "toArray", function toArray() {
            if (this == null || typeof this !== "object") throw new TypeErrorCtor("Iterator.prototype.toArray requires an object receiver");
            const out = [];
            while (true) {
                const step = this.next();
                if (step.done) return out;
                out.push(step.value);
            }
        });
    }
})();
