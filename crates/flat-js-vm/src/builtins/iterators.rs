//! Iterators

use super::*;

/// Iterators
pub(super) fn call_iterator(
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
        B_ITERATOR_CTOR => {
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(JsObject::new(Some(realm.iterator_proto))))))
        }
        B_ITERATOR_FROM => {
            let v = arg(0);
            if let Some(sr) = v.as_str() {
                return Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator {
                    kind: JsIterKind::String(sr),
                    index: 0,
                    done: false,
                    proto: Some(realm.iterator_proto),
                }))));
            }
            if let Some(r) = v.as_obj() {
                match heap.get(r) {
                    HeapObj::Iterator(_) | HeapObj::Generator(_) => return Ok(v),
                    HeapObj::Array(_) => return Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator {
                        kind: JsIterKind::Array(r),
                        index: 0,
                        done: false,
                        proto: Some(realm.iterator_proto),
                    })))),
                    HeapObj::Set(_) => return Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator {
                        kind: JsIterKind::Set(r),
                        index: 0,
                        done: false,
                        proto: Some(realm.iterator_proto),
                    })))),
                    HeapObj::Map(_) => return Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator {
                        kind: JsIterKind::Map(r),
                        index: 0,
                        done: false,
                        proto: Some(realm.iterator_proto),
                    })))),
                    _ => return Ok(v),
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Iterator.from requires an object or string"))
        }
        B_ITERATOR_TO_ARRAY => {
            let mut out = JsArray::new(Some(realm.array_proto));
            if let Some(r) = this_val.as_obj() {
                if matches!(heap.get(r), HeapObj::Iterator(_)) {
                    loop {
                        let (done, v) = advance_builtin_iterator(r, heap, strings, realm).unwrap_or((true, JsValue::UNDEFINED));
                        if done { break; }
                        out.elements.push(v);
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))))
        }
        B_ITER_SELF => Ok(this_val),
        B_ARRAY_VALUES | B_ARRAY_KEYS | B_ARRAY_ENTRIES => {
            let Some(ar) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Array iterator requires an object"));
            };
            let kind = match id {
                B_ARRAY_KEYS => JsIterKind::ArrayKeys(ar),
                B_ARRAY_ENTRIES => JsIterKind::ArrayEntries(ar),
                _ => JsIterKind::Array(ar),
            };
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator {
                kind,
                index: 0,
                done: false,
                proto: Some(realm.array_iterator_proto),
            }))))
        }
        B_STRING_ITER => {
            let sr = value_to_string(this_val, heap, strings, wk);
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator {
                kind: JsIterKind::String(sr),
                index: 0,
                done: false,
                proto: Some(realm.string_iterator_proto),
            }))))
        }
        B_MAP_ITER | B_MAP_KEYS | B_MAP_VALUES | B_SET_ITER | B_SET_ENTRIES => {
            let is_map = !matches!(id, B_SET_ITER | B_SET_ENTRIES);
            let r = match this_val.as_obj() {
                Some(r) if is_map && matches!(heap.get(r), HeapObj::Map(_)) => r,
                Some(r) if !is_map && matches!(heap.get(r), HeapObj::Set(_)) => r,
                _ => return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Collection iterator requires a Map or Set receiver")),
            };
            let kind = match id {
                B_MAP_KEYS => JsIterKind::MapKeys(r),
                B_MAP_VALUES => JsIterKind::MapValues(r),
                B_MAP_ITER => JsIterKind::Map(r),
                B_SET_ENTRIES => JsIterKind::SetEntries(r),
                _ => JsIterKind::Set(r),
            };
            let proto = Some(if is_map { realm.map_iterator_proto } else { realm.set_iterator_proto });
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator { kind, index: 0, done: false, proto }))))
        }
        B_ITER_NEXT => {
            let (done, val) = if let Some(ir) = this_val.as_obj() {
                advance_builtin_iterator(ir, heap, strings, realm).unwrap_or((true, JsValue::UNDEFINED))
            } else {
                (true, JsValue::UNDEFINED)
            };
            let mut entry = JsObject::new(Some(realm.object_proto));
            prop_list_define(&mut entry.props, PropKey::Str(wk.value), PropDesc::data(val));
            prop_list_define(&mut entry.props, PropKey::Str(wk.done), PropDesc::data(JsValue::from_bool(done)));
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(entry))))
        }
        _ => unreachable!(),
    }
}

