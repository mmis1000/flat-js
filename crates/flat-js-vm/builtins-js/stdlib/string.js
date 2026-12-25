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
def(strProto, "isWellFormed", function isWellFormed() {
    if (this === null || this === undefined) throw new TypeErrorCtor("String.prototype.isWellFormed called on null or undefined");
    const s = toStr(this);
    const len = s.length;
    for (let i = 0; i < len; i++) {
        const c = vmCall(strCharCodeAt, s, i);
        if (c >= 0xD800 && c <= 0xDBFF) {
            if (i + 1 >= len) return false;
            const c2 = vmCall(strCharCodeAt, s, i + 1);
            if (c2 < 0xDC00 || c2 > 0xDFFF) return false;
            i++;
        } else if (c >= 0xDC00 && c <= 0xDFFF) {
            return false;
        }
    }
    return true;
}, 0);

def(strProto, "toWellFormed", function toWellFormed() {
    if (this === null || this === undefined) throw new TypeErrorCtor("String.prototype.toWellFormed called on null or undefined");
    const s = toStr(this);
    const len = s.length;
    let out = "";
    for (let i = 0; i < len; i++) {
        const c = vmCall(strCharCodeAt, s, i);
        if (c >= 0xD800 && c <= 0xDBFF) {
            if (i + 1 < len) {
                const c2 = vmCall(strCharCodeAt, s, i + 1);
                if (c2 >= 0xDC00 && c2 <= 0xDFFF) {
                    out += vmCall(strCharAt, s, i) + vmCall(strCharAt, s, i + 1);
                    i++;
                    continue;
                }
            }
            out += "\uFFFD";
        } else if (c >= 0xDC00 && c <= 0xDFFF) {
            out += "\uFFFD";
        } else {
            out += vmCall(strCharAt, s, i);
        }
    }
    return out;
}, 0);
