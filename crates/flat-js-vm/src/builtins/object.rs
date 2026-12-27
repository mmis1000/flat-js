//! `Object`

use super::*;

/// `Object.defineProperty` and property descriptors
pub(super) fn call_define_property(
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
        B_OBJECT_DEFINE_PROP => {
            let target = arg(0);
            let key_v = arg(1);
            let key = if key_v.is_sym() {
                PropKey::Sym(key_v.as_sym_unchecked())
            } else {
                PropKey::Str(value_to_string(key_v, heap, strings, wk))
            };
            let desc_v = arg(2);
            let (Some(tr), Some(dr)) = (target.as_obj(), desc_v.as_obj()) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Object.defineProperty called on non-object"));
            };
            let (mut val, mut writable, mut enumerable, mut configurable) = (JsValue::UNDEFINED, false, false, false);
            let (mut get_fn, mut set_fn) = (None, None);
            let (mut has_val, mut has_w, mut has_e, mut has_c, mut has_g, mut has_s) = (false, false, false, false, false, false);
            let k_val = PropKey::Str(wk.value);
            let k_w = PropKey::Str(strings.intern_str("writable"));
            let k_e = PropKey::Str(strings.intern_str("enumerable"));
            let k_c = PropKey::Str(strings.intern_str("configurable"));
            let k_g = PropKey::Str(strings.intern_str("get"));
            let k_s = PropKey::Str(strings.intern_str("set"));
            for (k_probe, slot_id) in [(k_val, 0u8), (k_w, 1), (k_e, 2), (k_c, 3), (k_g, 4), (k_s, 5)] {
                if let Some(pv) = lookup_data_prop_chain(heap, dr, k_probe) {
                    match slot_id {
                        0 => { has_val = true; val = pv; }
                        1 => { has_w = true; writable = to_boolean(pv, heap, strings); }
                        2 => { has_e = true; enumerable = to_boolean(pv, heap, strings); }
                        3 => { has_c = true; configurable = to_boolean(pv, heap, strings); }
                        4 => {
                            has_g = true;
                            if !pv.is_undefined() {
                                let Some(gr) = pv.as_obj().filter(|&r| heap.is_callable(r)) else {
                                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Getter must be a function"));
                                };
                                get_fn = Some(gr);
                            }
                        }
                        _ => {
                            has_s = true;
                            if !pv.is_undefined() {
                                let Some(sr) = pv.as_obj().filter(|&r| heap.is_callable(r)) else {
                                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Setter must be a function"));
                                };
                                set_fn = Some(sr);
                            }
                        }
                    }
                }
            }
            let is_accessor = has_g || has_s;
            let is_data = has_val || has_w;
            if is_accessor && is_data {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Invalid property descriptor. Cannot both specify accessors and a value or writable attribute"));
            }
            // ES262 10.4.6.6 ModuleNamespace.[[DefineOwnProperty]]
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
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot define property on Module Namespace"));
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
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine property on Module Namespace"));
                    }
                    return Ok(target);
                }
            }
            if key == PropKey::Str(wk.length) && matches!(heap.get(tr), HeapObj::Array(_)) {
                let (cur_len, cur_writable) = match heap.get(tr) {
                    HeapObj::Array(a) => {
                        let cw = a.props.as_deref()
                            .and_then(|p| prop_list_get(p, PropKey::Str(wk.length)))
                            .and_then(|d| match d.kind { PropKind::Data { writable, .. } => Some(writable), _ => None })
                            .unwrap_or(true);
                        (a.len(), cw)
                    }
                    _ => (0, true),
                };
                let mut final_len = cur_len;
                if has_val {
                    let f = to_number_checked(val, heap, strings, wk, realm)?;
                    if !f.is_finite() || f < 0.0 || f > 4294967295.0 || f.trunc() != f {
                        return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid array length"));
                    }
                    final_len = f as usize;
                }
                if is_accessor || (has_e && enumerable) || (has_c && configurable) {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine property: length"));
                }
                if !cur_writable && ((has_w && writable) || (has_val && final_len != cur_len)) {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine property: length"));
                }
                let shrunk = !has_val || heap.set_array_len(tr, final_len, strings);
                let new_w = if has_w { writable } else { cur_writable };
                if !shrunk {
                    final_len = heap.array_len(tr);
                }
                if !new_w {
                    heap.define_own_prop(
                        tr,
                        PropKey::Str(wk.length),
                        PropDesc {
                            kind: PropKind::Data { value: JsValue::from_number(final_len as f64), writable: new_w },
                            enumerable: false,
                            configurable: false,
                        },
                    );
                }
                if !shrunk {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot delete property of array"));
                }
                return Ok(target);
            }
            let array_idx_opt = if matches!(heap.get(tr), HeapObj::Array(_)) {
                if let PropKey::Str(sr) = key {
                    let s = strings.get(sr).to_rust_string();
                    parse_array_index_str(&s).map(|i| i as usize)
                } else {
                    None
                }
            } else {
                None
            };
            let mapped_target = match heap.get(tr) {
                HeapObj::Object(o) => o.mapped_args.as_ref().and_then(|ma| {
                    ma.1.iter().find(|(k, _)| *k == key).map(|&(_, slot)| (ma.0, slot))
                }),
                _ => None,
            };
            let existing = heap.own_props(tr).and_then(|p| prop_list_get(p, key).copied()).map(|mut d| {
                if let Some((env, slot)) = mapped_target {
                    if let PropKind::Data { ref mut value, .. } = d.kind {
                        *value = heap.get_env(env).get_slot(slot);
                    }
                }
                d
            }).or_else(|| {
                let idx = array_idx_opt?;
                match heap.get(tr) {
                    HeapObj::Array(a) => a.get_present(idx).map(PropDesc::data),
                    _ => None,
                }
            });
            let desc = if let Some(cur) = existing {
                let cur_is_acc = matches!(cur.kind, PropKind::Accessor { .. });
                if !cur.configurable {
                    if has_c && configurable {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine non-configurable property"));
                    }
                    if has_e && enumerable != cur.enumerable {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine non-configurable property"));
                    }
                    if (is_accessor && !cur_is_acc) || (is_data && cur_is_acc) {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine non-configurable property"));
                    }
                    match cur.kind {
                        PropKind::Data { value: cv, writable: cw } => {
                            if !cw {
                                if has_w && writable {
                                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine non-writable property"));
                                }
                                if has_val && !same_value_heap(val, cv, heap) {
                                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine non-writable property"));
                                }
                            }
                        }
                        PropKind::Accessor { get: cg, set: cs } => {
                            if (has_g && get_fn != cg) || (has_s && set_fn != cs) {
                                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine non-configurable accessor"));
                            }
                        }
                    }
                }
                let final_e = if has_e { enumerable } else { cur.enumerable };
                let final_c = if has_c { configurable } else { cur.configurable };
                if is_accessor || (!is_data && cur_is_acc) {
                    let (cg, cs) = match cur.kind { PropKind::Accessor { get, set } => (get, set), _ => (None, None) };
                    PropDesc {
                        kind: PropKind::Accessor { get: if has_g { get_fn } else { cg }, set: if has_s { set_fn } else { cs } },
                        enumerable: final_e,
                        configurable: final_c,
                    }
                } else {
                    let (cv, cw) = match cur.kind { PropKind::Data { value, writable } => (value, writable), _ => (JsValue::UNDEFINED, false) };
                    PropDesc {
                        kind: PropKind::Data { value: if has_val { val } else { cv }, writable: if has_w { writable } else { cw } },
                        enumerable: final_e,
                        configurable: final_c,
                    }
                }
            } else {
                if tr == realm.throw_type_error {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot define property, object is not extensible"));
                }
                let beyond_fixed_len = match heap.get(tr) {
                    HeapObj::Array(a) => {
                        array_idx_opt.map_or(false, |i| i >= a.len()) && !heap.array_len_writable(a, wk.length)
                    }
                    _ => false,
                };
                if beyond_fixed_len || !heap.is_extensible(tr) {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot define property, object is not extensible"));
                }
                if is_accessor {
                    PropDesc { kind: PropKind::Accessor { get: get_fn, set: set_fn }, enumerable, configurable }
                } else {
                    PropDesc { kind: PropKind::Data { value: val, writable }, enumerable, configurable }
                }
            };
            if let Some(idx) = array_idx_opt {
                if let HeapObj::Array(a) = heap.get_mut(tr) {
                    match desc.kind {
                        PropKind::Data { value, writable: true } if desc.enumerable && desc.configurable => {
                            a.set(idx, value);
                            if let Some(props) = &mut a.props {
                                prop_list_delete(props, key);
                            }
                        }
                        _ => {
                            if idx >= a.len() {
                                a.resize(idx + 1);
                            }
                            a.clear(idx);
                            heap.define_own_prop(tr, key, desc);
                        }
                    }
                }
            } else {
                heap.define_own_prop(tr, key, desc);
                if let Some((env, slot)) = mapped_target {
                    if is_accessor {
                        if let HeapObj::Object(o) = heap.get_mut(tr) {
                            if let Some(ma) = &mut o.mapped_args {
                                ma.1.retain(|(k, _)| *k != key);
                            }
                        }
                    } else {
                        if has_val {
                            heap.get_env_mut(env).set_slot(slot, val);
                        }
                        if has_w && !writable {
                            if let HeapObj::Object(o) = heap.get_mut(tr) {
                                if let Some(ma) = &mut o.mapped_args {
                                    ma.1.retain(|(k, _)| *k != key);
                                }
                            }
                        }
                    }
                }
            }
            Ok(target)
        }
        B_OBJECT_GET_OWN_PROP_DESC => {
            let target = arg(0);
            if target.is_nullish() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object"));
            }
            let key_v = arg(1);
            let key = if key_v.is_sym() {
                PropKey::Sym(key_v.as_sym_unchecked())
            } else {
                PropKey::Str(value_to_string(key_v, heap, strings, wk))
            };
            let str_prim = if target.is_str() {
                Some(target.as_str_unchecked())
            } else if let Some(r) = target.as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    o.primitive.and_then(|p| p.as_str())
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(sr) = str_prim {
                let units = strings.get(sr).to_utf16();
                let desc_opt = if key == PropKey::Str(wk.length) {
                    Some(PropDesc {
                        kind: PropKind::Data { value: JsValue::from_number(units.len() as f64), writable: false },
                        enumerable: false,
                        configurable: false,
                    })
                } else if let PropKey::Str(ksr) = key {
                    let ks = strings.get(ksr).to_rust_string();
                    parse_array_index_str(&ks).and_then(|idx| {
                        units.get(idx as usize).map(|&u| PropDesc {
                            kind: PropKind::Data { value: JsValue::from_str(strings.intern_utf16(&[u])), writable: false },
                            enumerable: true,
                            configurable: false,
                        })
                    })
                } else {
                    None
                };
                if let Some(d) = desc_opt {
                    let obj = heap.alloc(HeapObj::Object(JsObject::new(Some(realm.object_proto))));
                    let k_w = strings.intern_str("writable");
                    let k_e = strings.intern_str("enumerable");
                    let k_c = strings.intern_str("configurable");
                    if let PropKind::Data { value, writable } = d.kind {
                        heap.define_own_str_prop(obj, wk.value, PropDesc::data(value));
                        heap.define_own_str_prop(obj, k_w, PropDesc::data(JsValue::from_bool(writable)));
                    }
                    heap.define_own_str_prop(obj, k_e, PropDesc::data(JsValue::from_bool(d.enumerable)));
                    heap.define_own_str_prop(obj, k_c, PropDesc::data(JsValue::from_bool(d.configurable)));
                    return Ok(JsValue::from_obj(obj));
                }
                if target.is_str() {
                    return Ok(JsValue::UNDEFINED);
                }
            }
            let Some(mut tr) = target.as_obj() else { return Ok(JsValue::UNDEFINED); };
            if let HeapObj::Proxy(px) = heap.get(tr) {
                if px.handler.is_none() {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot perform 'getOwnPropertyDescriptor' on a proxy that has been revoked"));
                }
                tr = px.target;
            }
            let desc_opt = if let Some(mut d) = heap.own_props(tr).and_then(|p| prop_list_get(p, key).copied()) {
                if let HeapObj::Object(o) = heap.get(tr) {
                    if let Some(ma) = &o.mapped_args {
                        if let Some(&(_, slot)) = ma.1.iter().find(|(k, _)| *k == key) {
                            if let PropKind::Data { ref mut value, .. } = d.kind {
                                *value = heap.get_env(ma.0).get_slot(slot);
                            }
                        }
                    } else if let Some(mns) = &o.module_ns {
                        if let PropKey::Str(ksr) = key {
                            if let Some(&(_, tenv, tname)) = mns.iter().find(|(k, _, _)| *k == ksr) {
                                let te = heap.get_env(tenv);
                                if let Some(slot) = te.resolve_index(tname) {
                                    if (te.get_flag(slot) & crate::heap::SLOT_TDZ) != 0 {
                                        let nstr = strings.get(tname).to_rust_string();
                                        return Err(make_error_obj(heap, strings, wk, realm.reference_error_proto, "ReferenceError", &format!("Cannot access '{nstr}' before initialization")));
                                    }
                                    if let PropKind::Data { ref mut value, .. } = d.kind {
                                        *value = te.get_slot(slot);
                                    }
                                }
                            }
                        }
                    }
                }
                Some(d)
            } else {
                match heap.get(tr) {
                    HeapObj::Array(a) => {
                        if key == PropKey::Str(wk.length) {
                            Some(PropDesc {
                                kind: PropKind::Data { value: JsValue::from_number(a.len() as f64), writable: true },
                                enumerable: false,
                                configurable: false,
                            })
                        } else if let PropKey::Str(sr) = key {
                            strings.get(sr).array_index().and_then(|i| a.get_present(i)).map(PropDesc::data)
                        } else { None }
                    }
                    HeapObj::Fn(f) => {
                        if f.props.is_none() {
                            if key == PropKey::Str(wk.length) {
                                Some(PropDesc::readonly(JsValue::from_i32(f.length as i32), false, true))
                            } else if key == PropKey::Str(wk.name) {
                                Some(PropDesc::readonly(JsValue::from_str(f.name), false, true))
                            } else { None }
                        } else { None }
                    }
                    _ => None,
                }
            };
            let Some(desc) = desc_opt else { return Ok(JsValue::UNDEFINED); };
            let mut out = JsObject::new(Some(realm.object_proto));
            let k_e = PropKey::Str(strings.intern_str("enumerable"));
            let k_c = PropKey::Str(strings.intern_str("configurable"));
            match desc.kind {
                PropKind::Data { value, writable } => {
                    let k_w = PropKey::Str(strings.intern_str("writable"));
                    prop_list_set_data(&mut out.props, PropKey::Str(wk.value), value);
                    prop_list_set_data(&mut out.props, k_w, JsValue::from_bool(writable));
                }
                PropKind::Accessor { get, set } => {
                    let k_g = PropKey::Str(strings.intern_str("get"));
                    let k_s = PropKey::Str(strings.intern_str("set"));
                    prop_list_set_data(&mut out.props, k_g, get.map_or(JsValue::UNDEFINED, JsValue::from_obj));
                    prop_list_set_data(&mut out.props, k_s, set.map_or(JsValue::UNDEFINED, JsValue::from_obj));
                }
            }
            prop_list_set_data(&mut out.props, k_e, JsValue::from_bool(desc.enumerable));
            prop_list_set_data(&mut out.props, k_c, JsValue::from_bool(desc.configurable));
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(out))))
        }
        B_OBJECT_DEFINE_PROPS => {
            let target = arg(0);
            let Some(tr) = target.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Object.defineProperties called on non-object"));
            };
            if let Some(pr) = arg(1).as_obj() {
                let entries: Vec<(PropKey, JsValue)> = heap.own_props(pr).map(|ps| {
                    ps.iter().filter(|(_, d)| d.enumerable).filter_map(|(k, d)| {
                        if let PropKind::Data { value, .. } = d.kind { Some((*k, value)) } else { None }
                    }).collect()
                }).unwrap_or_default();
                let k_v = PropKey::Str(wk.value);
                let k_w = PropKey::Str(strings.intern_str("writable"));
                let k_e = PropKey::Str(strings.intern_str("enumerable"));
                let k_c = PropKey::Str(strings.intern_str("configurable"));
                let k_g = PropKey::Str(strings.intern_str("get"));
                let k_s = PropKey::Str(strings.intern_str("set"));
                for (key, desc_v) in entries {
                    let mut val = JsValue::UNDEFINED;
                    let mut writable = false;
                    let mut enumerable = false;
                    let mut configurable = false;
                    let mut get_fn = None;
                    let mut set_fn = None;
                    let mut is_accessor = false;
                    if let Some(dr) = desc_v.as_obj() {
                        if let Some(ps) = heap.own_props(dr) {
                            for &(k, d) in ps {
                                if let PropKind::Data { value: pv, .. } = d.kind {
                                    if k == k_v { val = pv; }
                                    else if k == k_w { writable = pv.is_bool() && pv.as_bool_unchecked(); }
                                    else if k == k_e { enumerable = pv.is_bool() && pv.as_bool_unchecked(); }
                                    else if k == k_c { configurable = pv.is_bool() && pv.as_bool_unchecked(); }
                                    else if k == k_g { is_accessor = true; get_fn = pv.as_obj(); }
                                    else if k == k_s { is_accessor = true; set_fn = pv.as_obj(); }
                                }
                            }
                        }
                    }
                    let desc = if is_accessor {
                        PropDesc { kind: PropKind::Accessor { get: get_fn, set: set_fn }, enumerable, configurable }
                    } else {
                        PropDesc { kind: PropKind::Data { value: val, writable }, enumerable, configurable }
                    };
                    heap.define_own_prop(tr, key, desc);
                }
            }
            Ok(target)
        }
        B_OBJECT_GET_OWN_PROP_DESCS => {
            let mut out = JsObject::new(Some(realm.object_proto));
            if let Some(tr) = arg(0).as_obj() {
                if let Some(ps) = heap.own_props(tr).cloned() {
                    let k_e = PropKey::Str(strings.intern_str("enumerable"));
                    let k_c = PropKey::Str(strings.intern_str("configurable"));
                    let k_w = PropKey::Str(strings.intern_str("writable"));
                    let k_g = PropKey::Str(strings.intern_str("get"));
                    let k_s = PropKey::Str(strings.intern_str("set"));
                    for (k, desc) in ps {
                        let mut d_obj = JsObject::new(Some(realm.object_proto));
                        match desc.kind {
                            PropKind::Data { value, writable } => {
                                prop_list_set_data(&mut d_obj.props, PropKey::Str(wk.value), value);
                                prop_list_set_data(&mut d_obj.props, k_w, JsValue::from_bool(writable));
                            }
                            PropKind::Accessor { get, set } => {
                                prop_list_set_data(&mut d_obj.props, k_g, get.map_or(JsValue::UNDEFINED, JsValue::from_obj));
                                prop_list_set_data(&mut d_obj.props, k_s, set.map_or(JsValue::UNDEFINED, JsValue::from_obj));
                            }
                        }
                        prop_list_set_data(&mut d_obj.props, k_e, JsValue::from_bool(desc.enumerable));
                        prop_list_set_data(&mut d_obj.props, k_c, JsValue::from_bool(desc.configurable));
                        let dr = heap.alloc(HeapObj::Object(d_obj));
                        prop_list_define(&mut out.props, k, PropDesc::data(JsValue::from_obj(dr)));
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(out))))
        }
        _ => unreachable!(),
    }
}

