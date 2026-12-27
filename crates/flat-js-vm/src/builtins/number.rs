//! `Number`, `Math` and the functions for URIs

use super::*;

/// `encodeURI` and the like
pub(super) fn call_uri(
    id: u16,
    _this_val: JsValue,
    args: &[JsValue],
    heap: &mut Heap,
    strings: &mut StringPool,
    _symbols: &mut SymbolTable,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let arg = |i: usize| args.get(i).copied().unwrap_or(JsValue::UNDEFINED);
    match id {
        B_ENCODE_URI | B_ENCODE_URI_COMP => {
            let sr = value_to_string(arg(0), heap, strings, wk);
            if !crate::limits::has_memory(strings.len_of(sr).saturating_mul(6)) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid string length"));
            }
            let units = strings.get(sr).to_utf16();
            let comp = id == B_ENCODE_URI_COMP;
            let mut out = String::with_capacity(units.len());
            let mut i = 0;
            while i < units.len() {
                if !crate::limits::has_room(&mut out) {
                    return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid string length"));
                }
                let u = units[i];
                if (0xDC00..=0xDFFF).contains(&u) {
                    return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed"));
                }
                let ch = if (0xD800..=0xDBFF).contains(&u) {
                    if i + 1 >= units.len() {
                        return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed"));
                    }
                    let u2 = units[i + 1];
                    if !(0xDC00..=0xDFFF).contains(&u2) {
                        return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed"));
                    }
                    i += 2;
                    let cp = 0x10000 + (((u as u32) - 0xD800) << 10) + ((u2 as u32) - 0xDC00);
                    char::from_u32(cp).unwrap()
                } else {
                    i += 1;
                    char::from_u32(u as u32).unwrap()
                };
                if ch.is_ascii() {
                    let b = ch as u8;
                    let keep = b.is_ascii_alphanumeric()
                        || matches!(b, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')')
                        || (!comp && matches!(b, b';' | b'/' | b'?' | b':' | b'@' | b'&' | b'=' | b'+' | b'$' | b',' | b'#'));
                    if keep {
                        out.push(ch);
                    } else {
                        out.push_str(&format!("%{:02X}", b));
                    }
                } else {
                    let mut buf = [0u8; 4];
                    for &b in ch.encode_utf8(&mut buf).as_bytes() {
                        out.push_str(&format!("%{:02X}", b));
                    }
                }
            }
            Ok(JsValue::from_str(strings.intern_str(&out)))
        }
        B_DECODE_URI | B_DECODE_URI_COMP => {
            let sr = value_to_string(arg(0), heap, strings, wk);
            if !crate::limits::has_memory(strings.len_of(sr).saturating_mul(6)) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid string length"));
            }
            let units = strings.get(sr).to_utf16();
            let comp = id == B_DECODE_URI_COMP;
            let mut out: Vec<u16> = Vec::with_capacity(units.len());
            let mut i = 0;
            while i < units.len() {
                let u = units[i];
                if u == b'%' as u16 {
                    let start = i;
                    if i + 2 >= units.len() {
                        return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed"));
                    }
                    let parse_hex_byte = |pos: usize| -> Option<u8> {
                        if pos + 2 >= units.len() || units[pos] != b'%' as u16 {
                            return None;
                        }
                        let (h1, h2) = (units[pos + 1], units[pos + 2]);
                        let digit = |h: u16| char::from_u32(h as u32).and_then(|c| c.to_digit(16));
                        Some((digit(h1)? * 16 + digit(h2)?) as u8)
                    };
                    let Some(b0) = parse_hex_byte(i) else {
                        return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed"));
                    };
                    i += 3;
                    if b0 < 0x80 {
                        if !comp && matches!(b0, b';' | b'/' | b'?' | b':' | b'@' | b'&' | b'=' | b'+' | b'$' | b',' | b'#') {
                            out.extend_from_slice(&units[start..i]);
                        } else {
                            out.push(b0 as u16);
                        }
                    } else {
                        let n = if b0 & 0xE0 == 0xC0 { 2 }
                            else if b0 & 0xF0 == 0xE0 { 3 }
                            else if b0 & 0xF8 == 0xF0 { 4 }
                            else { return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed")); };
                        let mut utf8_bytes = [0u8; 4];
                        utf8_bytes[0] = b0;
                        for j in 1..n {
                            let Some(bj) = parse_hex_byte(i) else {
                                return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed"));
                            };
                            if bj & 0xC0 != 0x80 {
                                return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed"));
                            }
                            utf8_bytes[j] = bj;
                            i += 3;
                        }
                        match core::str::from_utf8(&utf8_bytes[..n]) {
                            Ok(decoded_str) => {
                                let mut ubuf = [0u16; 2];
                                for ch in decoded_str.chars() {
                                    out.extend_from_slice(ch.encode_utf16(&mut ubuf));
                                }
                            }
                            Err(_) => return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed")),
                        }
                    }
                } else {
                    out.push(u);
                    i += 1;
                }
            }
            Ok(JsValue::from_str(strings.intern_utf16(&out)))
        }
        _ => unreachable!(),
    }
}

