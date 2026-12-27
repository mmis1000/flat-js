//! Conversions and operators on values

use super::*;

impl Vm {
    #[inline(always)]
    pub(crate) fn is_truthy(&self, v: JsValue) -> bool {
        crate::builtins::to_boolean(v, &self.heap, &self.strings)
    }

    pub fn format_value(&mut self, v: JsValue) -> String {
        if let Some(r) = v.as_obj() {
            match self.heap.get(r) {
                HeapObj::Fn(f) => {
                    let is_builtin = f.is_builtin;
                    let (pid, entry) = (f.prog_id, f.entry);
                    if !is_builtin {
                        if let Some(sr) = self.lookup_fn_source(pid, entry) {
                            return self.strings.get(sr).to_rust_string();
                        }
                    }
                    let name = match self.heap.get(r) {
                        HeapObj::Fn(f) => self.strings.get(f.name).to_rust_string(),
                        _ => String::new(),
                    };
                    return format!("function {}() {{ [native code] }}", name);
                }
                HeapObj::NativeFn(nf) => {
                    let is_default_ctor = nf.id == B_DEFAULT_CLASS_CTOR;
                    let name_sr = nf.name;
                    if is_default_ctor {
                        if let Some((pid, pc)) = self.heap.class_ext(r).and_then(|c| c.site) {
                            if let Some(sr) = self.lookup_fn_source(pid, pc) {
                                return self.strings.get(sr).to_rust_string();
                            }
                        }
                    }
                    let name = self.strings.get(name_sr).to_rust_string();
                    return format!("function {}() {{ [native code] }}", name);
                }
                HeapObj::BoundFn(_) => {
                    return "function () { [native code] }".to_string();
                }
                _ => {}
            }
        }
        let sr = value_to_string(v, &self.heap, &mut self.strings, &self.wk);
        self.strings.get(sr).to_rust_string()
    }

    pub(super) fn strict_eq_val(&self, a: JsValue, b: JsValue) -> bool {
        if let (Some(ar), Some(br)) = (a.as_bigint(), b.as_bigint()) {
            if let (HeapObj::BigInt(ab), HeapObj::BigInt(bb)) = (self.heap.get(ar), self.heap.get(br)) {
                return ab == bb;
            }
        }
        JsValue::strict_eq(a, b)
    }

    /// Abstract equality `==` per ES262.
    pub(super) fn abstract_eq(&self, a: JsValue, b: JsValue) -> bool {
        if a.is_bigint() || b.is_bigint() {
            if let (Some(ar), Some(br)) = (a.as_bigint(), b.as_bigint()) {
                if let (HeapObj::BigInt(ab), HeapObj::BigInt(bb)) = (self.heap.get(ar), self.heap.get(br)) {
                    return ab == bb;
                }
            }
            if let (Some(ar), true) = (a.as_bigint(), b.is_number()) {
                let bf = b.to_f64();
                if !bf.is_finite() || bf.fract() != 0.0 { return false; }
                if let HeapObj::BigInt(ab) = self.heap.get(ar) {
                    return *ab == JsBigInt::from_finite_integer_f64(bf);
                }
            }
            if let (true, Some(br)) = (a.is_number(), b.as_bigint()) {
                let af = a.to_f64();
                if !af.is_finite() || af.fract() != 0.0 { return false; }
                if let HeapObj::BigInt(bb) = self.heap.get(br) {
                    return JsBigInt::from_finite_integer_f64(af) == *bb;
                }
            }
            if let (Some(ar), true) = (a.as_bigint(), b.is_str()) {
                let s = self.strings.get(b.as_str_unchecked()).to_rust_string();
                if let (HeapObj::BigInt(ab), Some(bb)) = (self.heap.get(ar), JsBigInt::parse_str(&s)) {
                    return *ab == bb;
                }
                return false;
            }
            if let (true, Some(br)) = (a.is_str(), b.as_bigint()) {
                let s = self.strings.get(a.as_str_unchecked()).to_rust_string();
                if let (Some(ab), HeapObj::BigInt(bb)) = (JsBigInt::parse_str(&s), self.heap.get(br)) {
                    return ab == *bb;
                }
                return false;
            }
            if a.is_bool() {
                return self.abstract_eq(JsValue::from_i32(a.as_bool_unchecked() as i32), b);
            }
            if b.is_bool() {
                return self.abstract_eq(a, JsValue::from_i32(b.as_bool_unchecked() as i32));
            }
            return false;
        }
        if a.is_number() && b.is_number() {
            return a.to_f64() == b.to_f64();
        }
        if a.0 == b.0 {
            return true;
        }
        if a.is_nullish() {
            return b.is_nullish() || self.heap.is_htmldda(b);
        }
        if b.is_nullish() {
            return self.heap.is_htmldda(a);
        }
        if a.is_number() && b.is_str() {
            let s = self.strings.get(b.as_str_unchecked()).to_rust_string();
            return a.to_f64() == js_string_to_number(&s);
        }
        if a.is_str() && b.is_number() {
            let s = self.strings.get(a.as_str_unchecked()).to_rust_string();
            return js_string_to_number(&s) == b.to_f64();
        }
        if a.is_bool() {
            return self.abstract_eq(JsValue::from_i32(a.as_bool_unchecked() as i32), b);
        }
        if b.is_bool() {
            return self.abstract_eq(a, JsValue::from_i32(b.as_bool_unchecked() as i32));
        }
        false
    }