/// `Object.freeze`, `seal` and `preventExtensions`
pub(super) fn call_integrity(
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
        B_OBJECT_FREEZE => {
            let target = arg(0);
            if let Some(r) = target.as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    if let Some(mns) = &o.module_ns {
                        let mut entries: Vec<(StrRef, (GcRef, StrRef))> = mns.iter().map(|&(en, te, tn)| (en, (te, tn))).collect();
                        sort_module_ns_str_keys(&mut entries, strings);
                        for (_, (tenv, tname)) in entries {
                            let te = heap.get_env(tenv);
                            if let Some(slot) = te.resolve_index(tname) {
                                if (te.get_flag(slot) & crate::heap::SLOT_TDZ) != 0 {
                                    let nstr = strings.get(tname).to_rust_string();
                                    return Err(make_error_obj(heap, strings, wk, realm.reference_error_proto, "ReferenceError", &format!("Cannot access '{nstr}' before initialization")));
                                }
                            }
                            return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot freeze module namespace object with exports"));
                        }
                        return Ok(target);
                    }
                }
                match heap.get_mut(r) {
                    HeapObj::Object(o) => {
                        o.extensible = false;
                        for (_, d) in o.props.iter_mut() {
                            d.configurable = false;
                            if let PropKind::Data { writable, .. } = &mut d.kind {
                                *writable = false;
                            }
                        }
                    }
                    HeapObj::Array(a) => {
                        a.extensible = false;
                        let elems: Vec<(usize, JsValue)> = a.present().collect();
                        let len = a.len();
                        let props = a.props.get_or_insert_with(|| Box::new(PropList::new()));
                        for (_, d) in props.iter_mut() {
                            d.configurable = false;
                            if let PropKind::Data { writable, .. } = &mut d.kind {
                                *writable = false;
                            }
                        }
                        for (i, v) in elems {
                            let k = PropKey::Str(strings.intern_str(&i.to_string()));
                            if prop_list_get(props, k).is_none() {
                                prop_list_define(props, k, PropDesc::readonly(v, true, false));
                            }
                        }
                        prop_list_define(
                            props,
                            PropKey::Str(wk.length),
                            PropDesc::readonly(JsValue::from_number(len as f64), false, false),
                        );
                    }
                    _ => return Ok(JsValue::UNDEFINED),
                }
            }
            Ok(target)
        }
        B_OBJECT_PREVENT_EXT => {
            let target = arg(0);
            if let Some(r) = target.as_obj() {
                if !heap.is_fixed_length(r) {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot prevent extensions of a typed array that can change its length"));
                }
                heap.prevent_extensions(r);
            }
            Ok(target)
        }
        B_OBJECT_IS_EXTENSIBLE => {
            let ext = arg(0).as_obj().map_or(false, |r| {
                if r == realm.throw_type_error {
                    return false;
                }
                heap.is_extensible(r)
            });
            Ok(JsValue::from_bool(ext))
        }
        B_OBJECT_IS_FROZEN | B_OBJECT_IS_SEALED
            if arg(0).as_obj().map_or(false, |r| !matches!(heap.get(r), HeapObj::Object(_) | HeapObj::Array(_))) =>
        {
            Ok(JsValue::UNDEFINED)
        }
        B_OBJECT_IS_FROZEN => {
            if let Some(r) = arg(0).as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    if let Some(mns) = &o.module_ns {
                        let mut entries: Vec<(StrRef, (GcRef, StrRef))> = mns.iter().map(|&(en, te, tn)| (en, (te, tn))).collect();
                        sort_module_ns_str_keys(&mut entries, strings);
                        for (_, (tenv, tname)) in entries {
                            let te = heap.get_env(tenv);
                            if let Some(slot) = te.resolve_index(tname) {
                                if (te.get_flag(slot) & crate::heap::SLOT_TDZ) != 0 {
                                    let nstr = strings.get(tname).to_rust_string();
                                    return Err(make_error_obj(heap, strings, wk, realm.reference_error_proto, "ReferenceError", &format!("Cannot access '{nstr}' before initialization")));
                                }
                            }
                            return Ok(JsValue::FALSE);
                        }
                        return Ok(JsValue::TRUE);
                    }
                }
            }
            let frozen = arg(0).as_obj().map_or(true, |r| {
                if r == realm.throw_type_error {
                    return true;
                }
                match heap.get(r) {
                    HeapObj::Object(o) => !o.extensible && o.props.iter().all(|(_, d)| {
                        !d.configurable && match d.kind {
                            PropKind::Data { writable, .. } => !writable,
                            PropKind::Accessor { .. } => true,
                        }
                    }),
                    HeapObj::Array(a) => {
                        if a.extensible {
                            return false;
                        }
                        let len_frozen = a.props.as_deref()
                            .and_then(|p| prop_list_get(p, PropKey::Str(wk.length)))
                            .map_or(false, |d| matches!(d.kind, PropKind::Data { writable: false, .. }));
                        if !len_frozen {
                            return false;
                        }
                        a.props.as_deref().map_or(true, |p| p.iter().all(|(_, d)| {
                            !d.configurable && match d.kind {
                                PropKind::Data { writable, .. } => !writable,
                                PropKind::Accessor { .. } => true,
                            }
                        }))
                    }
                    _ => false,
                }
            });
            Ok(JsValue::from_bool(frozen))
        }
        B_OBJECT_SEAL => {
            let target = arg(0);
            if let Some(r) = target.as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    if let Some(mns) = &o.module_ns {
                        let mut entries: Vec<(StrRef, (GcRef, StrRef))> = mns.iter().map(|&(en, te, tn)| (en, (te, tn))).collect();
                        sort_module_ns_str_keys(&mut entries, strings);
                        for (_, (tenv, tname)) in entries {
                            let te = heap.get_env(tenv);
                            if let Some(slot) = te.resolve_index(tname) {
                                if (te.get_flag(slot) & crate::heap::SLOT_TDZ) != 0 {
                                    let nstr = strings.get(tname).to_rust_string();
                                    return Err(make_error_obj(heap, strings, wk, realm.reference_error_proto, "ReferenceError", &format!("Cannot access '{nstr}' before initialization")));
                                }
                            }
                        }
                        return Ok(target);
                    }
                }
                match heap.get_mut(r) {
                    HeapObj::Object(o) => {
                        o.extensible = false;
                        for (_, d) in o.props.iter_mut() {
                            d.configurable = false;
                        }
                    }
                    HeapObj::Array(a) => {
                        a.extensible = false;
                        let elems: Vec<(usize, JsValue)> = a.present().collect();
                        let props = a.props.get_or_insert_with(|| Box::new(PropList::new()));
                        for (_, d) in props.iter_mut() {
                            d.configurable = false;
                        }
                        for &(i, v) in &elems {
                            let k = PropKey::Str(strings.intern_str(&i.to_string()));
                            if prop_list_get(props, k).is_none() {
                                prop_list_define(props, k, PropDesc {
                                    kind: PropKind::Data { value: v, writable: true },
                                    enumerable: true,
                                    configurable: false,
                                });
                            }
                        }
                        // The values can still change, so there must only be one copy
                        for (i, _) in elems {
                            a.clear(i);
                        }
                    }
                    _ => return Ok(JsValue::UNDEFINED),
                }
            }
            Ok(target)
        }
        B_OBJECT_IS_SEALED => {
            if let Some(r) = arg(0).as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    if let Some(mns) = &o.module_ns {
                        let mut entries: Vec<(StrRef, (GcRef, StrRef))> = mns.iter().map(|&(en, te, tn)| (en, (te, tn))).collect();
                        sort_module_ns_str_keys(&mut entries, strings);
                        for (_, (tenv, tname)) in entries {
                            let te = heap.get_env(tenv);
                            if let Some(slot) = te.resolve_index(tname) {
                                if (te.get_flag(slot) & crate::heap::SLOT_TDZ) != 0 {
                                    let nstr = strings.get(tname).to_rust_string();
                                    return Err(make_error_obj(heap, strings, wk, realm.reference_error_proto, "ReferenceError", &format!("Cannot access '{nstr}' before initialization")));
                                }
                            }
                        }
                        return Ok(JsValue::TRUE);
                    }
                }
            }
            let sealed = arg(0).as_obj().map_or(true, |r| match heap.get(r) {
                HeapObj::Object(o) => !o.extensible && o.props.iter().all(|(_, d)| !d.configurable),
                HeapObj::Array(a) => !a.extensible && a.props.as_deref().map_or(true, |p| p.iter().all(|(_, d)| !d.configurable)),
                _ => false,
            });
            Ok(JsValue::from_bool(sealed))
        }
        _ => unreachable!(),
    }
}

