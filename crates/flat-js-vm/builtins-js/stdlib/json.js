// `JSON`

// --- JSON.rawJSON / JSON.isRawJSON / JSON.parse(reviver) / JSON.stringify(replacer, space) ---
const rawJsonSet = __vm__.states.rawJson || (__vm__.states.rawJson = new WeakMap());
const nativeJsonParse = JSON.parse;
const nativeJsonStringify = JSON.stringify;
const vmJsonText = __vm__.jsonText;

def(JSON, "rawJSON", function rawJSON(text) {
    const jsonString = toStr(text);
    if (jsonString.length === 0) throw new SyntaxErrorCtor("JSON.rawJSON cannot be empty");
    const first = vmCall(strCharCodeAt, jsonString, 0);
    const last = vmCall(strCharCodeAt, jsonString, jsonString.length - 1);
    if (first === 0x20 || first === 0x09 || first === 0x0A || first === 0x0D ||
        last === 0x20 || last === 0x09 || last === 0x0A || last === 0x0D ||
        first === 0x7B || first === 0x5B) {
        throw new SyntaxErrorCtor("Invalid rawJSON value");
    }
    nativeJsonParse(jsonString);
    const obj = objectCreate(null);
    defineProperty(obj, "rawJSON", { __proto__: null, value: jsonString, writable: false, enumerable: true, configurable: false });
    objectFreeze(obj);
    vmCall(weakSet, rawJsonSet, obj, true);
    return obj;
});

def(JSON, "isRawJSON", function isRawJSON(O) {
    return isObj(O) && vmCall(weakHas, rawJsonSet, O);
});

// `node` is [value, source text or child nodes] from the parser, or undefined
function internalize(holder, name, reviver, node) {
    const val = holder[name];
    const matches = node !== undefined && objectIs(node[0], val);
    const context = {};
    if (isObj(val)) {
        const isArr = isArrayFn(val);
        const children = matches ? node[1] : undefined;
        const keys = isArr ? undefined : full.keys(val);
        const len = isArr ? toLength(val.length) : keys.length;
        for (let i = 0; i < len; i++) {
            const key = isArr ? StringCtor(i) : keys[i];
            const child = children === undefined || (isArr && i >= children.length) ? undefined : children[key];
            const el = internalize(val, key, reviver, child);
            if (el === undefined) reflectDeleteProperty(val, key);
            else reflectDefineProperty(val, key, { __proto__: null, value: el, writable: true, enumerable: true, configurable: true });
        }
    } else if (matches) {
        createData(context, "source", node[1]);
    }
    return rApply(reviver, holder, [name, val, context]);
}
def(JSON, "parse", function parse(text, reviver) {
    const source = toStr(text);
    if (!isCallable(reviver)) return nativeJsonParse(source);
    const node = nativeJsonParse(source, true);
    return internalize({ "": node[0] }, "", reviver, node);
}, 2);

const booleanValueOf = Boolean.prototype.valueOf;
const bigintValueOf = BigInt.prototype.valueOf;
def(JSON, "stringify", function stringify(value, replacer, space) {
    if (replacer === undefined && space === undefined && !(isObj(value) && vmCall(weakHas, rawJsonSet, value))) {
        // Fast path when no replacer/space and no toJSON/rawJSON on top-level
        if (value === null || (!isObj(value) && typeof value !== "bigint")) return nativeJsonStringify(value);
    }
    const replacerFn = isCallable(replacer) ? replacer : null;
    let propList = null;
    if (replacerFn === null && isArrayFn(replacer)) {
        propList = [];
        const len = toLength(replacer.length);
        for (let i = 0; i < len; i++) {
            const item = replacer[i];
            let s = null;
            if (typeof item === "string") s = item;
            else if (typeof item === "number") s = toStr(item);
            else if (slotOf(item) === "String" || slotOf(item) === "Number") s = toStr(item);
            if (s !== null && vmCall(arrIndexOf, propList, s) === -1) vmCall(arrPush, propList, s);
        }
    }
    let gap = "";
    if (typeof space === "number" || slotOf(space) === "Number") {
        const n = mathMin(10, toIntOrInf(space));
        for (let i = 0; i < n; i++) gap += " ";
    } else if (typeof space === "string" || slotOf(space) === "String") {
        gap = vmCall(strSlice, toStr(space), 0, 10);
    }
    if (replacerFn === null && propList === null) {
        const text = vmJsonText(value, gap);
        if (text !== undefined) return text;
    }
    const stack = [];
    function ser(holder, key, indent) {
        let val = holder[key];
        if (isObj(val) || typeof val === "bigint") {
            const toJSON = val.toJSON;
            if (isCallable(toJSON)) val = vmCall(toJSON, val, key);
        }
        if (replacerFn !== null) val = vmCall(replacerFn, holder, key, val);
        if (isObj(val)) {
            if (vmCall(weakHas, rawJsonSet, val)) return val.rawJSON;
            const slot = slotOf(val);
            if (slot === "Number") val = +val;
            else if (slot === "String") val = toStr(val);
            else if (slot === "Boolean") val = rApply(booleanValueOf, val, []);
            else if (slot === "BigInt") val = rApply(bigintValueOf, val, []);
        }
        if (val === null) return "null";
        if (val === true) return "true";
        if (val === false) return "false";
        if (typeof val === "string") return nativeJsonStringify(val);
        if (typeof val === "number") return isFiniteFn(val) ? StringCtor(val) : "null";
        if (typeof val === "bigint") throw new TypeErrorCtor("Do not know how to serialize a BigInt");
        if (!isObj(val) || isCallable(val)) return undefined;
        for (let i = 0; i < stack.length; i++) {
            if (stack[i] === val) throw new TypeErrorCtor("Converting circular structure to JSON");
        }
        vmCall(arrPush, stack, val);
        const stepback = indent;
        const nextIndent = indent + gap;
        let out;
        if (isArrayFn(val)) {
            const parts = [];
            const len = toLength(val.length);
            for (let i = 0; i < len; i++) {
                const p = ser(val, StringCtor(i), nextIndent);
                vmCall(arrPush, parts, p === undefined ? "null" : p);
            }
            if (parts.length === 0) out = "[]";
            else if (gap === "") out = "[" + vmCall(arrJoin, parts, ",") + "]";
            else out = "[\n" + nextIndent + vmCall(arrJoin, parts, ",\n" + nextIndent) + "\n" + stepback + "]";
        } else {
            const keys = propList !== null ? propList : full.keys(val);
            const parts = [];
            for (let i = 0; i < keys.length; i++) {
                const k = keys[i];
                const p = ser(val, k, nextIndent);
                if (p !== undefined) {
                    vmCall(arrPush, parts, nativeJsonStringify(k) + (gap === "" ? ":" : ": ") + p);
                }
            }
            if (parts.length === 0) out = "{}";
            else if (gap === "") out = "{" + vmCall(arrJoin, parts, ",") + "}";
            else out = "{\n" + nextIndent + vmCall(arrJoin, parts, ",\n" + nextIndent) + "\n" + stepback + "}";
        }
        vmCall(arrPop, stack);
        return out;
    }
    return ser({ "": value }, "", "");
});