/// `Math`
pub(super) fn call_math(
    id: u16,
    _this_val: JsValue,
    args: &[JsValue],
    heap: &mut Heap,
    strings: &mut StringPool,
    _symbols: &mut SymbolTable,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let arg = |i: usize| args.get(i).copied().unwrap_or(JsValue::UNDEFINED);
    match id {
        // --- Math ---
        B_MATH_ABS => Ok(JsValue::from_number(value_to_f64(arg(0), strings).abs())),
        B_MATH_FLOOR => Ok(JsValue::from_number(value_to_f64(arg(0), strings).floor())),
        B_MATH_CEIL => Ok(JsValue::from_number(value_to_f64(arg(0), strings).ceil())),
        B_MATH_ROUND => {
            let x = value_to_f64(arg(0), strings);
            let r = if x.fract() == 0.0 || !x.is_finite() {
                x
            } else {
                let f = x.floor();
                (if x - f >= 0.5 { f + 1.0 } else { f }).copysign(x)
            };
            Ok(JsValue::from_number(r))
        }
        B_MATH_TRUNC => Ok(JsValue::from_number(value_to_f64(arg(0), strings).trunc())),
        B_MATH_SQRT => Ok(JsValue::from_number(value_to_f64(arg(0), strings).sqrt())),
        B_MATH_POW => Ok(JsValue::from_number(js_pow(value_to_f64(arg(0), strings), value_to_f64(arg(1), strings)))),
        B_MATH_SIN => Ok(JsValue::from_number(value_to_f64(arg(0), strings).sin())),
        B_MATH_COS => Ok(JsValue::from_number(value_to_f64(arg(0), strings).cos())),
        B_MATH_TAN => Ok(JsValue::from_number(value_to_f64(arg(0), strings).tan())),
        B_MATH_ACOS => Ok(JsValue::from_number(value_to_f64(arg(0), strings).acos())),
        B_MATH_SUM_PRECISE => {
            let Some(r) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Math.sumPrecise requires an iterable"));
            };
            let items: Vec<JsValue> = match heap.get(r) {
                HeapObj::Array(a) => a.to_vec(),
                HeapObj::Set(s) => s.live().collect(),
                _ => return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Math.sumPrecise requires an iterable")),
            };
            let mut nan = false;
            let mut pinf = false;
            let mut ninf = false;
            let mut all_neg_zero = true;
            let mut finite = Vec::with_capacity(items.len());
            for v in items {
                if !v.is_number() {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Math.sumPrecise: element is not a number"));
                }
                let x = v.to_f64();
                nan |= x.is_nan();
                pinf |= x == f64::INFINITY;
                ninf |= x == f64::NEG_INFINITY;
                all_neg_zero &= x == 0.0 && x.is_sign_negative();
                if x.is_finite() {
                    finite.push(x);
                }
            }
            Ok(JsValue::from_number(if nan || (pinf && ninf) {
                f64::NAN
            } else if pinf {
                f64::INFINITY
            } else if ninf {
                f64::NEG_INFINITY
            } else if all_neg_zero {
                -0.0
            } else {
                sum_exact(&finite)
            }))
        }
        B_MATH_ACOSH => Ok(JsValue::from_number(value_to_f64(arg(0), strings).acosh())),
        B_MATH_ASIN => Ok(JsValue::from_number(value_to_f64(arg(0), strings).asin())),
        B_MATH_ASINH => Ok(JsValue::from_number(value_to_f64(arg(0), strings).asinh())),
        B_MATH_ATAN => Ok(JsValue::from_number(value_to_f64(arg(0), strings).atan())),
        B_MATH_ATANH => Ok(JsValue::from_number(value_to_f64(arg(0), strings).atanh())),
        B_MATH_ATAN2 => Ok(JsValue::from_number(value_to_f64(arg(0), strings).atan2(value_to_f64(arg(1), strings)))),
        B_MATH_CBRT => Ok(JsValue::from_number(value_to_f64(arg(0), strings).cbrt())),
        B_MATH_COSH => Ok(JsValue::from_number(value_to_f64(arg(0), strings).cosh())),
        B_MATH_EXPM1 => Ok(JsValue::from_number(value_to_f64(arg(0), strings).exp_m1())),
        B_MATH_FROUND => Ok(JsValue::from_number((value_to_f64(arg(0), strings) as f32) as f64)),
        B_MATH_HYPOT => {
            let mut sum_sq = 0.0_f64;
            let mut largest = 0.0_f64;
            let mut has_inf = false;
            let mut has_nan = false;
            for &a in args {
                let x = value_to_f64(a, strings);
                if x.is_infinite() { has_inf = true; }
                else if x.is_nan() { has_nan = true; }
                else { largest = largest.max(x.abs()); }
            }
            // Scale so that squaring neither overflows nor underflows
            if largest > 0.0 {
                let scale = 2f64.powi((largest.log2().floor() as i32).clamp(-1000, 1000));
                for &a in args {
                    let x = value_to_f64(a, strings) / scale;
                    sum_sq += x * x;
                }
                sum_sq = sum_sq.sqrt() * scale;
            }
            let res = if has_inf { f64::INFINITY } else if has_nan { f64::NAN } else { sum_sq };
            Ok(JsValue::from_number(res))
        }
        B_MATH_LOG => Ok(JsValue::from_number(value_to_f64(arg(0), strings).ln())),
        B_MATH_LOG1P => Ok(JsValue::from_number(value_to_f64(arg(0), strings).ln_1p())),
        B_MATH_LOG10 => Ok(JsValue::from_number(value_to_f64(arg(0), strings).log10())),
        B_MATH_LOG2 => Ok(JsValue::from_number(value_to_f64(arg(0), strings).log2())),
        B_MATH_SINH => Ok(JsValue::from_number(value_to_f64(arg(0), strings).sinh())),
        B_MATH_TANH => Ok(JsValue::from_number(value_to_f64(arg(0), strings).tanh())),
        B_MATH_EXP => Ok(JsValue::from_number(value_to_f64(arg(0), strings).exp())),
        B_MATH_RANDOM => Ok(JsValue::from_f64(heap.next_random())),
        B_MATH_SIGN => {
            let x = value_to_f64(arg(0), strings);
            let r = if x.is_nan() || x == 0.0 { x } else if x > 0.0 { 1.0 } else { -1.0 };
            Ok(JsValue::from_number(r))
        }
        B_MATH_CLZ32 => {
            let u = to_int32_f64(value_to_f64(arg(0), strings)) as u32;
            Ok(JsValue::from_i32(u.leading_zeros() as i32))
        }
        B_MATH_IMUL => {
            let a = to_int32_f64(value_to_f64(arg(0), strings));
            let b = to_int32_f64(value_to_f64(arg(1), strings));
            Ok(JsValue::from_i32(a.wrapping_mul(b)))
        }
        B_MATH_MAX => {
            let mut best = f64::NEG_INFINITY;
            for &a in args {
                let x = value_to_f64(a, strings);
                if x.is_nan() { return Ok(JsValue::NAN); }
                if x > best || (x == 0.0 && best == 0.0 && !x.is_sign_negative()) { best = x; }
            }
            Ok(JsValue::from_number(best))
        }
        B_MATH_MIN => {
            let mut best = f64::INFINITY;
            for &a in args {
                let x = value_to_f64(a, strings);
                if x.is_nan() { return Ok(JsValue::NAN); }
                if x < best || (x == 0.0 && best == 0.0 && x.is_sign_negative()) { best = x; }
            }
            Ok(JsValue::from_number(best))
        }
        B_MATH_F16ROUND => {
            let x = value_to_f64(arg(0), strings);
            Ok(JsValue::from_number(f64_to_f16_f64(x)))
        }
        _ => unreachable!(),
    }
}

