//! `Array`

use super::*;

/// `Array`
pub(super) fn call_array(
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
        // --- Array ---
        B_ARRAY_CTOR => {
            let mut arr = JsArray::new(Some(realm.array_proto));
            if args.len() == 1 && args[0].is_number() {
                let n = args[0].to_f64();
                if n >= 0.0 && n.is_finite() && n.fract() == 0.0 && n < 4294967296.0 {
                    let len = n as usize;
                    arr.resize(len);
                } else {
                    return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid array length"));
                }
            } else {
                arr.elements.extend_from_slice(args);
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(arr))))
        }
        B_ARRAY_IS_ARRAY => {
            let is_arr = match arg(0).as_obj() {
                Some(r) => array_through_proxies(r, heap, strings, wk, realm)?,
                None => false,
            };
            Ok(JsValue::from_bool(is_arr))
        }
        B_ARRAY_OF => {
            let mut arr = JsArray::new(Some(realm.array_proto));
            arr.elements.extend_from_slice(args);
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(arr))))
        }
        B_ARRAY_PUSH => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get_mut(r) {
                    arr.elements.extend_from_slice(args);
                    return Ok(JsValue::from_i32(arr.elements.len() as i32));
                }
            }
            Ok(JsValue::ZERO)
        }
        B_ARRAY_POP => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get_mut(r) {
                    return Ok(arr.elements.pop().unwrap_or(JsValue::UNDEFINED));
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_ARRAY_SHIFT => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get_mut(r) {
                    if arr.elements.is_empty() {
                        return Ok(JsValue::UNDEFINED);
                    }
                    return Ok(arr.elements.remove(0));
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_ARRAY_UNSHIFT => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get_mut(r) {
                    arr.elements.splice(0..0, args.iter().copied());
                    return Ok(JsValue::from_i32(arr.elements.len() as i32));
                }
            }
            Ok(JsValue::ZERO)
        }
        B_ARRAY_SLICE => {
            if !has_room(this_val, args, heap) {
                return Ok(JsValue::UNDEFINED);
            }
            let mut out = JsArray::new(Some(realm.array_proto));
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get(r) {
                    let len = arr.elements.len();
                    let start = if args.is_empty() || arg(0).is_undefined() {
                        0
                    } else {
                        resolve_slice_index(value_to_f64(arg(0), strings) as i64, len)
                    };
                    let end = if args.len() < 2 || arg(1).is_undefined() {
                        len
                    } else {
                        resolve_slice_index(value_to_f64(arg(1), strings) as i64, len)
                    };
                    if start < end {
                        out.elements.extend_from_slice(&arr.elements[start..end]);
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))))
        }
        B_ARRAY_SPLICE => {
            if !has_room(this_val, args, heap) {
                return Ok(JsValue::UNDEFINED);
            }
            let mut removed = JsArray::new(Some(realm.array_proto));
            if let Some(r) = this_val.as_obj() {
                let start_f = if args.is_empty() { 0.0 } else { value_to_f64(arg(0), strings) };
                let del_opt = if args.len() >= 2 { Some(value_to_f64(arg(1), strings)) } else { None };
                if let HeapObj::Array(arr) = heap.get_mut(r) {
                    let len = arr.elements.len();
                    let start = resolve_slice_index(start_f as i64, len);
                    let del_count = match del_opt {
                        Some(d) => (d.max(0.0) as usize).min(len - start),
                        None => if args.is_empty() { 0 } else { len - start },
                    };
                    let insert = if args.len() > 2 { &args[2..] } else { &[] };
                    let drained: Vec<JsValue> = arr.elements.splice(start..start + del_count, insert.iter().copied()).collect();
                    removed.elements = drained;
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(removed))))
        }
        B_ARRAY_CONCAT => {
            if !has_room(this_val, args, heap) {
                return Ok(JsValue::UNDEFINED);
            }
            let mut out = JsArray::new(Some(realm.array_proto));
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get(r) {
                    out.elements.extend_from_slice(&arr.elements);
                } else {
                    out.elements.push(this_val);
                }
            }
            for &a in args {
                if let Some(ar) = a.as_obj() {
                    if let HeapObj::Array(arr) = heap.get(ar) {
                        out.elements.extend_from_slice(&arr.elements);
                        continue;
                    }
                }
                out.elements.push(a);
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))))
        }
        B_ARRAY_JOIN => {
            let sep_sr = if args.is_empty() || arg(0).is_undefined() {
                wk.str_comma
            } else {
                value_to_string(arg(0), heap, strings, wk)
            };
            let elems = match this_val.as_obj().map(|r| heap.get(r)) {
                Some(HeapObj::Array(arr)) => arr.elements.as_slice(),
                _ => &[],
            };
            Ok(match join(elems, sep_sr, heap, strings, wk) {
                Some(text) => JsValue::from_str(strings.intern_js(text)),
                None => return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid string length")),
            })
        }
        B_ARRAY_INDEX_OF => {
            let search = arg(0);
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get(r) {
                    if arr.props.is_some() || arr.sparse.is_some() {
                        return Ok(JsValue::from_i32(-2));
                    }
                    let from = if args.len() >= 2 {
                        resolve_slice_index(value_to_f64(arg(1), strings) as i64, arr.elements.len())
                    } else {
                        0
                    };
                    if let Some(i) = find_element(id, &arr.elements[from..], search, heap) {
                        // Let the caller inspect inherited properties at the first hole.
                        let index = if arr.elements[from + i].is_empty() { -2 } else { (from + i) as i32 };
                        return Ok(JsValue::from_i32(index));
                    }
                    return Ok(JsValue::from_i32(-1));
                }
            }
            Ok(JsValue::from_i32(-2))
        }
        B_ARRAY_INCLUDES => {
            let search = arg(0);
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get(r) {
                    let from = if args.len() >= 2 {
                        resolve_slice_index(value_to_f64(arg(1), strings) as i64, arr.elements.len())
                    } else {
                        0
                    };
                    crate::limits::scan(arr.elements.len() * 2);
                    return Ok(JsValue::from_bool(find_element(id, &arr.elements[from..], search, heap).is_some()));
                }
            }
            Ok(JsValue::FALSE)
        }
        B_ARRAY_REVERSE => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get_mut(r) {
                    arr.elements.reverse();
                }
            }
            Ok(this_val)
        }
        B_ARRAY_FILL => {
            if !has_room(this_val, args, heap) {
                return Ok(JsValue::UNDEFINED);
            }
            let val = arg(0);
            let start_opt = if args.len() >= 2 && !arg(1).is_undefined() { Some(value_to_f64(arg(1), strings) as i64) } else { None };
            let end_opt = if args.len() >= 3 && !arg(2).is_undefined() { Some(value_to_f64(arg(2), strings) as i64) } else { None };
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get_mut(r) {
                    let len = arr.elements.len();
                    let s = start_opt.map_or(0, |i| resolve_slice_index(i, len));
                    let e = end_opt.map_or(len, |i| resolve_slice_index(i, len));
                    if s < e {
                        arr.elements[s..e].fill(val);
                    }
                }
            }
            Ok(this_val)
        }
        B_ARRAY_FROM => {
            if !has_room(JsValue::UNDEFINED, args, heap) {
                return Ok(JsValue::UNDEFINED);
            }
            let src = arg(0);
            let mut elems = Vec::new();
            if let Some(sr) = src.as_str() {
                let s = strings.get(sr).to_rust_string();
                for ch in s.chars() {
                    let mut buf = [0u8; 4];
                    elems.push(JsValue::from_str(strings.intern_str(ch.encode_utf8(&mut buf))));
                }
            } else if let Some(r) = src.as_obj() {
                match heap.get(r) {
                    HeapObj::Array(a) => elems = a.to_vec(),
                    HeapObj::Set(s) => {
                        elems.reserve_exact(s.len());
                        elems.extend(s.live());
                    }
                    HeapObj::Map(m) => {
                        let pairs: Vec<_> = m.live().collect();
                        for (k, v) in pairs {
                            let pair = heap.alloc(HeapObj::Array(JsArray::from_vec(vec![k, v], Some(realm.array_proto))));
                            elems.push(JsValue::from_obj(pair));
                        }
                    }
                    _ => {
                        if let Some(lv) = lookup_data_prop_chain(heap, r, PropKey::Str(wk.length)) {
                            let len = value_to_f64(lv, strings).max(0.0).min(1_000_000.0) as usize;
                            for i in 0..len {
                                let k = PropKey::Str(strings.intern_index(i));
                                elems.push(lookup_data_prop_chain(heap, r, k).unwrap_or(JsValue::UNDEFINED));
                            }
                        }
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(elems, Some(realm.array_proto))))))
        }
        B_ARRAY_AT => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(a) = heap.get(r) {
                    let len = a.elements.len() as i64;
                    let idx_f = value_to_f64(arg(0), strings);
                    let mut k = if idx_f.is_nan() { 0 } else { idx_f.trunc() as i64 };
                    if k < 0 { k += len; }
                    if k >= 0 && k < len {
                        return Ok(present(a.elements[k as usize]));
                    }
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_ARRAY_FLAT => {
            let depth = if args.is_empty() || arg(0).is_undefined() {
                1usize
            } else {
                let d = value_to_f64(arg(0), strings);
                if d.is_nan() || d <= 0.0 { 0 } else if d.is_infinite() { usize::MAX } else { d.trunc() as usize }
            };
            let mut out = Vec::new();
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(a) = heap.get(r) {
                    if !flatten_array_into(&a.elements, depth, 0, heap, &mut out) {
                        return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Maximum call stack size exceeded"));
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(out, Some(realm.array_proto))))))
        }
        B_ARRAY_COPY_WITHIN => {
            if !has_room(this_val, args, heap) {
                return Ok(JsValue::UNDEFINED);
            }
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(a) = heap.get_mut(r) {
                    let len = a.elements.len() as i64;
                    let norm = |v: JsValue, def: i64| -> usize {
                        if v.is_undefined() { return def.clamp(0, len) as usize; }
                        let f = value_to_f64(v, strings);
                        let i = if f.is_nan() { 0 } else { f.trunc() as i64 };
                        (if i < 0 { (len + i).max(0) } else { i.min(len) }) as usize
                    };
                    let to = norm(arg(0), 0);
                    let from = norm(arg(1), 0);
                    let end = norm(arg(2), len);
                    let count = (end.saturating_sub(from)).min((len as usize).saturating_sub(to));
                    a.elements.copy_within(from..from + count, to);
                }
            }
            Ok(this_val)
        }
        B_ARRAY_TO_REVERSED => {
            if !has_room(this_val, args, heap) {
                return Ok(JsValue::UNDEFINED);
            }
            let elems = match this_val.as_obj().map(|r| heap.get(r)) {
                Some(HeapObj::Array(a)) => a.elements.iter().rev().copied().map(present).collect(),
                _ => Vec::new(),
            };
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(elems, Some(realm.array_proto))))))
        }
        B_ARRAY_TO_SPLICED => {
            if !has_room(this_val, args, heap) {
                return Ok(JsValue::UNDEFINED);
            }
            let src = match this_val.as_obj().map(|r| heap.get(r)) {
                Some(HeapObj::Array(a)) => a.elements.as_slice(),
                _ => &[],
            };
            let len = src.len() as i64;
            let sf = value_to_f64(arg(0), strings);
            let si = if sf.is_nan() { 0 } else { sf.trunc() as i64 };
            let start = (if si < 0 { (len + si).max(0) } else { si.min(len) }) as usize;
            let del = if args.is_empty() {
                0
            } else if args.len() < 2 {
                src.len() - start
            } else {
                let df = value_to_f64(arg(1), strings);
                (df as usize).min(src.len() - start)
            };
            let insert = if args.len() > 2 { &args[2..] } else { &[] };
            let mut elems = Vec::with_capacity(src.len() - del + insert.len());
            elems.extend(src[..start].iter().copied().map(present));
            elems.extend_from_slice(insert);
            elems.extend(src[start + del..].iter().copied().map(present));
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(elems, Some(realm.array_proto))))))
        }
        B_ARRAY_WITH => {
            if !has_room(this_val, args, heap) {
                return Ok(JsValue::UNDEFINED);
            }
            let mut elems = if let Some(r) = this_val.as_obj() {
                match heap.get(r) { HeapObj::Array(a) => a.elements.iter().map(|&v| present(v)).collect(), _ => Vec::new() }
            } else { Vec::new() };
            let len = elems.len() as i64;
            let idx_f = value_to_f64(arg(0), strings);
            let mut k = if idx_f.is_nan() { 0 } else { idx_f.trunc() as i64 };
            if k < 0 { k += len; }
            if k < 0 || k >= len {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid index"));
            }
            elems[k as usize] = arg(1);
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(elems, Some(realm.array_proto))))))
        }
        B_ARRAY_SORT => {
            if let Some(r) = this_val.as_obj() {
                let HeapObj::Array(a) = heap.get(r) else { return Ok(this_val) };
                let mut keyed: Vec<(bool, String, JsValue)> = a.elements.iter().map(|&v| {
                    if v.is_undefined() {
                        (true, String::new(), v)
                    } else {
                        let sr = value_to_string(v, heap, strings, wk);
                        (false, strings.get(sr).to_rust_string(), v)
                    }
                }).collect();
                keyed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                if let HeapObj::Array(a) = heap.get_mut(r) {
                    for (slot, (_, _, v)) in a.elements.iter_mut().zip(keyed) {
                        *slot = v;
                    }
                }
            }
            Ok(this_val)
        }
        B_ARRAY_LAST_INDEX_OF => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(a) = heap.get(r) {
                    if a.elements.is_empty() { return Ok(JsValue::from_i32(-1)); }
                    let len = a.elements.len() as i64;
                    let from = if args.len() >= 2 {
                        let f = value_to_f64(arg(1), strings);
                        let i = if f.is_nan() { 0 } else { f.trunc() as i64 };
                        if i < 0 { len + i } else { i.min(len - 1) }
                    } else { len - 1 };
                    let needle = arg(0);
                    crate::limits::scan(a.elements.len() * 2);
                    let end = (from + 1).max(0) as usize;
                    if let Some(i) = find_element(id, &a.elements[..end], needle, heap) {
                        return Ok(JsValue::from_i32(i as i32));
                    }
                }
            }
            Ok(JsValue::from_i32(-1))
        }
        _ => unreachable!(),
    }
}

