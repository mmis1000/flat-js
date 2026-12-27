// `Iterator` and its helpers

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
            if (!isObj(obj)) throw new TypeErrorCtor("Value is not an iterator");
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
    const wrapState = __vm__.states.iteratorWrapper || (__vm__.states.iteratorWrapper = new WeakMap());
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
        for (let i = 0; i < recs.length; i++) createData(open, i, recs[i]);
        const drop = (rec) => {
            let n = 0;
            let found = false;
            for (let i = 0; i < open.length; i++) {
                if (!found && open[i] === rec) found = true;
                else createData(open, n++, open[i]);
            }
            open.length = n;
        };
        // stepValue that closes the other iterators when this one fails
        const advance = (rec, wantValue) => {
            try {
                const step = step1(rec.next, rec.iter);
                if (step.done) {
                    drop(rec);
                    return DONE;
                }
                return wantValue ? step.value : undefined;
            } catch (e) {
                drop(rec);
                closeAllQuietly(itersOf(open));
                throw e;
            }
        };
        const mismatch = () => {
            closeAllQuietly(itersOf(open));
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
                            closeAll(itersOf(open));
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
        }, () => closeAll(itersOf(open)));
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
            if (!isCallable(method)) throw new TypeErrorCtor("Iterator.concat argument is not iterable");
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
    const helperState = __vm__.states.iteratorHelper || (__vm__.states.iteratorHelper = new WeakMap());
    def(iterHelperProto, "next", function next() {
        const st = isObj(this) ? vmCall(weakGet, helperState, this) : undefined;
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
        const st = isObj(this) ? vmCall(weakGet, helperState, this) : undefined;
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
        if (!isCallable(mapper)) {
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
        if (!isCallable(predicate)) {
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
            const n = +limit;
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
            const n = +limit;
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

    const MAX_SAFE_INTEGER = 9007199254740991;
    const MAX_PART = 4294967295;
    // The size of the arrays that `chunks` and `windows` make
    function checkPartSize(iter, size) {
        let error;
        if (typeof size !== "number" || size % 1 !== 0) error = new TypeErrorCtor("The size must be an integer");
        else if (size < 1 || size > MAX_PART) error = new RangeErrorCtor("The size must be from 1 to " + MAX_PART);
        else return;
        closeQuietly(iter);
        throw error;
    }
    function copyFrom(list, start) {
        const out = [];
        for (let i = start; i < list.length; i++) createData(out, i - start, list[i]);
        return out;
    }
    // The iterator is at its end, but `part` is still to be given out
    function lastPart(st, part) {
        st.onReturn = null;
        st.step = () => {
            st.done = true;
            return finished();
        };
        return { value: part, done: false };
    }

    def(iterProto, "chunks", function chunks(chunkSize) {
        if (!isObj(this)) throw new TypeErrorCtor("Iterator.prototype.chunks requires an object receiver");
        const iter = this;
        checkPartSize(iter, chunkSize);
        const next = iter.next;
        return makeIterHelper((st) => {
            const part = [];
            while (part.length < chunkSize) {
                const step = step1(next, iter);
                if (step.done) {
                    if (part.length !== 0) return lastPart(st, part);
                    st.done = true;
                    return finished();
                }
                createData(part, part.length, step.value);
            }
            return { value: part, done: false };
        }, () => closeIter(iter));
    }, 1);

    def(iterProto, "windows", function windows(windowSize, undersized) {
        if (!isObj(this)) throw new TypeErrorCtor("Iterator.prototype.windows requires an object receiver");
        const iter = this;
        checkPartSize(iter, windowSize);
        if (undersized !== undefined && undersized !== "only-full" && undersized !== "allow-partial") {
            closeQuietly(iter);
            throw new TypeErrorCtor("undersized must be 'only-full' or 'allow-partial'");
        }
        const next = iter.next;
        let last = [];
        return makeIterHelper((st) => {
            while (true) {
                const step = step1(next, iter);
                if (step.done) {
                    if (undersized === "allow-partial" && last.length !== 0 && last.length < windowSize) return lastPart(st, last);
                    st.done = true;
                    return finished();
                }
                const value = step.value;
                if (last.length === windowSize) last = copyFrom(last, 1);
                createData(last, last.length, value);
                if (last.length === windowSize) return { value: copyFrom(last, 0), done: false };
            }
        }, () => closeIter(iter));
    }, 1);

    def(iterProto, "includes", function includes(searchElement, skippedElements) {
        if (!isObj(this)) throw new TypeErrorCtor("Iterator.prototype.includes requires an object receiver");
        const toSkip = skippedElements === undefined ? 0 : skippedElements;
        let error;
        if (typeof toSkip !== "number" || (toSkip % 1 !== 0 && toSkip !== Infinity && toSkip !== -Infinity)) {
            error = new TypeErrorCtor("skippedElements must be an integer or infinite");
        } else if (toSkip < 0 || (toSkip > MAX_SAFE_INTEGER && toSkip !== Infinity)) {
            error = new RangeErrorCtor("skippedElements is out of range");
        }
        if (error !== undefined) {
            closeQuietly(this);
            throw error;
        }
        const next = this.next;
        let skipped = 0;
        while (true) {
            const step = step1(next, this);
            if (step.done) return false;
            const v = step.value;
            if (skipped < toSkip) {
                skipped++;
            } else if (v === searchElement || (v !== v && searchElement !== searchElement)) {
                closeIter(this);
                return true;
            }
        }
    }, 1);

    def(iterProto, "join", function join(separator) {
        if (!isObj(this)) throw new TypeErrorCtor("Iterator.prototype.join requires an object receiver");
        const textOf = (value) => {
            try {
                return toStr(value);
            } catch (e) {
                closeQuietly(this);
                throw e;
            }
        };
        const between = separator === undefined ? "," : textOf(separator);
        const next = this.next;
        let out = "";
        let isFirst = true;
        while (true) {
            const step = step1(next, this);
            if (step.done) return out;
            const v = step.value;
            if (isFirst) isFirst = false;
            else out += between;
            if (v !== undefined && v !== null) out += textOf(v);
        }
    }, 1);

    def(iterProto, "flatMap", function flatMap(mapper) {
        if (!isObj(this)) throw new TypeErrorCtor("Iterator.prototype.flatMap requires an object receiver");
        const iter = this;
        if (!isCallable(mapper)) {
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
                    if (!isObj(mapped)) {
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
        if (!isCallable(reducer)) {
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
        if (!isCallable(fn)) {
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
        if (!isCallable(predicate)) {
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
        if (!isCallable(predicate)) {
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
        if (!isCallable(predicate)) {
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

// --- %IteratorPrototype%[@@dispose] & %AsyncIteratorPrototype%[@@asyncDispose] ---
if (typeof Symbol.dispose !== "undefined") {
    def(Iterator.prototype, Symbol.dispose, function dispose() {
        const ret = this.return;
        if (ret !== undefined && ret !== null) {
            if (!isCallable(ret)) throw new TypeErrorCtor("return is not a function");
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
                if (!isCallable(ret)) {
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
