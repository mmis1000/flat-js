//! Typed arrays and `DataView`

use super::*;

// Fields of `__vm__.taInfo`, as in `stdlib/core.js`; TA_HOLDS_BIGINT is any other number
const TA_LENGTH: i32 = 0;
const TA_BYTE_OFFSET: i32 = 1;
const TA_TRACKS_LENGTH: i32 = 2;
const TA_IMMUTABLE: i32 = 4;

/// `DataView`
pub(super) fn call_data_view(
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
        B_DV_CTOR => {
            let Some(br) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "First argument to DataView constructor must be an ArrayBuffer"));
            };
            let HeapObj::ArrayBuffer(ab) = heap.get(br) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "First argument to DataView constructor must be an ArrayBuffer"));
            };
            if ab.detached {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot construct DataView on detached ArrayBuffer"));
            }
            let ab_len = ab.data.len();
            let is_resizable = ab.max_byte_length.is_some();
            let byte_offset = if args.len() >= 2 && !arg(1).is_undefined() {
                let f = value_to_f64(arg(1), strings);
                if f < 0.0 || f as usize > ab_len {
                    return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Start offset is outside the bounds of the buffer"));
                }
                f as usize
            } else { 0 };
            let (byte_length, length_tracking) = if args.len() >= 3 && !arg(2).is_undefined() {
                let f = value_to_f64(arg(2), strings);
                if f < 0.0 || byte_offset + (f as usize) > ab_len {
                    return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid DataView length"));
                }
                (f as usize, false)
            } else {
                (ab_len - byte_offset, is_resizable)
            };
            Ok(JsValue::from_obj(heap.alloc(HeapObj::DataView(JsDataView {
                buffer: br,
                byte_offset,
                byte_length,
                length_tracking,
                proto: Some(realm.data_view_proto),
                props: None,
            }))))
        }
        B_DV_BYTE_LENGTH_GET | B_DV_BYTE_OFFSET_GET | B_DV_BUFFER_GET => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::DataView(dv) = heap.get(r) {
                    let (buf, bo) = (dv.buffer, dv.byte_offset);
                    if id == B_DV_BUFFER_GET {
                        return Ok(JsValue::from_obj(buf));
                    }
                    let Some(eff_blen) = dv.effective_byte_length(heap) else {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot access detached or out-of-bounds DataView"));
                    };
                    return Ok(match id {
                        B_DV_BYTE_LENGTH_GET => JsValue::from_number(eff_blen as f64),
                        _ => JsValue::from_number(bo as f64),
                    });
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "DataView.prototype getter called on incompatible receiver"))
        }
        B_DV_GET_I8 | B_DV_GET_U8 | B_DV_GET_I16 | B_DV_GET_U16
        | B_DV_GET_I32 | B_DV_GET_U32 | B_DV_GET_F16 | B_DV_GET_F32 | B_DV_GET_F64
        | B_DV_GET_BI64 | B_DV_GET_BU64 => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "DataView method called on incompatible receiver"));
            };
            let HeapObj::DataView(dv) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "DataView method called on incompatible receiver"));
            };
            let (buf, bo) = (dv.buffer, dv.byte_offset);
            let eff_blen = dv.effective_byte_length(heap);
            let off_f = if args.is_empty() || arg(0).is_undefined() {
                0.0
            } else {
                let n = to_number_checked(arg(0), heap, strings, wk, realm)?;
                if n.is_nan() { 0.0 } else { n.trunc() }
            };
            if !off_f.is_finite() || off_f < 0.0 || off_f > 9007199254740991.0 {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Offset is outside the bounds of the DataView"));
            }
            let esize = match id {
                B_DV_GET_I8 | B_DV_GET_U8 => 1,
                B_DV_GET_I16 | B_DV_GET_U16 | B_DV_GET_F16 => 2,
                B_DV_GET_I32 | B_DV_GET_U32 | B_DV_GET_F32 => 4,
                _ => 8,
            };
            let Some(blen) = eff_blen else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot perform DataView operation on a detached or out-of-bounds ArrayBuffer"));
            };
            let ab_len = match heap.get(buf) {
                HeapObj::ArrayBuffer(ab) => ab.data.len(),
                _ => 0,
            };
            let off_u = off_f as usize;
            if off_u.checked_add(esize).map_or(true, |end| end > blen) || bo.checked_add(off_u).and_then(|s| s.checked_add(esize)).map_or(true, |end| end > ab_len) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Offset is outside the bounds of the DataView"));
            }
            let le = args.len() >= 2 && arg(1).is_bool() && arg(1).as_bool_unchecked();
            let off = bo + off_u;
            let bytes: [u8; 8] = {
                let HeapObj::ArrayBuffer(ab) = heap.get(buf) else { return Ok(JsValue::UNDEFINED); };
                let mut tmp = [0u8; 8];
                tmp[..esize].copy_from_slice(&ab.data[off..off + esize]);
                tmp
            };
            let v = match id {
                B_DV_GET_I8 => JsValue::from_i32(bytes[0] as i8 as i32),
                B_DV_GET_U8 => JsValue::from_i32(bytes[0] as i32),
                B_DV_GET_I16 => {
                    let b: [u8; 2] = [bytes[0], bytes[1]];
                    JsValue::from_i32((if le { i16::from_le_bytes(b) } else { i16::from_be_bytes(b) }) as i32)
                }
                B_DV_GET_U16 => {
                    let b: [u8; 2] = [bytes[0], bytes[1]];
                    JsValue::from_i32((if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) }) as i32)
                }
                B_DV_GET_F16 => {
                    let b: [u8; 2] = [bytes[0], bytes[1]];
                    let bits = if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) };
                    JsValue::from_f64(f16_bits_to_f64(bits))
                }
                B_DV_GET_I32 => {
                    let b: [u8; 4] = [bytes[0], bytes[1], bytes[2], bytes[3]];
                    JsValue::from_i32(if le { i32::from_le_bytes(b) } else { i32::from_be_bytes(b) })
                }
                B_DV_GET_U32 => {
                    let b: [u8; 4] = [bytes[0], bytes[1], bytes[2], bytes[3]];
                    JsValue::from_number((if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) }) as f64)
                }
                B_DV_GET_F32 => {
                    let b: [u8; 4] = [bytes[0], bytes[1], bytes[2], bytes[3]];
                    JsValue::from_f64((if le { f32::from_le_bytes(b) } else { f32::from_be_bytes(b) }) as f64)
                }
                B_DV_GET_BI64 => {
                    let n = if le { i64::from_le_bytes(bytes) } else { i64::from_be_bytes(bytes) };
                    JsValue::from_bigint(heap.alloc(HeapObj::BigInt(JsBigInt::from_i64(n))))
                }
                B_DV_GET_BU64 => {
                    let n = if le { u64::from_le_bytes(bytes) } else { u64::from_be_bytes(bytes) };
                    JsValue::from_bigint(heap.alloc(HeapObj::BigInt(JsBigInt::from_u64(n))))
                }
                _ => JsValue::from_f64(if le { f64::from_le_bytes(bytes) } else { f64::from_be_bytes(bytes) }),
            };
            Ok(v)
        }
        B_DV_SET_I8 | B_DV_SET_U8 | B_DV_SET_I16 | B_DV_SET_U16
        | B_DV_SET_I32 | B_DV_SET_U32 | B_DV_SET_F16 | B_DV_SET_F32 | B_DV_SET_F64
        | B_DV_SET_BI64 | B_DV_SET_BU64 => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "DataView method called on incompatible receiver"));
            };
            let HeapObj::DataView(dv) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "DataView method called on incompatible receiver"));
            };
            let (buf, bo) = (dv.buffer, dv.byte_offset);
            let eff_blen = dv.effective_byte_length(heap);
            if matches!(heap.get(buf), HeapObj::ArrayBuffer(ab) if ab.immutable) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot write to an immutable ArrayBuffer"));
            }
            let off_f = if args.is_empty() || arg(0).is_undefined() {
                0.0
            } else {
                let n = to_number_checked(arg(0), heap, strings, wk, realm)?;
                if n.is_nan() { 0.0 } else { n.trunc() }
            };
            if !off_f.is_finite() || off_f < 0.0 || off_f > 9007199254740991.0 {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Offset is outside the bounds of the DataView"));
            }
            let is_bi = id == B_DV_SET_BI64 || id == B_DV_SET_BU64;
            let (f, bi_i64, bi_u64) = if is_bi {
                if let Some(br) = arg(1).as_bigint() {
                    if let HeapObj::BigInt(bi) = heap.get(br) {
                        let v64 = bi.to_i64_wrapping();
                        (0.0, v64, v64 as u64)
                    } else {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert value to BigInt"));
                    }
                } else {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert value to BigInt"));
                }
            } else {
                (to_number_checked(arg(1), heap, strings, wk, realm)?, 0i64, 0u64)
            };
            let le = args.len() >= 3 && arg(2).is_bool() && arg(2).as_bool_unchecked();
            let esize = match id {
                B_DV_SET_I8 | B_DV_SET_U8 => 1,
                B_DV_SET_I16 | B_DV_SET_U16 | B_DV_SET_F16 => 2,
                B_DV_SET_I32 | B_DV_SET_U32 | B_DV_SET_F32 => 4,
                _ => 8,
            };
            let Some(blen) = eff_blen else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot perform DataView operation on a detached or out-of-bounds ArrayBuffer"));
            };
            let ab_len = match heap.get(buf) {
                HeapObj::ArrayBuffer(ab) => ab.data.len(),
                _ => 0,
            };
            let off_u = off_f as usize;
            if off_u.checked_add(esize).map_or(true, |end| end > blen) || bo.checked_add(off_u).and_then(|s| s.checked_add(esize)).map_or(true, |end| end > ab_len) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Offset is outside the bounds of the DataView"));
            }
            let off = bo + off_u;
            if let HeapObj::ArrayBuffer(ab) = heap.get_mut(buf) {
                match id {
                    B_DV_SET_I8 => ab.data[off] = to_int32_f64(f) as i8 as u8,
                    B_DV_SET_U8 => ab.data[off] = to_int32_f64(f) as u8,
                    B_DV_SET_I16 => {
                        let v = to_int32_f64(f) as i16;
                        ab.data[off..off + 2].copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
                    }
                    B_DV_SET_U16 => {
                        let v = to_int32_f64(f) as u16;
                        ab.data[off..off + 2].copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
                    }
                    B_DV_SET_F16 => {
                        let v = f64_to_f16_bits(f);
                        ab.data[off..off + 2].copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
                    }
                    B_DV_SET_I32 => {
                        let v = to_int32_f64(f);
                        ab.data[off..off + 4].copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
                    }
                    B_DV_SET_U32 => {
                        let v = to_int32_f64(f) as u32;
                        ab.data[off..off + 4].copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
                    }
                    B_DV_SET_F32 => {
                        let v = f as f32;
                        ab.data[off..off + 4].copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
                    }
                    B_DV_SET_BI64 => {
                        ab.data[off..off + 8].copy_from_slice(&if le { bi_i64.to_le_bytes() } else { bi_i64.to_be_bytes() });
                    }
                    B_DV_SET_BU64 => {
                        ab.data[off..off + 8].copy_from_slice(&if le { bi_u64.to_le_bytes() } else { bi_u64.to_be_bytes() });
                    }
                    _ => {
                        ab.data[off..off + 8].copy_from_slice(&if le { f.to_le_bytes() } else { f.to_be_bytes() });
                    }
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        _ => unreachable!(),
    }
}