/// An indexOf search stops at a hole for the JS fallback. For includes and lastIndexOf
/// the caller has already ruled out inherited elements.
fn find_element(id: u16, elements: &[JsValue], needle: JsValue, heap: &Heap) -> Option<usize> {
    #[inline]
    fn search(id: u16, elements: &[JsValue], hole_matches: bool, eq: impl Fn(JsValue) -> bool) -> Option<usize> {
        if id == B_ARRAY_LAST_INDEX_OF {
            elements.iter().rposition(|&v| eq(v))
        } else if hole_matches {
            elements.iter().position(|&v| v.is_empty() || eq(v))
        } else {
            elements.iter().position(|&v| eq(v))
        }
    }
    let hole_matches = id == B_ARRAY_INDEX_OF || (id == B_ARRAY_INCLUDES && needle.is_undefined());
    if needle.is_number() {
        let n = needle.to_f64();
        if n != 0.0 && !n.is_nan() {
            // Compare with both representations of the same number.
            let (int, double) = (JsValue::from_number(n), JsValue::from_f64(n));
            return search(id, elements, hole_matches, |v| v == int || v == double);
        }
    } else if !needle.is_bigint() {
        return search(id, elements, hole_matches, |v| v == needle);
    }
    if id == B_ARRAY_INCLUDES {
        search(id, elements, hole_matches, |v| same_value_zero_heap(v, needle, heap))
    } else {
        search(id, elements, hole_matches, |v| strict_eq_heap(v, needle, heap))
    }
}

