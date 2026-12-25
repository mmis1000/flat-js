//! Operators

use super::*;

impl Vm {
    /// Unary and binary operators
    pub(super) fn op_operator(&mut self, op: i32) -> StepResult {
        let op_pc = self.pc;
        let mut pc = op_pc + 1;
        let mut sp = self.sp;
        let mut scope = self.scope;
        instruction_macros!($ self, pc, sp, scope);

        let mut done = false;
        loop {
            // `continue` in an opcode arm means "this instruction is finished".
            if done {
                sync_to_self!();
                return StepResult::Yielded;
            }
            done = true;

            match op {
                // 79: BPlus
                79 => {
                    ensure_primitive!(sp - 2, "default", op_pc);
                    ensure_primitive!(sp - 1, "default", op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    match self.js_add(a, b) {
                        Ok(v) => self.stack[sp - 1] = v,
                        Err(err) => handle_throw!(err),
                    }
                }
                // 80: BMinus
                80 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 80) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            match a.as_i32_unchecked().checked_sub(b.as_i32_unchecked()) {
                                Some(diff) => JsValue::from_i32(diff),
                                None => JsValue::from_f64(a.as_i32_unchecked() as f64 - b.as_i32_unchecked() as f64),
                            }
                        } else {
                            JsValue::from_f64(value_to_f64(a, &self.strings) - value_to_f64(b, &self.strings))
                        };
                    }
                }
                // 81: BCaret (^)
                81 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 81) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            JsValue::from_i32(a.as_i32_unchecked() ^ b.as_i32_unchecked())
                        } else {
                            JsValue::from_i32(to_int32_f64(value_to_f64(a, &self.strings)) ^ to_int32_f64(value_to_f64(b, &self.strings)))
                        };
                    }
                }
                // 82: BAmpersand (&)
                82 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 82) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            JsValue::from_i32(a.as_i32_unchecked() & b.as_i32_unchecked())
                        } else {
                            JsValue::from_i32(to_int32_f64(value_to_f64(a, &self.strings)) & to_int32_f64(value_to_f64(b, &self.strings)))
                        };
                    }
                }
                // 83: BBar (|)
                83 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 83) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            JsValue::from_i32(a.as_i32_unchecked() | b.as_i32_unchecked())
                        } else {
                            JsValue::from_i32(to_int32_f64(value_to_f64(a, &self.strings)) | to_int32_f64(value_to_f64(b, &self.strings)))
                        };
                    }
                }
                // 84: BGreaterThan (>)
                84 => {
                    ensure_primitive!(sp - 2, "number", op_pc);
                    ensure_primitive!(sp - 1, "number", op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    let res = if JsValue::both_int32(a, b) {
                        a.as_i32_unchecked() > b.as_i32_unchecked()
                    } else {
                        match self.relational_cmp(a, b) {
                            Ok(ord) => ord == Some(core::cmp::Ordering::Greater),
                            Err(err) => handle_throw!(err),
                        }
                    };
                    self.stack[sp - 1] = JsValue::from_bool(res);
                }
                // 85: BGreaterThanGreaterThan (>>)
                85 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 85) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        let ai = if a.is_int32() { a.as_i32_unchecked() } else { to_int32_f64(value_to_f64(a, &self.strings)) };
                        let bi = (if b.is_int32() { b.as_i32_unchecked() } else { to_int32_f64(value_to_f64(b, &self.strings)) } as u32) & 0x1F;
                        self.stack[sp - 1] = JsValue::from_i32(ai >> bi);
                    }
                }
                // 86: BGreaterThanGreaterThanGreaterThan (>>>)
                86 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 86) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        let au = (if a.is_int32() { a.as_i32_unchecked() } else { to_int32_f64(value_to_f64(a, &self.strings)) }) as u32;
                        let bi = (if b.is_int32() { b.as_i32_unchecked() } else { to_int32_f64(value_to_f64(b, &self.strings)) } as u32) & 0x1F;
                        self.stack[sp - 1] = JsValue::from_number((au >> bi) as f64);
                    }
                }
                // 87: BGreaterThanEquals (>=)
                87 => {
                    ensure_primitive!(sp - 2, "number", op_pc);
                    ensure_primitive!(sp - 1, "number", op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    let res = if JsValue::both_int32(a, b) {
                        a.as_i32_unchecked() >= b.as_i32_unchecked()
                    } else {
                        match self.relational_cmp(a, b) {
                            Ok(ord) => matches!(ord, Some(core::cmp::Ordering::Greater | core::cmp::Ordering::Equal)),
                            Err(err) => handle_throw!(err),
                        }
                    };
                    self.stack[sp - 1] = JsValue::from_bool(res);
                }
                // 88: BLessThan (<)
                88 => {
                    ensure_primitive!(sp - 2, "number", op_pc);
                    ensure_primitive!(sp - 1, "number", op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    let res = if JsValue::both_int32(a, b) {
                        a.as_i32_unchecked() < b.as_i32_unchecked()
                    } else {
                        match self.relational_cmp(a, b) {
                            Ok(ord) => ord == Some(core::cmp::Ordering::Less),
                            Err(err) => handle_throw!(err),
                        }
                    };
                    self.stack[sp - 1] = JsValue::from_bool(res);
                }
                // 89: BLessThanLessThan (<<)
                89 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 89) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        let ai = if a.is_int32() { a.as_i32_unchecked() } else { to_int32_f64(value_to_f64(a, &self.strings)) };
                        let bi = (if b.is_int32() { b.as_i32_unchecked() } else { to_int32_f64(value_to_f64(b, &self.strings)) } as u32) & 0x1F;
                        self.stack[sp - 1] = JsValue::from_i32(ai << bi);
                    }
                }
                // 90: BLessThanEquals (<=)
                90 => {
                    ensure_primitive!(sp - 2, "number", op_pc);
                    ensure_primitive!(sp - 1, "number", op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    let res = if JsValue::both_int32(a, b) {
                        a.as_i32_unchecked() <= b.as_i32_unchecked()
                    } else {
                        match self.relational_cmp(a, b) {
                            Ok(ord) => matches!(ord, Some(core::cmp::Ordering::Less | core::cmp::Ordering::Equal)),
                            Err(err) => handle_throw!(err),
                        }
                    };
                    self.stack[sp - 1] = JsValue::from_bool(res);
                }
                // 91: BEqualsEquals (==) | 93: BExclamationEquals (!=)
                91 | 93 => {
                    let a0 = self.stack[sp - 2];
                    let b0 = self.stack[sp - 1];
                    if a0.is_obj() && !b0.is_obj() && !b0.is_nullish() {
                        ensure_primitive!(sp - 2, "default", op_pc);
                    } else if b0.is_obj() && !a0.is_obj() && !a0.is_nullish() {
                        ensure_primitive!(sp - 1, "default", op_pc);
                    }
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    let eq = self.abstract_eq(a, b);
                    self.stack[sp - 1] = JsValue::from_bool(eq == (op == 91));
                }
                // 95: BAsterisk (*)
                95 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 95) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            let ai = a.as_i32_unchecked();
                            let bi = b.as_i32_unchecked();
                            if (ai == 0 && bi < 0) || (bi == 0 && ai < 0) {
                                JsValue::from_f64(-0.0)
                            } else {
                                match ai.checked_mul(bi) {
                                    Some(prod) => JsValue::from_i32(prod),
                                    None => JsValue::from_f64(ai as f64 * bi as f64),
                                }
                            }
                        } else {
                            JsValue::from_f64(value_to_f64(a, &self.strings) * value_to_f64(b, &self.strings))
                        };
                    }
                }
                // 96: BSlash (/)
                96 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 96) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = JsValue::from_f64(value_to_f64(a, &self.strings) / value_to_f64(b, &self.strings));
                    }
                }
                // 97: BPercent (%)
                97 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 97) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            let ai = a.as_i32_unchecked();
                            let bi = b.as_i32_unchecked();
                            if bi != 0 && !(ai == i32::MIN && bi == -1) && !(ai < 0 && ai % bi == 0) {
                                JsValue::from_i32(ai % bi)
                            } else {
                                JsValue::from_f64((ai as f64) % (bi as f64))
                            }
                        } else {
                            JsValue::from_f64(value_to_f64(a, &self.strings) % value_to_f64(b, &self.strings))
                        };
                    }
                }
                // 98: BAsteriskAsterisk (**)
                98 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 98) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        let af = value_to_f64(a, &self.strings);
                        let bf = value_to_f64(b, &self.strings);
                        let r = if bf == 0.0 {
                            1.0
                        } else if af.abs() == 1.0 && bf.is_infinite() {
                            f64::NAN
                        } else {
                            crate::value::js_pow(af, bf)
                        };
                        self.stack[sp - 1] = JsValue::from_number(r);
                    }
                }
                // 122: PrefixUnaryPlus (+)
                122 => {
                    ensure_primitive!(sp - 1, "number", op_pc);
                    let v = self.stack[sp - 1];
                    if v.is_bigint() || v.is_sym() {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Cannot convert a BigInt or Symbol value to a number",
                        );
                        handle_throw!(err);
                    }
                    if !v.is_number() {
                        self.stack[sp - 1] = JsValue::from_number(value_to_f64(v, &self.strings));
                    }
                }
                // 123: PrefixUnaryMinus (-)
                123 => {
                    ensure_primitive!(sp - 1, "number", op_pc);
                    let v = self.stack[sp - 1];
                    if let Some(br) = v.as_bigint() {
                        let neg = match self.heap.get(br) {
                            HeapObj::BigInt(bi) => bi.neg(),
                            _ => JsBigInt::zero(),
                        };
                        self.stack[sp - 1] = JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(neg)));
                    } else if v.is_sym() {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Cannot convert a Symbol value to a number",
                        );
                        handle_throw!(err);
                    } else {
                        self.stack[sp - 1] = if v.is_int32() {
                            let i = v.as_i32_unchecked();
                            if i == 0 {
                                JsValue::from_f64(-0.0)
                            } else if i == i32::MIN {
                                JsValue::from_f64(-(i as f64))
                            } else {
                                JsValue::from_i32(-i)
                            }
                        } else {
                            JsValue::from_f64(-value_to_f64(v, &self.strings))
                        };
                    }
                }
                // 125: PrefixTilde (~)
                125 => {
                    ensure_primitive!(sp - 1, "number", op_pc);
                    let v = self.stack[sp - 1];
                    if let Some(br) = v.as_bigint() {
                        let not = match self.heap.get(br) {
                            HeapObj::BigInt(bi) => bi.bitnot(),
                            _ => JsBigInt::zero(),
                        };
                        self.stack[sp - 1] = JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(not)));
                    } else if v.is_sym() {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Cannot convert a Symbol value to a number",
                        );
                        handle_throw!(err);
                    } else {
                        let i = if v.is_int32() { v.as_i32_unchecked() } else { to_int32_f64(value_to_f64(v, &self.strings)) };
                        self.stack[sp - 1] = JsValue::from_i32(!i);
                    }
                }
                _ => unreachable!(),
            }
        }
    }
}
