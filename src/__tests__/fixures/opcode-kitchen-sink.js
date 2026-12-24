;

var outerVar = 10;
let outerLet = 20;
const outerConst = 30;
let topLevelTdz;

const target = {
    count: 1,
    nested: { value: 2 },
    list: [1, 2, 3],
    flag: false,
    text: 'hello',
};
let restResult;

target.count += 1;
target.count -= 1;
target.count /= 1;
target.count *= 2;
target.count >>>= 1;
target.count %= 2;
target.count &= 3;
target.count |= 4;
target.count ^= 1;
target.count <<= 1;
target.count >>= 1;
target.count **= 2;
target.count++;
target.count--;
++target.count;
--target.count;
delete target.missing;
typeof target.count;
typeof missingGlobal;
target.flag && target.count;
target.flag || target.count;
target.missing ?? target.count;
target.flag &&= true;
target.flag ||= false;
target.missing ??= 1;
/kitchen-sink/gi;
[, 0, ...target.list, 9];
({
    __proto__: null,
    shorthand: target,
    plain: 1,
    method(x) { return x + 1; },
});
let [firstFromList] = target.list;
firstFromList;

function directEval(code) {
    return eval(code);
}

function directEvalSpread(parts) {
    return eval(...parts);
}

function bodyScopeActivationDemo(a = 1) {
    var local = a + 1;
    return local;
}

function callValue(fn) {
    return fn(1, 2);
}

function callValueSpread(fn, args) {
    return fn(...args);
}

function bindAndCall(fn, self) {
    return fn.bind(self, 1)(2);
}

function makeFunctionCtor() {
    return new Function('a', 'b', 'return a + b;');
}

function readTagged(strings) {
    return strings.raw[0];
}

function breakThroughFinally(values) {
    for (const value of values) {
        try {
            if (value > 1) {
                break;
            }
        } finally {
            target.flag = !target.flag;
        }
    }
}

function throwReferenceErrorPath() {
    return missingBinding;
}

function throwNormally() {
    throw 1;
}

function makeStatics() {
    var unchecked = 1;
    let checked = 2;
    const frozen = 3;
    let delayed;

    delayed = checked;
    unchecked = unchecked + 1;
    checked = checked + 1;

    function writeUnchecked() {
        unchecked += 1;
        unchecked -= 1;
        unchecked /= 1;
        unchecked *= 1;
        unchecked >>>= 1;
        unchecked++;
        unchecked--;
        ++unchecked;
        --unchecked;
        return typeof unchecked;
    }

    function writeChecked() {
        checked += 1;
        checked -= 1;
        checked /= 1;
        checked *= 1;
        checked >>>= 1;
        checked++;
        checked--;
        ++checked;
        --checked;
        return typeof checked;
    }

    function readConst() {
        return frozen + outerConst;
    }

    function typeofChecked() {
        return typeof checked;
    }

    function typeofUnchecked() {
        return typeof unchecked;
    }

    function unaryChecked() {
        return -checked;
    }

    return {
        writeUnchecked,
        writeChecked,
        readConst,
        typeofChecked,
        typeofUnchecked,
        unaryChecked,
    };
}

class BaseBox {
    constructor(value) {
        this.value = value;
    }

    method(extra) {
        return this.value + extra;
    }

    get doubled() {
        return this.value * 2;
    }

    set doubled(next) {
        this.value = next / 2;
    }
}

class DerivedBox extends BaseBox {
    constructor(...args) {
        super(...args);
        this.kind = 'derived';
    }

    method(...args) {
        return super.method(...args) * 2;
    }

    static create() {
        return new DerivedBox(...[4]);
    }
}

function* counter(start) {
    yield start;
    yield start + 1;
    yield* [start + 2, start + 3];
    return start + 4;
}

async function asyncPath(promiseLike) {
    debugger;
    try {
        return await promiseLike;
    } finally {
        target.flag = true;
    }
}

async function* asyncCounter(start) {
    yield start;
}

async function asyncIteratorPath() {
    for await (const item of asyncCounter(1)) {
        outerLet += item;
    }
}

for (const key in target) {
    target.flag = key in target;
}

for (const item of target.list) {
    outerLet += item;
}

with (target.nested) {
    value = 2;
    value += 1;
    value -= 1;
    value /= 1;
    value *= 1;
    value >>>= 1;
}

with ({
    callMe(value) {
        return value + 1;
    },
    localValue: 1,
}) {
    callMe(1);
    eval('localValue');
}

({
    [({
        toString() {
            return 'drop';
        },
    })]: target.count,
    ...restResult
} = {
    drop: 4,
    keep: 5,
    tail: 6,
});

switch (target.text) {
    case 'hello':
        outerVar += 1;
        break;
    default:
        outerVar -= 1;
}

try {
    throw new Error('boom');
} catch (error) {
    target.caught = error.message;
} finally {
    target.finalized = true;
}

directEval('1 + 2');
directEvalSpread(['1 + 2']);
bodyScopeActivationDemo();
callValue(function (a, b) { return a + b; });
callValueSpread(function (a, b) { return a + b; }, [1, 2]);
bindAndCall(function (a, b) { return this.base + a + b; }, { base: 5 });
makeFunctionCtor()('3', '4');
makeStatics();
DerivedBox.create();
readTagged`line\nbreak`;
counter(1);
asyncPath(Promise.resolve(5));
asyncIteratorPath();
breakThroughFinally([1, 2, 3]);
throwReferenceErrorPath;
throwNormally;

const spreadCopy = { ...target, spreadMarker: 1 };
spreadCopy.spreadMarker;

{
    let blockTdz;
    blockTdz = outerVar;
}

({
    plus: 1 + 2,
    minus: 4 - 1,
    multiply: 2 * 3,
    exponent: 2 ** 3,
    divide: 8 / 2,
    modulo: 9 % 4,
    eq: 1 == '1',
    seq: 1 === 1,
    neq: 1 != 2,
    sneq: 1 !== 2,
    gt: 2 > 1,
    gte: 2 >= 2,
    lt: 1 < 2,
    lte: 2 <= 2,
    bitAnd: 3 & 1,
    bitOr: 1 | 2,
    bitXor: 3 ^ 1,
    shl: 1 << 2,
    shr: 8 >> 1,
    ushr: -1 >>> 1,
    unaryPlus: +'2',
    template: `value ${outerVar}`,
    unaryMinus: -outerVar,
    logicalNot: !0,
    bitwiseNot: ~1,
    instanceOf: [] instanceof Array,
    inCheck: 'count' in target,
    ternary: target.flag ? outerVar : outerLet,
});

class PrivateCounter {
    accessor number = 1;
    static start = 1;
    static { this.start++; }
    #value = 1;
    #get() { return this.#value; }
    read() { return this.#get(); }
}
new PrivateCounter().read();

for (using resource of [null]) {}

function decorate() {}
@decorate class Decorated { @decorate method() {} }

{ function hoistedFromBlock() {} }
