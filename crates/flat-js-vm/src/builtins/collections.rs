//! `Map`, `Set`, the weak collections and `DisposableStack`

use super::*;

fn weak_collection(v: JsValue, is_set: bool, heap: &mut Heap) -> Option<&mut JsWeakMap> {
    match heap.get_mut(v.as_obj()?) {
        HeapObj::WeakMap(w) if w.is_set == is_set => Some(w),
        _ => None,
    }
}

/// `WeakRef`, `WeakMap`, `WeakSet`, `FinalizationRegistry` and `DisposableStack`
pub(super) fn call_weak(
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
    match id {
        B_WEAKREF_CTOR => {
            let target = arg(0);
            if !can_be_held_weakly(target, symbols) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Invalid value used as weak ref target"));
            }
            heap.keep_for_job(target);
            let mut obj = JsObject::new_boxed(Some(realm.weakref_proto), target);
            obj.cls = CLS_WEAKREF;
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
        }
        B_WEAKREF_DEREF => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    if let (CLS_WEAKREF, Some(pv)) = (o.cls, o.primitive) {
                        heap.keep_for_job(pv);
                        return Ok(pv);
                    }
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "WeakRef.prototype.deref called on incompatible receiver"))
        }
        B_WEAKSET_CTOR => {
            Ok(JsValue::from_obj(heap.alloc(HeapObj::WeakMap(Box::new(JsWeakMap { is_set: true, ..JsWeakMap::new(Some(realm.weakset_proto)) })))))
        }
        B_WEAKSET_ADD => {
            let Some(w) = weak_collection(this_val, true, heap) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakSet.prototype.add called on incompatible receiver"));
            };
            if let Some((table, id)) = w.place_mut(arg(0)).filter(|_| can_be_held_weakly(arg(0), symbols)) {
                table.set(id, JsValue::TRUE);
                return Ok(this_val);
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Invalid value used in weak set"))
        }
        B_WEAKSET_HAS => {
            let Some(w) = weak_collection(this_val, true, heap) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakSet.prototype.has called on incompatible receiver"));
            };
            Ok(JsValue::from_bool(w.place(arg(0)).is_some_and(|(table, id)| table.get(id).is_some())))
        }
        B_WEAKSET_DELETE => {
            let Some(w) = weak_collection(this_val, true, heap) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakSet.prototype.delete called on incompatible receiver"));
            };
            Ok(JsValue::from_bool(w.place_mut(arg(0)).is_some_and(|(table, id)| table.delete(id))))
        }
        // --- WeakMap ---
        B_WEAKMAP_CTOR => Ok(JsValue::from_obj(heap.alloc(HeapObj::WeakMap(Box::new(JsWeakMap::new(Some(realm.weakmap_proto))))))),
        B_WEAKMAP_GET => {
            let Some(w) = weak_collection(this_val, false, heap) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakMap.prototype.get called on incompatible receiver"));
            };
            Ok(w.place(arg(0)).and_then(|(table, id)| table.get(id)).unwrap_or(JsValue::UNDEFINED))
        }
        B_WEAKMAP_SET => {
            let Some(w) = weak_collection(this_val, false, heap) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakMap.prototype.set called on incompatible receiver"));
            };
            if let Some((table, id)) = w.place_mut(arg(0)).filter(|_| can_be_held_weakly(arg(0), symbols)) {
                table.set(id, arg(1));
                return Ok(this_val);
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Invalid value used as weak map key"))
        }
        B_WEAKMAP_HAS => {
            let Some(w) = weak_collection(this_val, false, heap) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakMap.prototype.has called on incompatible receiver"));
            };
            Ok(JsValue::from_bool(w.place(arg(0)).is_some_and(|(table, id)| table.get(id).is_some())))
        }
        B_WEAKMAP_DELETE => {
            let Some(w) = weak_collection(this_val, false, heap) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakMap.prototype.delete called on incompatible receiver"));
            };
            Ok(JsValue::from_bool(w.place_mut(arg(0)).is_some_and(|(table, id)| table.delete(id))))
        }
        B_DISP_STACK_CTOR => {
            let obj = JsObject::new_boxed(Some(realm.object_proto), JsValue::FALSE);
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
        }
        B_DISP_STACK_DISPOSED_GET => {
            let d = this_val
                .as_obj()
                .and_then(|r| match heap.get(r) {
                    HeapObj::Object(o) => o.primitive,
                    _ => None,
                })
                .unwrap_or(JsValue::FALSE);
            Ok(d)
        }
        B_DISP_STACK_USE => Ok(arg(0)),
        B_DISP_STACK_DISPOSE => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Object(o) = heap.get_mut(r) {
                    o.primitive = Some(JsValue::TRUE);
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_DISP_STACK_MOVE => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Object(o) = heap.get_mut(r) {
                    o.primitive = Some(JsValue::TRUE);
                }
            }
            let obj = JsObject::new_boxed(Some(realm.object_proto), JsValue::FALSE);
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
        }
        B_FIN_REG_CTOR => {
            let mut callee = arg(0).as_obj();
            while let Some(HeapObj::Proxy(p)) = callee.map(|r| heap.get(r)) {
                callee = Some(p.target);
            }
            let callable = matches!(
                callee.map(|r| heap.get(r)),
                Some(HeapObj::Fn(_) | HeapObj::NativeFn(_) | HeapObj::BoundFn(_) | HeapObj::PromiseResolver(_) | HeapObj::AutoAccessorFn(_))
            );
            if !callable {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "FinalizationRegistry: cleanup must be callable"));
            }
            let state = heap.alloc(HeapObj::Registry(Box::new(Registry::new(arg(0)))));
            let mut obj = JsObject::new_boxed(Some(realm.fin_reg_proto), JsValue::from_obj(state));
            obj.cls = CLS_FIN_REG;
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
        }
        B_FIN_REG_REGISTER | B_FIN_REG_UNREGISTER => {
            let state = this_val.as_obj().and_then(|r| match heap.get(r) {
                HeapObj::Object(o) if o.cls == CLS_FIN_REG => o.primitive.and_then(|v| v.as_obj()),
                _ => None,
            });
            let fail = |heap: &mut Heap, strings: &mut StringPool, message: &str| Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", message));
            let Some(state) = state else { return fail(heap, strings, "Receiver is not a FinalizationRegistry") };
            if id == B_FIN_REG_UNREGISTER {
                let token = arg(0);
                if !can_be_held_weakly(token, symbols) {
                    return fail(heap, strings, "Invalid unregister token");
                }
                let HeapObj::Registry(registry) = heap.get_mut(state) else { return Ok(JsValue::FALSE) };
                return Ok(JsValue::from_bool(registry.unregister(token)));
            }
            let (target, held, token) = (arg(0), arg(1), arg(2));
            if !can_be_held_weakly(target, symbols) {
                return fail(heap, strings, "Invalid target for FinalizationRegistry.prototype.register");
            }
            if target.0 == held.0 {
                return fail(heap, strings, "target and holdings must not be same");
            }
            if !token.is_undefined() && !can_be_held_weakly(token, symbols) {
                return fail(heap, strings, "Invalid unregister token");
            }
            if let HeapObj::Registry(registry) = heap.get_mut(state) {
                registry.register(target, held, token);
            }
            Ok(JsValue::UNDEFINED)
        }
        _ => unreachable!(),
    }
}

