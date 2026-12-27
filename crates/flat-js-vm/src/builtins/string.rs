//! `String`

use super::*;
use crate::heap::{JsString, MAX_STRING_LEN};

/// `String`
pub(super) fn call_string(
    id: u16,
    this_val: JsValue,
    args: &[JsValue],
    heap: &mut Heap,
    strings: &mut StringPool,
    symbols: &mut SymbolTable,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let arg = |i: usize| args.get(i).copied().unwrap_or(JsValue::UNDEFINED);
    if matches!(
        id,
        B_STRING_CHAR_AT
            | B_STRING_CHAR_CODE_AT
            | B_STRING_SLICE
            | B_STRING_SUBSTRING
            | B_STRING_INDEX_OF
            | B_STRING_LAST_INDEX_OF
            | B_STRING_INCLUDES
            | B_STRING_STARTS_WITH
            | B_STRING_ENDS_WITH
            | B_STRING_SPLIT
            | B_STRING_TRIM
            | B_STRING_TRIM_START
            | B_STRING_TRIM_END
            | B_STRING_TO_LOWER
            | B_STRING_TO_UPPER
            | B_STRING_REPEAT
            | B_STRING_REPLACE_ALL
            | B_STRING_PAD_START
            | B_STRING_PAD_END
            | B_STRING_CODE_POINT_AT
            | B_STRING_AT
            | B_STRING_CONCAT
            | B_STRING_NORMALIZE
            | B_STRING_LOCALE_COMPARE
    ) && this_val.is_nullish()
    {
        return Err(make_error_obj(
            heap,
            strings,
            wk,
            realm.type_error_proto,
            "TypeError",
            "String.prototype method called on null or undefined",
        ));
    }

    match id {
        // --- String ---
        B_STRING_CTOR => {
            if args.is_empty() {
                Ok(JsValue::from_str(wk.empty))
            } else if arg(0).is_sym() {
                Ok(symbol_text(symbols.description(arg(0).as_sym_unchecked()), strings))
            } else {
                Ok(JsValue::from_str(value_to_string(arg(0), heap, strings, wk)))
            }
        }
        B_STRING_FROM_CHAR_CODE => {
            let units: Vec<u16> = args
                .iter()
                .map(|&a| (to_int32_f64(value_to_f64(a, strings)) & 0xFFFF) as u16)
                .collect();
            Ok(JsValue::from_str(strings.intern_utf16(&units)))
        }
        B_STRING_CHAR_AT => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let idx = value_to_f64(arg(0), strings) as isize;
            let unit = if idx >= 0 { strings.get(sr).code_unit_at(idx as usize) } else { None };
            match unit {
                Some(u) => Ok(JsValue::from_str(strings.intern_utf16(&[u]))),
                None => Ok(JsValue::from_str(wk.empty)),
            }
        }
        B_STRING_CHAR_CODE_AT => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let idx = value_to_f64(arg(0), strings) as isize;
            let unit = if idx >= 0 { strings.get(sr).code_unit_at(idx as usize) } else { None };
            match unit {
                Some(u) => Ok(JsValue::from_i32(u as i32)),
                None => Ok(JsValue::NAN),
            }
        }
        B_STRING_SLICE => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let len = strings.len_of(sr);
            let s = if args.is_empty() || arg(0).is_undefined() { 0 } else { resolve_slice_index(value_to_f64(arg(0), strings) as i64, len) };
            let e = if args.len() < 2 || arg(1).is_undefined() { len } else { resolve_slice_index(value_to_f64(arg(1), strings) as i64, len) };
            Ok(JsValue::from_str(strings.slice(sr, s.min(e), e)))
        }
        B_STRING_SUBSTRING => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let len = strings.len_of(sr);
            let clamp = |v: JsValue, def: usize| {
                if v.is_undefined() { def } else {
                    let f = value_to_f64(v, strings);
                    if f.is_nan() || f < 0.0 { 0 } else { (f as usize).min(len) }
                }
            };
            let mut s = clamp(arg(0), 0);
            let mut e = clamp(arg(1), len);
            if s > e { core::mem::swap(&mut s, &mut e); }
            Ok(JsValue::from_str(strings.slice(sr, s, e)))
        }
        B_STRING_INDEX_OF | B_STRING_INCLUDES | B_STRING_STARTS_WITH | B_STRING_ENDS_WITH => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let needle_sr = value_to_string(arg(0), heap, strings, wk);
            let (hay, needle) = (strings.get(sr), strings.get(needle_sr));
            let default = if id == B_STRING_ENDS_WITH { hay.len() } else { 0 };
            let pos = if arg(1).is_undefined() { default } else { clamp_index(value_to_f64(arg(1), strings), hay.len()) };
            let matches_at = |p: usize| {
                p + needle.len() <= hay.len() && hay.has_at(p, needle)
            };
            Ok(match id {
                B_STRING_INDEX_OF => JsValue::from_i32(find_units(hay, needle, pos).map_or(-1, |i| i as i32)),
                B_STRING_INCLUDES => JsValue::from_bool(find_units(hay, needle, pos).is_some()),
                B_STRING_STARTS_WITH => JsValue::from_bool(matches_at(pos)),
                _ => JsValue::from_bool(pos.checked_sub(needle.len()).map_or(false, matches_at)),
            })
        }
        B_STRING_SPLIT => {
            // (separator string, limit), already converted by the JS side
            let sr = value_to_string(this_val, heap, strings, wk);
            let sep_sr = value_to_string(arg(0), heap, strings, wk);
            let limit = if arg(1).is_undefined() { usize::MAX } else { value_to_f64(arg(1), strings) as usize };
            let (len, sep_len) = (strings.len_of(sr), strings.len_of(sep_sr));
            let mut parts = Vec::new();
            if sep_len == 0 {
                parts.extend((0..len.min(limit)).map(|i| JsValue::from_str(strings.slice(sr, i, i + 1))));
            } else {
                let mut from = 0;
                while parts.len() < limit {
                    let at = find_units(strings.get(sr), strings.get(sep_sr), from);
                    parts.push(JsValue::from_str(strings.slice(sr, from, at.unwrap_or(len))));
                    match at {
                        Some(at) => from = at + sep_len,
                        None => break,
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(parts, Some(realm.array_proto))))))
        }
        B_STRING_TRIM | B_STRING_TRIM_START | B_STRING_TRIM_END => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let s = strings.get(sr);
            let is_space = |i: usize| {
                s.code_unit_at(i).and_then(|u| char::from_u32(u as u32)).map_or(false, crate::value::is_js_space)
            };
            let (mut start, mut end) = (0, s.len());
            if id != B_STRING_TRIM_END {
                while start < end && is_space(start) { start += 1; }
            }
            if id != B_STRING_TRIM_START {
                while end > start && is_space(end - 1) { end -= 1; }
            }
            Ok(JsValue::from_str(strings.slice(sr, start, end)))
        }
        B_STRING_TO_LOWER => {
            let sr = value_to_string(this_val, heap, strings, wk);
            Ok(JsValue::from_str(map_text(sr, strings, |s| s.to_lowercase())))
        }
        B_STRING_TO_UPPER => {
            let sr = value_to_string(this_val, heap, strings, wk);
            Ok(JsValue::from_str(map_text(sr, strings, |s| s.to_uppercase())))
        }
        B_STRING_REPEAT => {
            if this_val.is_sym() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a string"));
            }
            let sr = value_to_string(this_val, heap, strings, wk);
            let n = to_number_checked(arg(0), heap, strings, wk, realm)?;
            let count = if n.is_nan() { 0.0 } else { n.trunc() };
            if count < 0.0 || !count.is_finite() {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid count value"));
            }
            let base = strings.get(sr);
            if base.len() == 0 || count == 0.0 {
                return Ok(JsValue::from_str(wk.empty));
            }
            let size = count * base.len() as f64;
            if size > 32.0 * 1024.0 * 1024.0 || !crate::limits::has_memory(size as usize * 2) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid string length"));
            }
            let text = match base {
                JsString::Latin1(b) => JsString::Latin1(b.repeat(count as usize)),
                JsString::Utf16(u) => JsString::Utf16(u.repeat(count as usize)),
            };
            Ok(JsValue::from_str(strings.intern_js(text)))
        }
        B_STRING_FROM_CODE_POINT => {
            let mut units: Vec<u16> = Vec::with_capacity(args.len());
            for &a in args {
                let f = to_number_checked(a, heap, strings, wk, realm)?;
                if !f.is_finite() || f < 0.0 || f > 0x10FFFF as f64 || f.trunc() != f {
                    return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid code point"));
                }
                let cp = f as u32;
                if cp <= 0xFFFF {
                    units.push(cp as u16);
                } else {
                    let v = cp - 0x10000;
                    units.push((0xD800 + (v >> 10)) as u16);
                    units.push((0xDC00 + (v & 0x3FF)) as u16);
                }
            }
            Ok(JsValue::from_str(strings.intern_utf16(&units)))
        }
        B_STRING_AT => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let len = strings.len_of(sr) as i64;
            let idx_f = value_to_f64(arg(0), strings);
            let mut k = if idx_f.is_nan() { 0 } else { idx_f.trunc() as i64 };
            if k < 0 { k += len; }
            if k >= 0 && k < len {
                Ok(JsValue::from_str(strings.slice(sr, k as usize, k as usize + 1)))
            } else {
                Ok(JsValue::UNDEFINED)
            }
        }
        B_STRING_CODE_POINT_AT => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let units = strings.get(sr);
            let pf = value_to_f64(arg(0), strings);
            let pos = if pf.is_nan() { 0 } else { pf.trunc() as i64 };
            if pos < 0 || pos as usize >= units.len() {
                return Ok(JsValue::UNDEFINED);
            }
            let p = pos as usize;
            let first = units.code_unit_at(p).unwrap() as u32;
            if (0xD800..=0xDBFF).contains(&first) && p + 1 < units.len() {
                let second = units.code_unit_at(p + 1).unwrap() as u32;
                if (0xDC00..=0xDFFF).contains(&second) {
                    let cp = ((first - 0xD800) << 10) + (second - 0xDC00) + 0x10000;
                    return Ok(JsValue::from_i32(cp as i32));
                }
            }
            Ok(JsValue::from_i32(first as i32))
        }
        B_STRING_CONCAT => {
            let first = value_to_string(this_val, heap, strings, wk);
            let mut parts = vec![first];
            parts.extend(args.iter().map(|&a| value_to_string(a, heap, strings, wk)));
            let len: usize = parts.iter().map(|&part| strings.len_of(part)).sum();
            if len > MAX_STRING_LEN {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid string length"));
            }
            if len >= crate::limits::LONG {
                // Shares the text of its parts
                return Ok(JsValue::from_str(parts[1..].iter().fold(first, |out, &part| strings.concat(out, part))));
            }
            let mut out = Vec::with_capacity(len);
            for part in parts {
                match strings.get(part) {
                    JsString::Latin1(b) => out.extend(b.iter().copied().map(u16::from)),
                    JsString::Utf16(u) => out.extend_from_slice(u),
                }
            }
            Ok(JsValue::from_str(strings.intern_utf16(&out)))
        }
        B_STRING_LAST_INDEX_OF => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let nsr = value_to_string(arg(0), heap, strings, wk);
            let pf = if arg(1).is_undefined() { f64::NAN } else { value_to_f64(arg(1), strings) };
            let (hay, needle) = (strings.get(sr).to_utf16(), strings.get(nsr).to_utf16());
            let idx = hay.len().checked_sub(needle.len()).and_then(|last| {
                let from = if pf.is_nan() { last } else { clamp_index(pf, last) };
                (0..=from).rev().find(|&i| {
                    let same = needle.iter().zip(&hay[i..]).take_while(|(a, b)| a == b).count();
                    crate::limits::scan(same * 4);
                    same == needle.len()
                })
            });
            Ok(JsValue::from_i32(idx.map_or(-1, |i| i as i32)))
        }
        B_STRING_NORMALIZE => {
            use unicode_normalization::UnicodeNormalization;
            if this_val.is_sym() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a string"));
            }
            let sr = value_to_string(this_val, heap, strings, wk);
            let form_str = if args.is_empty() || arg(0).is_undefined() {
                "NFC".to_string()
            } else {
                if arg(0).is_sym() {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a string"));
                }
                let fsr = value_to_string(arg(0), heap, strings, wk);
                strings.get(fsr).to_rust_string()
            };
            if !crate::limits::has_memory(strings.len_of(sr).saturating_mul(4)) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid string length"));
            }
            if !matches!(form_str.as_str(), "NFC" | "NFD" | "NFKC" | "NFKD") {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "The normalization form should be one of NFC, NFD, NFKC, NFKD."));
            }
            let mut is_too_long = false;
            let norm = map_text(sr, strings, |s| {
                let mut out = String::with_capacity(s.len() + 16);
                let mut collect = |chars: &mut dyn Iterator<Item = char>| {
                    for c in chars {
                        if is_too_long || !crate::limits::has_room(&mut out) {
                            is_too_long = true;
                            return;
                        }
                        out.push(c);
                    }
                };
                match form_str.as_str() {
                    "NFC" => collect(&mut s.nfc()),
                    "NFD" => collect(&mut s.nfd()),
                    "NFKC" => collect(&mut s.nfkc()),
                    _ => collect(&mut s.nfkd()),
                }
                out
            });
            if is_too_long {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid string length"));
            }
            Ok(JsValue::from_str(norm))
        }
        B_STRING_PAD_START | B_STRING_PAD_END => {
            if this_val.is_sym() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a string"));
            }
            let sr = value_to_string(this_val, heap, strings, wk);
            let s_units = strings.get(sr).to_utf16();
            let target_f = to_number_checked(arg(0), heap, strings, wk, realm)?;
            let target_len = if target_f.is_nan() || target_f <= 0.0 {
                0usize
            } else {
                target_f.trunc() as usize
            };
            if target_len <= s_units.len() {
                return Ok(JsValue::from_str(sr));
            }
            let fill_units = if args.len() < 2 || arg(1).is_undefined() {
                vec![b' ' as u16]
            } else {
                if arg(1).is_sym() {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a string"));
                }
                let fsr = value_to_string(arg(1), heap, strings, wk);
                strings.get(fsr).to_utf16()
            };
            if fill_units.is_empty() {
                return Ok(JsValue::from_str(sr));
            }
            if target_len > MAX_STRING_LEN || !crate::limits::has_memory(target_len.saturating_mul(4)) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid string length"));
            }
            let pad_needed = target_len - s_units.len();
            let mut pad: Vec<u16> = Vec::with_capacity(pad_needed);
            while pad.len() < pad_needed {
                let rem = pad_needed - pad.len();
                let take = rem.min(fill_units.len());
                pad.extend_from_slice(&fill_units[..take]);
            }
            let mut out: Vec<u16> = Vec::with_capacity(target_len);
            if id == B_STRING_PAD_START {
                out.extend_from_slice(&pad);
                out.extend_from_slice(&s_units);
            } else {
                out.extend_from_slice(&s_units);
                out.extend_from_slice(&pad);
            }
            Ok(JsValue::from_str(strings.intern_utf16(&out)))
        }
        B_STRING_REPLACE_ALL => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let hay = strings.get(sr).to_rust_string();
            let nsr = value_to_string(arg(0), heap, strings, wk);
            let needle = strings.get(nsr).to_rust_string();
            let rsr = value_to_string(arg(1), heap, strings, wk);
            let rep = strings.get(rsr).to_rust_string();
            let out = hay.replace(&needle, &rep);
            Ok(JsValue::from_str(strings.intern_str(&out)))
        }
        B_STRING_LOCALE_COMPARE => {
            let a = value_to_string(this_val, heap, strings, wk);
            let b = value_to_string(arg(0), heap, strings, wk);
            let ord = {
                use unicode_normalization::UnicodeNormalization;
                let (a, b) = (strings.get(a).to_rust_string(), strings.get(b).to_rust_string());
                // Canonically equivalent strings compare equal
                if a.is_ascii() && b.is_ascii() { a.cmp(&b) } else { a.nfc().cmp(b.nfc()) }
            };
            let res = match ord { core::cmp::Ordering::Less => -1, core::cmp::Ordering::Equal => 0, core::cmp::Ordering::Greater => 1 };
            Ok(JsValue::from_i32(res))
        }
        _ => unreachable!(),
    }
}