/// `None` if the text is too long
fn join(elements: &[JsValue], separator: StrRef, heap: &Heap, strings: &mut StringPool, wk: &WellKnownStrings) -> Option<crate::heap::JsString> {
    use crate::heap::{JsString, MAX_STRING_LEN};
    use crate::limits;
    let sep_len = strings.len_of(separator);
    let mut out = JsString::Latin1(Vec::new());
    for (i, &el) in elements.iter().enumerate() {
        if out.len() > MAX_STRING_LEN {
            return None;
        }
        if !limits::spend(2 + sep_len as u64 / 8) {
            break;
        }
        if !limits::fits(out.len().saturating_mul(4)) {
            limits::exceed(limits::Exceeded::Memory);
            break;
        }
        if i > 0 {
            out.push_string(strings.get(separator));
        }
        if el.is_int32() {
            out.push_latin1(crate::value::decimal_i32(el.as_i32_unchecked(), &mut [0; 11]));
        } else if !el.is_nullish() && !el.is_empty() {
            let s = value_to_string(el, heap, strings, wk);
            limits::scan(strings.len_of(s));
            out.push_string(strings.get(s));
        }
    }
    (out.len() <= MAX_STRING_LEN).then_some(out)
}

/// A missing element reads as undefined.
fn present(v: JsValue) -> JsValue {
    if v.is_empty() { JsValue::UNDEFINED } else { v }
}

