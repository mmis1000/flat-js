//! Conversions and comparisons of values

use super::*;

/// ES262 CanBeHeldWeakly
pub(super) fn can_be_held_weakly(v: JsValue, symbols: &SymbolTable) -> bool {
    v.is_obj() || v.as_sym().is_some_and(|id| symbols.key_for(id).is_none())
}

pub(crate) fn lookup_data_prop_chain(heap: &Heap, start: GcRef, key: PropKey) -> Option<JsValue> {
    let mut cur = Some(start);
    let mut guard = 0;
    while let Some(r) = cur {
        if guard > 32 { break; }
        guard += 1;
        if let Some(props) = heap.own_props(r) {
            if let Some(d) = prop_list_get(props, key) {
                if let PropKind::Data { value, .. } = d.kind {
                    return Some(value);
                }
            }
        }
        cur = heap.proto_of(r);
    }
    None
}

/// Convert any `JsValue` to its ES262 `String` representation (leaf, non-reentrant).
pub fn value_to_string(
    v: JsValue,
    heap: &Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
) -> StrRef {
    if v.is_str() {
        return v.as_str_unchecked();
    }
    if v.is_int32() {
        return strings.intern_int(v.as_i32_unchecked());
    }
    if v.is_f64() {
        let s = js_number_to_string(v.as_f64_unchecked());
        return strings.intern_str(&s);
    }
    if v.is_bool() {
        return if v.as_bool_unchecked() { wk.str_true } else { wk.str_false };
    }
    if v.is_null() {
        return wk.str_null;
    }
    if v.is_undefined() || v.is_empty() {
        return wk.str_undefined;
    }
    if let Some(br) = v.as_bigint() {
        if let HeapObj::BigInt(bi) = heap.get(br) {
            let s = bi.to_decimal_string();
            return strings.intern_str(&s);
        }
    }
    if v.is_sym() {
        return strings.intern_str("Symbol()");
    }
    if let Some(r) = v.as_obj() {
        match heap.get(r) {
            HeapObj::Array(arr) => {
                let elems = arr.to_vec();
                let mut out = String::new();
                for (i, elem) in elems.into_iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    if !elem.is_nullish() {
                        let s = value_to_string(elem, heap, strings, wk);
                        out.push_str(&strings.get(s).to_rust_string());
                    }
                }
                return strings.intern_str(&out);
            }
            HeapObj::Object(o) => {
                if let Some(pv) = o.primitive {
                    return value_to_string(pv, heap, strings, wk);
                }
                // Error objects (including Test262Error which only defines `.message`)
                if let Some(mv) = lookup_data_prop_chain(heap, r, PropKey::Str(wk.message)) {
                    let nstr = if let Some(nv) = lookup_data_prop_chain(heap, r, PropKey::Str(wk.name)) {
                        let ns = value_to_string(nv, heap, strings, wk);
                        strings.get(ns).to_rust_string()
                    } else if let Some(cv) = lookup_data_prop_chain(heap, r, PropKey::Str(wk.constructor)) {
                        if let Some(cr) = cv.as_obj() {
                            match heap.get(cr) {
                                HeapObj::Fn(f) if !strings.is_empty(f.name) => strings.get(f.name).to_rust_string(),
                                HeapObj::NativeFn(nf) if !strings.is_empty(nf.name) => strings.get(nf.name).to_rust_string(),
                                _ => "Error".to_string(),
                            }
                        } else {
                            "Error".to_string()
                        }
                    } else {
                        "Error".to_string()
                    };
                    let ms = value_to_string(mv, heap, strings, wk);
                    let mstr = strings.get(ms).to_rust_string();
                    let full = if mstr.is_empty() { nstr } else { format!("{nstr}: {mstr}") };
                    return strings.intern_str(&full);
                }
                return wk.str_object_object;
            }
            _ => return wk.str_object_object,
        }
    }
    wk.str_undefined
}

pub fn value_to_f64(v: JsValue, strings: &StringPool) -> f64 {
    if v.is_int32() {
        v.as_i32_unchecked() as f64
    } else if v.is_f64() {
        v.as_f64_unchecked()
    } else if v.is_bool() {
        if v.as_bool_unchecked() { 1.0 } else { 0.0 }
    } else if v.is_null() {
        0.0
    } else if v.is_str() {
        let s = strings.get(v.as_str_unchecked()).to_rust_string();
        js_string_to_number(&s)
    } else {
        f64::NAN
    }
}