/// `Object` and `Object.prototype`
pub(super) fn call_object(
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
        // --- Object ---
        B_OBJECT_CTOR => {
            let v = arg(0);
            if v.is_obj() {
                Ok(v)
            } else if v.is_nullish() {
                Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(JsObject::new(Some(realm.object_proto))))))
            } else {
                let proto = if v.is_number() {
                    realm.number_proto
                } else if v.is_str() {
                    realm.string_proto
                } else if v.is_bool() {
                    realm.boolean_proto
                } else if v.is_sym() {
                    realm.symbol_proto
                } else if v.is_bigint() {
                    realm.bigint_proto
                } else {
                    realm.object_proto
                };
                let mut obj = JsObject::new_boxed(Some(proto), v);
                if v.is_str() {
                    let sr = v.as_str_unchecked();
                    let units = strings.get(sr).to_utf16();
                    let len = units.len();
                    for (i, &u) in units.iter().enumerate() {
                        let k = PropKey::Str(strings.intern_str(&i.to_string()));
                        let ch = strings.intern_utf16(&[u]);
                        prop_list_define(&mut obj.props, k, PropDesc {
                            kind: PropKind::Data { value: JsValue::from_str(ch), writable: false },
                            enumerable: true,
                            configurable: false,
                        });
                    }
                    prop_list_define(&mut obj.props, PropKey::Str(wk.length), PropDesc {
                        kind: PropKind::Data { value: JsValue::from_number(len as f64), writable: false },
                        enumerable: false,
                        configurable: false,
                    });
                }
                Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
            }
        }
        B_OBJECT_PROTO_VALUE_OF => Ok(this_val),
        B_OBJECT_KEYS | B_OBJECT_VALUES | B_OBJECT_ENTRIES => {
            let target = arg(0);
            if target.is_nullish() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object"));
            }
            let mut out = JsArray::new(Some(realm.array_proto));
            if id != B_OBJECT_KEYS {
                // Getters and exotic objects are read by the JS side
                let data = |p: &crate::heap::PropList| p.iter().all(|(_, d)| matches!(d.kind, PropKind::Data { .. }));
                let plain = match target.as_obj().map(|r| heap.get(r)) {
                    Some(HeapObj::Object(o)) => o.mapped_args.is_none() && o.module_ns.is_none() && o.primitive.is_none() && data(&o.props),
                    Some(HeapObj::Array(a)) => a.props.is_none(),
                    _ => false,
                };
                if !plain {
                    return Ok(JsValue::UNDEFINED);
                }
            }
            if target.is_str() {
                let units = strings.get(target.as_str_unchecked()).to_utf16();
                for (i, &u) in units.iter().enumerate() {
                    let k = strings.intern_str(&i.to_string());
                    let v = JsValue::from_str(strings.intern_utf16(&[u]));
                    match id {
                        B_OBJECT_KEYS => out.elements.push(JsValue::from_str(k)),
                        B_OBJECT_VALUES => out.elements.push(v),
                        B_OBJECT_ENTRIES => {
                            let mut pair = JsArray::new(Some(realm.array_proto));
                            pair.elements.push(JsValue::from_str(k));
                            pair.elements.push(v);
                            let pr = heap.alloc(HeapObj::Array(pair));
                            out.elements.push(JsValue::from_obj(pr));
                        }
                        _ => {}
                    }
                }
                return Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))));
            }
            if let Some(r) = target.as_obj() {
                let is_module_ns = matches!(heap.get(r), HeapObj::Object(o) if o.module_ns.is_some());
                let mut items: Vec<(StrRef, JsValue)> = if is_module_ns {
                    let (props_snap, mns_snap) = match heap.get(r) {
                        HeapObj::Object(o) => (o.props.clone(), o.module_ns.as_deref().cloned().unwrap_or_default()),
                        _ => (PropList::new(), Vec::new()),
                    };
                    let mut v = Vec::new();
                    for (k, d) in props_snap.iter().filter(|(_, d)| d.enumerable) {
                        if let (PropKey::Str(sr), PropKind::Data { value, .. }) = (k, d.kind) {
                            let mut cur_val = value;
                            if let Some(&(_, tenv, tname)) = mns_snap.iter().find(|(en, _, _)| *en == *sr) {
                                let te = heap.get_env(tenv);
                                if let Some(slot) = te.resolve_index(tname) {
                                    if (te.get_flag(slot) & crate::heap::SLOT_TDZ) != 0 {
                                        let nstr = strings.get(tname).to_rust_string();
                                        return Err(make_error_obj(heap, strings, wk, realm.reference_error_proto, "ReferenceError", &format!("Cannot access '{nstr}' before initialization")));
                                    }
                                    cur_val = te.get_slot(slot);
                                }
                            }
                            v.push((*sr, cur_val));
                        }
                    }
                    v
                } else {
                    match heap.get(r) {
                        HeapObj::Object(o) => o
                            .props
                            .iter()
                            .filter(|(_, d)| d.enumerable)
                            .filter_map(|(k, d)| match (k, d.kind) {
                                (PropKey::Str(sr), PropKind::Data { value, .. }) => Some((*sr, value)),
                                (PropKey::Str(sr), PropKind::Accessor { .. }) if id == B_OBJECT_KEYS => Some((*sr, JsValue::UNDEFINED)),
                                _ => None,
                            })
                            .collect(),
                        HeapObj::Array(a) => {
                            let described = described_indices(a, strings);
                            let mut v: Vec<(StrRef, JsValue)> = a
                                .present()
                                .filter(|(i, _)| !described.contains(i))
                                .map(|(i, val)| (strings.intern_str(&i.to_string()), val))
                                .collect();
                            if let Some(props) = &a.props {
                                for (k, d) in props.iter().filter(|(_, d)| d.enumerable) {
                                    match (k, d.kind) {
                                        (PropKey::Str(sr), PropKind::Data { value, .. }) => v.push((*sr, value)),
                                        (PropKey::Str(sr), PropKind::Accessor { .. }) if id == B_OBJECT_KEYS => v.push((*sr, JsValue::UNDEFINED)),
                                        _ => {}
                                    }
                                }
                            }
                            v
                        }
                        other => {
                            let elements = match other {
                                HeapObj::TypedArray(t) => t.effective_length(heap).unwrap_or(0),
                                _ => 0,
                            };
                            let mut v: Vec<(StrRef, JsValue)> =
                                (0..elements).map(|i| (strings.intern_str(&i.to_string()), JsValue::UNDEFINED)).collect();
                            v.extend(heap.own_props(r).into_iter().flatten().filter(|(_, d)| d.enumerable).filter_map(|(k, d)| {
                                match (k, d.kind) {
                                    (PropKey::Str(sr), PropKind::Data { value, .. }) => Some((*sr, value)),
                                    (PropKey::Str(sr), PropKind::Accessor { .. }) if id == B_OBJECT_KEYS => Some((*sr, JsValue::UNDEFINED)),
                                    _ => None,
                                }
                            }));
                            v
                        }
                    }
                };
                if is_module_ns {
                    sort_module_ns_str_keys(&mut items, strings);
                } else {
                    sort_ordinary_str_keys(&mut items, strings);
                }
                for (k, v) in items {
                    match id {
                        B_OBJECT_KEYS => out.elements.push(JsValue::from_str(k)),
                        B_OBJECT_VALUES => out.elements.push(v),
                        B_OBJECT_ENTRIES => {
                            let mut pair = JsArray::new(Some(realm.array_proto));
                            pair.elements.push(JsValue::from_str(k));
                            pair.elements.push(v);
                            let pr = heap.alloc(HeapObj::Array(pair));
                            out.elements.push(JsValue::from_obj(pr));
                        }
                        _ => unreachable!(),
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))))
        }
        B_OBJECT_ASSIGN => {
            let target = arg(0);
            let Some(tr) = target.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object"));
            };
            for &src in args.iter().skip(1) {
                if let Some(sr) = src.as_obj() {
                    let copied: Vec<(PropKey, JsValue)> = match heap.get(sr) {
                        HeapObj::Object(o) => o
                            .props
                            .iter()
                            .filter(|(_, d)| d.enumerable)
                            .filter_map(|(k, d)| match d.kind {
                                PropKind::Data { value, .. } => Some((*k, value)),
                                _ => None,
                            })
                            .collect(),
                        _ => Vec::new(),
                    };
                    crate::limits::copied(copied.len());
                    if let Some(props) = heap.own_props_mut(tr) {
                        for (k, v) in copied {
                            prop_list_set_data(props, k, v);
                        }
                    }
                }
            }
            Ok(target)
        }
        B_OBJECT_CREATE => {
            let p = arg(0);
            let proto = if p.is_null() {
                None
            } else if let Some(r) = p.as_obj() {
                Some(r)
            } else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Object prototype may only be an Object or null"));
            };
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(JsObject::new(proto)))))
        }
        B_OBJECT_GET_PROTO => {
            let v = arg(0);
            if v.is_nullish() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object"));
            }
            if let Some(r) = v.as_obj() {
                Ok(heap.proto_of(r).map_or(JsValue::NULL, JsValue::from_obj))
            } else if v.is_bool() {
                Ok(JsValue::from_obj(realm.boolean_proto))
            } else if v.is_number() {
                Ok(JsValue::from_obj(realm.number_proto))
            } else if v.is_str() {
                Ok(JsValue::from_obj(realm.string_proto))
            } else if v.is_sym() {
                Ok(JsValue::from_obj(realm.symbol_proto))
            } else if v.is_bigint() {
                Ok(JsValue::from_obj(realm.bigint_proto))
            } else {
                Ok(JsValue::NULL)
            }
        }
        B_OBJECT_SET_PROTO => {
            let target = arg(0);
            if target.is_nullish() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object"));
            }
            let p = arg(1);
            let new_proto = if p.is_null() {
                None
            } else if let Some(pr) = p.as_obj() {
                Some(pr)
            } else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Object prototype may only be an Object or null"));
            };
            if let Some(r) = target.as_obj() {
                let cur_proto = heap.proto_of(r);
                if cur_proto == new_proto {
                    return Ok(target);
                }
                if !heap.is_extensible(r) || r == realm.object_proto {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Object is not extensible"));
                }
                // Cycle check
                let mut walk = new_proto;
                while let Some(w) = walk {
                    if w == r {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cyclic __proto__ value"));
                    }
                    walk = heap.proto_of(w);
                }
                heap.set_proto(r, new_proto);
            }
            Ok(target)
        }
        B_OBJECT_HAS_OWN | B_OBJECT_PROTO_HAS_OWN => {
            let (obj_v, key_v) = if id == B_OBJECT_HAS_OWN {
                (arg(0), arg(1))
            } else {
                (this_val, arg(0))
            };
            let key = if key_v.is_sym() {
                PropKey::Sym(key_v.as_sym_unchecked())
            } else {
                PropKey::Str(value_to_string(key_v, heap, strings, wk))
            };
            let has = if let Some(r) = obj_v.as_obj() {
                match heap.get(r) {
                    HeapObj::Array(a) => {
                        if key == PropKey::Str(wk.length) {
                            true
                        } else if let PropKey::Str(sr) = key {
                            strings.get(sr).array_index().map_or(false, |i| a.get_present(i).is_some())
                                || a.props.as_deref().map_or(false, |p| prop_list_get(p, key).is_some())
                        } else {
                            a.props.as_deref().map_or(false, |p| prop_list_get(p, key).is_some())
                        }
                    }
                    HeapObj::Fn(f) => {
                        f.props.as_deref().map_or(false, |p| prop_list_get(p, key).is_some())
                    }
                    _ => heap.own_props(r).map_or(false, |p| prop_list_get(p, key).is_some()),
                }
            } else {
                false
            };
            Ok(JsValue::from_bool(has))
        }
        B_OBJECT_IS => Ok(JsValue::from_bool(JsValue::same_value(arg(0), arg(1)))),
        B_OBJECT_GET_OWN_PROP_NAMES => {
            if arg(0).is_nullish() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object"));
            }
            let mut out = JsArray::new(Some(realm.array_proto));
            if arg(0).is_str() {
                let len = strings.get(arg(0).as_str_unchecked()).len();
                for i in 0..len {
                    out.elements.push(JsValue::from_str(strings.intern_str(&i.to_string())));
                }
                out.elements.push(JsValue::from_str(wk.length));
                return Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))));
            }
            if let Some(r) = arg(0).as_obj() {
                let mut str_keys: Vec<(StrRef, ())> = Vec::new();
                let mut is_array = false;
                match heap.get(r) {
                    HeapObj::Array(a) => {
                        let described = described_indices(a, strings);
                        for (i, _) in a.present().filter(|(i, _)| !described.contains(i)) {
                            str_keys.push((strings.intern_str(&i.to_string()), ()));
                        }
                        str_keys.push((wk.length, ()));
                        is_array = true;
                    }
                    HeapObj::TypedArray(t) => {
                        for i in 0..t.effective_length(heap).unwrap_or(0) {
                            str_keys.push((strings.intern_str(&i.to_string()), ()));
                        }
                    }
                    _ => {}
                }
                if let Some(props) = heap.own_props(r).cloned() {
                    for (k, _) in props {
                        if let PropKey::Str(sr) = k {
                            if !(is_array && sr == wk.length) {
                                str_keys.push((sr, ()));
                            }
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
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))))
        }
        B_OBJECT_GET_OWN_PROP_SYMS => {
            if arg(0).is_nullish() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object"));
            }
            let mut out = JsArray::new(Some(realm.array_proto));
            if let Some(r) = arg(0).as_obj() {
                if let Some(props) = heap.own_props(r).cloned() {
                    for (k, _) in props {
                        if let PropKey::Sym(id) = k {
                            out.elements.push(JsValue::from_sym(id));
                        }
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))))
        }
        B_OBJECT_FROM_ENTRIES => {
            let mut out = JsObject::new(Some(realm.object_proto));
            if let Some(r) = arg(0).as_obj() {
                let pairs: Vec<(JsValue, JsValue)> = match heap.get(r) {
                    HeapObj::Array(a) => a.elements.iter().filter_map(|&el| {
                        let er = el.as_obj()?;
                        match heap.get(er) {
                            HeapObj::Array(pa) => Some((pa.get(0), pa.get(1))),
                            _ => None,
                        }
                    }).collect(),
                    HeapObj::Map(m) => m.live().collect(),
                    _ => Vec::new(),
                };
                for (k, v) in pairs {
                    let pk = if k.is_sym() {
                        PropKey::Sym(k.as_sym_unchecked())
                    } else {
                        PropKey::Str(value_to_string(k, heap, strings, wk))
                    };
                    prop_list_define(&mut out.props, pk, PropDesc::data(v));
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(out))))
        }
        B_OBJECT_PROTO_IS_PROTO_OF => {
            let Some(this_r) = this_val.as_obj() else { return Ok(JsValue::FALSE); };
            let Some(mut cur) = arg(0).as_obj() else { return Ok(JsValue::FALSE); };
            while let Some(p) = heap.proto_of(cur) {
                if p == this_r { return Ok(JsValue::TRUE); }
                cur = p;
            }
            Ok(JsValue::FALSE)
        }
        B_OBJECT_PROTO_PROP_IS_ENUM => {
            let Some(this_r) = this_val.as_obj() else { return Ok(JsValue::FALSE); };
            let key_v = arg(0);
            let key = if key_v.is_sym() {
                PropKey::Sym(key_v.as_sym_unchecked())
            } else {
                PropKey::Str(value_to_string(key_v, heap, strings, wk))
            };
            let en = match heap.own_props(this_r).and_then(|p| prop_list_get(p, key)) {
                Some(d) => d.enumerable,
                None => {
                    let index = match key {
                        PropKey::Str(s) => strings.get(s).array_index(),
                        PropKey::Sym(_) => None,
                    };
                    index.map_or(false, |i| match heap.get(this_r) {
                        HeapObj::Array(a) => a.get_present(i).is_some(),
                        HeapObj::TypedArray(t) => i < t.effective_length(heap).unwrap_or(0),
                        HeapObj::Object(o) => o.primitive.and_then(|p| p.as_str()).map_or(false, |s| i < strings.len_of(s)),
                        _ => false,
                    })
                }
            };
            Ok(JsValue::from_bool(en))
        }
        // Overridden in JS, which reads @@toStringTag and calls `B_VM_BUILTIN_TAG` for the rest
        B_OBJECT_PROTO_TO_STRING => Ok(JsValue::from_str(wk.str_object_object)),
        _ => unreachable!(),
    }
}