/// `Number`, `parseInt` and `parseFloat`
pub(super) fn call_number(
    id: u16,
    this_val: JsValue,
    args: &[JsValue],
    heap: &mut Heap,
    strings: &mut StringPool,
    _symbols: &mut SymbolTable,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let arg = |i: usize| args.get(i).copied().unwrap_or(JsValue::UNDEFINED);
    match id {
        B_GLOBAL_IS_NAN => Ok(JsValue::from_bool(value_to_f64(arg(0), strings).is_nan())),
        B_GLOBAL_IS_FINITE => Ok(JsValue::from_bool(value_to_f64(arg(0), strings).is_finite())),
        B_GLOBAL_PARSE_FLOAT => {
            let sr = value_to_string(arg(0), heap, strings, wk);
            let s = strings.get(sr).to_rust_string();
            let t = s.trim_start_matches(crate::value::is_js_space);
            // Parse longest valid numeric prefix
            let mut end = 0;
            let bytes = t.as_bytes();
            if end < bytes.len() && (bytes[end] == b'+' || bytes[end] == b'-') {
                end += 1;
            }
            if t[end..].starts_with("Infinity") {
                return Ok(JsValue::from_f64(if t.starts_with('-') { f64::NEG_INFINITY } else { f64::INFINITY }));
            }
            let mut has_digit = false;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                has_digit = true;
                end += 1;
            }
            if end < bytes.len() && bytes[end] == b'.' {
                end += 1;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    has_digit = true;
                    end += 1;
                }
            }
            if has_digit && end < bytes.len() && (bytes[end] == b'e' || bytes[end] == b'E') {
                let exp_start = end;
                end += 1;
                if end < bytes.len() && (bytes[end] == b'+' || bytes[end] == b'-') {
                    end += 1;
                }
                let mut exp_digits = false;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    exp_digits = true;
                    end += 1;
                }
                if !exp_digits {
                    end = exp_start;
                }
            }
            if !has_digit {
                Ok(JsValue::NAN)
            } else {
                Ok(JsValue::from_number(t[..end].parse::<f64>().unwrap_or(f64::NAN)))
            }
        }
        B_GLOBAL_PARSE_INT => {
            let sr = value_to_string(arg(0), heap, strings, wk);
            let s = strings.get(sr).to_rust_string();
            let mut t = s.trim_start_matches(crate::value::is_js_space);
            let mut sign = 1.0f64;
            if let Some(rest) = t.strip_prefix('-') {
                sign = -1.0;
                t = rest;
            } else if let Some(rest) = t.strip_prefix('+') {
                t = rest;
            }
            let mut radix = if args.len() >= 2 && !arg(1).is_undefined() {
                to_int32_f64(value_to_f64(arg(1), strings))
            } else {
                0
            };
            if radix == 0 {
                if t.starts_with("0x") || t.starts_with("0X") {
                    radix = 16;
                    t = &t[2..];
                } else {
                    radix = 10;
                }
            } else if radix == 16 && (t.starts_with("0x") || t.starts_with("0X")) {
                t = &t[2..];
            }
            if !(2..=36).contains(&radix) {
                return Ok(JsValue::NAN);
            }
            let end = t.find(|c: char| !c.is_digit(radix as u32)).unwrap_or(t.len());
            if end == 0 {
                Ok(JsValue::NAN)
            } else {
                Ok(JsValue::from_number(sign * digits_to_f64(&t[..end], radix as u32)))
            }
        }
        // --- Number & Boolean ---
        B_NUMBER_CTOR => {
            if args.is_empty() {
                Ok(JsValue::ZERO)
            } else {
                let v = arg(0);
                if v.is_sym() {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a number"));
                }
                if let Some(br) = v.as_bigint() {
                    if let HeapObj::BigInt(bi) = heap.get(br) {
                        return Ok(JsValue::from_number(bi.to_f64()));
                    }
                }
                Ok(JsValue::from_number(value_to_f64(v, strings)))
            }
        }
        B_NUMBER_IS_NAN => Ok(JsValue::from_bool(arg(0).is_f64() && arg(0).as_f64_unchecked().is_nan())),
        B_NUMBER_IS_FINITE => Ok(JsValue::from_bool(arg(0).is_int32() || (arg(0).is_f64() && arg(0).as_f64_unchecked().is_finite()))),
        B_NUMBER_IS_INTEGER => {
            let v = arg(0);
            let ok = if v.is_int32() {
                true
            } else if v.is_f64() {
                let f = v.as_f64_unchecked();
                f.is_finite() && f.trunc() == f
            } else {
                false
            };
            Ok(JsValue::from_bool(ok))
        }
        B_NUMBER_IS_SAFE_INTEGER => {
            let v = arg(0);
            let ok = if v.is_int32() {
                true
            } else if v.is_f64() {
                let f = v.as_f64_unchecked();
                f.is_finite() && f.trunc() == f && f.abs() <= 9007199254740991.0
            } else {
                false
            };
            Ok(JsValue::from_bool(ok))
        }
        B_NUMBER_TO_FIXED => {
            let n = this_number_value(this_val, heap, strings, wk, realm)?;
            let df = if args.is_empty() || arg(0).is_undefined() { 0.0 } else { to_number_checked(arg(0), heap, strings, wk, realm)? };
            let di = if df.is_nan() { 0.0 } else { df.trunc() };
            if !(0.0..=100.0).contains(&di) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "toFixed() digits argument must be between 0 and 100"));
            }
            if !(n.abs() < 1e21) {
                return Ok(JsValue::from_str(strings.intern_str(&js_number_to_string(n))));
            }
            let s = format_fixed(n, di as usize);
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_NUMBER_TO_EXPONENTIAL => {
            let n = this_number_value(this_val, heap, strings, wk, realm)?;
            if args.is_empty() || arg(0).is_undefined() {
                if !n.is_finite() {
                    return Ok(JsValue::from_str(strings.intern_str(&js_number_to_string(n))));
                }
                let s = shortest_exponential(if n == 0.0 { 0.0 } else { n }).replace("e", "e+").replace("e+-", "e-");
                return Ok(JsValue::from_str(strings.intern_str(&s)));
            }
            let df = to_number_checked(arg(0), heap, strings, wk, realm)?;
            if !n.is_finite() {
                return Ok(JsValue::from_str(strings.intern_str(&js_number_to_string(n))));
            }
            let di = if df.is_nan() { 0.0 } else { df.trunc() };
            if !(0.0..=100.0).contains(&di) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "toExponential() argument must be between 0 and 100"));
            }
            let (digits, e) = round_to_digits(n.abs(), di as usize + 1);
            let s = format!("{}{}", if n < 0.0 { "-" } else { "" }, exponential(&digits, e));
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_NUMBER_TO_PRECISION => {
            let n = this_number_value(this_val, heap, strings, wk, realm)?;
            if args.is_empty() || arg(0).is_undefined() {
                return Ok(JsValue::from_str(strings.intern_str(&js_number_to_string(n))));
            }
            let pf = to_number_checked(arg(0), heap, strings, wk, realm)?;
            if !n.is_finite() {
                return Ok(JsValue::from_str(strings.intern_str(&js_number_to_string(n))));
            }
            let pi = if pf.is_nan() { 0.0 } else { pf.trunc() };
            if !(1.0..=100.0).contains(&pi) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "toPrecision() argument must be between 1 and 100"));
            }
            let p = pi as usize;
            let (digits, e) = round_to_digits(n.abs(), p);
            let body = if e < -6 || e >= p as i32 {
                exponential(&digits, e)
            } else if e < 0 {
                format!("0.{}{digits}", "0".repeat((-e - 1) as usize))
            } else if e as usize + 1 == p {
                digits
            } else {
                format!("{}.{}", &digits[..e as usize + 1], &digits[e as usize + 1..])
            };
            let s = format!("{}{body}", if n < 0.0 { "-" } else { "" });
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_NUMBER_TO_STRING => {
            let n = this_number_value(this_val, heap, strings, wk, realm)?;
            let radix_f = if args.is_empty() || arg(0).is_undefined() {
                10.0
            } else {
                let f = to_number_checked(arg(0), heap, strings, wk, realm)?;
                if f.is_nan() { 0.0 } else { f.trunc() }
            };
            if !(2.0..=36.0).contains(&radix_f) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "toString() radix argument must be between 2 and 36"));
            }
            let radix = radix_f as u32;
            if !n.is_finite() || n == 0.0 || radix == 10 {
                return Ok(JsValue::from_str(strings.intern_str(&js_number_to_string(n))));
            }
            let sign = if n < 0.0 { "-" } else { "" };
            let s = format!("{sign}{}", to_radix_string(n.abs(), radix));
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        _ => unreachable!(),
    }
}

