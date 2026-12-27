// `Promise`

// --- Promise.try, Promise.resolve/reject, Promise.prototype.catch/finally, Promise.all/race/allSettled/any ---
function newPromiseCapability(C) {
    if (!isCallable(C)) {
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
    if (!isCallable(resFn) || !isCallable(rejFn)) {
        throw new TypeErrorCtor("Promise resolve or reject function is not callable");
    }
    return { promise: promise, resolve: resFn, reject: rejFn };
}

def(PromiseCtor, "try", function tryFn(callbackfn) {
    if (!isObj(this)) {
        throw new TypeErrorCtor("Promise.try requires a constructor receiver");
    }
    const args = [];
    for (let i = 1; i < arguments.length; i++) vmCall(arrPush, args, arguments[i]);
    let val;
    try {
        val = rApply(callbackfn, undefined, args);
    } catch (e) {
        const cap = newPromiseCapability(this);
        rApply(cap.reject, undefined, [e]);
        return cap.promise;
    }
    return rApply(promiseResolveFn, this, [val]);
});

def(PromiseCtor, "resolve", function resolve(x) {
    if (!isObj(this)) {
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
// AsyncGeneratorAwaitReturn
const { drainAsyncGenerator } = __vm__;
__vm__.defineRootHook("[asyncGenReturn]", (request) => {
    const generator = request[0], resolve = request[1], reject = request[2];
    const finish = (settle, value) => {
        settle(value);
        drainAsyncGenerator(generator);
    };
    let p;
    try {
        p = rApply(promiseResolveFn, PromiseCtor, [request[4]]);
    } catch (e) {
        finish(reject, e);
        return request[3];
    }
    vmThen(p, (value) => finish(resolve, { value, done: true }), (e) => finish(reject, e));
    return request[3];
});
// Calls an executor of `new Promise` that is no ordinary function
__vm__.defineRootHook("[runExecutor]", (resolve, reject, executor) => {
    executor(resolve, reject);
});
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
    if (!isCallable(method)) throw new TypeErrorCtor("Value is not async iterable");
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
        if (isCallable(handler)) {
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
    if (!isObj(this)) {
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
    if (!isObj(promise)) {
        throw new TypeErrorCtor("Promise.prototype.finally requires an object receiver");
    }
    const C = speciesConstructor(promise, PromiseCtor);
    if (!isCallable(onFinally)) {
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
        if (!isCallable(promiseResolve)) {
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
                if (remaining === 0) return rApply(cap.resolve, undefined, [values]);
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
        if (!isCallable(promiseResolve)) {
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
        if (!isCallable(promiseResolve)) {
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
                if (remaining === 0) return rApply(cap.resolve, undefined, [values]);
            };
            const onRejected = (r) => {
                if (alreadyCalled) return;
                alreadyCalled = true;
                defineProperty(values, curIdx, { __proto__: null, value: { status: "rejected", reason: r }, writable: true, enumerable: true, configurable: true });
                remaining--;
                if (remaining === 0) return rApply(cap.resolve, undefined, [values]);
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
        if (!isCallable(promiseResolve)) {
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
                if (remaining === 0) return rApply(cap.reject, undefined, [allRejected(errors)]);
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

// --- Promise.allKeyed & Promise.allSettledKeyed (TC39 await-dictionary) ---
def(PromiseCtor, "allKeyed", function allKeyed(promises) {
    const C = this;
    const cap = newPromiseCapability(C);
    try {
        if (!isObj(promises)) {
            throw new TypeErrorCtor("Promise.allKeyed requires an object");
        }
        const resolveMethod = C.resolve;
        if (!isCallable(resolveMethod)) throw new TypeErrorCtor("Promise.resolve is not a function");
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
                if (remaining === 0) return rApply(cap.resolve, undefined, [result]);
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
        if (!isObj(promises)) {
            throw new TypeErrorCtor("Promise.allSettledKeyed requires an object");
        }
        const resolveMethod = C.resolve;
        if (!isCallable(resolveMethod)) throw new TypeErrorCtor("Promise.resolve is not a function");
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
                if (remaining === 0) return rApply(cap.resolve, undefined, [result]);
            };
            const onRejected = function (r) {
                if (alreadyCalled) return;
                alreadyCalled = true;
                result[key] = { status: "rejected", reason: r };
                remaining--;
                if (remaining === 0) return rApply(cap.resolve, undefined, [result]);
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