/// Changes a text with a function for strings that have no surrogate without its other half. Those stay as they are.
fn map_text(text: StrRef, strings: &mut StringPool, mut change: impl FnMut(&str) -> String) -> StrRef {
    let JsString::Utf16(units) = strings.get(text) else {
        let changed = change(&strings.get(text).to_rust_string());
        return strings.intern_str(&changed);
    };
    let mut out = Vec::with_capacity(units.len());
    let mut part = String::new();
    for c in char::decode_utf16(units.iter().copied()) {
        match c {
            Ok(c) => part.push(c),
            Err(e) => {
                out.extend(change(&part).encode_utf16());
                part.clear();
                out.push(e.unpaired_surrogate());
            }
        }
    }
    out.extend(change(&part).encode_utf16());
    strings.intern_utf16(&out)
}

/// What `String` makes of a symbol
pub(super) fn symbol_text(description: Option<StrRef>, strings: &mut StringPool) -> JsValue {
    JsValue::from_str(match description {
        Some(d) => strings.enclose("Symbol(", d, ")"),
        None => strings.intern_str("Symbol()"),
    })
}

/// First position at or after `from` where `needle` occurs in `hay`, in code units.
pub(crate) fn find_units(hay: &crate::heap::JsString, needle: &crate::heap::JsString, from: usize) -> Option<usize> {
    use crate::heap::JsString::{Latin1, Utf16};
    fn find<T: PartialEq + Copy>(h: &[T], n: &[T], from: usize) -> Option<usize> {
        let Some(&first) = n.first() else { return (from <= h.len()).then_some(from) };
        let last = h.len().checked_sub(n.len())?;
        let mut i = from;
        while i <= last {
            i += h[i..=last].iter().position(|&c| c == first)?;
            if n.len() <= 2 {
                if n.len() == 1 || h[i + 1] == n[1] {
                    return Some(i);
                }
            } else if n.len() < 64 {
                if h[i..i + n.len()] == *n {
                    return Some(i);
                }
            } else {
                match n.iter().zip(&h[i..]).position(|(a, b)| a != b) {
                    None => return Some(i),
                    Some(same) => {
                        if !crate::limits::spend(same as u64 / 2 + 1) {
                            return None;
                        }
                    }
                }
            }
            i += 1;
        }
        None
    }
    match (hay, needle) {
        (Latin1(h), Latin1(n)) => find(h, n, from),
        (Utf16(h), Utf16(n)) => find(h, n, from),
        (Latin1(_), Utf16(_)) => None,
        (Utf16(h), Latin1(n)) => {
            let Some(&first) = n.first() else { return (from <= h.len()).then_some(from) };
            let last = h.len().checked_sub(n.len())?;
            let mut i = from;
            while i <= last {
                i += h[i..=last].iter().position(|&c| c == u16::from(first))?;
                let same = n.iter().zip(&h[i..]).take_while(|(a, b)| u16::from(**a) == **b).count();
                if same == n.len() {
                    return Some(i);
                }
                if n.len() >= 64 && !crate::limits::spend(same as u64 / 2 + 1) {
                    return None;
                }
                i += 1;
            }
            None
        }
    }
}