/// The number that is nearest to an integer with these digits
fn digits_to_f64(digits: &str, radix: u32) -> f64 {
    if radix == 10 {
        return digits.parse().unwrap_or(f64::NAN);
    }
    // More bits than a double has. All that follows them only matters if it is not zero.
    const ENOUGH: u128 = 1 << 100;
    let (mut value, mut dropped) = (0u128, 0i32);
    for digit in digits.chars().filter_map(|c| c.to_digit(radix)) {
        if value < ENOUGH {
            value = value * radix as u128 + digit as u128;
        } else {
            value |= (digit != 0) as u128;
            dropped = dropped.saturating_add(1);
        }
    }
    value as f64 * (radix as f64).powi(dropped)
}

/// A positive finite number in another radix, with as few digits as it takes to tell it from all other numbers
fn to_radix_string(n: f64, radix: u32) -> String {
    if n <= MAX_SAFE && n.trunc() == n {
        return JsBigInt::from_u64(n as u64).to_radix_string(radix);
    }
    let digit = |d: u32| char::from_digit(d, radix).unwrap_or('0');
    let (digits, point) = shortest_digits(n, radix);
    let text: String = digits.iter().map(|&d| digit(d)).collect();
    if point <= 0 {
        format!("0.{}{text}", "0".repeat(-point as usize))
    } else if point as usize >= text.len() {
        format!("{text}{}", "0".repeat(point as usize - text.len()))
    } else {
        format!("{}.{}", &text[..point as usize], &text[point as usize..])
    }
}

