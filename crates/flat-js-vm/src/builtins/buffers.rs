//! `ArrayBuffer`, `SharedArrayBuffer` and `Atomics`

use super::*;

/// `ArrayBuffer` and `SharedArrayBuffer`
pub(super) fn call_array_buffer(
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
        // --- ArrayBuffer & TypedArrays ---
        B_ARRAY_BUFFER_CTOR | B_SAB_CTOR => {
            let f = if args.is_empty() || arg(0).is_undefined() {
                0.0
            } else {
                let n = to_number_checked(arg(0), heap, strings, wk, realm)?;
                if n.is_nan() { 0.0 } else { n.trunc() }
            };
            if !f.is_finite() || f < 0.0 || f > 64.0 * 1024.0 * 1024.0 {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid array buffer length"));
            }
            let len = f as usize;
            let mut max_byte_length: Option<usize> = None;
            if args.len() >= 2 {
                if let Some(or) = arg(1).as_obj() {
                    let k_mbl = PropKey::Str(strings.intern_str("maxByteLength"));
                    if let Some(mv) = lookup_data_prop_chain(heap, or, k_mbl) {
                        if !mv.is_undefined() {
                            let mn = to_number_checked(mv, heap, strings, wk, realm)?;
                            let mf = if mn.is_nan() { 0.0 } else { mn.trunc() };
                            if !mf.is_finite() || mf < 0.0 || mf > 64.0 * 1024.0 * 1024.0 || (mf as usize) < len {
                                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid maxByteLength"));
                            }
                            max_byte_length = Some(mf as usize);
                        }
                    }
                }
            }
            if !crate::limits::has_memory(len) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Array buffer allocation failed"));
            }
            let shared = id == B_SAB_CTOR;
            let proto = if shared { realm.sab_proto } else { realm.array_buffer_proto };
            Ok(JsValue::from_obj(heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer {
                data: Bytes::new(vec![0u8; len], shared),
                max_byte_length,
                shared,
                detached: false,
                immutable: false,
                proto: Some(proto),
            }))))
        }
        B_AB_RESIZABLE_GET | B_SAB_GROWABLE_GET | B_AB_MAX_BYTE_LENGTH_GET | B_SAB_MAX_BYTE_LENGTH_GET => {
            let want_shared = matches!(id, B_SAB_GROWABLE_GET | B_SAB_MAX_BYTE_LENGTH_GET);
            match this_val.as_obj().map(|r| heap.get(r)) {
                Some(HeapObj::ArrayBuffer(ab)) if ab.shared == want_shared => Ok(match id {
                    B_AB_RESIZABLE_GET | B_SAB_GROWABLE_GET => JsValue::from_bool(ab.max_byte_length.is_some()),
                    _ if ab.detached => JsValue::ZERO,
                    _ => JsValue::from_number(ab.max_byte_length.unwrap_or(ab.data.len()) as f64),
                }),
                _ => Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Buffer accessor called on incompatible receiver")),
            }
        }
        B_AB_RESIZE | B_SAB_GROW => {
            let is_sab_method = id == B_SAB_GROW;
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "ArrayBuffer.prototype.resize called on incompatible receiver"));
            };
            let (detached, max_opt) = match heap.get(r) {
                HeapObj::ArrayBuffer(ab) if (ab.shared) == is_sab_method => (ab.detached, ab.max_byte_length),
                _ => return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "ArrayBuffer.prototype.resize called on incompatible receiver")),
            };
            let Some(max_len) = max_opt else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "ArrayBuffer is not resizable"));
            };
            let n = if args.is_empty() || arg(0).is_undefined() {
                0.0
            } else {
                let x = to_number_checked(arg(0), heap, strings, wk, realm)?;
                if x.is_nan() { 0.0 } else { x.trunc() }
            };
            if detached {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot resize a detached ArrayBuffer"));
            }
            let is_shrunk_shared = matches!(heap.get(r), HeapObj::ArrayBuffer(ab) if ab.shared && n < ab.data.len() as f64);
            if !(0.0..=max_len as f64).contains(&n) || is_shrunk_shared {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid resize length"));
            }
            let new_len = n as usize;
            if !crate::limits::has_memory(new_len * 2) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Array buffer allocation failed"));
            }
            if let HeapObj::ArrayBuffer(ab) = heap.get_mut(r) {
                ab.data.resize(new_len, 0);
            }
            Ok(JsValue::UNDEFINED)
        }
        B_AB_DETACHED_GET | B_AB_IMMUTABLE_GET => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::ArrayBuffer(ab) = heap.get(r) {
                    if !ab.shared {
                        return Ok(JsValue::from_bool(if id == B_AB_DETACHED_GET { ab.detached } else { ab.immutable }));
                    }
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "ArrayBuffer accessor called on incompatible receiver"))
        }
        B_AB_TRANSFER | B_AB_TRANSFER_FIXED | B_AB_TRANSFER_IMMUTABLE => {
            let r = match this_val.as_obj() {
                Some(r) if matches!(heap.get(r), HeapObj::ArrayBuffer(ab) if !ab.shared) => r,
                _ => return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "ArrayBuffer.prototype.transfer called on incompatible receiver")),
            };
            let new_len = if arg(0).is_undefined() {
                None
            } else {
                let n = to_number_checked(arg(0), heap, strings, wk, realm)?;
                let n = if n.is_nan() { 0.0 } else { n.trunc() };
                if !(0.0..=9007199254740991.0).contains(&n) {
                    return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid array buffer length"));
                }
                Some(n)
            };
            let HeapObj::ArrayBuffer(ab) = heap.get(r) else { unreachable!() };
            if ab.detached {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot transfer a detached ArrayBuffer"));
            }
            if ab.immutable {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot transfer an immutable ArrayBuffer"));
            }
            let max_byte_length = if id == B_AB_TRANSFER { ab.max_byte_length } else { None };
            let new_len = new_len.unwrap_or(ab.data.len() as f64);
            if new_len > max_byte_length.map_or(64.0 * 1024.0 * 1024.0, |m| m as f64) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid array buffer length"));
            }
            let new_len = new_len as usize;
            if new_len > ab.data.len() && !crate::limits::has_memory(new_len) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Array buffer allocation failed"));
            }
            let HeapObj::ArrayBuffer(ab) = heap.get_mut(r) else { unreachable!() };
            ab.detached = true;
            let mut data = ab.data.take();
            data.reserve_exact(new_len.saturating_sub(data.len()));
            data.resize(new_len, 0);
            Ok(JsValue::from_obj(heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer {
                data: Bytes::Own(data),
                max_byte_length,
                shared: false,
                detached: false,
                immutable: id == B_AB_TRANSFER_IMMUTABLE,
                proto: Some(realm.array_buffer_proto),
            }))))
        }
        B_AB_IS_VIEW => {
            let ok = arg(0).as_obj().map_or(false, |r| {
                matches!(heap.get(r), HeapObj::TypedArray(_) | HeapObj::DataView(_))
            });
            Ok(JsValue::from_bool(ok))
        }
        B_AB_BYTE_LENGTH_GET | B_SAB_BYTE_LENGTH_GET => {
            let is_sab = id == B_SAB_BYTE_LENGTH_GET;
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::ArrayBuffer(ab) = heap.get(r) {
                    if (ab.shared) == is_sab {
                        return Ok(JsValue::from_i32(ab.data.len() as i32));
                    }
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "get byteLength called on incompatible receiver"))
        }
        B_AB_SLICE | B_SAB_SLICE => {
            let is_sab = id == B_SAB_SLICE;
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "slice called on incompatible receiver"));
            };
            let HeapObj::ArrayBuffer(ab) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "slice called on incompatible receiver"));
            };
            if (ab.shared) != is_sab {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "slice called on incompatible receiver"));
            }
            let len = ab.data.len() as i64;
            let s_raw = value_to_f64(arg(0), strings).trunc() as i64;
            let start = (if s_raw < 0 { (len + s_raw).max(0) } else { s_raw.min(len) }) as usize;
            let e_raw = if args.len() < 2 || arg(1).is_undefined() { len } else { value_to_f64(arg(1), strings).trunc() as i64 };
            let end = (if e_raw < 0 { (len + e_raw).max(0) } else { e_raw.min(len) }) as usize;
            if !crate::limits::has_memory(end.saturating_sub(start)) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Array buffer allocation failed"));
            }
            let HeapObj::ArrayBuffer(ab) = heap.get(r) else { unreachable!() };
            let data = if end > start { ab.data[start..end].to_vec() } else { Vec::new() };
            let default_proto = if is_sab { realm.sab_proto } else { realm.array_buffer_proto };
            let out_proto = lookup_data_prop_chain(heap, r, PropKey::Str(wk.constructor))
                .and_then(|c| c.as_obj())
                .and_then(|cr| {
                    let sp = lookup_data_prop_chain(heap, cr, PropKey::Sym(SYM_SPECIES))
                        .and_then(|s| s.as_obj())
                        .unwrap_or(cr);
                    lookup_data_prop_chain(heap, sp, PropKey::Str(wk.prototype)).and_then(|p| p.as_obj())
                })
                .unwrap_or(default_proto);
            Ok(JsValue::from_obj(heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer { data: Bytes::new(data, is_sab), max_byte_length: None, shared: is_sab, detached: false, immutable: false, proto: Some(out_proto) }))))
        }
        _ => unreachable!(),
    }
}

