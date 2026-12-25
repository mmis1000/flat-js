// `String`

// --- String.raw ---
def(String, "raw", function raw(template) {
    const cooked = toObj(template);
    const rawArr = toObj(cooked.raw);
    const literalSegments = toLength(rawArr.length);
    if (literalSegments <= 0) return "";
    let out = "";
    const subCount = arguments.length - 1;
    for (let i = 0; i < literalSegments; i++) {
        out += toStr(rawArr[i]);
        if (i + 1 === literalSegments) return out;
        if (i < subCount) {
            out += toStr(arguments[i + 1]);
        }
    }
    return out;
});

// --- String.prototype.isWellFormed & toWellFormed ---
const wellFormed = __vm__.wellFormed;
def(strProto, "isWellFormed", function isWellFormed() {
    if (this === null || this === undefined) throw new TypeErrorCtor("String.prototype.isWellFormed called on null or undefined");
    const s = toStr(this);
    return wellFormed(s) === s;
}, 0);

def(strProto, "toWellFormed", function toWellFormed() {
    if (this === null || this === undefined) throw new TypeErrorCtor("String.prototype.toWellFormed called on null or undefined");
    return wellFormed(toStr(this));
}, 0);