const MAX_SAFE: f64 = 9007199254740992.0;

/// The digits of a positive number after `0.`, and the power of the radix to multiply that by. This is the exact
/// algorithm of Steele and White: `r / s` is what is left, and `low / s` and `high / s` are how far away from it another
/// number still rounds to `n`.
fn shortest_digits(n: f64, radix: u32) -> (Vec<u32>, i32) {
    let bits = n.to_bits();
    let (biased, fraction) = ((bits >> 52) as i32, bits & ((1 << 52) - 1));
    let mantissa = if biased == 0 { fraction } else { fraction | 1 << 52 };
    let exponent = biased.max(1) - 1075;
    // The numbers below a power of two are only half as far apart
    let uneven = fraction == 0 && biased > 1;
    let scale = 1 + uneven as usize;
    let power = |bits: usize| JsBigInt::from_u64(1).shl_bits(bits);
    let mut r = JsBigInt::from_u64(mantissa).shl_bits(exponent.max(0) as usize + scale);
    let mut s = power((-exponent).max(0) as usize + scale);
    let mut low = power(exponent.max(0) as usize);
    let mut high = low.shl_bits(uneven as usize);
    // Halfway to another number rounds to the even mantissa
    let even = mantissa % 2 == 0;
    let above = |r: &JsBigInt, high: &JsBigInt, s: &JsBigInt| match r.add(high).sub(s) {
        rest if rest.is_zero() => even,
        rest => !rest.neg,
    };
    let mut point = 0;
    while above(&r, &high, &s) {
        s.mul_u32_add(radix, 0);
        point += 1;
    }
    let mut digits = Vec::new();
    loop {
        for value in [&mut r, &mut low, &mut high] {
            value.mul_u32_add(radix, 0);
        }
        if digits.is_empty() && !above(&r, &high, &s) {
            point -= 1;
            continue;
        }
        let mut digit = 0;
        loop {
            let rest = r.sub(&s);
            if rest.neg {
                break;
            }
            r = rest;
            digit += 1;
        }
        let gap = low.sub(&r);
        let down = if gap.is_zero() { even } else { !gap.neg };
        let up = above(&r, &high, &s);
        if !down && !up {
            digits.push(digit);
            continue;
        }
        let half = r.add(&r).sub(&s);
        let nearer_up = if half.is_zero() { digit % 2 == 1 } else { !half.neg };
        digits.push(digit + (up && (!down || nearer_up)) as u32);
        return (digits, point);
    }
}

