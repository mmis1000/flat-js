//! `Function` and errors

use super::*;

/// `Function` and errors
pub(super) fn call_function(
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
        B_FN_PROTO_TO_STRING => {
            let s = if let Some(r) = this_val.as_obj() {
                match heap.get(r) {
                    HeapObj::Fn(f) => {
                        native_function_text(&strings.get(f.name).to_rust_string())
                    }
                    HeapObj::NativeFn(nf) => {
                        native_function_text(&strings.get(nf.name).to_rust_string())
                    }
                    HeapObj::BoundFn(_) | HeapObj::PromiseResolver(_) | HeapObj::AutoAccessorFn(_) => {
                        "function () { [native code] }".to_string()
                    }
                    HeapObj::Proxy(_) => {
                        let mut cur = r;
                        let mut callable = false;
                        for _ in 0..64 {
                            match heap.get(cur) {
                                HeapObj::Proxy(px) => cur = px.target,
                                HeapObj::Fn(_) | HeapObj::NativeFn(_) | HeapObj::BoundFn(_) | HeapObj::PromiseResolver(_) | HeapObj::AutoAccessorFn(_) => {
                                    callable = true;
                                    break;
                                }
                                _ => break,
                            }
                        }
                        if callable {
                            "function () { [native code] }".to_string()
                        } else {
                            return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Function.prototype.toString requires a function"));
                        }
                    }
                    _ => return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Function.prototype.toString requires a function")),
                }
            } else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Function.prototype.toString requires a function"));
            };
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_FN_BIND => {
            let Some(tr) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Bind must be called on a function"));
            };
            let bound_this = arg(0);
            let bound_args = if args.len() > 1 { args[1..].to_vec() } else { Vec::new() };
            let target_proto = heap.proto_of(tr).or(Some(realm.function_proto));
            let target_len = match heap.get(tr) {
                HeapObj::Fn(f) => f.length as i64,
                HeapObj::NativeFn(nf) => nf.length as i64,
                _ => lookup_data_prop_chain(heap, tr, PropKey::Str(wk.length))
                    .map(|v| value_to_f64(v, strings) as i64)
                    .unwrap_or(0),
            };
            let bound_len = (target_len - bound_args.len() as i64).max(0) as i32;
            let target_name = match heap.get(tr) {
                HeapObj::Fn(f) => strings.get(f.name).to_rust_string(),
                HeapObj::NativeFn(nf) => strings.get(nf.name).to_rust_string(),
                _ => lookup_data_prop_chain(heap, tr, PropKey::Str(wk.name))
                    .and_then(|v| v.as_str())
                    .map(|sr| strings.get(sr).to_rust_string())
                    .unwrap_or_default(),
            };
            let bound_name = strings.intern_str(&format!("bound {target_name}"));
            let mut bprops = PropList::with_capacity(2);
            prop_list_define(&mut bprops, PropKey::Str(wk.length), PropDesc::readonly(JsValue::from_i32(bound_len), false, true));
            prop_list_define(&mut bprops, PropKey::Str(wk.name), PropDesc::readonly(JsValue::from_str(bound_name), false, true));
            let bf = heap.alloc(HeapObj::BoundFn(JsBoundFn {
                target: tr,
                bound_this,
                bound_args,
                proto: target_proto,
                props: Some(Box::new(bprops)),
            }));
            Ok(JsValue::from_obj(bf))
        }
        B_FUNCTION_CTOR => {
            // Handled via dynamic compilation trampoline when available; fallback returns no-op function.
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Function constructor requires host compiler"))
        }
        B_ERROR_PROTO_TO_STRING => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Error.prototype.toString requires that 'this' be an Object"));
            };
            let name_str = match lookup_data_prop_chain(heap, r, PropKey::Str(wk.name)) {
                None => "Error".to_string(),
                Some(v) if v.is_undefined() => "Error".to_string(),
                Some(v) => {
                    let s = value_to_string(v, heap, strings, wk);
                    strings.get(s).to_rust_string()
                }
            };
            let msg_str = match lookup_data_prop_chain(heap, r, PropKey::Str(wk.message)) {
                None => String::new(),
                Some(v) if v.is_undefined() => String::new(),
                Some(v) => {
                    let s = value_to_string(v, heap, strings, wk);
                    strings.get(s).to_rust_string()
                }
            };
            let out = if name_str.is_empty() {
                msg_str
            } else if msg_str.is_empty() {
                name_str
            } else {
                format!("{name_str}: {msg_str}")
            };
            Ok(JsValue::from_str(strings.intern_str(&out)))
        }
        // --- Errors ---
        B_SUPPRESSED_ERROR_CTOR => {
            let mut obj = JsObject::new(Some(realm.suppressed_error_proto));
            obj.is_error = true;
            let k_err = PropKey::Str(strings.intern_str("error"));
            let k_sup = PropKey::Str(strings.intern_str("suppressed"));
            prop_list_define(&mut obj.props, k_err, PropDesc::data(arg(0)));
            prop_list_define(&mut obj.props, k_sup, PropDesc::data(arg(1)));
            if args.len() >= 3 && !arg(2).is_undefined() {
                let ms = value_to_string(arg(2), heap, strings, wk);
                prop_list_define(&mut obj.props, PropKey::Str(wk.message), PropDesc::data(JsValue::from_str(ms)));
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
        }
        B_ERROR_CTOR
        | B_TYPE_ERROR_CTOR
        | B_REF_ERROR_CTOR
        | B_RANGE_ERROR_CTOR
        | B_SYNTAX_ERROR_CTOR
        | B_EVAL_ERROR_CTOR
        | B_URI_ERROR_CTOR
        | B_AGGREGATE_ERROR_CTOR => {
            let proto = match id {
                B_ERROR_CTOR => realm.error_proto,
                B_TYPE_ERROR_CTOR => realm.type_error_proto,
                B_REF_ERROR_CTOR => realm.reference_error_proto,
                B_RANGE_ERROR_CTOR => realm.range_error_proto,
                B_SYNTAX_ERROR_CTOR => realm.syntax_error_proto,
                B_EVAL_ERROR_CTOR => realm.eval_error_proto,
                B_URI_ERROR_CTOR => realm.uri_error_proto,
                _ => realm.aggregate_error_proto,
            };
            let msg_idx = if id == B_AGGREGATE_ERROR_CTOR { 1 } else { 0 };
            let mut obj = JsObject::new(Some(proto));
            obj.is_error = true;
            if args.len() > msg_idx && !arg(msg_idx).is_undefined() {
                if arg(msg_idx).is_sym() {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a string"));
                }
                let sr = value_to_string(arg(msg_idx), heap, strings, wk);
                prop_list_define(&mut obj.props, PropKey::Str(wk.message), PropDesc::method(JsValue::from_str(sr), false));
            }
            let opts_idx = msg_idx + 1;
            if args.len() > opts_idx {
                if let Some(or) = arg(opts_idx).as_obj() {
                    let k_cause = PropKey::Str(strings.intern_str("cause"));
                    if let Some(cv) = lookup_data_prop_chain(heap, or, k_cause) {
                        prop_list_define(&mut obj.props, k_cause, PropDesc::method(cv, false));
                    }
                }
            }
            let err_ref = heap.alloc(HeapObj::Object(obj));
            if id == B_AGGREGATE_ERROR_CTOR {
                let k_errs = strings.intern_str("errors");
                heap.define_own_str_prop(err_ref, k_errs, PropDesc::method(arg(0), false));
            }
            Ok(JsValue::from_obj(err_ref))
        }
        B_FN_HAS_INSTANCE => {
            let Some(mut target_ref) = this_val.as_obj() else {
                return Ok(JsValue::FALSE);
            };
            // Unwrap BoundFn chain
            for _ in 0..64 {
                if let HeapObj::BoundFn(bf) = heap.get(target_ref) {
                    target_ref = bf.target;
                } else {
                    break;
                }
            }
            let is_callable = matches!(
                heap.get(target_ref),
                HeapObj::Fn(_) | HeapObj::NativeFn(_) | HeapObj::BoundFn(_) | HeapObj::PromiseResolver(_) | HeapObj::Proxy(_)
            );
            if !is_callable {
                return Ok(JsValue::FALSE);
            }
            let Some(mut cur_obj) = arg(0).as_obj() else {
                return Ok(JsValue::FALSE);
            };
            let proto_val = lookup_data_prop_chain(heap, target_ref, PropKey::Str(wk.prototype))
                .unwrap_or(JsValue::UNDEFINED);
            let Some(proto_ref) = proto_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Function has non-object prototype in instanceof check"));
            };
            for _ in 0..256 {
                let Some(next) = heap.proto_of(cur_obj) else {
                    return Ok(JsValue::FALSE);
                };
                if next == proto_ref {
                    return Ok(JsValue::TRUE);
                }
                cur_obj = next;
            }
            Ok(JsValue::FALSE)
        }
        B_FUNCTION_PROTO => Ok(JsValue::UNDEFINED),
        B_THROW_TYPE_ERROR => Err(make_error_obj(
            heap,
            strings,
            wk,
            realm.type_error_proto,
            "TypeError",
            "'caller', 'callee', and 'arguments' properties may not be accessed on strict mode functions or the arguments objects for calls to them",
        )),
        B_DEFAULT_CLASS_CTOR => Ok(this_val),
        _ => unreachable!(),
    }
}

/// Source text of a function without source, in the `NativeFunction` syntax. That has no place for
/// names that are not property names, such as that of the getter of `RegExp["$&"]`.
pub(super) fn native_function_text(name: &str) -> String {
    let base = name.strip_prefix("get ").or_else(|| name.strip_prefix("set ")).unwrap_or(name);
    let base = base.strip_prefix("[Symbol.").and_then(|n| n.strip_suffix(']')).unwrap_or(base);
    let valid = !base.starts_with(|c: char| c.is_ascii_digit())
        && base.chars().all(|c| c.is_alphanumeric() || c == '$' || c == '_');
    format!("function {}() {{ [native code] }}", if valid { name } else { "" })
}