/// The constructors of typed arrays
pub(super) fn call_typed_array_constructor(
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
        B_INT8_ARRAY_CTOR
        | B_UINT8_ARRAY_CTOR
        | B_UINT8_CLAMPED_ARRAY_CTOR
        | B_INT16_ARRAY_CTOR
        | B_UINT16_ARRAY_CTOR
        | B_INT32_ARRAY_CTOR
        | B_UINT32_ARRAY_CTOR
        | B_FLOAT32_ARRAY_CTOR
        | B_FLOAT64_ARRAY_CTOR
        | B_BIGINT64_ARRAY_CTOR
        | B_BIGUINT64_ARRAY_CTOR => {
            let kind = match id {
                B_INT8_ARRAY_CTOR => TypedArrayKind::Int8,
                B_UINT8_ARRAY_CTOR => TypedArrayKind::Uint8,
                B_UINT8_CLAMPED_ARRAY_CTOR => TypedArrayKind::Uint8Clamped,
                B_INT16_ARRAY_CTOR => TypedArrayKind::Int16,
                B_UINT16_ARRAY_CTOR => TypedArrayKind::Uint16,
                B_INT32_ARRAY_CTOR => TypedArrayKind::Int32,
                B_UINT32_ARRAY_CTOR => TypedArrayKind::Uint32,
                B_FLOAT32_ARRAY_CTOR => TypedArrayKind::Float32,
                B_FLOAT64_ARRAY_CTOR => TypedArrayKind::Float64,
                B_BIGINT64_ARRAY_CTOR => TypedArrayKind::BigInt64,
                _ => TypedArrayKind::BigUint64,
            };
            let esize = kind.elem_size();
            if let Some(br) = arg(0).as_obj() {
                match heap.get(br) {
                    HeapObj::ArrayBuffer(ab) => {
                        let byte_offset = if args.len() >= 2 && !arg(1).is_undefined() { value_to_f64(arg(1), strings) as usize } else { 0 };
                        let explicit_len = args.len() >= 3 && !arg(2).is_undefined();
                        let length_tracking = !explicit_len && ab.max_byte_length.is_some();
                        let length = if explicit_len {
                            value_to_f64(arg(2), strings) as usize
                        } else {
                            (ab.data.len().saturating_sub(byte_offset)) / esize
                        };
                        return Ok(JsValue::from_obj(heap.alloc(HeapObj::TypedArray(JsTypedArray {
                            buffer: br,
                            kind,
                            byte_offset,
                            length,
                            length_tracking,
                            proto: Some(realm.typed_array_proto_for(kind)),
                            props: None,
                        }))));
                    }
                    HeapObj::Array(a) => {
                        let length = a.len();
                        // The elements are copied too
                        if crate::limits::buffer_size(length, esize + size_of::<JsValue>()).is_none() {
                            return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Array buffer allocation failed"));
                        }
                        let elems = a.to_vec();
                        let mut data = vec![0u8; length * esize];
                        for (i, v) in elems.into_iter().enumerate() {
                            let off = i * esize;
                            let bi_i64 = v.as_bigint().and_then(|r| match heap.get(r) {
                                HeapObj::BigInt(bi) => Some(bi.to_i64_wrapping()),
                                _ => None,
                            });
                            let f = value_to_f64(v, strings);
                            match kind {
                                TypedArrayKind::Int8 => data[off] = to_int32_f64(f) as i8 as u8,
                                TypedArrayKind::Uint8 => data[off] = to_int32_f64(f) as u8,
                                TypedArrayKind::Uint8Clamped => {
                                    data[off] = if f.is_nan() || f <= 0.0 { 0 } else if f >= 255.0 { 255 } else { f.round_ties_even() as u8 };
                                }
                                TypedArrayKind::Int16 => data[off..off + 2].copy_from_slice(&(to_int32_f64(f) as i16).to_le_bytes()),
                                TypedArrayKind::Uint16 => data[off..off + 2].copy_from_slice(&(to_int32_f64(f) as u16).to_le_bytes()),
                                TypedArrayKind::Int32 => data[off..off + 4].copy_from_slice(&to_int32_f64(f).to_le_bytes()),
                                TypedArrayKind::Uint32 => data[off..off + 4].copy_from_slice(&to_uint32_f64(f).to_le_bytes()),
                                TypedArrayKind::Float32 => data[off..off + 4].copy_from_slice(&(f as f32).to_le_bytes()),
                                TypedArrayKind::Float64 => data[off..off + 8].copy_from_slice(&f.to_le_bytes()),
                                TypedArrayKind::BigInt64 => data[off..off + 8].copy_from_slice(&bi_i64.unwrap_or(f as i64).to_le_bytes()),
                                TypedArrayKind::BigUint64 => data[off..off + 8].copy_from_slice(&bi_i64.map_or(f as u64, |x| x as u64).to_le_bytes()),
                            }
                        }
                        let buf = heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer {
                            data: Bytes::Own(data),
                            max_byte_length: None,
                            shared: false,
                            detached: false,
                            immutable: false,
                            proto: Some(realm.array_buffer_proto),
                        }));
                        return Ok(JsValue::from_obj(heap.alloc(HeapObj::TypedArray(JsTypedArray {
                            buffer: buf,
                            kind,
                            byte_offset: 0,
                            length,
                            length_tracking: false,
                            proto: Some(realm.typed_array_proto_for(kind)),
                            props: None,
                        }))));
                    }
                    HeapObj::TypedArray(src) => {
                        let (sbuf, skind, sbo) = (src.buffer, src.kind, src.byte_offset);
                        let slen = src.effective_length(heap).unwrap_or(0);
                        let sesize = skind.elem_size();
                        // The source is copied too
                        if crate::limits::buffer_size(sbo + slen * sesize + slen.saturating_mul(esize), 1).is_none() {
                            return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Array buffer allocation failed"));
                        }
                        let sdata = match heap.get(sbuf) {
                            HeapObj::ArrayBuffer(ab) if !ab.detached => ab.data[..ab.data.len().min(sbo + slen * sesize)].to_vec(),
                            _ => Vec::new(),
                        };
                        let mut data = vec![0u8; slen * esize];
                        let is_big = |k: TypedArrayKind| matches!(k, TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64);
                        let same_bytes = kind as u8 == skind as u8 || (is_big(kind) && is_big(skind));
                        if same_bytes && sbo + slen * esize <= sdata.len() {
                            data.copy_from_slice(&sdata[sbo..sbo + slen * esize]);
                        }
                        for i in 0..if same_bytes { 0 } else { slen } {
                            let soff = sbo + i * sesize;
                            if soff + sesize > sdata.len() { break; }
                            let f: f64 = match skind {
                                TypedArrayKind::Int8 => (sdata[soff] as i8) as f64,
                                TypedArrayKind::Uint8 | TypedArrayKind::Uint8Clamped => sdata[soff] as f64,
                                TypedArrayKind::Int16 => i16::from_le_bytes([sdata[soff], sdata[soff + 1]]) as f64,
                                TypedArrayKind::Uint16 => u16::from_le_bytes([sdata[soff], sdata[soff + 1]]) as f64,
                                TypedArrayKind::Int32 => i32::from_le_bytes(sdata[soff..soff + 4].try_into().unwrap()) as f64,
                                TypedArrayKind::Uint32 => u32::from_le_bytes(sdata[soff..soff + 4].try_into().unwrap()) as f64,
                                TypedArrayKind::Float32 => f32::from_le_bytes(sdata[soff..soff + 4].try_into().unwrap()) as f64,
                                TypedArrayKind::Float64 => f64::from_le_bytes(sdata[soff..soff + 8].try_into().unwrap()),
                                TypedArrayKind::BigInt64 => i64::from_le_bytes(sdata[soff..soff + 8].try_into().unwrap()) as f64,
                                TypedArrayKind::BigUint64 => u64::from_le_bytes(sdata[soff..soff + 8].try_into().unwrap()) as f64,
                            };
                            let off = i * esize;
                            match kind {
                                TypedArrayKind::Int8 => data[off] = to_int32_f64(f) as i8 as u8,
                                TypedArrayKind::Uint8 => data[off] = to_int32_f64(f) as u8,
                                TypedArrayKind::Uint8Clamped => {
                                    data[off] = if f.is_nan() || f <= 0.0 { 0 } else if f >= 255.0 { 255 } else { f.round_ties_even() as u8 };
                                }
                                TypedArrayKind::Int16 => data[off..off + 2].copy_from_slice(&(to_int32_f64(f) as i16).to_le_bytes()),
                                TypedArrayKind::Uint16 => data[off..off + 2].copy_from_slice(&(to_int32_f64(f) as u16).to_le_bytes()),
                                TypedArrayKind::Int32 => data[off..off + 4].copy_from_slice(&to_int32_f64(f).to_le_bytes()),
                                TypedArrayKind::Uint32 => data[off..off + 4].copy_from_slice(&to_uint32_f64(f).to_le_bytes()),
                                TypedArrayKind::Float32 => data[off..off + 4].copy_from_slice(&(f as f32).to_le_bytes()),
                                TypedArrayKind::Float64 => data[off..off + 8].copy_from_slice(&f.to_le_bytes()),
                                TypedArrayKind::BigInt64 => data[off..off + 8].copy_from_slice(&(f as i64).to_le_bytes()),
                                TypedArrayKind::BigUint64 => data[off..off + 8].copy_from_slice(&(f as u64).to_le_bytes()),
                            }
                        }
                        let buf = heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer {
                            data: Bytes::Own(data),
                            max_byte_length: None,
                            shared: false,
                            detached: false,
                            immutable: false,
                            proto: Some(realm.array_buffer_proto),
                        }));
                        return Ok(JsValue::from_obj(heap.alloc(HeapObj::TypedArray(JsTypedArray {
                            buffer: buf,
                            kind,
                            byte_offset: 0,
                            length: slen,
                            length_tracking: false,
                            proto: Some(realm.typed_array_proto_for(kind)),
                            props: None,
                        }))));
                    }
                    _ => {}
                }
            }
            let length = value_to_f64(arg(0), strings).max(0.0);
            // Too large a number becomes the largest `usize`
            let length = length as usize;
            let mut data: Vec<u8> = Vec::new();
            let Some(size) = crate::limits::buffer_size(length, esize).filter(|&size| data.try_reserve_exact(size).is_ok()) else {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Array buffer allocation failed"));
            };
            data.resize(size, 0);
            let buf = heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer {
                data: Bytes::Own(data),
                max_byte_length: None,
                shared: false,
                detached: false,
                immutable: false,
                proto: Some(realm.array_buffer_proto),
            }));
            Ok(JsValue::from_obj(heap.alloc(HeapObj::TypedArray(JsTypedArray {
                buffer: buf,
                kind,
                byte_offset: 0,
                length,
                length_tracking: false,
                proto: Some(realm.typed_array_proto_for(kind)),
                props: None,
            }))))
        }
        B_TYPED_ARRAY_BASE_CTOR => Err(make_error_obj(
            heap,
            strings,
            wk,
            realm.type_error_proto,
            "TypeError",
            "Abstract class TypedArray not directly constructable",
        )),
        _ => unreachable!(),
    }
}