pub(super) fn this_number_value(
    this_val: JsValue,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<f64, JsValue> {
    if this_val.is_number() {
        return Ok(this_val.to_f64());
    }
    if let Some(r) = this_val.as_obj() {
        if let HeapObj::Object(o) = heap.get(r) {
            if let Some(pv) = o.primitive {
                if pv.is_number() && o.cls != CLS_DATE {
                    return Ok(pv.to_f64());
                }
            }
        }
    }
    Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Number.prototype method requires that 'this' be a Number"))
}

/// Add one unit in the last place of a decimal string such as "9.99".
pub(super) fn increment_decimal(s: &mut Vec<u8>) {
    for b in s.iter_mut().rev() {
        match *b {
            b'.' => {}
            b'9' => *b = b'0',
            _ => {
                *b += 1;
                return;
            }
        }
    }
    s.insert(0, b'1');
}

/// `n` with `digits` fraction digits. Rust rounds an exact tie to even, JS away from zero.
pub(super) fn format_fixed(n: f64, digits: usize) -> String {
    let a = n.abs();
    let mut s = format!("{:.*}", digits, a).into_bytes();
    let longer = format!("{:.*}", digits + 1, a);
    // `a` has at most digits + 1 decimals exactly when it has at most that many binary ones
    let exact = (a * 2f64.powi(digits as i32 + 1)).fract() == 0.0;
    if exact && longer.ends_with('5') {
        s = longer.into_bytes();
        s.pop();
        if s.last() == Some(&b'.') {
            s.pop();
        }
        increment_decimal(&mut s);
    }
    if n < 0.0 {
        s.insert(0, b'-');
    }
    String::from_utf8(s).unwrap()
}

/// The first `count` significant digits of `a` >= 0 (ties away from zero) and the decimal exponent.
pub(super) fn round_to_digits(a: f64, count: usize) -> (String, i32) {
    let split = |s: String| {
        let (m, e) = s.split_once('e').unwrap();
        (m.replace('.', ""), e.parse::<i32>().unwrap())
    };
    let (longer, e) = split(format!("{:.*e}", count, a));
    if longer.ends_with('5') {
        // 800 digits hold every f64 exactly
        let (exact, _) = split(format!("{:.800e}", a));
        if exact.as_bytes()[count] == b'5' && exact.as_bytes()[count + 1..].iter().all(|&b| b == b'0') {
            let mut d = longer.into_bytes();
            d.pop();
            let carried = d.iter().all(|&b| b == b'9');
            increment_decimal(&mut d);
            d.truncate(count);
            return (String::from_utf8(d).unwrap(), e + carried as i32);
        }
    }
    split(format!("{:.*e}", count - 1, a))
}

pub(super) fn exponential(digits: &str, e: i32) -> String {
    let (first, rest) = digits.split_at(1);
    let sign = if e < 0 { '-' } else { '+' };
    let dot = if rest.is_empty() { "" } else { "." };
    format!("{first}{dot}{rest}e{sign}{}", e.abs())
}

/// ES262 21.3.2.34 Math.sumPrecise over finite numbers: exact sum, rounded once.
pub(super) fn sum_exact(items: &[f64]) -> f64 {
    // Fixed point with 32 bits per limb; limb 0 starts at 2^-1074
    let mut limbs = [0i64; 70];
    for (n, &x) in items.iter().enumerate() {
        let bits = x.to_bits();
        let exp = ((bits >> 52) & 0x7FF) as usize;
        let frac = bits & 0x000F_FFFF_FFFF_FFFF;
        let (m, shift) = if exp == 0 { (frac, 0) } else { (frac | 1 << 52, exp - 1) };
        let wide = (m as u128) << (shift % 32);
        for i in 0..3 {
            let part = (wide >> (32 * i)) as u32 as i64;
            limbs[shift / 32 + i] += if x.is_sign_negative() { -part } else { part };
        }
        if n % (1 << 30) == (1 << 30) - 1 {
            carry_limbs(&mut limbs);
        }
    }
    carry_limbs(&mut limbs);
    let neg = limbs[69] < 0;
    if neg {
        limbs.iter_mut().for_each(|l| *l = -*l);
        carry_limbs(&mut limbs);
    }
    let bit = |i: usize| (limbs[i / 32] >> (i % 32)) & 1 == 1;
    let Some(top) = (0..70 * 32).rev().find(|&i| bit(i)) else { return 0.0 };
    let mag = if top <= 52 {
        f64::from_bits((limbs[0] | limbs[1] << 32) as u64)
    } else {
        let low = top - 52;
        let mut m = (low..=top).rev().fold(0u64, |acc, i| (acc << 1) | bit(i) as u64);
        if bit(low - 1) && (m & 1 == 1 || (0..low - 1).any(bit)) {
            m += 1;
        }
        // The implicit leading bit of `m` adds one to the exponent field
        let out = ((low as u64) << 52) + m;
        if out >= 0x7FF << 52 { f64::INFINITY } else { f64::from_bits(out) }
    };
    if neg { -mag } else { mag }
}

pub(super) fn carry_limbs(limbs: &mut [i64; 70]) {
    for i in 0..69 {
        let carry = limbs[i] >> 32;
        limbs[i] -= carry << 32;
        limbs[i + 1] += carry;
    }
}
