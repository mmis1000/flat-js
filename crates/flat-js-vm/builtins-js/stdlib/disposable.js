// Explicit resource management

// --- DisposableStack (ES2025 Explicit Resource Management, private WeakMap state) ---
if (typeof DisposableStack === "function") {
    const dsState = __vm__.states.disposableStack || (__vm__.states.disposableStack = new WeakMap());
    const dsProto = DisposableStack.prototype;
    const DisposableStackCtor = function DisposableStack() {
        if (new.target === undefined) throw new TypeErrorCtor("Constructor DisposableStack requires 'new'");
        const obj = objectCreate(protoFor(new.target, dsProto));
        vmCall(weakSet, dsState, obj, { disposed: false, stack: [] });
        return obj;
    };
    __vm__.setMeta(DisposableStackCtor, "DisposableStack", 0, true);
    defineProperty(DisposableStackCtor, "prototype", { value: dsProto, writable: false, enumerable: false, configurable: false });
    defineProperty(dsProto, "constructor", { value: DisposableStackCtor, writable: true, enumerable: false, configurable: true });
    defineProperty(dsProto, Symbol.toStringTag, { value: "DisposableStack", writable: false, enumerable: false, configurable: true });

    function getDsState(self, name) {
        const st = isObj(self) ? vmCall(weakGet, dsState, self) : undefined;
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
        // Reading the method can move the resources to another stack
        const { stack } = st;
        if (!isObj(value)) throw new TypeErrorCtor("DisposableStack.prototype.use requires an object or null/undefined");
        const method = value[symDispose];
        if (!isCallable(method)) throw new TypeErrorCtor("Object is not disposable");
        vmCall(arrPush, stack, { value: value, method: method });
        return value;
    }, 1);

    def(dsProto, "adopt", function adopt(value, onDispose) {
        const st = getDsState(this, "adopt");
        if (st.disposed) throw new ReferenceErrorCtor("DisposableStack has already been disposed");
        if (!isCallable(onDispose)) throw new TypeErrorCtor("onDispose is not a function");
        vmCall(arrPush, st.stack, { value: undefined, method: function () { return onDispose(value); } });
        return value;
    }, 2);

    def(dsProto, "defer", function defer(onDispose) {
        const st = getDsState(this, "defer");
        if (st.disposed) throw new ReferenceErrorCtor("DisposableStack has already been disposed");
        if (!isCallable(onDispose)) throw new TypeErrorCtor("onDispose is not a function");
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
    const adsState = __vm__.states.asyncDisposableStack || (__vm__.states.asyncDisposableStack = new WeakMap());
    const adsProto = AsyncDisposableStack.prototype;
    const AsyncDisposableStackCtor = function AsyncDisposableStack() {
        if (new.target === undefined) throw new TypeErrorCtor("Constructor AsyncDisposableStack requires 'new'");
        const obj = objectCreate(protoFor(new.target, adsProto));
        vmCall(weakSet, adsState, obj, { disposed: false, stack: [] });
        return obj;
    };
    __vm__.setMeta(AsyncDisposableStackCtor, "AsyncDisposableStack", 0, true);
    defineProperty(AsyncDisposableStackCtor, "prototype", { value: adsProto, writable: false, enumerable: false, configurable: false });
    defineProperty(adsProto, "constructor", { value: AsyncDisposableStackCtor, writable: true, enumerable: false, configurable: true });
    defineProperty(adsProto, Symbol.toStringTag, { value: "AsyncDisposableStack", writable: false, enumerable: false, configurable: true });

    const getAdsState = function (recv, name) {
        const st = isObj(recv) ? vmCall(weakGet, adsState, recv) : undefined;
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
        if (!isObj(value)) {
            throw new TypeErrorCtor("AsyncDisposableStack.prototype.use requires an object or null/undefined");
        }
        const { stack } = st;
        let method = value[symAsyncDispose];
        let isSync = false;
        if (method === undefined || method === null) {
            method = value[symDispose];
            isSync = true;
        }
        if (!isCallable(method)) {
            throw new TypeErrorCtor("Object is not async disposable");
        }
        vmCall(arrPush, stack, { value: value, method: method, isSync: isSync });
        return value;
    }, 1);

    def(adsProto, "adopt", function adopt(value, onDisposeAsync) {
        const st = getAdsState(this, "adopt");
        if (st.disposed) throw new ReferenceErrorCtor("AsyncDisposableStack has already been disposed");
        if (!isCallable(onDisposeAsync)) {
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
        if (!isCallable(onDisposeAsync)) {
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
                    try {
                        res = vmCall(item.method, item.value);
                        if (item.isSync) res = undefined;
                    } catch (e) {
                        if (!item.isSync) throw e;
                        res = new PromiseCtor((_, reject) => reject(e));
                    }
                    hasAwaited = true;
                    res = vmCall(resolvePromise, PromiseCtor, res);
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