    pub(super) fn typeof_val(&self, v: JsValue) -> StrRef {
        if v.is_undefined() || v.is_empty() {
            self.wk.typeof_undefined
        } else if v.is_null() {
            self.wk.typeof_object
        } else if v.is_bool() {
            self.wk.typeof_boolean
        } else if v.is_number() {
            self.wk.typeof_number
        } else if v.is_str() {
            self.wk.typeof_string
        } else if v.is_sym() {
            self.wk.typeof_symbol
        } else if v.is_bigint() {
            self.wk.typeof_bigint
        } else if v.is_host() {
            self.wk.typeof_function
        } else if let Some(r) = v.as_obj() {
            if self.heap.is_htmldda(v) {
                self.wk.typeof_undefined
            } else if self.heap.is_callable(r) {
                self.wk.typeof_function
            } else {
                self.wk.typeof_object
            }
        } else {
            self.wk.typeof_undefined
        }
    }

    pub(super) fn to_property_key(&mut self, v: JsValue) -> PropKey {
        if v.is_sym() {
            PropKey::Sym(v.as_sym_unchecked())
        } else {
            PropKey::Str(value_to_string(v, &self.heap, &mut self.strings, &self.wk))
        }
    }

    pub(super) fn to_str_key(&mut self, v: JsValue) -> StrRef {
        value_to_string(v, &self.heap, &mut self.strings, &self.wk)
    }