pub fn advance_builtin_iterator(
    ir: GcRef,
    heap: &mut Heap,
    strings: &mut StringPool,
    realm: &Realm,
) -> Option<(bool, JsValue)> {
    let idx = match heap.get_mut(ir) {
        HeapObj::Iterator(it) => {
            if it.done {
                return Some((true, JsValue::UNDEFINED));
            }
            let cur = it.index;
            it.index += 1;
            cur
        }
        _ => return Some((true, JsValue::UNDEFINED)),
    };
    enum Action {
        Done,
        KeyAt(usize, StrRef),
        Str(StrRef),
        Array(GcRef),
        ArrayKeys(GcRef),
        ArrayEntries(GcRef),
        Collection(GcRef),
    }
    let action = match heap.get(ir) {
        HeapObj::Iterator(it) => match &it.kind {
            JsIterKind::Keys(target_opt, ks) => {
                let mut cur_i = idx;
                let mut found = None;
                while cur_i < ks.len() {
                    let k = ks[cur_i];
                    let still_enum = if let Some(mut tr) = *target_opt {
                        let pk = PropKey::Str(k);
                        let k_idx = strings.get(k).array_index();
                        let mut exists = false;
                        for _ in 0..64 {
                            match heap.get(tr) {
                                HeapObj::Array(arr) => {
                                    if let Some(ai) = k_idx {
                                        if arr.get_present(ai).is_some() {
                                            exists = true;
                                            break;
                                        }
                                    }
                                }
                                HeapObj::TypedArray(ta) => {
                                    if let Some(ai) = k_idx {
                                        if ai < ta.effective_length(heap).unwrap_or(0) {
                                            exists = true;
                                            break;
                                        }
                                    }
                                }
                                HeapObj::Object(o) => {
                                    if let (Some(ai), Some(pv)) = (k_idx, o.primitive) {
                                        if pv.is_str() && ai < strings.get(pv.as_str_unchecked()).len() {
                                            exists = true;
                                            break;
                                        }
                                    }
                                }
                                _ => {}
                            }
                            if let Some(d) = heap.own_props(tr).and_then(|ps| ps.iter().find(|(k, _)| *k == pk).map(|(_, d)| d)) {
                                exists = d.enumerable;
                                break;
                            }
                            match heap.proto_of(tr) {
                                Some(next) => tr = next,
                                None => break,
                            }
                        }
                        exists
                    } else {
                        true
                    };
                    if still_enum {
                        found = Some((cur_i, k));
                        break;
                    }
                    cur_i += 1;
                }
                match found {
                    Some((fi, k)) => Action::KeyAt(fi, k),
                    None => Action::Done,
                }
            }
            JsIterKind::String(sr) => Action::Str(*sr),
            JsIterKind::Array(ar) => Action::Array(*ar),
            JsIterKind::ArrayKeys(ar) => Action::ArrayKeys(*ar),
            JsIterKind::ArrayEntries(ar) => Action::ArrayEntries(*ar),
            JsIterKind::Set(r)
            | JsIterKind::SetEntries(r)
            | JsIterKind::Map(r)
            | JsIterKind::MapKeys(r)
            | JsIterKind::MapValues(r) => Action::Collection(*r),
            JsIterKind::Custom(_, _) => return None,
        },
        _ => Action::Done,
    };
    let res = match action {
        Action::Done => (true, JsValue::UNDEFINED),
        Action::KeyAt(fi, k) => {
            if let HeapObj::Iterator(it) = heap.get_mut(ir) {
                it.index = fi + 1;
            }
            return Some((false, JsValue::from_str(k)));
        }
        Action::Str(sr) => {
            if let Some(u) = strings.get(sr).code_unit_at(idx) {
                if (0xD800..=0xDBFF).contains(&u) {
                    if let Some(u2) = strings.get(sr).code_unit_at(idx + 1) {
                        if (0xDC00..=0xDFFF).contains(&u2) {
                            if let HeapObj::Iterator(it) = heap.get_mut(ir) {
                                it.index = idx + 2;
                            }
                            return Some((false, JsValue::from_str(strings.intern_utf16(&[u, u2]))));
                        }
                    }
                }
                (false, JsValue::from_str(strings.intern_utf16(&[u])))
            } else {
                (true, JsValue::UNDEFINED)
            }
        }
        Action::Array(ar) => match heap.get(ar) {
            HeapObj::Array(a) => {
                if idx < a.len() {
                    if let Some(v) = a.get_present(idx) {
                        (false, v)
                    } else {
                        // Sparse hole or accessor property in a.props / prototype: fall back to slow path
                        if let HeapObj::Iterator(it) = heap.get_mut(ir) {
                            it.index = idx;
                        }
                        return None;
                    }
                } else {
                    (true, JsValue::UNDEFINED)
                }
            }
            _ => {
                // Array-like object or Proxy: fall back to slow path
                if let HeapObj::Iterator(it) = heap.get_mut(ir) {
                    it.index = idx;
                }
                return None;
            }
        },
        Action::ArrayKeys(ar) => match heap.get(ar) {
            HeapObj::Array(a) if idx < a.len() => (false, JsValue::from_number(idx as f64)),
            HeapObj::Array(_) => (true, JsValue::UNDEFINED),
            _ => {
                if let HeapObj::Iterator(it) = heap.get_mut(ir) {
                    it.index = idx;
                }
                return None;
            }
        },
        Action::ArrayEntries(ar) => {
            enum EntryRes {
                Val(JsValue),
                Done,
                Slow,
            }
            let elem = match heap.get(ar) {
                HeapObj::Array(a) => {
                    if idx < a.len() {
                        a.get_present(idx).map_or(EntryRes::Slow, EntryRes::Val)
                    } else {
                        EntryRes::Done
                    }
                }
                _ => EntryRes::Slow,
            };
            match elem {
                EntryRes::Val(v) => {
                    let mut pair = JsArray::new(Some(realm.array_proto));
                    pair.elements.push(JsValue::from_number(idx as f64));
                    pair.elements.push(v);
                    (false, JsValue::from_obj(heap.alloc(HeapObj::Array(pair))))
                }
                EntryRes::Done => (true, JsValue::UNDEFINED),
                EntryRes::Slow => {
                    if let HeapObj::Iterator(it) = heap.get_mut(ir) {
                        it.index = idx;
                    }
                    return None;
                }
            }
        }
        Action::Collection(cr) => {
            // Skip entries deleted since the last step
            let found = match heap.get(cr) {
                HeapObj::Map(m) => (idx..m.entries.len()).find(|&i| !m.entries[i].0.is_empty()).map(|i| (i, m.entries[i])),
                HeapObj::Set(s) => (idx..s.entries.len()).find(|&i| !s.entries[i].is_empty()).map(|i| (i, (s.entries[i], s.entries[i]))),
                _ => None,
            };
            match found {
                None => {
                    heap.release_collection_iter(cr);
                    (true, JsValue::UNDEFINED)
                }
                Some((i, (k, v))) => {
                    let HeapObj::Iterator(it) = heap.get_mut(ir) else { unreachable!() };
                    it.index = i + 1;
                    match it.kind {
                        JsIterKind::Set(_) | JsIterKind::MapKeys(_) => (false, k),
                        JsIterKind::MapValues(_) => (false, v),
                        _ => {
                            let pair = JsArray::from_vec(vec![k, v], Some(realm.array_proto));
                            (false, JsValue::from_obj(heap.alloc(HeapObj::Array(pair))))
                        }
                    }
                }
            }
        }
    };
    if res.0 {
        if let HeapObj::Iterator(it) = heap.get_mut(ir) {
            it.done = true;
        }
    }
    Some(res)
}
