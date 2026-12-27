// The functions of `Object` and `Reflect` with support for proxies. Last, because it replaces some of what the files before it define.

// --- Full ES262 Proxy trap dispatch for Object.* / Reflect.* / `in` ---
{
    // [target, handler, unchecked] of a proxy, null if it was revoked, and undefined for other objects.
    // The traps of an unchecked proxy may contradict the target, but their results still need the right type.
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
        if (!isCallable(trap)) {
            throw new TypeErrorCtor("Proxy trap '" + trapName + "' is not a function");
        }
        return trap;
    }
    function toPropKey(p) {
        if (typeof p === "string" || typeof p === "symbol") return p;
        if (!isObj(p)) return "" + p;
        const toPrim = p[symToPrimitive];
        if (toPrim !== undefined && toPrim !== null) {
            if (!isCallable(toPrim)) throw new TypeErrorCtor("@@toPrimitive is not a function");
            const res = vmCall(toPrim, p, "string");
            if (isObj(res)) throw new TypeErrorCtor("Cannot convert object to primitive value");
            return typeof res === "symbol" ? res : "" + res;
        }
        const ts = p.toString;
        if (isCallable(ts)) {
            const res = vmCall(ts, p);
            if (!isObj(res)) return typeof res === "symbol" ? res : "" + res;
        }
        const vo = p.valueOf;
        if (isCallable(vo)) {
            const res = vmCall(vo, p);
            if (!isObj(res)) return typeof res === "symbol" ? res : "" + res;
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
        if (!isObj(Obj)) throw new TypeErrorCtor("Property description must be an object");
        const desc = { __proto__: null };
        if ("enumerable" in Obj) desc.enumerable = !!Obj.enumerable;
        if ("configurable" in Obj) desc.configurable = !!Obj.configurable;
        if ("value" in Obj) desc.value = Obj.value;
        if ("writable" in Obj) desc.writable = !!Obj.writable;
        if ("get" in Obj) {
            const g = Obj.get;
            if (g !== undefined && !isCallable(g)) throw new TypeErrorCtor("Getter must be a function");
            desc.get = g;
        }
        if ("set" in Obj) {
            const s = Obj.set;
            if (s !== undefined && !isCallable(s)) throw new TypeErrorCtor("Setter must be a function");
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

    // User code and errors of ToUint32 and ToNumber for an array length
    function convertLength(O, key, desc) {
        if (key === "length" && "value" in desc && slotOf(O) === "Array") {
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
        const mutable = !vmTaInfo(O, TA_IMMUTABLE);
        return fromPropDesc({ __proto__: null, value: O[key], writable: mutable, enumerable: true, configurable: mutable });
    }
    // [[DefineOwnProperty]] of a typed array element, or undefined when `key` is an ordinary key
    function defineElement(O, key, desc) {
        if (!isElementKey(O, key)) return undefined;
        if (!(key in O)) return false;
        if (vmTaInfo(O, TA_IMMUTABLE)) return isCompatiblePropDesc(true, desc, internalDesc(O, key));
        if (desc.configurable === false || desc.enumerable === false || desc.writable === false || isAccessorDesc(desc)) return false;
        if ("value" in desc) O[key] = desc.value;
        return true;
    }

    function reflDefineProperty(O, P, Attributes) {
        if (!isObj(O)) throw new TypeErrorCtor("Reflect.defineProperty called on non-object");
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
            if (pi[2]) return true;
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
        // Throws if the variable of the export is not initialized
        if (vmIsModuleNs(O)) internalDesc(O, key);
        try {
            origDefProp(O, key, desc);
            return true;
        } catch (e) {
            return false;
        }
    }

    function objDefineProperty(O, P, Attributes) {
        if (!isObj(O)) throw new TypeErrorCtor("Object.defineProperty called on non-object");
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
        if (!isObj(O)) throw new TypeErrorCtor("Reflect.getOwnPropertyDescriptor called on non-object");
        const key = toPropKey(P);
        const pi = proxyInfo(O);
        if (pi === null) throw new TypeErrorCtor("Cannot perform 'getOwnPropertyDescriptor' on a proxy that has been revoked");
        if (pi !== undefined) {
            const target = pi[0], handler = pi[1];
            const trap = getTrap(handler, "getOwnPropertyDescriptor");
            if (trap === undefined) return reflGetOwnPropDesc(target, key);
            const res = rApply(trap, handler, [target, key]);
            if (res !== undefined && !isObj(res)) {
                throw new TypeErrorCtor("'getOwnPropertyDescriptor' on proxy: trap returned neither object nor undefined");
            }
            if (pi[2]) return res === undefined ? undefined : fromPropDesc(completePropDesc(toPropDesc(res)));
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
        if (!isObj(V)) return false;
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
            if (!isObj(thisVal)) {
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
        if (!isObj(O)) throw new TypeErrorCtor("Reflect.ownKeys called on non-object");
        const pi = proxyInfo(O);
        if (pi === null) throw new TypeErrorCtor("Cannot perform 'ownKeys' on a proxy that has been revoked");
        if (pi !== undefined) {
            const target = pi[0], handler = pi[1];
            const trap = getTrap(handler, "ownKeys");
            if (trap === undefined) return reflOwnKeys(target);
            const list = rApply(trap, handler, [target]);
            if (!isObj(list)) throw new TypeErrorCtor("'ownKeys' on proxy: trap returned non-object");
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
            if (pi[2]) return keys;
            const ext = reflIsExtensible(target);
            const targetKeys = reflOwnKeys(target);
            const targetNonCfg = [];
            const targetCfg = [];
            for (let i = 0; i < targetKeys.length; i++) {
                const tk = targetKeys[i];
                const td = internalDesc(target, tk);
                if (td !== undefined && !td.configurable) vmCall(arrPush, targetNonCfg, tk);
                else vmCall(arrPush, targetCfg, tk);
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
        if (!isObj(O)) throw new TypeErrorCtor("Reflect.has called on non-object");
        const key = toPropKey(P);
        const pi = proxyInfo(O);
        if (pi === null) throw new TypeErrorCtor("Cannot perform 'has' on a proxy that has been revoked");
        if (pi !== undefined) {
            const target = pi[0], handler = pi[1];
            const trap = getTrap(handler, "has");
            if (trap === undefined) return reflHas(target, key);
            const ok = !!rApply(trap, handler, [target, key]);
            if (!ok && !pi[2]) {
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
        if (!isObj(O)) throw new TypeErrorCtor("Reflect.deleteProperty called on non-object");
        const key = toPropKey(P);
        const pi = proxyInfo(O);
        if (pi === null) throw new TypeErrorCtor("Cannot perform 'deleteProperty' on a proxy that has been revoked");
        if (pi !== undefined) {
            const target = pi[0], handler = pi[1];
            const trap = getTrap(handler, "deleteProperty");
            if (trap === undefined) return reflDeleteProperty(target, key);
            const ok = !!rApply(trap, handler, [target, key]);
            if (!ok) return false;
            if (pi[2]) return true;
            const td = internalDesc(target, key);
            if (td !== undefined && (!td.configurable || !reflIsExtensible(target))) {
                throw new TypeErrorCtor("'deleteProperty' on proxy: trap returned truish for non-configurable property");
            }
            return true;
        }
        return isElementKey(O, key) ? !(key in O) : origReflDel(O, key);
    }

    function reflGetProto(O) {
        if (!isObj(O)) throw new TypeErrorCtor("Reflect.getPrototypeOf called on non-object");
        const pi = proxyInfo(O);
        if (pi === null) throw new TypeErrorCtor("Cannot perform 'getPrototypeOf' on a proxy that has been revoked");
        if (pi !== undefined) {
            const target = pi[0], handler = pi[1];
            const trap = getTrap(handler, "getPrototypeOf");
            if (trap === undefined) return reflGetProto(target);
            const res = rApply(trap, handler, [target]);
            if (res !== null && !isObj(res)) {
                throw new TypeErrorCtor("'getPrototypeOf' on proxy: trap returned neither object nor null");
            }
            if (pi[2]) return res;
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
        if (!isObj(O)) throw new TypeErrorCtor("Reflect.setPrototypeOf called on non-object");
        if (proto !== null && !isObj(proto)) throw new TypeErrorCtor("Object prototype may only be an Object or null");
        const pi = proxyInfo(O);
        if (pi === null) throw new TypeErrorCtor("Cannot perform 'setPrototypeOf' on a proxy that has been revoked");
        if (pi !== undefined) {
            const target = pi[0], handler = pi[1];
            const trap = getTrap(handler, "setPrototypeOf");
            if (trap === undefined) return reflSetProto(target, proto);
            const ok = !!rApply(trap, handler, [target, proto]);
            if (!ok) return false;
            if (pi[2]) return true;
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
        if (!isObj(O)) throw new TypeErrorCtor("Reflect.isExtensible called on non-object");
        const pi = proxyInfo(O);
        if (pi === null) throw new TypeErrorCtor("Cannot perform 'isExtensible' on a proxy that has been revoked");
        if (pi !== undefined) {
            const target = pi[0], handler = pi[1];
            const trap = getTrap(handler, "isExtensible");
            if (trap === undefined) return reflIsExtensible(target);
            const res = !!rApply(trap, handler, [target]);
            if (!pi[2] && res !== reflIsExtensible(target)) {
                throw new TypeErrorCtor("'isExtensible' on proxy: trap result does not reflect extensibility of proxy target");
            }
            return res;
        }
        return origIsExt(O);
    }

    function objIsExtensible(O) {
        if (!isObj(O)) return false;
        const pi = proxyInfo(O);
        if (pi !== undefined) return reflIsExtensible(O);
        return origIsExt(O);
    }

    const vmPreventExtensions = Reflect.preventExtensions;
    function reflPreventExtensions(O) {
        if (!isObj(O)) throw new TypeErrorCtor("Reflect.preventExtensions called on non-object");
        const pi = proxyInfo(O);
        if (pi === null) throw new TypeErrorCtor("Cannot perform 'preventExtensions' on a proxy that has been revoked");
        if (pi !== undefined) {
            const target = pi[0], handler = pi[1];
            const trap = getTrap(handler, "preventExtensions");
            if (trap === undefined) return reflPreventExtensions(target);
            const ok = !!rApply(trap, handler, [target]);
            if (ok && !pi[2] && reflIsExtensible(target)) {
                throw new TypeErrorCtor("'preventExtensions' on proxy: trap returned truish but target is extensible");
            }
            return ok;
        }
        return vmPreventExtensions(O);
    }

    function objPreventExtensions(O) {
        if (!isObj(O)) return O;
        const pi = proxyInfo(O);
        if (pi !== undefined) {
            if (!reflPreventExtensions(O)) throw new TypeErrorCtor("'preventExtensions' on proxy: trap returned falsish");
            return O;
        }
        return origPrevExt(O);
    }

    full.ownKeys = reflOwnKeys;
    __vm__.lib.getProto = reflGetProto;
    full.getOwnDesc = internalDesc;
    full.defineProperty = objDefineProperty;
    full.keys = objKeys;
    const Reflect_construct = Reflect.construct;
    const origReflGet = Reflect.get;
    const origReflSet = Reflect.set;

    function reflGet(O, P, Receiver) {
        if (!isObj(O)) throw new TypeErrorCtor("Reflect.get called on non-object");
        const key = toPropKey(P);
        const recv = arguments.length >= 3 ? Receiver : O;
        const pi = proxyInfo(O);
        if (pi === null) throw new TypeErrorCtor("Cannot perform 'get' on a proxy that has been revoked");
        if (pi !== undefined) {
            const target = pi[0], handler = pi[1];
            const trap = getTrap(handler, "get");
            if (trap === undefined) return reflGet(target, key, recv);
            const res = rApply(trap, handler, [target, key, recv]);
            if (pi[2]) return res;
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
            if (!isObj(Receiver)) return false;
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
        if (!isObj(O)) throw new TypeErrorCtor("Reflect.set called on non-object");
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
            if (pi[2]) return true;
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
                if (vmTaInfo(O, TA_IMMUTABLE)) return false;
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
    // Whether `with (object)` supplies a variable
    __vm__.defineRootHook("[withHas]", (object, name) => {
        if (!reflHas(object, name)) return false;
        const hidden = object[symUnscopables];
        return !isObj(hidden) || !hidden[name];
    });
    __vm__.defineRootHook("[proxySet]", proxySetStrict);
    __vm__.defineRootHook("[superSetSloppy]", reflSet);
    __vm__.defineRootHook("[superSetStrict]", (O, P, V, receiver) => {
        if (!reflSet(O, P, V, receiver)) throw new TypeErrorCtor("Cannot assign to a read only property");
        return true;
    });
    __vm__.defineRootHook("[proxyDelete]", proxyDeleteStrict);
    // `{ a, ...rest } = from`, unless `from` is an ordinary object without getters
    __vm__.defineRootHook("[objectRest]", (from, excluded) => {
        const out = {};
        const skip = new SetCtor();
        for (let i = 0; i < excluded.length; i++) vmCall(setAdd, skip, excluded[i]);
        const keys = reflOwnKeys(from);
        for (let i = 0; i < keys.length; i++) {
            if (vmCall(setHas, skip, keys[i])) continue;
            const desc = internalDesc(from, keys[i]);
            if (desc !== undefined && desc.enumerable) createData(out, keys[i], from[keys[i]]);
        }
        return out;
    });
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
    __vm__.defineRootHook("[construct]", (F, args, newTarget) => rConstruct(F, args, newTarget));
    __vm__.defineRootHook("[constructExotic]", (Ctor, args, newTarget) => {
        if (Ctor === PromiseCtor && (args.length === 0 || !isCallable(args[0]))) throw new TypeErrorCtor("Promise resolver is not a function");
        const defaultProto = Ctor.prototype;
        const proto = protoFor(newTarget, defaultProto);
        // As a superclass, Object ignores its argument
        const obj = Reflect_construct(Ctor, Ctor === ObjectCtor ? [] : args);
        origSetProto(obj, proto);
        return obj;
    });
    // The same for constructors that check their arguments before they read it
    __vm__.defineRootHook("[constructThenRead]", (Ctor, args, newTarget) => {
        const obj = Reflect_construct(Ctor, args);
        origSetProto(obj, protoFor(newTarget, Ctor.prototype));
        return obj;
    });
    __vm__.defineRootHook("[call]", (f, thisArg, args) => rApply(f, thisArg, args));
    // What the callback of a `FinalizationRegistry` returns is not used
    __vm__.defineRootHook("[cleanUp]", (request) => { rApply(request[0], undefined, [request[1]]); });
    __vm__.defineRootHook("[proxyGet]", (O, P, receiver) => reflGet(O, P, receiver));
    __vm__.defineRootHook("[proxySetSloppy]", (O, P, V, receiver) => reflSet(O, P, V, receiver));
    __vm__.defineRootHook("[proxySetStrict]", (O, P, V, receiver) => {
        if (!reflSet(O, P, V, receiver)) throw new TypeErrorCtor("'set' on proxy: trap returned falsish");
        return true;
    });
    __vm__.defineRootHook("[setLengthStrict]", function (value) {
        if (!reflDefineProperty(this, "length", { __proto__: null, value })) throw new TypeErrorCtor("Cannot assign to read only property 'length'");
    });
    __vm__.defineRootHook("[setLengthSloppy]", function (value) { reflDefineProperty(this, "length", { __proto__: null, value }); });
    __vm__.defineRootHook("[defineField]", (obj, key, value) =>
        objDefineProperty(obj, key, { __proto__: null, value, writable: true, enumerable: true, configurable: true }));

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
        if (!isObj(O)) return O;
        // Elements of a typed array can not be frozen, unless they already are
        if (slotOf(O) === "TypedArray" && (!vmPreventExtensions(O) || 0 in O && !vmTaInfo(O, TA_IMMUTABLE))) throw new TypeErrorCtor("Cannot freeze array buffer views with elements");
        if (proxyInfo(O) !== undefined || origFreeze(O) === undefined) {
            if (!setIntegrityLevel(O, "frozen")) throw new TypeErrorCtor("Cannot freeze object");
        }
        return O;
    }

    function objSeal(O) {
        if (!isObj(O)) return O;
        if (proxyInfo(O) !== undefined || origSeal(O) === undefined) {
            if (!setIntegrityLevel(O, "sealed")) throw new TypeErrorCtor("Cannot seal object");
        }
        return O;
    }

    function objIsFrozen(O) {
        if (!isObj(O)) return true;
        const res = proxyInfo(O) !== undefined ? undefined : origIsFrozen(O);
        return res !== undefined ? res : testIntegrityLevel(O, "frozen");
    }

    function objIsSealed(O) {
        if (!isObj(O)) return true;
        const res = proxyInfo(O) !== undefined ? undefined : origIsSealed(O);
        return res !== undefined ? res : testIntegrityLevel(O, "sealed");
    }

    function objDefineProperties(O, Properties) {
        if (!isObj(O)) throw new TypeErrorCtor("Object.defineProperties called on non-object");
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
        if (O !== null && !isObj(O)) throw new TypeErrorCtor("Object prototype may only be an Object or null");
        const obj = origObjCreate(O);
        return Properties === undefined ? obj : objDefineProperties(obj, Properties);
    }
    const origIsEnumerable = nativeIsEnumerable;
    // Call fn(key) for each own enumerable property that still exists when its turn comes
    function eachEnumerable(from, symbols, fn) {
        const plain = proxyInfo(from) === undefined;
        const keys = reflOwnKeys(from);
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
            if (!isObj(entry)) throw new TypeErrorCtor("Iterator value is not an entry object");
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