/// Typed arrays
pub(super) fn call_typed_array(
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
        B_TA_LENGTH_GET | B_TA_BYTE_LENGTH_GET | B_TA_BYTE_OFFSET_GET | B_TA_BUFFER_GET => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::TypedArray(t) = heap.get(r) {
                    let (buf, kind, bo) = (t.buffer, t.kind, t.byte_offset);
                    let eff_len = t.effective_length(heap);
                    return Ok(match id {
                        B_TA_LENGTH_GET => JsValue::from_i32(eff_len.unwrap_or(0) as i32),
                        B_TA_BYTE_LENGTH_GET => JsValue::from_i32((eff_len.unwrap_or(0) * kind.elem_size()) as i32),
                        B_TA_BYTE_OFFSET_GET => JsValue::from_i32(if eff_len.is_none() { 0 } else { bo as i32 }),
                        _ => JsValue::from_obj(buf),
                    });
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "TypedArray.prototype getter called on incompatible receiver"))
        }
        // (typedArray, what): 0 length or -1 when out of bounds, 1 byte offset, 2 is length-tracking, 3 holds BigInts,
        // 4 has an immutable buffer (also for a DataView)
        B_VM_TA_INFO => {
            if let Some(HeapObj::DataView(dv)) = arg(0).as_obj().map(|r| heap.get(r)) {
                return Ok(JsValue::from_bool(matches!(heap.get(dv.buffer), HeapObj::ArrayBuffer(ab) if ab.immutable)));
            }
            let Some(HeapObj::TypedArray(t)) = arg(0).as_obj().map(|r| heap.get(r)) else { return Ok(JsValue::UNDEFINED) };
            Ok(match value_to_f64(arg(1), strings) as i32 {
                TA_LENGTH => t.effective_length(heap).map_or(JsValue::from_i32(-1), |n| JsValue::from_i32(n as i32)),
                TA_BYTE_OFFSET => JsValue::from_i32(t.byte_offset as i32),
                TA_TRACKS_LENGTH => JsValue::from_bool(t.length_tracking),
                TA_IMMUTABLE => JsValue::from_bool(t.is_immutable(heap)),
                _ => JsValue::from_bool(matches!(t.kind, TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64)),
            })
        }
        B_VM_VALIDATE_TA => {
            if let Some(r) = arg(0).as_obj() {
                if let HeapObj::TypedArray(t) = heap.get(r) {
                    if arg(1) == JsValue::TRUE && t.is_immutable(heap) {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot write to an immutable ArrayBuffer"));
                    }
                    if let Some(len) = t.effective_length(heap) {
                        return Ok(JsValue::from_i32(len as i32));
                    }
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "TypedArray buffer is detached or out of bounds"));
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method requires a TypedArray receiver"))
        }
        B_VM_SORT_TYPED_ARRAY => {
            if let Some(r) = arg(0).as_obj() {
                crate::sort::typed_array(heap, r);
            }
            Ok(JsValue::UNDEFINED)
        }
        B_VM_SORT_PRIMITIVES => {
            let len = value_to_f64(arg(1), strings) as usize;
            Ok(JsValue::from_bool(arg(0).as_obj().is_some_and(|r| crate::sort::primitives(heap, strings, wk, r, len))))
        }
        B_TA_SUBARRAY | B_TA_SLICE => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "TypedArray method called on incompatible receiver"));
            };
            let HeapObj::TypedArray(t) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "TypedArray method called on incompatible receiver"));
            };
            let (buf, kind, bo, len) = (t.buffer, t.kind, t.byte_offset, t.length);
            let esize = kind.elem_size();
            let li = len as i64;
            let s_raw = if args.is_empty() || arg(0).is_undefined() { 0 } else { value_to_f64(arg(0), strings).trunc() as i64 };
            let start = (if s_raw < 0 { (li + s_raw).max(0) } else { s_raw.min(li) }) as usize;
            let e_raw = if args.len() < 2 || arg(1).is_undefined() { li } else { value_to_f64(arg(1), strings).trunc() as i64 };
            let end = (if e_raw < 0 { (li + e_raw).max(0) } else { e_raw.min(li) }) as usize;
            let new_len = end.saturating_sub(start);
            if id == B_TA_SUBARRAY {
                Ok(JsValue::from_obj(heap.alloc(HeapObj::TypedArray(JsTypedArray {
                    buffer: buf,
                    kind,
                    byte_offset: bo + start * esize,
                    length: new_len,
                    length_tracking: false,
                    proto: Some(realm.typed_array_proto_for(kind)),
                    props: None,
                }))))
            } else {
                let bytes = match heap.get(buf) {
                    HeapObj::ArrayBuffer(ab) => {
                        let b0 = bo + start * esize;
                        let b1 = (b0 + new_len * esize).min(ab.data.len());
                        ab.data[b0..b1].to_vec()
                    }
                    _ => vec![0u8; new_len * esize],
                };
                let new_buf = heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer { data: Bytes::Own(bytes), max_byte_length: None, shared: false, detached: false, immutable: false, proto: Some(realm.array_buffer_proto) }));
                Ok(JsValue::from_obj(heap.alloc(HeapObj::TypedArray(JsTypedArray {
                    buffer: new_buf,
                    kind,
                    byte_offset: 0,
                    length: new_len,
                    length_tracking: false,
                    proto: Some(realm.typed_array_proto_for(kind)),
                    props: None,
                }))))
            }
        }
        B_TA_FILL => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::TypedArray(t) = heap.get(r) {
                    let (buf, kind, bo, len) = (t.buffer, t.kind, t.byte_offset, t.length);
                    let f = value_to_f64(arg(0), strings);
                    let li = len as i64;
                    let s_raw = if args.len() < 2 || arg(1).is_undefined() { 0 } else { value_to_f64(arg(1), strings).trunc() as i64 };
                    let start = (if s_raw < 0 { (li + s_raw).max(0) } else { s_raw.min(li) }) as usize;
                    let e_raw = if args.len() < 3 || arg(2).is_undefined() { li } else { value_to_f64(arg(2), strings).trunc() as i64 };
                    let end = (if e_raw < 0 { (li + e_raw).max(0) } else { e_raw.min(li) }) as usize;
                    let esize = kind.elem_size();
                    if let HeapObj::ArrayBuffer(ab) = heap.get_mut(buf) {
                        for i in start..end {
                            let off = bo + i * esize;
                            if off + esize <= ab.data.len() {
                                write_ta_elem_f64(&mut ab.data, off, kind, f);
                            }
                        }
                    }
                    return Ok(this_val);
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "TypedArray.prototype.fill called on incompatible receiver"))
        }
        B_TA_SET => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::TypedArray(t) = heap.get(r) {
                    let (buf, kind, bo, len) = (t.buffer, t.kind, t.byte_offset, t.length);
                    let offset = if args.len() >= 2 { value_to_f64(arg(1), strings).max(0.0) as usize } else { 0 };
                    let src_vals: Vec<f64> = if let Some(sr) = arg(0).as_obj() {
                        match heap.get(sr) {
                            HeapObj::Array(a) => a.to_vec().into_iter().map(|v| value_to_f64(v, strings)).collect(),
                            _ => Vec::new(),
                        }
                    } else { Vec::new() };
                    if offset + src_vals.len() > len {
                        return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "offset is out of bounds"));
                    }
                    let esize = kind.elem_size();
                    if let HeapObj::ArrayBuffer(ab) = heap.get_mut(buf) {
                        for (i, f) in src_vals.into_iter().enumerate() {
                            let off = bo + (offset + i) * esize;
                            if off + esize <= ab.data.len() {
                                write_ta_elem_f64(&mut ab.data, off, kind, f);
                            }
                        }
                    }
                    return Ok(JsValue::UNDEFINED);
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "TypedArray.prototype.set called on incompatible receiver"))
        }
        B_TA_TO_STRING_TAG_GET => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::TypedArray(t) = heap.get(r) {
                    let tag = match t.kind {
                        TypedArrayKind::Int8 => "Int8Array",
                        TypedArrayKind::Uint8 => "Uint8Array",
                        TypedArrayKind::Uint8Clamped => "Uint8ClampedArray",
                        TypedArrayKind::Int16 => "Int16Array",
                        TypedArrayKind::Uint16 => "Uint16Array",
                        TypedArrayKind::Int32 => "Int32Array",
                        TypedArrayKind::Uint32 => "Uint32Array",
                        TypedArrayKind::Float32 => "Float32Array",
                        TypedArrayKind::Float64 => "Float64Array",
                        TypedArrayKind::BigInt64 => "BigInt64Array",
                        TypedArrayKind::BigUint64 => "BigUint64Array",
                    };
                    return Ok(JsValue::from_str(strings.intern_str(tag)));
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        _ => unreachable!(),
    }
}

