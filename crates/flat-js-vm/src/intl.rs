//! ECMA-402 `Intl` internationalization builtins (pure Rust, `wasm32`-compatible).

use crate::builtins::{
    make_error_obj, value_to_f64, value_to_string, Realm, WellKnownStrings,
};
use crate::heap::{
    prop_list_define, Heap, HeapObj, JsArray, JsObject, PropDesc, PropKey, StringPool,
};
use crate::value::{js_number_to_string, JsValue};

/// Validate and canonicalize a BCP-47 language tag (simplified RFC 5646 / UTS 35).
pub fn canonicalize_locale_tag(raw: &str) -> Result<String, String> {
    let tag = raw.trim();
    if tag.is_empty() {
        return Err(format!("Invalid language tag: {raw}"));
    }
    // Reject non-ASCII or underscores or leading/trailing hyphens or empty subtags
    if !tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err(format!("Invalid language tag: {raw}"));
    }
    let parts: Vec<&str> = tag.split('-').collect();
    if parts.iter().any(|p| p.is_empty() || p.len() > 8) {
        return Err(format!("Invalid language tag: {raw}"));
    }
    // Primary language subtag: 2-3 or 5-8 ASCII letters
    let lang = parts[0];
    if !lang.bytes().all(|b| b.is_ascii_alphabetic())
        || !(lang.len() == 2 || lang.len() == 3 || (5..=8).contains(&lang.len()))
    {
        return Err(format!("Invalid language tag: {raw}"));
    }
    let mut out = Vec::with_capacity(parts.len());
    out.push(lang.to_ascii_lowercase());
    let mut i = 1;
    let mut in_ext = false;
    while i < parts.len() {
        let p = parts[i];
        if !in_ext && p.len() == 4 && p.bytes().all(|b| b.is_ascii_alphabetic()) && i == 1 {
            // Script subtag: Titlecase
            let mut s = p.to_ascii_lowercase();
            if let Some(first) = s.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            out.push(s);
        } else if !in_ext
            && (i == 1 || i == 2)
            && ((p.len() == 2 && p.bytes().all(|b| b.is_ascii_alphabetic()))
                || (p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit())))
        {
            // Region subtag: UPPERCASE
            out.push(p.to_ascii_uppercase());
        } else if p.len() == 1 {
            // Singleton extension (`-u-`, `-t-`, `-x-`)
            if i + 1 >= parts.len() {
                return Err(format!("Invalid language tag: {raw}"));
            }
            in_ext = true;
            out.push(p.to_ascii_lowercase());
        } else {
            out.push(p.to_ascii_lowercase());
        }
        i += 1;
    }
    Ok(out.join("-"))
}

/// Extract and canonicalize `locales` argument into a deduplicated list of tags.
pub fn canonicalize_locale_list(
    locales_val: JsValue,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<Vec<String>, JsValue> {
    if locales_val.is_undefined() {
        return Ok(Vec::new());
    }
    let raw_tags: Vec<String> = if let Some(sr) = locales_val.as_str() {
        vec![strings.get(sr).to_rust_string()]
    } else if let Some(r) = locales_val.as_obj() {
        match heap.get(r) {
            HeapObj::Array(a) => {
                let elems = a.elements.clone();
                let mut v = Vec::with_capacity(elems.len());
                for el in elems {
                    if !el.is_str() && !el.is_obj() {
                        return Err(make_error_obj(
                            heap, strings, wk, realm.type_error_proto, "TypeError",
                            "Language ID should be string or object",
                        ));
                    }
                    let sr = value_to_string(el, heap, strings, wk);
                    v.push(strings.get(sr).to_rust_string());
                }
                v
            }
            _ => {
                // Single Locale object or array-like
                let sr = value_to_string(locales_val, heap, strings, wk);
                let s = strings.get(sr).to_rust_string();
                if s != "[object Object]" {
                    vec![s]
                } else {
                    Vec::new()
                }
            }
        }
    } else {
        return Err(make_error_obj(
            heap, strings, wk, realm.type_error_proto, "TypeError",
            "Incorrect locale information provided",
        ));
    };

    let mut out = Vec::new();
    for raw in raw_tags {
        match canonicalize_locale_tag(&raw) {
            Ok(canon) => {
                if !out.contains(&canon) {
                    out.push(canon);
                }
            }
            Err(msg) => {
                return Err(make_error_obj(
                    heap, strings, wk, realm.range_error_proto, "RangeError", &msg,
                ));
            }
        }
    }
    Ok(out)
}

pub fn intl_get_canonical_locales(
    arg0: JsValue,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let list = canonicalize_locale_list(arg0, heap, strings, wk, realm)?;
    let mut arr = JsArray::new(Some(realm.array_proto));
    for tag in list {
        arr.elements.push(JsValue::from_str(strings.intern_str(&tag)));
    }
    Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(arr))))
}

