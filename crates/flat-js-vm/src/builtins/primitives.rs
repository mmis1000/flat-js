//! `Symbol`, `BigInt` and `Boolean`

use super::*;

/// `Symbol`, `BigInt`, `Boolean` and what all primitive wrappers share
pub(super) fn call_primitive(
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
        B_PRIMITIVE_VALUE_OF | B_STRING_PROTO_TO_STRING | B_NUMBER_VALUE_OF | B_BOOL_VALUE_OF | B_BOOL_PROTO_TO_STRING => {
            let pv = match this_val.as_obj().map(|r| heap.get(r)) {
                Some(HeapObj::Object(o)) if o.cls == CLS_NONE => o.primitive.unwrap_or(JsValue::UNDEFINED),
                _ => this_val,
            };
            let (ok, name) = match id {
                B_NUMBER_VALUE_OF => (pv.is_number(), "Number"),
                B_BOOL_VALUE_OF | B_BOOL_PROTO_TO_STRING => (pv.is_bool(), "Boolean"),
                _ => (pv.is_str(), "String"),
            };
            if !ok {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", &format!("Receiver is not a {name}")));
            }
            Ok(if id == B_BOOL_PROTO_TO_STRING { JsValue::from_str(value_to_string(pv, heap, strings, wk)) } else { pv })
        }
        B_SYMBOL_CTOR => {
            if !args.is_empty() && arg(0).is_sym() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a string"));
            }
            let desc = if args.is_empty() || arg(0).is_undefined() {
                None
            } else {
                Some(value_to_string(arg(0), heap, strings, wk))
            };
            Ok(JsValue::from_sym(symbols.create(desc)))
        }
        B_SYMBOL_FOR => {
            if arg(0).is_sym() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a string"));
            }
            let key = value_to_string(arg(0), heap, strings, wk);
            Ok(JsValue::from_sym(symbols.sym_for(key)))
        }
        B_SYMBOL_VALUE_OF => {
            if this_val.is_sym() {
                return Ok(this_val);
            }
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    if let Some(pv) = o.primitive {
                        if pv.is_sym() {
                            return Ok(pv);
                        }
                    }
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Symbol.prototype.valueOf requires that 'this' be a Symbol"))
        }
        B_SYMBOL_DESC_GET => {
            let sym_id = if this_val.is_sym() {
                Some(this_val.as_sym_unchecked())
            } else if let Some(r) = this_val.as_obj() {
                match heap.get(r) {
                    HeapObj::Object(o) => o.primitive.filter(|pv| pv.is_sym()).map(|pv| pv.as_sym_unchecked()),
                    _ => None,
                }
            } else {
                None
            };
            let Some(id) = sym_id else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Symbol.prototype.description requires that 'this' be a Symbol"));
            };
            match symbols.description(id) {
                Some(sr) => Ok(JsValue::from_str(sr)),
                None => Ok(JsValue::UNDEFINED),
            }
        }
        B_BIGINT_VALUE_OF => {
            if this_val.is_bigint() {
                return Ok(this_val);
            }
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    if let Some(pv) = o.primitive {
                        if pv.is_bigint() {
                            return Ok(pv);
                        }
                    }
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "BigInt.prototype.valueOf requires that 'this' be a BigInt"))
        }
        B_SYMBOL_KEY_FOR => {
            if !arg(0).is_sym() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Symbol.keyFor requires a symbol"));
            }
            match symbols.key_for(arg(0).as_sym_unchecked()) {
                Some(sr) => Ok(JsValue::from_str(sr)),
                None => Ok(JsValue::UNDEFINED),
            }
        }
        B_SYMBOL_TO_STRING => {
            let sym_id = if this_val.is_sym() {
                Some(this_val.as_sym_unchecked())
            } else if let Some(r) = this_val.as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    o.primitive.and_then(|pv| if pv.is_sym() { Some(pv.as_sym_unchecked()) } else { None })
                } else {
                    None
                }
            } else {
                None
            };
            let Some(sid) = sym_id else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Symbol.prototype.toString requires a symbol"));
            };
            let s = match symbols.description(sid) {
                Some(sr) => format!("Symbol({})", strings.get(sr).to_rust_string()),
                None => "Symbol()".to_string(),
            };
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_BIGINT_CTOR => {
            let v = arg(0);
            let bi = if v.is_bigint() {
                return Ok(v);
            } else if v.is_int32() {
                JsBigInt::from_i64(v.as_i32_unchecked() as i64)
            } else if v.is_f64() {
                let f = v.as_f64_unchecked();
                if !f.is_finite() || f.fract() != 0.0 {
                    return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "The number cannot be converted to a BigInt because it is not an integer"));
                }
                JsBigInt::from_finite_integer_f64(f)
            } else if v.is_bool() {
                JsBigInt::from_i64(v.as_bool_unchecked() as i64)
            } else if v.is_str() {
                let s = strings.get(v.as_str_unchecked()).to_rust_string();
                match JsBigInt::parse_str(&s) {
                    Some(b) => b,
                    None => return Err(make_error_obj(heap, strings, wk, realm.syntax_error_proto, "SyntaxError", "Cannot convert string to a BigInt")),
                }
            } else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert value to a BigInt"));
            };
            Ok(JsValue::from_bigint(heap.alloc(HeapObj::BigInt(bi))))
        }
        B_BIGINT_TO_STRING => {
            let Some(br) = call_leaf_builtin(B_BIGINT_VALUE_OF, this_val, &[], heap, strings, symbols, wk, realm)?.as_bigint() else {
                unreachable!()
            };
            let radix = if arg(0).is_undefined() {
                10
            } else {
                to_number_checked(arg(0), heap, strings, wk, realm)? as u32
            };
            if !(2..=36).contains(&radix) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "toString() radix argument must be between 2 and 36"));
            }
            let s = match heap.get(br) {
                HeapObj::BigInt(bi) => bi.to_radix_string(radix),
                _ => "0".to_string(),
            };
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_BOOLEAN_CTOR => {
            Ok(JsValue::from_bool(to_boolean(arg(0), heap, strings)))
        }
        B_BIGINT_AS_INT_N | B_BIGINT_AS_UINT_N => {
            if arg(0).is_bigint() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a BigInt value to a number"));
            }
            let bits_f = value_to_f64(arg(0), strings);
            let bits_f = if bits_f.is_nan() { 0.0 } else { bits_f.trunc() };
            if !(0.0..=9007199254740991.0).contains(&bits_f) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid bits argument"));
            }
            let v = if arg(1).is_number() {
                None
            } else {
                call_leaf_builtin(B_BIGINT_CTOR, JsValue::UNDEFINED, &[arg(1)], heap, strings, symbols, wk, realm)?.as_bigint()
            };
            let Some(br) = v else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert to BigInt"));
            };
            let HeapObj::BigInt(big) = heap.get(br) else { unreachable!() };
            match big.wrap_bits(bits_f as u64, id == B_BIGINT_AS_INT_N) {
                Some(res) => Ok(JsValue::from_bigint(heap.alloc(HeapObj::BigInt(res)))),
                None => Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Maximum BigInt size exceeded")),
            }
        }
        _ => unreachable!(),
    }
}