/// `Map` and `Set`
pub(super) fn call_collection(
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
        // --- Map ---
        B_MAP_CTOR => {
            let mut map = JsMap::new(Some(realm.map_proto));
            if args.len() >= 1 && !arg(0).is_nullish() {
                if let Some(ir) = arg(0).as_obj() {
                    let k0 = PropKey::Str(strings.intern_str("0"));
                    let k1 = PropKey::Str(strings.intern_str("1"));
                    let invalid_entry = |heap: &mut Heap, strings: &mut StringPool| {
                        make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Iterator value is not an entry object")
                    };
                    let mut insert = |er: GcRef, heap: &Heap| {
                        let (k, v) = match heap.get(er) {
                            HeapObj::Array(pa) => (pa.get(0), pa.get(1)),
                            _ => (
                                lookup_data_prop_chain(heap, er, k0).unwrap_or(JsValue::UNDEFINED),
                                lookup_data_prop_chain(heap, er, k1).unwrap_or(JsValue::UNDEFINED),
                            ),
                        };
                        map.set(canonical_key(k), v, heap);
                    };
                    match heap.get(ir) {
                        HeapObj::Array(a) => {
                            crate::limits::copied(a.elements.len());
                            for &el in &a.elements {
                                let Some(er) = el.as_obj() else { return Err(invalid_entry(heap, strings)) };
                                insert(er, heap);
                            }
                        }
                        HeapObj::Map(m) => {
                            crate::limits::copied(m.len());
                            for (pair, hash) in m.entries.hashed() {
                                map.entries.push(pair, hash);
                            }
                        }
                        HeapObj::Iterator(_) => {
                            let mut count = 0;
                            while let Some((false, el)) = advance_builtin_iterator(ir, heap, strings, realm) {
                                let Some(er) = el.as_obj() else { return Err(invalid_entry(heap, strings)) };
                                insert(er, heap);
                                count += 1;
                            }
                            crate::limits::copied(count);
                        }
                        _ => {}
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Map(map))))
        }
        B_MAP_GET => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.get called on incompatible receiver"));
            };
            let HeapObj::Map(m) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.get called on incompatible receiver"));
            };
            let k = arg(0);
            Ok(m.position(k, heap).map_or(JsValue::UNDEFINED, |i| m.entries.at(i).1))
        }
        B_MAP_SET => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.set called on incompatible receiver"));
            };
            let HeapObj::Map(m) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.set called on incompatible receiver"));
            };
            let k = canonical_key(arg(0));
            let v = arg(1);
            let hash = heap.hash_value(k);
            let pos = m.entries.find(hash, |entry| same_value_zero_heap(entry, k, heap));
            if let HeapObj::Map(m) = heap.get_mut(r) {
                match pos {
                    Some(i) => m.entries.replace(i, (k, v)),
                    None => m.entries.push((k, v), hash),
                }
            }
            Ok(this_val)
        }
        B_MAP_HAS => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.has called on incompatible receiver"));
            };
            let HeapObj::Map(m) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.has called on incompatible receiver"));
            };
            let k = arg(0);
            Ok(JsValue::from_bool(m.position(k, heap).is_some()))
        }
        B_MAP_DELETE => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.delete called on incompatible receiver"));
            };
            if !matches!(heap.get(r), HeapObj::Map(_)) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.delete called on incompatible receiver"));
            }
            let k = arg(0);
            let pos = if let HeapObj::Map(m) = heap.get(r) { m.position(k, heap) } else { None };
            if pos.is_some() {
                heap.delete_collection_entry(r, pos);
            }
            Ok(JsValue::from_bool(pos.is_some()))
        }
        B_MAP_CLEAR => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.clear called on incompatible receiver"));
            };
            let HeapObj::Map(_) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.clear called on incompatible receiver"));
            };
            heap.delete_collection_entry(r, None);
            Ok(JsValue::UNDEFINED)
        }
        // --- Set ---
        B_SET_CTOR => {
            let mut set = JsSet::new(Some(realm.set_proto));
            if args.len() >= 1 && !arg(0).is_nullish() {
                if let Some(sr) = arg(0).as_str() {
                    let s = strings.get(sr).to_rust_string();
                    for ch in s.chars() {
                        let mut buf = [0u8; 4];
                        let cs = ch.encode_utf8(&mut buf);
                        let v = JsValue::from_str(strings.intern_str(cs));
                        set.add(v, heap);
                    }
                } else if let Some(ir) = arg(0).as_obj() {
                    match heap.get(ir) {
                        HeapObj::Array(a) => {
                            crate::limits::copied(a.elements.len());
                            for &v in &a.elements {
                                set.add(canonical_key(v), heap);
                            }
                        }
                        HeapObj::Set(s) => {
                            crate::limits::copied(s.len());
                            for (value, hash) in s.entries.hashed() {
                                set.entries.push(value, hash);
                            }
                        }
                        HeapObj::Iterator(_) => {
                            let mut count = 0;
                            while let Some((false, v)) = advance_builtin_iterator(ir, heap, strings, realm) {
                                set.add(canonical_key(v), heap);
                                count += 1;
                            }
                            crate::limits::copied(count);
                        }
                        _ => {}
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Set(set))))
        }
        B_SET_ADD => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.add called on incompatible receiver"));
            };
            let HeapObj::Set(s) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.add called on incompatible receiver"));
            };
            let v = canonical_key(arg(0));
            let hash = heap.hash_value(v);
            let exists = s.entries.find(hash, |entry| same_value_zero_heap(entry, v, heap)).is_some();
            if !exists {
                if let HeapObj::Set(s) = heap.get_mut(r) { s.entries.push(v, hash); }
            }
            Ok(this_val)
        }
        B_SET_HAS => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.has called on incompatible receiver"));
            };
            let HeapObj::Set(s) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.has called on incompatible receiver"));
            };
            let v = arg(0);
            Ok(JsValue::from_bool(s.position(v, heap).is_some()))
        }
        B_SET_DELETE => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.delete called on incompatible receiver"));
            };
            if !matches!(heap.get(r), HeapObj::Set(_)) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.delete called on incompatible receiver"));
            }
            let v = arg(0);
            let pos = if let HeapObj::Set(s) = heap.get(r) { s.position(v, heap) } else { None };
            if pos.is_some() {
                heap.delete_collection_entry(r, pos);
            }
            Ok(JsValue::from_bool(pos.is_some()))
        }
        B_SET_UNION | B_SET_INTERSECTION | B_SET_DIFFERENCE | B_SET_SYM_DIFF
        | B_SET_IS_SUBSET | B_SET_IS_SUPERSET | B_SET_IS_DISJOINT => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype called on incompatible receiver"));
            };
            let HeapObj::Set(lhs) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype called on incompatible receiver"));
            };
            let Some(or) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Set method argument must be an object"));
            };
            let HeapObj::Set(rhs) = heap.get(or) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Set method argument must be a Set-like object"));
            };
            let mut result = JsSet::new(Some(realm.set_proto));
            Ok(match set_operation(id, lhs, rhs, heap, &mut result) {
                Some(v) => v,
                None => JsValue::from_obj(heap.alloc(HeapObj::Set(result))),
            })
        }
        B_SET_CLEAR => {
            let Some(r) = this_val.as_obj().filter(|&r| matches!(heap.get(r), HeapObj::Set(_))) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.clear called on incompatible receiver"));
            };
            heap.delete_collection_entry(r, None);
            Ok(JsValue::UNDEFINED)
        }
        B_MAP_SIZE_GET => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Map(m) = heap.get(r) {
                    return Ok(JsValue::from_i32(m.len() as i32));
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method get Map.prototype.size called on incompatible receiver"))
        }
        B_SET_SIZE_GET => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Set(s) = heap.get(r) {
                    return Ok(JsValue::from_i32(s.len() as i32));
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method get Set.prototype.size called on incompatible receiver"))
        }
        _ => unreachable!(),
    }
}