/// Counts the work for copying `this` and the arrays in the arguments. False means that the run is over.
fn has_room(this_val: JsValue, args: &[JsValue], heap: &Heap) -> bool {
    use crate::limits;
    let size = |v: &JsValue| match v.as_obj().map(|r| heap.get(r)) {
        Some(HeapObj::Array(a)) => a.elements.len(),
        Some(HeapObj::Set(s)) => s.len(),
        _ => 1,
    };
    let len = args.iter().map(size).sum::<usize>().saturating_add(size(&this_val));
    if !limits::spend(len as u64 / 8) {
        return false;
    }
    if !limits::fits(len.saturating_mul(size_of::<JsValue>())) {
        limits::exceed(limits::Exceeded::Memory);
        return false;
    }
    true
}

/// Whether a prototype chain certainly has no property with an integer name
pub(super) fn no_inherited_indices(heap: &Heap, strings: &StringPool, start: Option<GcRef>) -> bool {
    use crate::heap::JsString;
    let mut cur = start;
    while let Some(r) = cur {
        let (props, proto) = match heap.get(r) {
            HeapObj::Object(o) if o.primitive.is_none() => (Some(&*o.props), o.proto),
            // Array.prototype
            HeapObj::Array(a) if a.len() == 0 => (a.props.as_deref(), a.proto),
            _ => return false,
        };
        let is_index = |k: &PropKey| match k {
            PropKey::Str(s) => match strings.get(*s) {
                JsString::Latin1(b) => b.first().map_or(false, |c| c.is_ascii_digit()),
                JsString::Utf16(_) => false,
            },
            PropKey::Sym(_) => false,
        };
        if props.map_or(false, |p| p.iter().any(|(k, _)| is_index(k))) {
            return false;
        }
        cur = proto;
    }
    true
}