pub fn make_error_obj(
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    proto: GcRef,
    name: &str,
    msg: &str,
) -> JsValue {
    let mut obj = JsObject::new(Some(proto));
    obj.is_error = true;
    let ns = strings.intern_str(name);
    let ms = strings.intern_str(msg);
    prop_list_define(&mut obj.props, PropKey::Str(wk.name), PropDesc::method(JsValue::from_str(ns), false));
    prop_list_define(&mut obj.props, PropKey::Str(wk.message), PropDesc::method(JsValue::from_str(ms), false));
    JsValue::from_obj(heap.alloc(HeapObj::Object(obj)))
}

pub(super) fn same_value_zero(a: JsValue, b: JsValue) -> bool {
    if a.is_number() && b.is_number() {
        let af = a.to_f64();
        let bf = b.to_f64();
        (af.is_nan() && bf.is_nan()) || af == bf
    } else {
        a.0 == b.0
    }
}

/// `JSON.parse` and `Array.prototype.flat` recurse.
pub(super) const MAX_NESTING: usize = 2000;

pub(super) fn to_number_checked(
    v: JsValue,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<f64, JsValue> {
    if v.is_sym() || v.is_bigint() {
        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol or BigInt value to a number"));
    }
    Ok(value_to_f64(v, strings))
}

pub(super) fn same_value_heap(a: JsValue, b: JsValue, heap: &Heap) -> bool {
    if a.is_number() && b.is_number() {
        let fa = a.to_f64();
        let fb = b.to_f64();
        return (fa.is_nan() && fb.is_nan()) || fa.to_bits() == fb.to_bits();
    }
    same_value_zero_heap(a, b, heap)
}

pub(crate) fn strict_eq_heap(a: JsValue, b: JsValue, heap: &Heap) -> bool {
    if JsValue::strict_eq(a, b) {
        return true;
    }
    if let (Some(ar), Some(br)) = (a.as_bigint(), b.as_bigint()) {
        if let (HeapObj::BigInt(ba), HeapObj::BigInt(bb)) = (heap.get(ar), heap.get(br)) {
            return ba == bb;
        }
    }
    false
}

/// ES262 24.5.1 CanonicalizeKeyedCollectionKey: -0 becomes +0.
pub(super) fn canonical_key(v: JsValue) -> JsValue {
    if v.is_f64() && v.as_f64_unchecked() == 0.0 { JsValue::ZERO } else { v }
}

pub(crate) fn same_value_zero_heap(a: JsValue, b: JsValue, heap: &Heap) -> bool {
    if same_value_zero(a, b) {
        return true;
    }
    if let (Some(ar), Some(br)) = (a.as_bigint(), b.as_bigint()) {
        if let (HeapObj::BigInt(ba), HeapObj::BigInt(bb)) = (heap.get(ar), heap.get(br)) {
            return ba == bb;
        }
    }
    false
}

#[inline(always)]
pub(crate) fn to_boolean(v: JsValue, heap: &Heap, strings: &StringPool) -> bool {
    if v.is_bool() {
        v.as_bool_unchecked()
    } else if v.is_int32() {
        v.as_i32_unchecked() != 0
    } else if v.is_f64() {
        let d = v.as_f64_unchecked();
        d != 0.0 && !d.is_nan()
    } else if v.is_null() || v.is_undefined() || v.is_empty() {
        false
    } else if v.is_str() {
        !strings.is_empty(v.as_str_unchecked())
    } else if let Some(br) = v.as_bigint() {
        match heap.get(br) {
            HeapObj::BigInt(bi) => !bi.is_zero(),
            _ => false,
        }
    } else {
        !heap.is_htmldda(v)
    }
}

pub(super) fn parse_array_index_str(s: &str) -> Option<u32> {
    if s.is_empty() || (s.len() > 1 && s.starts_with('0')) {
        return None;
    }
    let v: u32 = s.parse().ok()?;
    if v == u32::MAX { None } else { Some(v) }
}