/// `Atomics`
pub(super) fn call_atomics(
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
        // AgentCanSuspend
        B_VM_ATOMICS_WAIT if args.is_empty() => Ok(JsValue::from_bool(heap.can_block)),
        // The value is not the expected one, or the VM would have stopped
        B_VM_ATOMICS_WAIT => Ok(JsValue::from_str(strings.intern_str(if is_wait_value(heap, args) { "timed-out" } else { "not-equal" }))),
        B_VM_ATOMICS_SWAP => {
            let Some(HeapObj::TypedArray(t)) = arg(0).as_obj().map(|r| heap.get(r)) else { return Ok(JsValue::TRUE) };
            let (kind, size, buffer) = (t.kind, t.kind.elem_size(), t.buffer);
            let at = t.byte_offset + arg(1).to_f64() as usize * size;
            let [old, expected, replacement] = [2, 3, 4].map(|i| elem_bytes(heap, kind, arg(i)));
            let HeapObj::ArrayBuffer(b) = heap.get_mut(buffer) else { return Ok(JsValue::TRUE) };
            let Some(element) = b.data.get_mut(at..at + size) else { return Ok(JsValue::TRUE) };
            if *element != old[..size] {
                return Ok(JsValue::FALSE);
            }
            if old == expected {
                element.copy_from_slice(&replacement[..size]);
            }
            Ok(JsValue::TRUE)
        }
        B_VM_ATOMICS_WAIT_ASYNC => {
            if !is_wait_value(heap, args) {
                return Ok(JsValue::FALSE);
            }
            heap.last_wait += 1;
            let id = heap.last_wait;
            heap.wait_resolvers.push((id, arg(4)));
            if let Some(HeapObj::ArrayBuffer(b)) = arg(0).as_obj().map(|r| heap.get(r)) {
                crate::agents::wait(&b.data, arg(1).to_f64() as usize, heap.agent, id, arg(2).to_f64());
            }
            Ok(JsValue::TRUE)
        }
        B_VM_ATOMICS_NOTIFY => {
            let Some(HeapObj::ArrayBuffer(b)) = arg(0).as_obj().map(|r| heap.get(r)) else { return Ok(JsValue::UNDEFINED) };
            let (count, own) = crate::agents::notify(&b.data, arg(1).to_f64() as usize, heap.agent, arg(2).to_f64());
            let mut result = vec![JsValue::from_number(count as f64)];
            for id in own {
                if let Some(at) = heap.wait_resolvers.iter().position(|r| r.0 == id) {
                    result.push(heap.wait_resolvers.remove(at).1);
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(result, Some(realm.array_proto))))))
        }
        B_ATOMICS_IS_LOCK_FREE => {
            let n = value_to_f64(arg(0), strings).trunc();
            Ok(JsValue::from_bool([1.0, 2.0, 4.0, 8.0].contains(&n)))
        }
        B_ATOMICS_PAUSE => {
            if !args.is_empty() && !arg(0).is_undefined() {
                let v = arg(0);
                let ok = if v.is_int32() {
                    true
                } else if v.is_f64() {
                    let f = v.as_f64_unchecked();
                    f.is_finite() && f.trunc() == f
                } else {
                    false
                };
                if !ok {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Atomics.pause argument must be an integral number or undefined"));
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_ATOMICS_WAIT | B_ATOMICS_NOTIFY => {
            let Some(tr) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Atomics requires an Int32Array or BigInt64Array"));
            };
            let HeapObj::TypedArray(t) = heap.get(tr) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Atomics requires an Int32Array or BigInt64Array"));
            };
            let (buf, kind, len) = (t.buffer, t.kind, t.length);
            if !matches!(kind, TypedArrayKind::Int32 | TypedArrayKind::BigInt64) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Atomics.wait/notify requires an Int32Array or BigInt64Array"));
            }
            if matches!(heap.get(buf), HeapObj::ArrayBuffer(ab) if ab.detached) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "TypedArray buffer is detached"));
            }
            let idx_raw = if args.len() < 2 || arg(1).is_undefined() {
                0.0
            } else {
                let n = to_number_checked(arg(1), heap, strings, wk, realm)?;
                if n.is_nan() { 0.0 } else { n.trunc() }
            };
            if !idx_raw.is_finite() || idx_raw < 0.0 || (idx_raw as usize) >= len {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Index out of bounds"));
            }
            if id == B_ATOMICS_NOTIFY {
                if args.len() >= 3 && !arg(2).is_undefined() {
                    let _ = to_number_checked(arg(2), heap, strings, wk, realm)?;
                }
                Ok(JsValue::ZERO)
            } else {
                if kind == TypedArrayKind::BigInt64 {
                    if !arg(2).is_bigint() {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert value to BigInt"));
                    }
                } else {
                    let _ = to_number_checked(arg(2), heap, strings, wk, realm)?;
                }
                if args.len() >= 4 && !arg(3).is_undefined() {
                    let _ = to_number_checked(arg(3), heap, strings, wk, realm)?;
                }
                Ok(JsValue::from_str(strings.intern_str("not-equal")))
            }
        }
        B_ATOMICS_LOAD | B_ATOMICS_STORE | B_ATOMICS_ADD | B_ATOMICS_SUB
        | B_ATOMICS_AND | B_ATOMICS_OR | B_ATOMICS_XOR | B_ATOMICS_EXCHANGE
        | B_ATOMICS_CMP_EXCHANGE => {
            let Some(tr) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Atomics requires an integer TypedArray"));
            };
            let HeapObj::TypedArray(t) = heap.get(tr) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Atomics requires an integer TypedArray"));
            };
            let (buf, kind, bo, len) = (t.buffer, t.kind, t.byte_offset, t.length);
            if matches!(kind, TypedArrayKind::Float16 | TypedArrayKind::Float32 | TypedArrayKind::Float64 | TypedArrayKind::Uint8Clamped) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Atomics requires an integer TypedArray"));
            }
            if let HeapObj::ArrayBuffer(ab) = heap.get(buf) {
                if ab.detached {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "TypedArray buffer is detached"));
                }
            }
            let idx_f = value_to_f64(arg(1), strings);
            if idx_f < 0.0 || idx_f as usize >= len {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Index out of bounds"));
            }
            let idx = idx_f as usize;
            let esize = kind.elem_size();
            let off = bo + idx * esize;
            let old_i32 = match heap.get(buf) {
                HeapObj::ArrayBuffer(ab) => match kind {
                    TypedArrayKind::Int8 => ab.data[off] as i8 as i32,
                    TypedArrayKind::Uint8 => ab.data[off] as i32,
                    TypedArrayKind::Int16 => i16::from_le_bytes(ab.data[off..off + 2].try_into().unwrap()) as i32,
                    TypedArrayKind::Uint16 => u16::from_le_bytes(ab.data[off..off + 2].try_into().unwrap()) as i32,
                    TypedArrayKind::Int32 => i32::from_le_bytes(ab.data[off..off + 4].try_into().unwrap()),
                    TypedArrayKind::Uint32 => u32::from_le_bytes(ab.data[off..off + 4].try_into().unwrap()) as i32,
                    _ => 0,
                },
                _ => 0,
            };
            if id == B_ATOMICS_LOAD {
                return Ok(JsValue::from_i32(old_i32));
            }
            let v = to_int32_f64(value_to_f64(arg(2), strings));
            let new_val = match id {
                B_ATOMICS_STORE | B_ATOMICS_EXCHANGE => v,
                B_ATOMICS_ADD => old_i32.wrapping_add(v),
                B_ATOMICS_SUB => old_i32.wrapping_sub(v),
                B_ATOMICS_AND => old_i32 & v,
                B_ATOMICS_OR => old_i32 | v,
                B_ATOMICS_XOR => old_i32 ^ v,
                B_ATOMICS_CMP_EXCHANGE => {
                    let rep = to_int32_f64(value_to_f64(arg(3), strings));
                    if old_i32 == v { rep } else { old_i32 }
                }
                _ => old_i32,
            };
            if let HeapObj::ArrayBuffer(ab) = heap.get_mut(buf) {
                write_ta_elem_f64(&mut ab.data, off, kind, new_val as f64);
            }
            Ok(JsValue::from_i32(if id == B_ATOMICS_STORE { v } else { old_i32 }))
        }
        _ => unreachable!(),
    }
}

/// A number or BigInt as an element of a typed array
pub(super) fn elem_bytes(heap: &Heap, kind: TypedArrayKind, value: JsValue) -> [u8; 8] {
    if let Some(HeapObj::BigInt(big)) = value.as_bigint().map(|r| heap.get(r)) {
        return big.to_i64_wrapping().to_le_bytes();
    }
    let mut bytes = [0; 8];
    write_ta_elem_f64(&mut bytes, 0, kind, value.to_f64());
    bytes
}

/// Whether the element that `atomicsWait` or `atomicsWaitAsync` got still has the value
pub fn is_wait_value(heap: &Heap, args: &[JsValue]) -> bool {
    let [buffer, at, _, value, ..] = *args else { return false };
    let Some(HeapObj::ArrayBuffer(b)) = buffer.as_obj().map(|r| heap.get(r)) else { return false };
    let (kind, size) = if value.is_bigint() { (TypedArrayKind::BigInt64, 8) } else { (TypedArrayKind::Int32, 4) };
    let at = at.to_f64() as usize;
    b.data.get(at..at + size) == Some(&elem_bytes(heap, kind, value)[..size])
}