pub(super) fn write_ta_elem_f64(data: &mut [u8], off: usize, kind: TypedArrayKind, f: f64) {
    match kind {
        TypedArrayKind::Int8 => data[off] = to_int32_f64(f) as i8 as u8,
        TypedArrayKind::Uint8 => data[off] = to_int32_f64(f) as u8,
        TypedArrayKind::Uint8Clamped => {
            data[off] = if f.is_nan() || f <= 0.0 { 0 } else if f >= 255.0 { 255 } else { f.round_ties_even() as u8 };
        }
        TypedArrayKind::Int16 => data[off..off + 2].copy_from_slice(&(to_int32_f64(f) as i16).to_le_bytes()),
        TypedArrayKind::Uint16 => data[off..off + 2].copy_from_slice(&(to_int32_f64(f) as u16).to_le_bytes()),
        TypedArrayKind::Int32 => data[off..off + 4].copy_from_slice(&to_int32_f64(f).to_le_bytes()),
        TypedArrayKind::Uint32 => data[off..off + 4].copy_from_slice(&(to_int32_f64(f) as u32).to_le_bytes()),
        TypedArrayKind::Float32 => data[off..off + 4].copy_from_slice(&(f as f32).to_le_bytes()),
        TypedArrayKind::Float64 => data[off..off + 8].copy_from_slice(&f.to_le_bytes()),
        TypedArrayKind::BigInt64 => data[off..off + 8].copy_from_slice(&(f as i64).to_le_bytes()),
        TypedArrayKind::BigUint64 => data[off..off + 8].copy_from_slice(&(f as u64).to_le_bytes()),
    }
}

