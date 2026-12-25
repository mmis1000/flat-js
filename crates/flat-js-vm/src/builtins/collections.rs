//! `Map`, `Set`, the weak collections and `DisposableStack`

use super::*;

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
            Ok(JsValue::from_obj(heap.alloc(HeapObj::WeakMap(JsWeakMap::new(Some(realm.weakset_proto))))))
        }
        B_WEAKSET_ADD => {
            let Some(HeapObj::WeakMap(w)) = this_val.as_obj().map(|r| heap.get_mut(r)) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakSet.prototype.add called on incompatible receiver"));
            };
            if let Some((table, id)) = w.place_mut(arg(0)).filter(|_| can_be_held_weakly(arg(0), symbols)) {
                table.set(id, JsValue::TRUE);
                return Ok(this_val);
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Invalid value used in weak set"))
        }
        B_WEAKSET_HAS => {
            let Some(HeapObj::WeakMap(w)) = this_val.as_obj().map(|r| heap.get_mut(r)) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakSet.prototype.has called on incompatible receiver"));
            };
            Ok(JsValue::from_bool(w.place(arg(0)).is_some_and(|(table, id)| table.get(id).is_some())))
        }
        B_WEAKSET_DELETE => {
            let Some(HeapObj::WeakMap(w)) = this_val.as_obj().map(|r| heap.get_mut(r)) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakSet.prototype.delete called on incompatible receiver"));
            };
            Ok(JsValue::from_bool(w.place_mut(arg(0)).is_some_and(|(table, id)| table.delete(id))))
        }
        // --- WeakMap ---
        B_WEAKMAP_CTOR => Ok(JsValue::from_obj(heap.alloc(HeapObj::WeakMap(JsWeakMap::new(Some(realm.weakmap_proto)))))),
        B_WEAKMAP_GET => {
            let Some(HeapObj::WeakMap(w)) = this_val.as_obj().map(|r| heap.get_mut(r)) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakMap.prototype.get called on incompatible receiver"));
            };
            Ok(w.place(arg(0)).and_then(|(table, id)| table.get(id)).unwrap_or(JsValue::UNDEFINED))
        }
        B_WEAKMAP_SET => {
            let Some(HeapObj::WeakMap(w)) = this_val.as_obj().map(|r| heap.get_mut(r)) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakMap.prototype.set called on incompatible receiver"));
            };
            if let Some((table, id)) = w.place_mut(arg(0)).filter(|_| can_be_held_weakly(arg(0), symbols)) {
                table.set(id, arg(1));
                return Ok(this_val);
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Invalid value used as weak map key"))
        }
        B_WEAKMAP_HAS => {
            let Some(HeapObj::WeakMap(w)) = this_val.as_obj().map(|r| heap.get_mut(r)) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakMap.prototype.has called on incompatible receiver"));
            };
            Ok(JsValue::from_bool(w.place(arg(0)).is_some_and(|(table, id)| table.get(id).is_some())))
        }
        B_WEAKMAP_DELETE => {
            let Some(HeapObj::WeakMap(w)) = this_val.as_obj().map(|r| heap.get_mut(r)) else {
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
            let mut entries = Vec::new();
            if args.len() >= 1 && !arg(0).is_nullish() {
                if let Some(ir) = arg(0).as_obj() {
                    let k0 = PropKey::Str(strings.intern_str("0"));
                    let k1 = PropKey::Str(strings.intern_str("1"));
                    let pairs: Vec<(JsValue, JsValue)> = match heap.get(ir) {
                        HeapObj::Array(a) => {
                            let elems = a.elements.clone();
                            let mut out = Vec::with_capacity(elems.len());
                            for el in elems {
                                let Some(er) = el.as_obj() else {
                                    return Err(make_error_obj(
                                        heap, strings, wk, realm.type_error_proto,
                                        "TypeError", "Iterator value is not an entry object",
                                    ));
                                };
                                let pair = match heap.get(er) {
                                    HeapObj::Array(pa) => (pa.get(0), pa.get(1)),
                                    _ => {
                                        let v0 = lookup_data_prop_chain(heap, er, k0).unwrap_or(JsValue::UNDEFINED);
                                        let v1 = lookup_data_prop_chain(heap, er, k1).unwrap_or(JsValue::UNDEFINED);
                                        (v0, v1)
                                    }
                                };
                                out.push(pair);
                            }
                            out
                        }
                        HeapObj::Map(m) => m.live().collect(),
                        HeapObj::Iterator(_) => {
                            let mut out = Vec::new();
                            let k0 = PropKey::Str(strings.intern_str("0"));
                            let k1 = PropKey::Str(strings.intern_str("1"));
                            while let Some((done, el)) = advance_builtin_iterator(ir, heap, strings, realm) {
                                if done { break; }
                                let Some(er) = el.as_obj() else {
                                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Iterator value is not an entry object"));
                                };
                                let pair = match heap.get(er) {
                                    HeapObj::Array(pa) => (pa.get(0), pa.get(1)),
                                    _ => {
                                        let v0 = lookup_data_prop_chain(heap, er, k0).unwrap_or(JsValue::UNDEFINED);
                                        let v1 = lookup_data_prop_chain(heap, er, k1).unwrap_or(JsValue::UNDEFINED);
                                        (v0, v1)
                                    }
                                };
                                out.push(pair);
                            }
                            out
                        }
                        _ => Vec::new(),
                    };
                    for (k, v) in pairs {
                        let k = canonical_key(k);
                        if let Some(e) = crate::limits::scanned_mut(&mut *entries).iter_mut().find(|(ek, _)| same_value_zero_heap(*ek, k, heap)) {
                            e.1 = v;
                        } else {
                            entries.push((k, v));
                        }
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Map(JsMap { entries, ..JsMap::new(Some(realm.map_proto)) }))))
        }
        B_MAP_GET => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.get called on incompatible receiver"));
            };
            let HeapObj::Map(m) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.get called on incompatible receiver"));
            };
            let k = arg(0);
            for &(ek, ev) in &m.entries {
                if same_value_zero_heap(ek, k, heap) { return Ok(ev); }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_MAP_SET => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.set called on incompatible receiver"));
            };
            if !matches!(heap.get(r), HeapObj::Map(_)) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.set called on incompatible receiver"));
            }
            let k = canonical_key(arg(0));
            let v = arg(1);
            let pos = if let HeapObj::Map(m) = heap.get(r) {
                crate::limits::scanned(&m.entries).iter().position(|&(ek, _)| same_value_zero_heap(ek, k, heap))
            } else { None };
            if let HeapObj::Map(m) = heap.get_mut(r) {
                if let Some(idx) = pos {
                    m.entries[idx].1 = v;
                } else {
                    m.entries.push((k, v));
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
            Ok(JsValue::from_bool(crate::limits::scanned(&m.entries).iter().any(|&(ek, _)| same_value_zero_heap(ek, k, heap))))
        }
        B_MAP_DELETE => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.delete called on incompatible receiver"));
            };
            if !matches!(heap.get(r), HeapObj::Map(_)) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.delete called on incompatible receiver"));
            }
            let k = arg(0);
            let pos = if let HeapObj::Map(m) = heap.get(r) {
                crate::limits::scanned(&m.entries).iter().position(|&(ek, _)| same_value_zero_heap(ek, k, heap))
            } else { None };
            if let Some(idx) = pos {
                heap.delete_collection_entry(r, idx);
                return Ok(JsValue::TRUE);
            }
            Ok(JsValue::FALSE)
        }
        B_MAP_CLEAR => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.clear called on incompatible receiver"));
            };
            let HeapObj::Map(m) = heap.get_mut(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.clear called on incompatible receiver"));
            };
            m.clear();
            Ok(JsValue::UNDEFINED)
        }
        // --- Set ---
        B_SET_CTOR => {
            let mut entries = Vec::new();
            if args.len() >= 1 && !arg(0).is_nullish() {
                if let Some(sr) = arg(0).as_str() {
                    let s = strings.get(sr).to_rust_string();
                    for ch in s.chars() {
                        let mut buf = [0u8; 4];
                        let cs = ch.encode_utf8(&mut buf);
                        let v = JsValue::from_str(strings.intern_str(cs));
                        if !crate::limits::scanned(&entries).iter().any(|&ev| same_value_zero_heap(ev, v, heap)) {
                            entries.push(v);
                        }
                    }
                } else if let Some(ir) = arg(0).as_obj() {
                    let vals: Vec<JsValue> = match heap.get(ir) {
                        HeapObj::Array(a) => a.elements.clone(),
                        HeapObj::Set(s) => s.live().collect(),
                        HeapObj::Iterator(_) => {
                            let mut out = Vec::new();
                            while let Some((done, v)) = advance_builtin_iterator(ir, heap, strings, realm) {
                                if done { break; }
                                out.push(v);
                            }
                            out
                        }
                        _ => Vec::new(),
                    };
                    for v in vals {
                        let v = canonical_key(v);
                        if !crate::limits::scanned(&entries).iter().any(|&ev| same_value_zero_heap(ev, v, heap)) {
                            entries.push(v);
                        }
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Set(JsSet { entries, ..JsSet::new(Some(realm.set_proto)) }))))
        }
        B_SET_ADD => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.add called on incompatible receiver"));
            };
            if !matches!(heap.get(r), HeapObj::Set(_)) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.add called on incompatible receiver"));
            }
            let v = canonical_key(arg(0));
            let exists = if let HeapObj::Set(s) = heap.get(r) {
                crate::limits::scanned(&s.entries).iter().any(|&ev| same_value_zero_heap(ev, v, heap))
            } else { false };
            if !exists {
                if let HeapObj::Set(s) = heap.get_mut(r) { s.entries.push(v); }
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
            Ok(JsValue::from_bool(crate::limits::scanned(&s.entries).iter().any(|&ev| same_value_zero_heap(ev, v, heap))))
        }
        B_SET_DELETE => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.delete called on incompatible receiver"));
            };
            if !matches!(heap.get(r), HeapObj::Set(_)) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.delete called on incompatible receiver"));
            }
            let v = arg(0);
            let pos = if let HeapObj::Set(s) = heap.get(r) {
                crate::limits::scanned(&s.entries).iter().position(|&ev| same_value_zero_heap(ev, v, heap))
            } else { None };
            if let Some(idx) = pos {
                heap.delete_collection_entry(r, idx);
                return Ok(JsValue::TRUE);
            }
            Ok(JsValue::FALSE)
        }
        B_SET_UNION | B_SET_INTERSECTION | B_SET_DIFFERENCE | B_SET_SYM_DIFF
        | B_SET_IS_SUBSET | B_SET_IS_SUPERSET | B_SET_IS_DISJOINT => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype called on incompatible receiver"));
            };
            let lhs: Vec<JsValue> = match heap.get(r) {
                HeapObj::Set(s) => s.live().collect(),
                _ => return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype called on incompatible receiver")),
            };
            let Some(or) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Set method argument must be an object"));
            };
            let rhs: Vec<JsValue> = match heap.get(or) {
                HeapObj::Set(s) => s.live().collect(),
                _ => return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Set method argument must be a Set-like object")),
            };
            Ok(set_operation(id, lhs, rhs, heap, realm))
        }
        B_SET_CLEAR => {
            let Some(HeapObj::Set(s)) = this_val.as_obj().map(|r| heap.get_mut(r)) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.clear called on incompatible receiver"));
            };
            s.clear();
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

