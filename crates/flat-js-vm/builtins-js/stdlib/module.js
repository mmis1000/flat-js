// `import()` and `ShadowRealm`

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
            if (!isObj(options)) {
                reject(new TypeErrorCtor("Import options must be an object"));
                return;
            }
            const attrs = options.with;
            if (attrs !== undefined) {
                if (!isObj(attrs)) {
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
        if (isCallable(testLoader)) {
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
    if (!isCallable(v)) throw new TypeErrorCtor("Only primitive values and functions can leave their ShadowRealm");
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
