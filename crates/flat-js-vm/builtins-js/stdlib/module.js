// `import()` and `ShadowRealm`

// --- Dynamic import hooks: [import], [import.source], [import.defer] ---
const vmModInfo = __vm__.modInfo;
const vmModSetStatus = __vm__.modSetStatus;
const vmModSetDeferredNs = __vm__.modSetDeferredNs;
const vmExecModBody = __vm__.execModBody;
// The Cyclic Module Records of the modules whose evaluation started, by handle
const modRecords = Object.create(null);
const MOD_LINKED = 0;
const MOD_EVALUATING = 1;
const MOD_EVALUATING_ASYNC = 2;
const MOD_EVALUATED = 3;
let modAsyncCount = 0;

function moduleRecord(mid) {
    if (mid in modRecords) return modRecords[mid];
    // A host can evaluate modules too. Such a module counts as evaluated here.
    const info = vmModInfo(mid);
    return {
        __proto__: null,
        id: mid,
        state: info[0] === 0 ? MOD_LINKED : MOD_EVALUATED,
        failed: info[0] === 3,
        error: info[5],
        hasTLA: info[1],
        deps: info[2],
        // Position in the depth-first search, and the lowest one that the module gets to
        index: 0,
        low: 0,
        // The module that the search entered first of those in a cycle
        root: undefined,
        // [[AsyncEvaluationOrder]]. 0 is for a module that is not or no longer asynchronous.
        order: 0,
        pending: 0,
        parents: [],
        promise: undefined,
        resolve: undefined,
        reject: undefined,
    };
}
function moduleDone(m) {
    m.order = 0;
    m.state = MOD_EVALUATED;
    vmModSetStatus(m.id, 2, undefined);
}
function moduleFailed(m, error) {
    m.order = 0;
    m.state = MOD_EVALUATED;
    m.failed = true;
    m.error = error;
    vmModSetStatus(m.id, 3, error);
}

