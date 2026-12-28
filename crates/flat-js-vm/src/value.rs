//! NaN-boxed `JsValue(u64)` representation.
//!
//! Layout:
//! - Any bit pattern `< 0xFFF8_0000_0000_0000` is an IEEE-754 `f64`
//!   (including `-0.0`, `±Infinity`, and canonical positive `NaN = 0x7FF8_0000_0000_0000`).
//! - Any bit pattern `>= 0xFFF8_0000_0000_0000` is a tagged value:
//!   `0xFFF8_0000_0000_0000 | ((tag as u64) << 32) | (payload as u64)`
//!   leaving 19 bits for tags (bits 32..50) and 32 bits for payload (bits 0..31).

/// Typed handle into the VM's GC-managed object arena.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct GcRef(pub u32);

/// Typed handle into the VM's interned string pool.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct StrRef(pub u32);

/// NaN-boxed 64-bit JavaScript value.
#[derive(Copy, Clone, PartialEq, Eq)]
#[repr(transparent)]
pub struct JsValue(pub u64);

pub const CANONICAL_NAN_BITS: u64 = 0x7FF8_0000_0000_0000;
pub const QNAN_TAG_BASE: u64 = 0xFFF8_0000_0000_0000;

pub const TAG_INT32: u32 = 0;
pub const TAG_BOOL: u32 = 1;
pub const TAG_NULL: u32 = 2;
pub const TAG_UNDEFINED: u32 = 3;
pub const TAG_EMPTY: u32 = 4;
pub const TAG_OBJ: u32 = 5;
pub const TAG_STR: u32 = 6;
pub const TAG_SYM: u32 = 7;
pub const TAG_BIGINT: u32 = 8;
pub const TAG_HOST: u32 = 9;

const INT32_PREFIX: u64 = QNAN_TAG_BASE | ((TAG_INT32 as u64) << 32);
const BOOL_PREFIX: u64 = QNAN_TAG_BASE | ((TAG_BOOL as u64) << 32);
const NULL_BITS: u64 = QNAN_TAG_BASE | ((TAG_NULL as u64) << 32);
const UNDEFINED_BITS: u64 = QNAN_TAG_BASE | ((TAG_UNDEFINED as u64) << 32);
const EMPTY_BITS: u64 = QNAN_TAG_BASE | ((TAG_EMPTY as u64) << 32);
const OBJ_PREFIX: u64 = QNAN_TAG_BASE | ((TAG_OBJ as u64) << 32);
const STR_PREFIX: u64 = QNAN_TAG_BASE | ((TAG_STR as u64) << 32);
const SYM_PREFIX: u64 = QNAN_TAG_BASE | ((TAG_SYM as u64) << 32);
const BIGINT_PREFIX: u64 = QNAN_TAG_BASE | ((TAG_BIGINT as u64) << 32);
const HOST_PREFIX: u64 = QNAN_TAG_BASE | ((TAG_HOST as u64) << 32);

#[test]
fn numeric_tag_ranges() {
    for v in [
        JsValue::from_f64(f64::NEG_INFINITY), JsValue::from_f64(-0.0), JsValue::NAN,
        JsValue::ZERO, JsValue::from_i32(-1), JsValue::FALSE, JsValue::TRUE,
        JsValue::NULL, JsValue::UNDEFINED, JsValue::EMPTY, JsValue::from_obj(GcRef(0)),
        JsValue::from_str(StrRef(0)), JsValue::from_sym(0), JsValue::from_bigint(GcRef(0)), JsValue::from_host(0),
    ] {
        assert_eq!(v.is_number(), v.is_f64() || v.is_int32());
        assert_eq!(v.is_number_bool_or_nullish(), v.is_number() || v.is_bool() || v.is_nullish());
    }
}

impl JsValue {
    pub const NULL: Self = Self(NULL_BITS);
    pub const UNDEFINED: Self = Self(UNDEFINED_BITS);
    pub const EMPTY: Self = Self(EMPTY_BITS);
    pub const FALSE: Self = Self(BOOL_PREFIX);
    pub const TRUE: Self = Self(BOOL_PREFIX | 1);
    pub const ZERO: Self = Self(INT32_PREFIX);
    pub const NAN: Self = Self(CANONICAL_NAN_BITS);

    #[inline(always)]
    pub const fn from_i32(v: i32) -> Self {
        Self(INT32_PREFIX | (v as u32 as u64))
    }

    #[inline(always)]
    pub fn from_f64(v: f64) -> Self {
        if v.is_nan() {
            Self(CANONICAL_NAN_BITS)
        } else {
            Self(v.to_bits())
        }
    }