pub fn intl_supported_values_of(
    arg0: JsValue,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let sr = value_to_string(arg0, heap, strings, wk);
    let key = strings.get(sr).to_rust_string();
    let vals: &[&str] = match key.as_str() {
        "calendar" => &["gregory", "iso8601"],
        "collation" => &["default", "eor", "search"],
        "currency" => &["EUR", "GBP", "JPY", "USD"],
        "numberingSystem" => &["latn"],
        "timeZone" => &["UTC"],
        "unit" => &[
            "day", "hour", "kilogram", "kilometer", "liter", "meter", "millisecond", "minute",
            "month", "percent", "second", "week", "year",
        ],
        _ => {
            return Err(make_error_obj(
                heap, strings, wk, realm.range_error_proto, "RangeError",
                &format!("Invalid key : {key}"),
            ));
        }
    };
    let mut arr = JsArray::new(Some(realm.array_proto));
    for v in vals {
        arr.elements.push(JsValue::from_str(strings.intern_str(v)));
    }
    Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(arr))))
}

pub fn intl_locale_ctor(
    tag_val: JsValue,
    proto: crate::value::GcRef,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    if !tag_val.is_str() && !tag_val.is_obj() {
        return Err(make_error_obj(
            heap, strings, wk, realm.type_error_proto, "TypeError",
            "First argument to Intl.Locale constructor can't be empty or missing",
        ));
    }
    let sr = value_to_string(tag_val, heap, strings, wk);
    let raw = strings.get(sr).to_rust_string();
    let canon = canonicalize_locale_tag(&raw).map_err(|msg| {
        make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", &msg)
    })?;
    let parts: Vec<&str> = canon.split('-').collect();
    let language = parts[0].to_string();
    let mut script: Option<String> = None;
    let mut region: Option<String> = None;
    let mut idx = 1;
    if idx < parts.len() && parts[idx].len() == 4 && parts[idx].bytes().all(|b| b.is_ascii_alphabetic()) {
        script = Some(parts[idx].to_string());
        idx += 1;
    }
    if idx < parts.len()
        && ((parts[idx].len() == 2 && parts[idx].bytes().all(|b| b.is_ascii_alphabetic()))
            || (parts[idx].len() == 3 && parts[idx].bytes().all(|b| b.is_ascii_digit())))
    {
        region = Some(parts[idx].to_string());
    }
    let mut base_parts = vec![language.as_str()];
    if let Some(ref sc) = script { base_parts.push(sc.as_str()); }
    if let Some(ref rg) = region { base_parts.push(rg.as_str()); }
    let base_name = base_parts.join("-");

    let mut obj = JsObject::new(Some(proto));
    let def_str = |obj: &mut JsObject, strings: &mut StringPool, k: &str, v: &str| {
        let ks = PropKey::Str(strings.intern_str(k));
        let vs = JsValue::from_str(strings.intern_str(v));
        prop_list_define(&mut obj.props, ks, PropDesc::data(vs));
    };
    def_str(&mut obj, strings, "__tag", &canon);
    def_str(&mut obj, strings, "baseName", &base_name);
    def_str(&mut obj, strings, "language", &language);
    if let Some(sc) = script { def_str(&mut obj, strings, "script", &sc); }
    if let Some(rg) = region { def_str(&mut obj, strings, "region", &rg); }
    Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
}

pub fn intl_make_service_instance(
    locales_val: JsValue,
    proto: crate::value::GcRef,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let list = canonicalize_locale_list(locales_val, heap, strings, wk, realm)?;
    let locale = list.into_iter().next().unwrap_or_else(|| "en".to_string());
    let mut obj = JsObject::new(Some(proto));
    let kl = PropKey::Str(strings.intern_str("__locale"));
    let vl = JsValue::from_str(strings.intern_str(&locale));
    prop_list_define(&mut obj.props, kl, PropDesc::data(vl));
    Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
}

pub fn intl_format_number(
    val: JsValue,
    strings: &mut StringPool,
) -> JsValue {
    let f = value_to_f64(val, strings);
    let s = if f.is_nan() {
        "NaN".to_string()
    } else if f == f64::INFINITY {
        "∞".to_string()
    } else if f == f64::NEG_INFINITY {
        "-∞".to_string()
    } else {
        js_number_to_string(f)
    };
    JsValue::from_str(strings.intern_str(&s))
}

pub fn intl_plural_select(val: JsValue, strings: &mut StringPool) -> JsValue {
    let f = value_to_f64(val, strings);
    let cat = if f == 1.0 { "one" } else { "other" };
    JsValue::from_str(strings.intern_str(cat))
}
