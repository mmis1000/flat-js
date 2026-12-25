// `Object`, `Function`, `Error` and `Date`

// --- legacy __defineGetter__/__defineSetter__/__lookupGetter__/__lookupSetter__ ---

def(Object.prototype, "__defineGetter__", function __defineGetter__(P, getter) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    if (!isCallable(getter)) throw new TypeErrorCtor("Getter must be a function");
    full.defineProperty(ObjectCtor(this), toKey(P), { __proto__: null, get: getter, enumerable: true, configurable: true });
});

def(Object.prototype, "__defineSetter__", function __defineSetter__(P, setter) {
    if (this === null || this === undefined) throw new TypeErrorCtor("Cannot convert undefined or null to object");
    if (!isCallable(setter)) throw new TypeErrorCtor("Setter must be a function");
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

// --- Function.prototype[Symbol.hasInstance] (ES262 20.2.3.6) ---
if (typeof Symbol.hasInstance !== "undefined") {
    const vmBoundTarget = __vm__.boundTarget;
    const hasInstFn = __vm__.setMeta(function (V) {
        const F = this;
        if (!isCallable(F)) return false;
        const bound = vmBoundTarget(F);
        if (bound !== undefined) return V instanceof bound;
        if (!isObj(V)) return false;
        const P = F.prototype;
        if (!isObj(P)) {
            throw new TypeErrorCtor("Function has non-object prototype in instanceof check");
        }
        let O = V;
        while (true) {
            O = objectGetPrototypeOf(O);
            if (O === null) return false;
            if (P === O) return true;
        }
    }, "[Symbol.hasInstance]", 1, false);
    // For `V instanceof this` if `this` has no such method
    __vm__.defineRootHook("[ordinaryHasInstance]", function (V) {
        if (!isCallable(this)) throw new TypeErrorCtor("Right-hand side of 'instanceof' is not callable");
        return vmCall(hasInstFn, this, V);
    });
    defineProperty(Function.prototype, Symbol.hasInstance, {
        value: hasInstFn,
        writable: false,
        enumerable: false,
        configurable: false,
    });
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
    if (!isObj(this)) {
        throw new TypeErrorCtor("Date.prototype[Symbol.toPrimitive] called on non-object");
    }
    let tryFirst;
    if (hint === "string" || hint === "default") tryFirst = "string";
    else if (hint === "number") tryFirst = "number";
    else throw new TypeErrorCtor("Invalid hint" + (typeof hint === "string" ? ": " + hint : ""));
    const order = tryFirst === "string" ? ["toString", "valueOf"] : ["valueOf", "toString"];
    for (let i = 0; i < 2; i++) {
        const m = this[order[i]];
        if (isCallable(m)) {
            const res = vmCall(m, this);
            if (!isObj(res)) return res;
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