/// Both inputs already have SameValueZero indexes. Read them in insertion order and
/// append to the result only once per key. A predicate returns its answer directly.
fn set_operation(id: u16, lhs: &JsSet, rhs: &JsSet, heap: &Heap, result: &mut JsSet) -> Option<JsValue> {
    use crate::limits;
    let len = lhs.len() + rhs.len();
    if !limits::spend(len as u64 * 8) {
        return Some(JsValue::UNDEFINED);
    }
    let (smaller, larger) = if lhs.len() <= rhs.len() { (lhs, rhs) } else { (rhs, lhs) };
    let contains = |set: &JsSet, (value, hash)| {
        set.entries.find(hash, |k| same_value_zero_heap(k, value, heap)).is_some()
    };
    match id {
        B_SET_IS_SUBSET => return Some(JsValue::from_bool(lhs.len() <= rhs.len() && lhs.entries.hashed().all(|e| contains(rhs, e)))),
        B_SET_IS_SUPERSET => return Some(JsValue::from_bool(lhs.len() >= rhs.len() && rhs.entries.hashed().all(|e| contains(lhs, e)))),
        B_SET_IS_DISJOINT => return Some(JsValue::from_bool(!smaller.entries.hashed().any(|e| contains(larger, e)))),
        _ => {}
    }
    if !limits::fits(len.saturating_mul(4 * size_of::<JsValue>())) {
        limits::exceed(limits::Exceeded::Memory);
        return Some(JsValue::UNDEFINED);
    }
    let mut add = |(value, hash)| result.entries.push(value, hash);
    match id {
        B_SET_UNION => {
            lhs.entries.hashed().for_each(&mut add);
            rhs.entries.hashed().filter(|&e| !contains(lhs, e)).for_each(add);
        }
        B_SET_INTERSECTION => smaller.entries.hashed().filter(|&e| contains(larger, e)).for_each(add),
        B_SET_DIFFERENCE | B_SET_SYM_DIFF => {
            lhs.entries.hashed().filter(|&e| !contains(rhs, e)).for_each(&mut add);
            if id == B_SET_SYM_DIFF {
                rhs.entries.hashed().filter(|&e| !contains(lhs, e)).for_each(add);
            }
        }
        _ => unreachable!(),
    }
    None
}