function waitForAll(promises) {
    return new PromiseCtor((resolve, reject) => {
        let remaining = promises.length;
        if (remaining === 0) resolve(undefined);
        for (let i = 0; i < promises.length; i++) promiseThen(promises[i], () => { if (--remaining === 0) resolve(undefined); }, reject);
    });
}
function executeAsyncModule(m) {
    promiseThen(vmExecModBody(m.id), () => asyncModuleFulfilled(m), (error) => asyncModuleRejected(m, error));
}
// Adds the modules that waited for `m` only to `list`, which is in the order of their evaluation
function gatherAvailableAncestors(m, list) {
    for (let i = 0; i < m.parents.length; i++) {
        const parent = m.parents[i];
        if (vmCall(arrIndexOf, list, parent) !== -1 || parent.root.failed) continue;
        if (--parent.pending !== 0) continue;
        let at = list.length;
        vmCall(arrPush, list, parent);
        for (; at > 0 && list[at - 1].order > parent.order; at--) list[at] = list[at - 1];
        list[at] = parent;
        if (!parent.hasTLA) gatherAvailableAncestors(parent, list);
    }
}
function asyncModuleFulfilled(m) {
    if (m.state === MOD_EVALUATED) return;
    moduleDone(m);
    if (m.promise !== undefined) (0, m.resolve)(undefined);
    const list = [];
    gatherAvailableAncestors(m, list);
    for (let i = 0; i < list.length; i++) {
        const ancestor = list[i];
        if (ancestor.state === MOD_EVALUATED) continue;
        if (ancestor.hasTLA) {
            executeAsyncModule(ancestor);
            continue;
        }
        try {
            vmExecModBody(ancestor.id);
        } catch (e) {
            asyncModuleRejected(ancestor, e);
            continue;
        }
        moduleDone(ancestor);
        if (ancestor.promise !== undefined) (0, ancestor.resolve)(undefined);
    }
}
function asyncModuleRejected(m, error) {
    if (m.state === MOD_EVALUATED) return;
    moduleFailed(m, error);
    if (m.promise !== undefined) (0, m.reject)(error);
    for (let i = 0; i < m.parents.length; i++) asyncModuleRejected(m.parents[i], error);
}
function readyForSyncExecution(mid, seen) {
    if (mid in seen) return true;
    seen[mid] = true;
    const { state, hasTLA, deps } = moduleRecord(mid);
    if (state === MOD_EVALUATED) return true;
    if (state !== MOD_LINKED || hasTLA) return false;
    for (let i = 0; i < deps.length; i++) if (!readyForSyncExecution(deps[i], seen)) return false;
    return true;
}
// Evaluates a module that was imported with `import defer`, when its namespace is used
function evaluateDeferred(mid) {
    let m = moduleRecord(mid);
    if (m.state === MOD_EVALUATED && !m.failed) return;
    if (!readyForSyncExecution(mid, objectCreate(null))) {
        throw new TypeErrorCtor("Cannot evaluate a deferred module that is still evaluating or has top-level await");
    }
    const ignore = () => {};
    promiseThen(evaluateModule(mid), ignore, ignore);
    m = moduleRecord(mid);
    if (m.failed) throw m.error;
}
// Evaluates a module, or what can not be deferred of it, and settles with its namespace
function importNamespace(kind, mid, resolve, reject) {
    const info = vmModInfo(mid);
    let job;
    if (kind === "defer") {
        const jobs = [];
        for (let i = 0; i < info[6].length; i++) vmCall(arrPush, jobs, evaluateModule(info[6][i]));
        job = waitForAll(jobs);
    } else {
        job = evaluateModule(mid);
    }
    promiseThen(job, () => resolve(kind === "defer" ? deferredNs(mid) : info[3]), reject);
}
// Evaluate() of a Cyclic Module Record
function evaluateModule(mid) {
    let m = moduleRecord(mid);
    if (m.root !== undefined && m.state !== MOD_EVALUATING) m = m.root;
    if (m.promise !== undefined) return m.promise;
    m.promise = new PromiseCtor((resolve, reject) => {
        m.resolve = resolve;
        m.reject = reject;
    });
    const stack = [];
    try {
        innerModuleEvaluation(m, stack, 0);
        if (m.state === MOD_EVALUATED) (0, m.resolve)(undefined);
    } catch (e) {
        for (let i = 0; i < stack.length; i++) moduleFailed(stack[i], e);
        (0, m.reject)(e);
    }
    return m.promise;
}
function innerModuleEvaluation(m, stack, index) {
    if (m.failed) throw m.error;
    if (m.state !== MOD_LINKED) return index;
    modRecords[m.id] = m;
    m.state = MOD_EVALUATING;
    vmModSetStatus(m.id, 1, undefined);
    m.index = m.low = index++;
    vmCall(arrPush, stack, m);
    const deps = m.deps;
    for (let i = 0; i < deps.length; i++) {
        let dep = moduleRecord(deps[i]);
        index = innerModuleEvaluation(dep, stack, index);
        if (dep.state === MOD_EVALUATING) {
            m.low = mathMin(m.low, dep.low);
        } else if (dep.root !== undefined) {
            dep = dep.root;
            if (dep.failed) throw dep.error;
        }
        if (dep.order !== 0) {
            m.pending++;
            vmCall(arrPush, dep.parents, m);
        }
    }
    if (m.pending > 0 || m.hasTLA) {
        m.order = ++modAsyncCount;
        if (m.pending === 0) executeAsyncModule(m);
    } else {
        vmExecModBody(m.id);
    }
    if (m.low === m.index) {
        let member;
        do {
            member = vmCall(arrPop, stack);
            member.root = m;
            if (member.order === 0) {
                moduleDone(member);
            } else {
                member.state = MOD_EVALUATING_ASYNC;
                vmModSetStatus(member.id, 1, undefined);
            }
        } while (member !== m);
    }
    return index;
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
                let unknown = undefined;
                for (let i = 0; i < keys.length; i++) {
                    const k = keys[i];
                    if (typeof k !== "string") continue;
                    const desc = reflectGetOwnPropertyDescriptor(attrs, k);
                    if (desc === undefined || !desc.enumerable) continue;
                    const v = attrs[k];
                    if (typeof v !== "string") valid = false;
                    else if (k === "type") attrType = v;
                    else unknown = k;
                }
                if (!valid) {
                    reject(new TypeErrorCtor("Import attribute value must be a string"));
                    return;
                }
                if (unknown !== undefined) {
                    reject(new TypeErrorCtor("Import attribute '" + unknown + "' is not supported"));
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