/// The values of a set, to look them up quickly. Objects and strings are the same if their references are.
struct Lookup {
    simple: std::collections::HashSet<u64>,
    bigints: Vec<JsValue>,
}

impl Lookup {
    fn new(values: &[JsValue]) -> Self {
        Lookup {
            simple: values.iter().filter(|v| !v.is_bigint()).map(|&v| Self::key(v)).collect(),
            bigints: values.iter().copied().filter(|v| v.is_bigint()).collect(),
        }
    }

    fn key(v: JsValue) -> u64 {
        // -0 becomes +0, and an integer has the same key as a double
        if v.is_number() { JsValue::from_f64(v.to_f64() + 0.0).0 } else { v.0 }
    }

    fn has(&self, v: JsValue, heap: &Heap) -> bool {
        if v.is_bigint() {
            crate::limits::scanned(&self.bigints).iter().any(|&b| same_value_zero_heap(b, v, heap))
        } else {
            self.simple.contains(&Self::key(v))
        }
    }
}

/// `union`, `isSubsetOf` and so on, for the values of two sets
fn set_operation(id: u16, lhs: Vec<JsValue>, rhs: Vec<JsValue>, heap: &mut Heap, realm: &Realm) -> JsValue {
    use crate::limits;
    let len = lhs.len() + rhs.len();
    if !limits::spend(len as u64 * 8) {
        return JsValue::UNDEFINED;
    }
    if !limits::fits(len * 4 * size_of::<JsValue>()) {
        limits::exceed(limits::Exceeded::Memory);
        return JsValue::UNDEFINED;
    }
    let (left, right) = (Lookup::new(&lhs), Lookup::new(&rhs));
    let heap_ref: &Heap = heap;
    let in_left = |v: &JsValue| left.has(*v, heap_ref);
    let in_right = |v: &JsValue| right.has(*v, heap_ref);
    let entries: Vec<JsValue> = match id {
        B_SET_UNION => {
            let new: Vec<JsValue> = rhs.iter().copied().filter(|v| !in_left(v)).collect();
            lhs.iter().copied().chain(new).collect()
        }
        // In the order of the smaller set
        B_SET_INTERSECTION if lhs.len() <= rhs.len() => lhs.iter().copied().filter(in_right).collect(),
        B_SET_INTERSECTION => rhs.iter().copied().filter(in_left).collect(),
        B_SET_DIFFERENCE => lhs.iter().copied().filter(|v| !in_right(v)).collect(),
        B_SET_SYM_DIFF => {
            let new: Vec<JsValue> = rhs.iter().copied().filter(|v| !in_left(v)).collect();
            lhs.iter().copied().filter(|v| !in_right(v)).chain(new).collect()
        }
        B_SET_IS_SUBSET => return JsValue::from_bool(lhs.iter().all(in_right)),
        B_SET_IS_SUPERSET => return JsValue::from_bool(rhs.iter().all(in_left)),
        _ => return JsValue::from_bool(!lhs.iter().any(in_right)),
    };
    JsValue::from_obj(heap.alloc(HeapObj::Set(JsSet { entries, ..JsSet::new(Some(realm.set_proto)) })))
}
