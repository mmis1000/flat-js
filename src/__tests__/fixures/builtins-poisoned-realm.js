// Runs built-ins before and after replacing every other built-in and global with something that throws.
// Evaluates to "checked <n>", followed by the calls whose outcome changed.
const apply = Reflect.apply, construct = Reflect.construct, stringify = JSON.stringify;
const Uint8 = Uint8Array, SetC = Set, DateC = Date;
const A = Array.prototype, St = String.prototype, T = Uint8Array.prototype.__proto__, P = Promise, O = Object;
const add = (a, b) => a + b, even = x => x % 2 === 0, dbl = x => x * 2, cmp = (a, b) => a - b;
const arr = () => [3, 1, 2], ta = () => new Uint8([3, 1, 2]), like = () => ({ length: 2, 0: 5, 1: 6 });
const I = Iterator.prototype, gen = function* () { yield 1; yield 2; yield 3 };
const calls = [], OBJ = O, capReflect = Reflect, capArray = Array, capJSON = JSON, capRegExp = RegExp, capAtomics = Atomics, capMap = Map, capMath = Math;
const on = (proto, self, list) => { for (const [name, ...args] of list) calls.push([name, proto[name], self, args]) };
const arrayCases = [["some", even], ["every", even], ["map", dbl], ["filter", even], ["reduce", add, 0], ["reduceRight", add, 0], ["find", even],
    ["findIndex", even], ["findLast", even], ["findLastIndex", even], ["forEach", dbl], ["indexOf", 2], ["lastIndexOf", 2], ["includes", 2],
    ["join", "-"], ["slice", 1], ["at", -1], ["with", 0, 9], ["toSorted", cmp], ["toReversed"], ["sort", cmp], ["reverse"], ["fill", 7, 1],
    ["copyWithin", 0, 1], ["toLocaleString"]];
on(A, arr, [...arrayCases, ["flat"], ["flatMap", x => [x, x]], ["concat", [4]], ["splice", 1, 1], ["toSpliced", 1, 1], ["push", 1], ["unshift", 1], ["pop"], ["shift"]]);
on(A, like, arrayCases.filter(c => c[0] !== "toLocaleString"));
on(T, ta, [...arrayCases, ["set", [1, 2]], ["subarray", 1]]);
on(St, () => "a-b-c", [["replace", "b", "[$&$`$']"], ["replace", /(b)/, "<$1>"], ["replaceAll", "-", "+"], ["split", "-"], ["split", /-/], ["match", /b/],
    ["match", /[a-z]/g], ["search", /c/], ["padStart", 8, "xy"], ["padEnd", 8], ["repeat", 2], ["at", 1], ["isWellFormed"], ["toWellFormed"], ["concat", "d"],
    ["substring", 1, 3], ["trim"], ["normalize"], ["localeCompare", "b"]]);
on(O, () => OBJ, [["groupBy", [1, 2, 3], x => even(x) ? "e" : "o"], ["entries", { a: 1 }], ["values", { a: 1 }], ["keys", { a: 1 }], ["assign", {}, { b: 2 }],
    ["fromEntries", [["x", 1]]], ["getOwnPropertyDescriptors", { a: 1 }], ["defineProperty", {}, "k", { value: 1, enumerable: true }],
    ["getOwnPropertyDescriptor", new Proxy({ a: 1 }, {}), "a"], ["freeze", { a: 1 }], ["isFrozen", {}], ["hasOwn", { a: 1 }, "a"], ["getOwnPropertyNames", { a: 1 }]]);
on(Reflect, () => capReflect, [["ownKeys", new Proxy({ a: 1, b: 2 }, { ownKeys: () => ["b", "a"] })], ["set", { a: 1 }, "a", 2], ["set", new Proxy({}, {}), "a", 2], ["get", { a: 1 }, "a"], ["has", { a: 1 }, "a"]]);
on(Array, () => capArray, [["from", { length: 2, 0: 1, 1: 2 }, dbl], ["of", 1, 2]]);
on(Uint8, () => Uint8, [["from", [1, 2], dbl], ["of", 1, 2], ["fromHex", "0aff"], ["fromBase64", "AQL/"]]);
on(Uint8.prototype, ta, [["toHex"], ["toBase64"], ["setFromHex", "0102"], ["setFromBase64", "AQL/"]]);
on(JSON, () => capJSON, [["stringify", { a: [1, { b: "x" }], c: new Date(0) }, null, 1], ["stringify", { a: 1, b: 2 }, ["b"]], ["parse", '{"a":[1,2]}', (k, v) => typeof v === "number" ? v + 1 : v]]);
on(RegExp, () => capRegExp, [["escape", "a.b c"]]);
on(Atomics, () => capAtomics, [["or", new Int32Array(2), 0, 5], ["load", new Int32Array(2), 0], ["compareExchange", new Int32Array(2), 0, 0, 4]]);
on(I, gen, [["map", dbl], ["filter", even], ["take", 2], ["drop", 1], ["flatMap", x => [x, x]]].map(c => c));
on(I, gen, [["toArray"], ["reduce", add], ["some", even], ["find", even]]);
on(Map, () => capMap, [["groupBy", [1, 2], even]]);
on(Set.prototype, () => new SetC([1, 2]), [["union", new Set([3])], ["intersection", new Set([2])], ["isSubsetOf", new Set([1, 2, 3])]]);
on(Date.prototype, () => new DateC(0), [["setUTCHours", 5], ["toJSON"], ["toISOString"], ["toUTCString"]]);
on(Math, () => capMath, [["sumPrecise", [1, 2, 3]], ["max", 1, 2]]);