    /// Construct an `int32` fast-path value when `v` is an exact non-`-0.0` `i32`,
    /// otherwise store as an unboxed `f64`.
    #[inline(always)]
    pub fn from_number(v: f64) -> Self {
        let i = v as i32;
        if (i as f64) == v && !(i == 0 && v.is_sign_negative()) {
            Self::from_i32(i)
        } else {
            Self::from_f64(v)
        }
    }

    #[inline(always)]
    pub const fn from_bool(b: bool) -> Self {
        Self(BOOL_PREFIX | (b as u64))
    }

    #[inline(always)]
    pub const fn from_obj(r: GcRef) -> Self {
        Self(OBJ_PREFIX | (r.0 as u64))
    }

    #[inline(always)]
    pub const fn from_str(r: StrRef) -> Self {
        Self(STR_PREFIX | (r.0 as u64))
    }

    #[inline(always)]
    pub const fn from_sym(id: u32) -> Self {
        Self(SYM_PREFIX | (id as u64))
    }

    #[inline(always)]
    pub const fn from_bigint(r: GcRef) -> Self {
        Self(BIGINT_PREFIX | (r.0 as u64))
    }

    #[inline(always)]
    pub const fn from_host(id: u32) -> Self {
        Self(HOST_PREFIX | (id as u64))
    }

    #[inline(always)]
    pub const fn is_f64(self) -> bool {
        self.0 < QNAN_TAG_BASE
    }

    #[inline(always)]
    pub const fn is_int32(self) -> bool {
        (self.0 >> 32) == (INT32_PREFIX >> 32)
    }

    #[inline(always)]
    pub const fn both_int32(a: Self, b: Self) -> bool {
        ((a.0 ^ INT32_PREFIX) | (b.0 ^ INT32_PREFIX)) < 0x1_0000_0000
    }

    #[inline(always)]
    pub const fn is_number(self) -> bool {
        self.0 < BOOL_PREFIX
    }

    /// These consecutive tags use to_f64 directly in numeric operators.
    /// EMPTY and all values needing a lookup or conversion follow them.
    #[inline(always)]
    pub(crate) const fn is_number_bool_or_nullish(self) -> bool {
        self.0 <= UNDEFINED_BITS
    }

    #[inline(always)]
    pub const fn is_bool(self) -> bool {
        (self.0 >> 32) == (BOOL_PREFIX >> 32)
    }

    #[inline(always)]
    pub const fn is_null(self) -> bool {
        self.0 == NULL_BITS
    }

    #[inline(always)]
    pub const fn is_undefined(self) -> bool {
        self.0 == UNDEFINED_BITS
    }