    pub(super) fn js_add(&mut self, a: JsValue, b: JsValue) -> Result<JsValue, JsValue> {
        if JsValue::both_int32(a, b) {
            return Ok(match a.as_i32_unchecked().checked_add(b.as_i32_unchecked()) {
                Some(sum) => JsValue::from_i32(sum),
                None => JsValue::from_f64(a.as_i32_unchecked() as f64 + b.as_i32_unchecked() as f64),
            });
        }
        if a.is_number() && b.is_number() {
            return Ok(JsValue::from_f64(a.to_f64() + b.to_f64()));
        }
        if a.is_str() || b.is_str() || a.is_obj() || b.is_obj() {
            if a.is_sym() || b.is_sym() {
                return Err(make_error_obj(
                    &mut self.heap,
                    &mut self.strings,
                    &self.wk,
                    self.realm.type_error_proto,
                    "TypeError",
                    "Cannot convert a Symbol value to a string",
                ));
            }
            let sa = value_to_string(a, &self.heap, &mut self.strings, &self.wk);
            let sb = value_to_string(b, &self.heap, &mut self.strings, &self.wk);
            if self.strings.len_of(sa) + self.strings.len_of(sb) > MAX_STRING_LEN {
                return Err(make_error_obj(
                    &mut self.heap,
                    &mut self.strings,
                    &self.wk,
                    self.realm.range_error_proto,
                    "RangeError",
                    "Invalid string length",
                ));
            }
            return Ok(JsValue::from_str(self.strings.concat(sa, sb)));
        }
        if a.is_bigint() || b.is_bigint() {
            if let (Some(ar), Some(br)) = (a.as_bigint(), b.as_bigint()) {
                let sum = match (self.heap.get(ar), self.heap.get(br)) {
                    (HeapObj::BigInt(ab), HeapObj::BigInt(bb)) => ab.add(bb),
                    _ => JsBigInt::zero(),
                };
                return Ok(JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(sum))));
            }
            return Err(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Cannot mix BigInt and other types, use explicit conversions",
            ));
        }
        if a.is_sym() || b.is_sym() {
            return Err(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Cannot convert a Symbol value to a number",
            ));
        }
        Ok(JsValue::from_f64(value_to_f64(a, &self.strings) + value_to_f64(b, &self.strings)))
    }

    pub(super) fn compare_bigint_f64(bi: &JsBigInt, f: f64) -> Option<core::cmp::Ordering> {
        use core::cmp::Ordering;
        if f.is_nan() { return None; }
        if f == f64::INFINITY { return Some(Ordering::Less); }
        if f == f64::NEG_INFINITY { return Some(Ordering::Greater); }
        let trunc = f.trunc();
        let frac = f - trunc;
        let fi = JsBigInt::from_finite_integer_f64(trunc);
        match bi.cmp(&fi) {
            Ordering::Equal => {
                if frac > 0.0 {
                    Some(Ordering::Less)
                } else if frac < 0.0 {
                    Some(Ordering::Greater)
                } else {
                    Some(Ordering::Equal)
                }
            }
            ord => Some(ord),
        }
    }

    pub(super) fn relational_cmp(&mut self, a: JsValue, b: JsValue) -> Result<Option<core::cmp::Ordering>, JsValue> {
        use core::cmp::Ordering;
        if a.is_sym() || b.is_sym() {
            return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a number"));
        }
        if a.is_bigint() || b.is_bigint() {
            if let (Some(ar), Some(br)) = (a.as_bigint(), b.as_bigint()) {
                if let (HeapObj::BigInt(ab), HeapObj::BigInt(bb)) = (self.heap.get(ar), self.heap.get(br)) {
                    return Ok(Some(ab.cmp(bb)));
                }
            }
            if let Some(ar) = a.as_bigint() {
                let ab = match self.heap.get(ar) { HeapObj::BigInt(x) => x.clone(), _ => JsBigInt::zero() };
                if b.is_str() {
                    let s = self.strings.get(b.as_str_unchecked()).to_rust_string();
                    return Ok(JsBigInt::parse_str(&s).map(|bb| ab.cmp(&bb)));
                }
                if b.is_bool() {
                    return Ok(Some(ab.cmp(&JsBigInt::from_i64(b.as_bool_unchecked() as i64))));
                }
                return Ok(Self::compare_bigint_f64(&ab, value_to_f64(b, &self.strings)));
            }
            if let Some(br) = b.as_bigint() {
                let bb = match self.heap.get(br) { HeapObj::BigInt(x) => x.clone(), _ => JsBigInt::zero() };
                if a.is_str() {
                    let s = self.strings.get(a.as_str_unchecked()).to_rust_string();
                    return Ok(JsBigInt::parse_str(&s).map(|ab| ab.cmp(&bb)));
                }
                if a.is_bool() {
                    return Ok(Some(JsBigInt::from_i64(a.as_bool_unchecked() as i64).cmp(&bb)));
                }
                return Ok(Self::compare_bigint_f64(&bb, value_to_f64(a, &self.strings)).map(Ordering::reverse));
            }
        }
        if a.is_str() && b.is_str() {
            return Ok(Some(self.strings.get(a.as_str_unchecked()).cmp_utf16(self.strings.get(b.as_str_unchecked()))));
        }
        let af = value_to_f64(a, &self.strings);
        let bf = value_to_f64(b, &self.strings);
        Ok(af.partial_cmp(&bf))
    }

    pub(super) fn bigint_binop(&mut self, a: JsValue, b: JsValue, op: i32) -> Result<JsValue, JsValue> {
        let (Some(ar), Some(br)) = (a.as_bigint(), b.as_bigint()) else {
            return Err(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Cannot mix BigInt and other types, use explicit conversions",
            ));
        };
        let (ab, bb) = match (self.heap.get(ar), self.heap.get(br)) {
            (HeapObj::BigInt(x), HeapObj::BigInt(y)) => (x.clone(), y.clone()),
            _ => unreachable!(),
        };
        let res = match op {
            op::B_MINUS => ab.sub(&bb),
            op::B_CARET => ab.bitxor(&bb),
            op::B_AMPERSAND => ab.bitand(&bb),
            op::B_BAR => ab.bitor(&bb),
            op::B_ASTERISK => ab.mul(&bb),
            op::B_SLASH => match ab.div_rem(&bb) {
                Some((q, _)) => q,
                None => return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.range_error_proto, "RangeError", "Division by zero")),
            },
            op::B_PERCENT => match ab.div_rem(&bb) {
                Some((_, r)) => r,
                None => return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.range_error_proto, "RangeError", "Division by zero")),
            },
            op::B_ASTERISK_ASTERISK => match ab.pow(&bb) {
                Some(p) => p,
                None => return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.range_error_proto, "RangeError", "Exponent must be positive")),
            },
            op::B_LESS_THAN_LESS_THAN | op::B_GREATER_THAN_GREATER_THAN => {
                // `89` = `<<`, `85` = `>>`. Negative shift reverses direction.
                let is_right = (op == op::B_GREATER_THAN_GREATER_THAN) ^ bb.neg;
                let shift = if ab.is_zero() {
                    0
                } else if bb.limbs.len() > 1 {
                    if is_right {
                        return Ok(JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(
                            if ab.neg { JsBigInt::from_i64(-1) } else { JsBigInt::zero() }
                        ))));
                    }
                    return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.range_error_proto, "RangeError", "Maximum BigInt size exceeded"));
                } else {
                    bb.limbs.first().copied().unwrap_or(0) as usize
                };
                if is_right {
                    ab.shr_arith(shift)
                } else {
                    if !ab.is_zero() && shift > crate::bigint::MAX_SHIFT {
                        return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.range_error_proto, "RangeError", "Maximum BigInt size exceeded"));
                    }
                    ab.shl_bits(shift)
                }
            }
            op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN => return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "BigInts have no unsigned right shift, use >> instead")),
            _ => JsBigInt::zero(),
        };
        Ok(JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(res))))
    }
}