/// Round an f64 to the nearest IEEE-754 binary16 value (ties-to-even) and return it as f64.
pub(super) fn f64_to_f16_f64(x: f64) -> f64 {
    if x.is_nan() || x.is_infinite() || x == 0.0 {
        return x;
    }
    let ax = x.abs();
    if ax >= 65520.0 {
        return if x < 0.0 { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    // binary16: min normal 2^-14, subnormal step 2^-24, 10 mantissa bits
    let exp = ax.log2().floor().max(-14.0);
    let step = (2.0_f64).powf(exp - 10.0);
    let q = ax / step;
    let mut r = q.floor();
    let diff = q - r;
    if diff > 0.5 || (diff == 0.5 && (r as u64) % 2 == 1) {
        r += 1.0;
    }
    let res = r * step;
    if x < 0.0 { -res } else { res }
}

pub(super) fn f16_bits_to_f64(bits: u16) -> f64 {
    let sign = if (bits & 0x8000) != 0 { -1.0_f64 } else { 1.0_f64 };
    let exp = ((bits >> 10) & 0x1f) as i32;
    let frac = (bits & 0x03ff) as u32;
    if exp == 0 {
        if frac == 0 {
            return if sign < 0.0 { -0.0 } else { 0.0 };
        }
        return sign * (frac as f64) * 2.0_f64.powi(-24);
    }
    if exp == 31 {
        return if frac == 0 { sign * f64::INFINITY } else { f64::NAN };
    }
    sign * (1.0 + (frac as f64) / 1024.0) * 2.0_f64.powi(exp - 15)
}

pub(super) fn f64_to_f16_bits(v: f64) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 48) & 0x8000) as u16;
    if v.is_nan() {
        return 0x7e00;
    }
    let abs = v.abs();
    if abs == 0.0 {
        return sign;
    }
    if abs >= 65520.0 {
        return sign | 0x7c00;
    }
    let exp = (((bits >> 52) & 0x7ff) as i32) - 1023;
    let frac = bits & ((1u64 << 52) - 1);
    if exp < -25 {
        return sign;
    }
    if exp < -14 {
        // Subnormal binary16: shift significand (1.frac) right by (-14 - exp) + 42 bits, round ties-to-even
        let shift = ((-14 - exp) as u32) + 42;
        let sig = (1u64 << 52) | frac;
        let q = sig >> shift;
        let rem_mask = (1u64 << shift) - 1;
        let rem = sig & rem_mask;
        let half = 1u64 << (shift - 1);
        let rounded = if rem > half || (rem == half && (q & 1) != 0) { q + 1 } else { q };
        return sign | (rounded as u16);
    }
    // Normal binary16: round 52-bit frac to 10 bits (shift = 42), ties-to-even
    let q = frac >> 42;
    let rem = frac & ((1u64 << 42) - 1);
    let half = 1u64 << 41;
    let mut mant = if rem > half || (rem == half && (q & 1) != 0) { q + 1 } else { q };
    let mut e16 = (exp + 15) as u16;
    if mant == 1024 {
        mant = 0;
        e16 += 1;
        if e16 >= 31 {
            return sign | 0x7c00;
        }
    }
    sign | (e16 << 10) | (mant as u16)
}