pub(super) fn sort_module_ns_str_keys<T>(items: &mut Vec<(StrRef, T)>, strings: &StringPool) {
    items.sort_by(|(a, _), (b, _)| strings.get(*a).to_utf16().cmp(&strings.get(*b).to_utf16()));
}

/// Elements of an array that also have an entry in its properties, because they are read-only for example
fn described_indices(a: &JsArray, strings: &StringPool) -> std::collections::HashSet<usize> {
    let index = |k: &PropKey| match k {
        PropKey::Str(s) => strings.get(*s).array_index(),
        PropKey::Sym(_) => None,
    };
    a.props.iter().flat_map(|p| p.iter()).filter_map(|(k, _)| index(k)).collect()
}

pub(super) fn sort_ordinary_str_keys<T>(items: &mut Vec<(StrRef, T)>, strings: &StringPool) {
    let mut indices: Vec<(u32, (StrRef, T))> = Vec::new();
    let mut others: Vec<(StrRef, T)> = Vec::new();
    for item in items.drain(..) {
        let s = strings.get(item.0).to_rust_string();
        if let Some(idx) = parse_array_index_str(&s) {
            indices.push((idx, item));
        } else {
            others.push(item);
        }
    }
    indices.sort_by_key(|(idx, _)| *idx);
    items.extend(indices.into_iter().map(|(_, it)| it));
    items.extend(others);
}