    #[inline(always)]
    pub const fn is_nullish(self) -> bool {
        self.is_null() || self.is_undefined()
    }

    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.0 == EMPTY_BITS
    }

    #[inline(always)]
    pub const fn is_obj(self) -> bool {
        (self.0 >> 32) == (OBJ_PREFIX >> 32)
    }

    #[inline(always)]
    pub const fn is_str(self) -> bool {
        (self.0 >> 32) == (STR_PREFIX >> 32)
    }

    #[inline(always)]
    pub const fn is_sym(self) -> bool {
        (self.0 >> 32) == (SYM_PREFIX >> 32)
    }

    #[inline(always)]
    pub const fn as_sym(self) -> Option<u32> {
        if self.is_sym() {
            Some(self.0 as u32)
        } else {
            None
        }
    }

    #[inline(always)]
    pub const fn is_bigint(self) -> bool {
        (self.0 >> 32) == (BIGINT_PREFIX >> 32)
    }

    #[inline(always)]
    pub const fn is_host(self) -> bool {
        (self.0 >> 32) == (HOST_PREFIX >> 32)
    }

    #[inline(always)]
    pub const fn as_i32_unchecked(self) -> i32 {
        self.0 as u32 as i32
    }

    #[inline(always)]
    pub fn as_f64_unchecked(self) -> f64 {
        f64::from_bits(self.0)
    }

    #[inline(always)]
    pub const fn as_bool_unchecked(self) -> bool {
        (self.0 & 1) != 0
    }

    #[inline(always)]
    pub const fn as_obj_unchecked(self) -> GcRef {
        GcRef(self.0 as u32)
    }

    #[inline(always)]
    pub const fn as_str_unchecked(self) -> StrRef {
        StrRef(self.0 as u32)
    }

    #[inline(always)]
    pub const fn as_sym_unchecked(self) -> u32 {
        self.0 as u32
    }

    #[inline(always)]
    pub const fn as_bigint_unchecked(self) -> GcRef {
        GcRef(self.0 as u32)
    }

    #[inline(always)]
    pub fn as_bigint(self) -> Option<GcRef> {
        if self.is_bigint() {
            Some(GcRef(self.0 as u32))
        } else {
            None
        }
    }

    /// Returns `Some(GcRef)` if this value holds a GC-managed heap handle (`TAG_OBJ` or `TAG_BIGINT`).
    #[inline(always)]
    pub fn as_gc_ref(self) -> Option<GcRef> {
        if self.is_obj() || self.is_bigint() {
            Some(GcRef(self.0 as u32))
        } else {
            None
        }
    }

    #[inline(always)]
    pub const fn as_host_unchecked(self) -> u32 {
        self.0 as u32
    }

    #[inline(always)]
    pub fn as_obj(self) -> Option<GcRef> {
        if self.is_obj() {
            Some(GcRef(self.0 as u32))
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn as_str(self) -> Option<StrRef> {
        if self.is_str() {
            Some(StrRef(self.0 as u32))
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn to_f64(self) -> f64 {
        if self.is_int32() {
            self.as_i32_unchecked() as f64
        } else if self.is_f64() {
            self.as_f64_unchecked()
        } else if self.is_bool() {
            if self.as_bool_unchecked() { 1.0 } else { 0.0 }
        } else if self.is_null() {
            0.0
        } else {
            f64::NAN
        }
    }

    #[inline(always)]
    pub fn to_i32_fast(self) -> i32 {
        if self.is_int32() {
            self.as_i32_unchecked()
        } else if self.is_f64() {
            to_int32_f64(self.as_f64_unchecked())
        } else {
            to_int32_f64(self.to_f64())
        }
    }

    #[inline(always)]
    pub fn to_u32_fast(self) -> u32 {
        self.to_i32_fast() as u32
    }

    /// ES262 `===` strict equality (assumes strings are interned).
    #[inline(always)]
    pub fn strict_eq(a: Self, b: Self) -> bool {
        if a.0 == b.0 {
            return a.0 != CANONICAL_NAN_BITS;
        }
        if a.is_number() && b.is_number() {
            a.to_f64() == b.to_f64()
        } else {
            false
        }
    }

    /// ES262 `SameValue` (Object.is).
    #[inline]
    pub fn same_value(a: Self, b: Self) -> bool {
        if a.is_number() && b.is_number() {
            let af = a.to_f64();
            let bf = b.to_f64();
            if af.is_nan() && bf.is_nan() {
                return true;
            }
            if af == 0.0 && bf == 0.0 {
                return af.is_sign_negative() == bf.is_sign_negative();
            }
            af == bf
        } else {
            a.0 == b.0
        }
    }
}

/// ES262 `ToInt32` for `f64`.
#[inline]
pub fn to_int32_f64(x: f64) -> i32 {
    // Within the i64 range the casts truncate and keep exactly the low 32 bits.
    if x.abs() < i64::MAX as f64 {
        return x as i64 as i32;
    }
    if !x.is_finite() {
        return 0;
    }
    let trunc = x.trunc();
    let rem = trunc % 4294967296.0;
    let u = if rem < 0.0 { rem + 4294967296.0 } else { rem };
    (u as u64 as u32) as i32
}

/// ES262 `ToUint32` for `f64`.
#[inline]
pub fn to_uint32_f64(x: f64) -> u32 {
    to_int32_f64(x) as u32
}

/// The shortest digits that identify a finite number, like `1.5e3`
pub fn shortest_exponential(n: f64) -> String {
    let shortest = format!("{n:e}");
    let digits = shortest.bytes().take_while(|&b| b != b'e').filter(u8::is_ascii_digit).count();
    if digits > 15 {
        // Two numbers of this length can be equally close. Rust takes the upper one, but JS the even one.
        let even = format!("{:.*e}", digits - 1, n);
        if even.parse() == Ok(n) {
            return even;
        }
    }
    shortest
}

/// The decimal digits of an integer, including its sign.
#[inline]
pub(crate) fn decimal_i32(n: i32, buf: &mut [u8; 11]) -> &[u8] {
    let mut at = buf.len();
    let mut rest = n.unsigned_abs();
    loop {
        at -= 1;
        buf[at] = b'0' + (rest % 10) as u8;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    if n < 0 {
        at -= 1;
        buf[at] = b'-';
    }
    &buf[at..]
}

/// Format a JS `f64` to its ECMAScript string representation.
pub fn js_number_to_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n == 0.0 {
        return "0".to_string();
    }
    if n.is_infinite() {
        return if n.is_sign_negative() {
            "-Infinity".to_string()
        } else {
            "Infinity".to_string()
        };
    }
    let neg = n.is_sign_negative();
    let abs_n = n.abs();
    // Fast path for integers that have all their digits. Larger ones need the shortest digits that identify them.
    let i = abs_n as i64;
    if (i as f64) == abs_n && i < 9_007_199_254_740_992 {
        return if neg { format!("-{i}") } else { i.to_string() };
    }
    // Exact ES262 Number::toString (6.1.6.1.20) using Rust's shortest-decimal {:e}
    let sci = shortest_exponential(abs_n);
    let (mantissa, exp_str) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp_str.parse().unwrap_or(0);
    let mut digits = String::with_capacity(mantissa.len());
    for b in mantissa.bytes() {
        if b != b'.' {
            digits.push(b as char);
        }
    }
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let k = digits.len() as i32;
    let dec_pos = exp + 1; // ES262 `n`
    let mut out = String::with_capacity(28);
    if neg {
        out.push('-');
    }
    if k <= dec_pos && dec_pos <= 21 {
        out.push_str(&digits);
        for _ in 0..(dec_pos - k) {
            out.push('0');
        }
    } else if 0 < dec_pos && dec_pos <= 21 {
        let split = dec_pos as usize;
        out.push_str(&digits[..split]);
        out.push('.');
        out.push_str(&digits[split..]);
    } else if -6 < dec_pos && dec_pos <= 0 {
        out.push_str("0.");
        for _ in 0..(-dec_pos) {
            out.push('0');
        }
        out.push_str(&digits);
    } else if k == 1 {
        out.push_str(&digits);
        out.push('e');
        if exp >= 0 {
            out.push('+');
        }
        out.push_str(&exp.to_string());
    } else {
        out.push_str(&digits[..1]);
        out.push('.');
        out.push_str(&digits[1..]);
        out.push('e');
        if exp >= 0 {
            out.push('+');
        }
        out.push_str(&exp.to_string());
    }
    out
}

/// ES262 WhiteSpace and LineTerminator
pub fn is_js_space(c: char) -> bool {
    matches!(c, '\t'..='\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}')
}

pub fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_space)
}

/// ES262 Number::exponentiate
pub fn js_pow(base: f64, exp: f64) -> f64 {
    if exp.is_nan() || (base.abs() == 1.0 && exp.is_infinite()) {
        f64::NAN
    } else {
        base.powf(exp)
    }
}

fn parse_radix_digits(digits: &str, radix: u32) -> f64 {
    if digits.is_empty() {
        return f64::NAN;
    }
    let mut big = crate::bigint::JsBigInt::zero();
    let mut small = 0u64;
    for c in digits.chars() {
        let Some(d) = c.to_digit(radix) else { return f64::NAN };
        if big.is_zero() && small >> 58 == 0 {
            small = small * radix as u64 + d as u64;
        } else {
            if big.is_zero() {
                big = crate::bigint::JsBigInt::from_u64(small);
            }
            big.mul_u32_add(radix, d);
        }
    }
    if big.is_zero() { small as f64 } else { big.to_f64() }
}

/// Parse a JS string to `f64` per ES262 `StringNumericLiteral`.
pub fn js_string_to_number(s: &str) -> f64 {
    let t = js_trim(s);
    if t.is_empty() {
        return 0.0;
    }
    if t == "Infinity" || t == "+Infinity" {
        return f64::INFINITY;
    }
    if t == "-Infinity" {
        return f64::NEG_INFINITY;
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return parse_radix_digits(hex, 16);
    }
    if let Some(bin) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        return parse_radix_digits(bin, 2);
    }
    if let Some(oct) = t.strip_prefix("0o").or_else(|| t.strip_prefix("0O")) {
        return parse_radix_digits(oct, 8);
    }
    if t.bytes().any(|b| matches!(b, b'i' | b'I' | b'n' | b'N')) {
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

impl core::fmt::Debug for JsValue {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.is_f64() {
            write!(f, "F64({})", self.as_f64_unchecked())
        } else if self.is_int32() {
            write!(f, "Int32({})", self.as_i32_unchecked())
        } else if self.is_bool() {
            write!(f, "Bool({})", self.as_bool_unchecked())
        } else if self.is_null() {
            write!(f, "Null")
        } else if self.is_undefined() {
            write!(f, "Undefined")
        } else if self.is_empty() {
            write!(f, "Empty")
        } else if self.is_obj() {
            write!(f, "Obj({})", self.as_obj_unchecked().0)
        } else if self.is_str() {
            write!(f, "Str({})", self.as_str_unchecked().0)
        } else if self.is_host() {
            write!(f, "Host({})", self.as_host_unchecked())
        } else {
            write!(f, "Tagged(0x{:016x})", self.0)
        }
    }
}