const isArray = Array.isArray, keysOf = Reflect.ownKeys, SetCtor = Set, MapCtor = Map, spreadSet = Set.prototype.forEach, spreadMap = Map.prototype.forEach;
const iterProtoOf = Object.getPrototypeOf, nextOf = { }, ErrorCtor = Error;
const show = v => {
    if (typeof v === "function" || typeof v === "symbol" || typeof v === "undefined") return typeof v;
    if (v === null || typeof v !== "object") return typeof v + ":" + v;
    let out = "";
    if (v instanceof SetCtor) apply(spreadSet, v, [x => { out += show(x) + "," }]);
    else if (v instanceof MapCtor) apply(spreadMap, v, [(x, k) => { out += show(k) + "=>" + show(x) + "," }]);
    else if (typeof v.next === "function") { for (let i = 0, r; i < 9 && !(r = v.next()).done; i++) out += show(r.value) + "," }
    else { const ks = keysOf(v); for (let i = 0; i < ks.length; i++) if (typeof ks[i] === "string") out += ks[i] + "=" + show(v[ks[i]]) + "," }
    return "{" + out + "}";
};
const runAll = () => {
    const res = [];
    for (let i = 0; i < calls.length; i++) {
        const c = calls[i], name = c[0], fn = c[1], self = c[2], args = c[3];
        const S = typeof self === "function" && self !== Array && self !== Uint8 ? self() : self;
        let r; try { r = show(apply(fn, S, args)) + "/" + show(typeof S === "function" || S === undefined ? 0 : S === ReflectObj || S === AtomicsObj || S === JSONObj || S === MathObj ? 0 : S) } catch (e) { r = "threw " + e }
        res[i] = name + " " + r;
    }
    return res;
};
const ReflectObj = Reflect, AtomicsObj = Atomics, JSONObj = JSON, MathObj = Math;
runAll();
const fresh = runAll();
// The spec itself looks these up
const observable = ["constructor", "exec", "hasIndices", "ignoreCase", "multiline", "dotAll", "sticky", "toJSON", "flags", "then", "next", "return", "toString", "valueOf", "toISOString", "toLocaleString", "has", "keys", "resolve", "add", "set", "global", "unicode", "unicodeSets", "size", "__proto__", "prototype", "lastIndex", "length", "name", "arguments", "caller"];
const seen = [];
const poison = holder => {
    const ks = keysOf(holder);
    for (let i = 0; i < ks.length; i++) {
        const k = ks[i];
        if (typeof k === "symbol") continue;
        let skip = false; for (let j = 0; j < observable.length; j++) if (observable[j] === k) skip = true;
        const d = getDesc(holder, k);
        if (skip || !d.configurable) continue;
        if (typeof d.value === "function") defineProp(holder, k, { __proto__: null, value() { throw new ErrorCtor("used " + k) } });
        else if (d.get) defineProp(holder, k, { __proto__: null, get() { throw new ErrorCtor("read " + k) } });
    }
};
const getDesc = Object.getOwnPropertyDescriptor, defineProp = Object.defineProperty;
const holders = [Array.prototype, String.prototype, T, Uint8Array.prototype, RegExp.prototype, Map.prototype, Set.prototype, WeakMap.prototype, WeakSet.prototype,
    Promise.prototype, Function.prototype, Object.prototype, Number.prototype, Date.prototype, I, Object, Reflect, Math, JSON, Array, Promise, Number, String, Symbol, Atomics];
for (let i = 0; i < holders.length; i++) poison(holders[i]);
const names = keysOf(globalThis), G = globalThis;
for (let i = 0; i < names.length; i++) if (typeof names[i] === "string" && typeof G[names[i]] !== "undefined" && names[i] !== "globalThis") { const d = getDesc(G, names[i]); if (d.configurable && d.value && names[i][0] >= "A" && names[i][0] <= "Z") defineProp(G, names[i], { __proto__: null, value: null, configurable: true, writable: true }) }
const poisoned = runAll();
let diff = "";
for (let i = 0; i < fresh.length; i++) if (fresh[i] !== poisoned[i]) diff += "\n" + fresh[i] + "  !==  " + poisoned[i];
"checked " + fresh.length + diff
