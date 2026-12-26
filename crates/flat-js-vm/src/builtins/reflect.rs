//! `Reflect`

use super::*;

/// `Reflect`
pub(super) fn call_reflect(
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
        B_REFLECT_GET_PROTO => {
            let Some(r) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Reflect.getPrototypeOf called on non-object"));
            };
            Ok(heap.proto_of(r).map_or(JsValue::NULL, JsValue::from_obj))
        }
        B_REFLECT_SET_PROTO => {
            let Some(tr) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Reflect.setPrototypeOf called on non-object"));
            };
            let pv = arg(1);
            let new_proto = if pv.is_null() {
                None
            } else if let Some(pr) = pv.as_obj() {
                Some(pr)
            } else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Object prototype may only be an Object or null"));
            };
            let cur_proto = heap.proto_of(tr);
            if cur_proto == new_proto {
                return Ok(JsValue::TRUE);
            }
            if !heap.is_extensible(tr) || tr == realm.object_proto {
                return Ok(JsValue::FALSE);
            }
            let mut walk = new_proto;
            let mut steps = 0;
            while let Some(w) = walk {
                if w == tr || steps > 256 {
                    return Ok(JsValue::FALSE);
                }
                walk = heap.proto_of(w);
                steps += 1;
            }
            heap.set_proto(tr, new_proto);
            Ok(JsValue::TRUE)
        }
        B_REFLECT_PREVENT_EXT => {
            let Some(tr) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Reflect.preventExtensions called on non-object"));
            };
            let fixed = heap.is_fixed_length(tr);
            if fixed {
                heap.prevent_extensions(tr);
            }
            Ok(JsValue::from_bool(fixed))
        }
        B_REFLECT_DEFINE_PROP => {
            let Some(tr) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Reflect.defineProperty called on non-object"));
            };
            let key_v = arg(1);
            let key = if key_v.is_sym() {
                PropKey::Sym(key_v.as_sym_unchecked())
            } else {
                PropKey::Str(value_to_string(key_v, heap, strings, wk))
            };
            let desc_v = arg(2);
            let Some(dr) = desc_v.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Property description must be an object"));
            };
            let mut val = JsValue::UNDEFINED;
            let mut has_val = false;
            let mut writable = false;
            let mut has_w = false;
            let mut enumerable = false;
            let mut has_e = false;
            let mut configurable = false;
            let mut has_c = false;
            let mut get_fn = None;
            let mut has_g = false;
            let mut set_fn = None;
            let mut has_s = false;
            let k_v = PropKey::Str(wk.value);
            let k_w = PropKey::Str(strings.intern_str("writable"));
            let k_e = PropKey::Str(strings.intern_str("enumerable"));
            let k_c = PropKey::Str(strings.intern_str("configurable"));
            let k_g = PropKey::Str(strings.intern_str("get"));
            let k_s = PropKey::Str(strings.intern_str("set"));
            if let Some(pv) = lookup_data_prop_chain(heap, dr, k_v) {
                val = pv; has_val = true;
            }
            if let Some(pv) = lookup_data_prop_chain(heap, dr, k_w) {
                writable = to_boolean(pv, heap, strings); has_w = true;
            }
            if let Some(pv) = lookup_data_prop_chain(heap, dr, k_e) {
                enumerable = to_boolean(pv, heap, strings); has_e = true;
            }
            if let Some(pv) = lookup_data_prop_chain(heap, dr, k_c) {
                configurable = to_boolean(pv, heap, strings); has_c = true;
            }
            if let Some(pv) = lookup_data_prop_chain(heap, dr, k_g) {
                if !pv.is_undefined() {
                    let Some(gr) = pv.as_obj().filter(|&r| heap.is_callable(r)) else {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Getter must be a function"));
                    };
                    get_fn = Some(gr);
                }
                has_g = true;
            }
            if let Some(pv) = lookup_data_prop_chain(heap, dr, k_s) {
                if !pv.is_undefined() {
                    let Some(sr) = pv.as_obj().filter(|&r| heap.is_callable(r)) else {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Setter must be a function"));
                    };
                    set_fn = Some(sr);
                }
                has_s = true;
            }
            let is_accessor = has_g || has_s;
            let is_data = has_val || has_w;
            if is_accessor && is_data {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Invalid property descriptor"));
            }
            if let PropKey::Str(ksr) = key {
                let mns_info = match heap.get(tr) {
                    HeapObj::Object(o) if o.module_ns.is_some() => {
                        let existing_prop = prop_list_get(&o.props, key).copied();
                        let binding = o.module_ns.as_deref().and_then(|mns| mns.iter().find(|(en, _, _)| *en == ksr).copied());
                        Some((existing_prop, binding))
                    }
                    _ => None,
                };
                if let Some((existing_prop, binding)) = mns_info {
                    let Some(cur_d) = existing_prop else {
                        return Ok(JsValue::FALSE);
                    };
                    let mut cur_val = match cur_d.kind { PropKind::Data { value, .. } => value, _ => JsValue::UNDEFINED };
                    if let Some((_, tenv, tname)) = binding {
                        let te = heap.get_env(tenv);
                        if let Some(slot) = te.resolve_index(tname) {
                            if (te.get_flag(slot) & crate::heap::SLOT_TDZ) != 0 {
                                let nstr = strings.get(tname).to_rust_string();
                                return Err(make_error_obj(heap, strings, wk, realm.reference_error_proto, "ReferenceError", &format!("Cannot access '{nstr}' before initialization")));
                            }
                            cur_val = te.get_slot(slot);
                        }
                    }
                    if (has_c && configurable) || (has_e && !enumerable) || is_accessor || (has_w && !writable) || (has_val && !same_value_heap(val, cur_val, heap)) {
                        return Ok(JsValue::FALSE);
                    }
                    return Ok(JsValue::TRUE);
                }
            }
            let existing = heap.own_props(tr).and_then(|p| prop_list_get(p, key).copied());
            let desc = if let Some(cur) = existing {
                let cur_is_acc = matches!(cur.kind, PropKind::Accessor { .. });
                if !cur.configurable {
                    if (has_c && configurable) || (has_e && enumerable != cur.enumerable) || (is_accessor && !cur_is_acc) || (is_data && cur_is_acc) {
                        return Ok(JsValue::FALSE);
                    }
                    match cur.kind {
                        PropKind::Data { value: cv, writable: cw } => {
                            if !cw && ((has_w && writable) || (has_val && !same_value_heap(val, cv, heap))) {
                                return Ok(JsValue::FALSE);
                            }
                        }
                        PropKind::Accessor { get: cg, set: cs } => {
                            if (has_g && get_fn != cg) || (has_s && set_fn != cs) {
                                return Ok(JsValue::FALSE);
                            }
                        }
                    }
                }
                let final_e = if has_e { enumerable } else { cur.enumerable };
                let final_c = if has_c { configurable } else { cur.configurable };
                if is_accessor || (!is_data && cur_is_acc) {
                    let (cg, cs) = match cur.kind { PropKind::Accessor { get, set } => (get, set), _ => (None, None) };
                    PropDesc { kind: PropKind::Accessor { get: if has_g { get_fn } else { cg }, set: if has_s { set_fn } else { cs } }, enumerable: final_e, configurable: final_c }
                } else {
                    let (cv, cw) = match cur.kind { PropKind::Data { value, writable } => (value, writable), _ => (JsValue::UNDEFINED, false) };
                    PropDesc { kind: PropKind::Data { value: if has_val { val } else { cv }, writable: if has_w { writable } else { cw } }, enumerable: final_e, configurable: final_c }
                }
            } else {
                if let HeapObj::Object(o) = heap.get(tr) {
                    if !o.extensible {
                        return Ok(JsValue::FALSE);
                    }
                }
                if is_accessor {
                    PropDesc { kind: PropKind::Accessor { get: get_fn, set: set_fn }, enumerable, configurable }
                } else {
                    PropDesc { kind: PropKind::Data { value: val, writable }, enumerable, configurable }
                }
            };
            heap.define_own_prop(tr, key, desc);
            Ok(JsValue::TRUE)
        }
        B_REFLECT_HAS => {
            let Some(r) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Reflect.has called on non-object"));
            };
            let key = if arg(1).is_sym() {
                PropKey::Sym(arg(1).as_sym_unchecked())
            } else {
                PropKey::Str(value_to_string(arg(1), heap, strings, wk))
            };
            if let HeapObj::Object(o) = heap.get(r) {
                if let Some(mns) = &o.module_ns {
                    if let PropKey::Str(ksr) = key {
                        if mns.iter().any(|(en, _, _)| *en == ksr) {
                            return Ok(JsValue::TRUE);
                        }
                    }
                }
            }
            Ok(JsValue::from_bool(lookup_data_prop_chain(heap, r, key).is_some()))
        }
        B_REFLECT_DELETE => {
            let Some(r) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Reflect.deleteProperty called on non-object"));
            };
            let key = if arg(1).is_sym() {
                PropKey::Sym(arg(1).as_sym_unchecked())
            } else {
                PropKey::Str(value_to_string(arg(1), heap, strings, wk))
            };
            if let HeapObj::Object(o) = heap.get(r) {
                if let Some(mns) = &o.module_ns {
                    if let PropKey::Str(ksr) = key {
                        return Ok(JsValue::from_bool(!mns.iter().any(|(en, _, _)| *en == ksr)));
                    }
                }
            }
            if key == PropKey::Str(wk.length) && matches!(heap.get(r), HeapObj::Array(_)) {
                return Ok(JsValue::FALSE);
            }
            if let (PropKey::Str(s), HeapObj::Array(a)) = (key, heap.get_mut(r)) {
                if let Some(i) = strings.get(s).array_index().filter(|&i| a.get_present(i).is_some()) {
                    a.clear(i);
                    return Ok(JsValue::TRUE);
                }
            }
            let ok = heap.own_props_mut(r).map_or(true, |p| prop_list_delete(p, key));
            if ok {
                if let HeapObj::Object(o) = heap.get_mut(r) {
                    if let Some(ma) = &mut o.mapped_args {
                        ma.1.retain(|(k, _)| *k != key);
                    }
                }
            }
            Ok(JsValue::from_bool(ok))
        }
        B_REFLECT_OWN_KEYS => {
            let Some(r) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Reflect.ownKeys called on non-object"));
            };
            let mut out = JsArray::new(Some(realm.array_proto));
            let mut str_keys: Vec<(StrRef, ())> = Vec::new();
            let mut sym_keys: Vec<u32> = Vec::new();
            match heap.get(r) {
                HeapObj::Array(a) => {
                    for (i, _) in a.present() {
                        str_keys.push((strings.intern_str(&i.to_string()), ()));
                    }
                    str_keys.push((wk.length, ()));
                }
                HeapObj::TypedArray(t) => {
                    if let Some(len) = t.effective_length(heap) {
                        for i in 0..len {
                            str_keys.push((strings.intern_str(&i.to_string()), ()));
                        }
                    }
                }
                HeapObj::Object(o) => {
                    if let Some(bp) = o.primitive {
                        if let Some(sr) = bp.as_str() {
                            let len = strings.len_of(sr);
                            for i in 0..len {
                                str_keys.push((strings.intern_str(&i.to_string()), ()));
                            }
                            str_keys.push((wk.length, ()));
                        }
                    }
                }
                _ => {}
            }
            if let Some(props) = heap.own_props(r) {
                crate::limits::copied(props.len());
                let has_elements = !str_keys.is_empty();
                let mut seen = crate::index::Names::default();
                str_keys.iter().for_each(|k| {
                    seen.insert(k.0);
                });
                for &(k, _) in props {
                    match k {
                        PropKey::Str(sr) => {
                            // An element that is no plain data is also a property
                            if !has_elements || seen.insert(sr) {
                                str_keys.push((sr, ()));
                            }
                        }
                        PropKey::Sym(id) => sym_keys.push(id),
                    }
                }
            }
            if matches!(heap.get(r), HeapObj::Object(o) if o.module_ns.is_some()) {
                sort_module_ns_str_keys(&mut str_keys, strings);
            } else {
                sort_ordinary_str_keys(&mut str_keys, strings);
            }
            for (sr, _) in str_keys {
                out.elements.push(JsValue::from_str(sr));
            }
            for id in sym_keys {
                out.elements.push(JsValue::from_sym(id));
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))))
        }
        _ => unreachable!(),
    }
}