pub(super) fn resolve_slice_index(idx: i64, len: usize) -> usize {
    if idx < 0 {
        (len as i64 + idx).max(0) as usize
    } else {
        // Not `idx as usize`, which cuts off the upper half
        idx.min(len as i64) as usize
    }
}

/// False if the arrays are nested too deeply
pub(super) fn flatten_array_into(elems: &[JsValue], depth: usize, level: usize, heap: &Heap, out: &mut Vec<JsValue>) -> bool {
    use crate::limits;
    if level > MAX_NESTING {
        return false;
    }
    // Arrays that contain the same array several times can grow without bound
    if !limits::spend(elems.len() as u64 + 1) {
        return true;
    }
    if !limits::fits((out.len() + elems.len()) * 2 * size_of::<JsValue>()) {
        limits::exceed(limits::Exceeded::Memory);
        return true;
    }
    for &e in elems {
        if limits::exceeded() {
            return true;
        }
        if depth > 0 {
            if let Some(r) = e.as_obj() {
                if let HeapObj::Array(a) = heap.get(r) {
                    if !flatten_array_into(&a.elements, depth - 1, level + 1, heap, out) {
                        return false;
                    }
                    continue;
                }
            }
        }
        if !e.is_empty() {
            out.push(e);
        }
    }
    true
}

/// `clamp(ToIntegerOrInfinity(v), 0, len)` for a number that is already converted
pub(super) fn clamp_index(f: f64, len: usize) -> usize {
    // A float-to-int cast saturates and maps NaN to 0
    (f as usize).min(len)
}

/// ES262 7.2.2 IsArray
pub(super) fn array_through_proxies(
    mut r: GcRef,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<bool, JsValue> {
    loop {
        match heap.get(r) {
            HeapObj::Array(_) => return Ok(true),
            HeapObj::Proxy(px) if px.handler.is_none() => {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot perform 'IsArray' on a proxy that has been revoked"));
            }
            HeapObj::Proxy(px) => r = px.target,
            _ => return Ok(false),
        }
    }
}
