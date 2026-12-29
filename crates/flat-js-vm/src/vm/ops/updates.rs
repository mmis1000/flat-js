//! Compound assignments, `++` and `--`

use super::*;

#[test]
fn compound_writes_only_overwrite_present_elements() {
    let mut vm = Vm::new();
    let proto = vm.heap.alloc(HeapObj::Object(JsObject::new(None)));
    let array = JsArray::from_vec(vec![JsValue::EMPTY, JsValue::from_i32(4)], Some(proto));
    let target = JsValue::from_obj(vm.heap.alloc(HeapObj::Array(array)));
    vm.stack[..4].copy_from_slice(&[target, JsValue::from_i32(0), JsValue::from_i32(4), JsValue::from_i32(1)]);
    assert_eq!(vm.update_data(op::B_PLUS_EQUAL, 4, 0), None);
    assert!(!vm.fast_set(target, JsValue::from_i32(0), JsValue::TRUE, 0));
    vm.stack[1] = JsValue::from_i32(1);
    assert_eq!(vm.update_data(op::B_PLUS_EQUAL, 4, 0), Some(JsValue::from_i32(5)));
    let HeapObj::Array(a) = vm.heap.get(target.as_obj().unwrap()) else { unreachable!() };
    assert_eq!(a.get_present(0), None);
    assert_eq!(a.get_present(1), Some(JsValue::from_i32(5)));
}

impl Vm {
    // Keep the numeric representation of dynamic assignments. Subtraction
    // and multiplication here always produce a floating-point result.
    #[inline]
    fn property_arithmetic(op: i32, x: f64, y: f64) -> JsValue {
        match op {
            op::B_MINUS_EQUAL => JsValue::from_f64(x - y),
            op::B_SLASH_EQUAL => JsValue::from_f64(x / y),
            op::B_ASTERISK_EQUAL => JsValue::from_f64(x * y),
            op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL => {
                let au = to_uint32_f64(x);
                let bu = to_uint32_f64(y) & 0x1F;
                JsValue::from_number((au >> bu) as f64)
            }
            _ => unreachable!(),
        }
    }

    /// The reference and old value were evaluated before the RHS. Only
    /// attempt a write that can finish without another call or conversion.
    #[inline(never)]
    pub(in crate::vm) fn update_data(&mut self, op: i32, sp: usize, pc: usize) -> Option<JsValue> {
        let (target, key, a, b) = (self.stack[sp - 4], self.stack[sp - 3], self.stack[sp - 2], self.stack[sp - 1]);
        let r = target.as_obj()?;
        if !a.is_number_bool_or_nullish() || !b.is_number_bool_or_nullish() || r == self.realm.global_obj {
            return None;
        }
        let result = if op == op::B_PLUS_EQUAL {
            fast_number_binop(op::B_PLUS, a, b)?
        } else {
            Self::property_arithmetic(op, a.to_f64(), b.to_f64())
        };
        let written = match self.heap.get(r) {
            // The RHS may have deleted the element. Let set_element look
            // up that specific key instead of scanning prototype indices.
            HeapObj::Array(_) if key.is_int32() => {
                let i = usize::try_from(key.as_i32_unchecked()).ok()?;
                self.heap.overwrite_dense(r, i, result)
            }
            HeapObj::Object(_) | HeapObj::TypedArray(_) => self.fast_set(target, key, result, pc),
            _ => false,
        };
        written.then_some(result)
    }

    /// Compound assignments, `++` and `--`
    pub(super) fn op_update(&mut self, op: i32) -> StepResult {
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
                // Dynamic compound assignments
                op::B_PLUS_EQUAL | op::B_MINUS_EQUAL | op::B_SLASH_EQUAL | op::B_ASTERISK_EQUAL
                | op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL => {
                    if op == op::B_PLUS_EQUAL {
                        ensure_primitive!(sp - 2, "default", op_pc);
                        ensure_primitive!(sp - 1, "default", op_pc);
                    } else {
                        ensure_numeric!(sp - 2, op_pc);
                        ensure_numeric!(sp - 1, op_pc);
                    }
                    sp -= 4;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let a = self.stack[sp + 2];
                    let b = self.stack[sp + 3];
                    let res = if op == op::B_PLUS_EQUAL {
                        match self.js_add(a, b) {
                            Ok(v) => v,
                            Err(err) => handle_throw!(err),
                        }
                    } else if a.is_bigint() || b.is_bigint() {
                        let bi_op = match op {
                            op::B_MINUS_EQUAL => op::B_MINUS,
                            op::B_SLASH_EQUAL => op::B_SLASH,
                            op::B_ASTERISK_EQUAL => op::B_ASTERISK,
                            op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL => {
                                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "BigInts have no unsigned right shift, use >> instead");
                                handle_throw!(err);
                            }
                            _ => unreachable!(),
                        };
                        match self.bigint_binop(a, b, bi_op) {
                            Ok(v) => v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        Self::property_arithmetic(op, value_to_f64(a, &self.strings), value_to_f64(b, &self.strings))
                    };
                    match self.set_property_or_env(target, key, res, false) {
                        Ok(PropSet::Done) => {
                            self.stack[sp] = res;
                            sp += 1;
                        }
                        Ok(PropSet::Setter(setter, recv, sval)) => {
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 2);
                            self.stack[arg_start] = sval;
                            sp = arg_start + 1;
                            let saved_flen = self.frames.len();
                            sync_to_self!();
                            match self.invoke_framed(
                                JsValue::from_obj(setter),
                                recv,
                                arg_start,
                                1,
                                arg_start,
                            ) {
                                CallOutcome::EnteredFrame => {
                                    if let Some(f) = self.frames.get_mut(saved_flen) {
                                        if f.kind == FrameType::Normal {
                                            f.kind = FrameType::OverrideReturn(res);
                                        }
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    self.stack[arg_start] = res;
                                    self.sp = arg_start + 1;
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropSet::ProxyTrap { trap, handler, target: pt, key: pk, val: pv, receiver }) => {
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 5);
                            self.stack[arg_start] = JsValue::from_obj(pt);
                            self.stack[arg_start + 1] = pk;
                            self.stack[arg_start + 2] = pv;
                            self.stack[arg_start + 3] = receiver;
                            sp = arg_start + 4;
                            let saved_flen = self.frames.len();
                            sync_to_self!();
                            match self.invoke_framed(
                                JsValue::from_obj(trap),
                                JsValue::from_obj(handler),
                                arg_start,
                                4,
                                arg_start,
                            ) {
                                CallOutcome::EnteredFrame => {
                                    if let Some(f) = self.frames.get_mut(saved_flen) {
                                        if f.kind == FrameType::Normal {
                                            f.kind = FrameType::OverrideReturn(res);
                                        }
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    self.stack[arg_start] = res;
                                    self.sp = arg_start + 1;
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropSet::WithProxyHas { wo, name, has_hook, val }) => {
                            let ret_dst = sp;
                            let wu = WithUnscopablesCont {
                                wo,
                                name,
                                env_parent: None,
                                stage: WithStage::HasBeforeSet,
                                lookup_for: WithUse::Set,
                                update_op: None,
                                set_val: val,
                                set_result_val: res,
                                ret_dst,
                                next_pc: pc,
                                caller: Caller { scope, ..self.save_caller() },
                            };
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 3);
                            self.stack[arg_start] = JsValue::from_obj(wo);
                            self.stack[arg_start + 1] = JsValue::from_str(name);
                            sp = arg_start + 2;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_framed(JsValue::from_obj(has_hook), JsValue::UNDEFINED, arg_start, 2, ret_dst) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let gv = self.stack[ret_dst];
                                    self.resume_with_unscopables_cont(wu, gv);
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Err(err) => handle_throw!(err),
                    }
                }
                // Static compound assignments
                op::B_PLUS_EQUAL_STATIC | op::B_PLUS_EQUAL_STATIC_UNCHECKED | op::B_MINUS_EQUAL_STATIC
                | op::B_MINUS_EQUAL_STATIC_UNCHECKED | op::B_SLASH_EQUAL_STATIC
                | op::B_SLASH_EQUAL_STATIC_UNCHECKED | op::B_ASTERISK_EQUAL_STATIC
                | op::B_ASTERISK_EQUAL_STATIC_UNCHECKED
                | op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL_STATIC
                | op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL_STATIC_UNCHECKED => {
                    if matches!(op, op::B_PLUS_EQUAL_STATIC | op::B_PLUS_EQUAL_STATIC_UNCHECKED) {
                        ensure_primitive!(sp - 2, "default", op_pc);
                        ensure_primitive!(sp - 1, "default", op_pc);
                    } else {
                        ensure_numeric!(sp - 2, op_pc);
                        ensure_numeric!(sp - 1, op_pc);
                    }
                    let b = self.stack[sp - 1];
                    let a = self.stack[sp - 2];
                    let idx = self.stack[sp - 3].to_i32_fast() as usize;
                    let depth = self.stack[sp - 4].to_i32_fast() as u32;
                    sp -= 4;

                    let res = if matches!(op, op::B_PLUS_EQUAL_STATIC | op::B_PLUS_EQUAL_STATIC_UNCHECKED) {
                        match self.js_add(a, b) {
                            Ok(v) => v,
                            Err(err) => handle_throw!(err),
                        }
                    } else if a.is_bigint() || b.is_bigint() {
                        let bi_op = match op {
                            op::B_MINUS_EQUAL_STATIC | op::B_MINUS_EQUAL_STATIC_UNCHECKED => op::B_MINUS,
                            op::B_SLASH_EQUAL_STATIC | op::B_SLASH_EQUAL_STATIC_UNCHECKED => op::B_SLASH,
                            op::B_ASTERISK_EQUAL_STATIC | op::B_ASTERISK_EQUAL_STATIC_UNCHECKED => op::B_ASTERISK,
                            op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL_STATIC
                            | op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL_STATIC_UNCHECKED => {
                                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "BigInts have no unsigned right shift, use >> instead");
                                handle_throw!(err);
                            }
                            _ => unreachable!(),
                        };
                        match self.bigint_binop(a, b, bi_op) {
                            Ok(v) => v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        match op {
                            op::B_MINUS_EQUAL_STATIC | op::B_MINUS_EQUAL_STATIC_UNCHECKED => {
                                if JsValue::both_int32(a, b) {
                                    match a.as_i32_unchecked().checked_sub(b.as_i32_unchecked()) {
                                        Some(v) => JsValue::from_i32(v),
                                        None => JsValue::from_f64(a.as_i32_unchecked() as f64 - b.as_i32_unchecked() as f64),
                                    }
                                } else {
                                    JsValue::from_f64(value_to_f64(a, &self.strings) - value_to_f64(b, &self.strings))
                                }
                            }
                            op::B_SLASH_EQUAL_STATIC | op::B_SLASH_EQUAL_STATIC_UNCHECKED => JsValue::from_f64(value_to_f64(a, &self.strings) / value_to_f64(b, &self.strings)),
                            op::B_ASTERISK_EQUAL_STATIC | op::B_ASTERISK_EQUAL_STATIC_UNCHECKED => JsValue::from_f64(value_to_f64(a, &self.strings) * value_to_f64(b, &self.strings)),
                            op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL_STATIC
                            | op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL_STATIC_UNCHECKED => {
                                let au = to_uint32_f64(value_to_f64(a, &self.strings));
                                let bu = to_uint32_f64(value_to_f64(b, &self.strings)) & 0x1F;
                                JsValue::from_number((au >> bu) as f64)
                            }
                            _ => unreachable!(),
                        }
                    };

                    let env_ref = if depth == 0 { scope } else { self.heap.env_outer(scope, depth) };
                    let checked = matches!(op, op::B_PLUS_EQUAL_STATIC | op::B_MINUS_EQUAL_STATIC | op::B_SLASH_EQUAL_STATIC | op::B_ASTERISK_EQUAL_STATIC | op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL_STATIC);
                    let env = self.heap.get_env_mut(env_ref);
                    let flags = if checked { env.get_flag(idx) } else { 0 };
                    if flags & SLOT_FROZEN != 0 || (flags & SLOT_FN_NAME != 0 && self.strict) {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Assignment to constant variable.",
                        );
                        handle_throw!(err);
                    }
                    if flags & SLOT_FN_NAME == 0 {
                        env.set_slot(idx, res);
                    }
                    self.stack[sp] = res;
                    sp += 1;
                }
                // Dynamic ++ / -- (postfix & prefix)
                op::POST_FIX_MINUS_MINUS | op::POST_FIX_PLUS_PLUS | op::PREFIX_PLUS_PLUS
                | op::PREFIX_MINUS_MINUS => {
                    let target_peek = self.stack[sp - 2];
                    let is_env = target_peek.as_obj().map_or(false, |r| matches!(self.heap.get(r), HeapObj::Env(_)));
                    if !target_peek.is_nullish() && !is_env && self.is_coercible_key(self.stack[sp - 1]) {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 1, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 2;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let uc = UpdateOpCont {
                        is_static: false,
                        is_inc: op::is_increment(op),
                        is_post: op::is_postfix(op),
                        checked: false,
                        stage: UpdateStage::Get,
                        target,
                        key,
                        result_val: JsValue::UNDEFINED,
                        ret_dst: sp,
                        next_pc: pc,
                        caller: Caller { scope, ..self.save_caller() },
                    };
                    sync_to_self!();
                    match self.start_dynamic_update_op(uc) {
                        CoerceOutcome::Ready | CoerceOutcome::Called => {
                            sync_from_self!();
                            continue;
                        }
                        CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                        CoerceOutcome::Throw(err) => {
                            sync_from_self!();
                            handle_throw!(err);
                        }
                    }
                }
                // Static ++ / -- (postfix & prefix)
                op::POST_FIX_MINUS_MINUS_STATIC | op::POST_FIX_MINUS_MINUS_STATIC_UNCHECKED
                | op::POST_FIX_PLUS_PLUS_STATIC | op::POST_FIX_PLUS_PLUS_STATIC_UNCHECKED
                | op::PREFIX_PLUS_PLUS_STATIC | op::PREFIX_PLUS_PLUS_STATIC_UNCHECKED
                | op::PREFIX_MINUS_MINUS_STATIC | op::PREFIX_MINUS_MINUS_STATIC_UNCHECKED => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    sp -= 2;
                    let env_ref = if depth == 0 { scope } else { self.heap.env_outer(scope, depth) };
                    let checked = matches!(op, op::POST_FIX_MINUS_MINUS_STATIC | op::POST_FIX_PLUS_PLUS_STATIC | op::PREFIX_PLUS_PLUS_STATIC | op::PREFIX_MINUS_MINUS_STATIC);
                    let is_inc = matches!(op, op::POST_FIX_PLUS_PLUS_STATIC | op::POST_FIX_PLUS_PLUS_STATIC_UNCHECKED | op::PREFIX_PLUS_PLUS_STATIC | op::PREFIX_PLUS_PLUS_STATIC_UNCHECKED);
                    let is_post = matches!(op, op::POST_FIX_MINUS_MINUS_STATIC | op::POST_FIX_MINUS_MINUS_STATIC_UNCHECKED | op::POST_FIX_PLUS_PLUS_STATIC | op::POST_FIX_PLUS_PLUS_STATIC_UNCHECKED);

                    let old = self.heap.get_env(env_ref).get_slot(idx);
                    if old.is_empty() {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.reference_error_proto,
                            "ReferenceError",
                            "Cannot access variable before initialization",
                        );
                        handle_throw!(err);
                    }
                    if old.is_int32() {
                        let env = self.heap.get_env_mut(env_ref);
                        if checked && (env.get_flag(idx) & SLOT_FROZEN) != 0 {
                            let err = make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.type_error_proto,
                                "TypeError",
                                "Assignment to constant variable.",
                            );
                            handle_throw!(err);
                        }
                        let oi = old.as_i32_unchecked();
                        let next = if is_inc {
                            oi.checked_add(1).map_or_else(|| JsValue::from_f64(oi as f64 + 1.0), JsValue::from_i32)
                        } else {
                            oi.checked_sub(1).map_or_else(|| JsValue::from_f64(oi as f64 - 1.0), JsValue::from_i32)
                        };
                        env.set_slot(idx, next);
                        self.stack[sp] = if is_post { old } else { next };
                        sp += 1;
                    } else {
                        let uc = UpdateOpCont {
                            is_static: true,
                            is_inc,
                            is_post,
                            checked,
                            stage: UpdateStage::Get,
                            target: JsValue::from_obj(env_ref),
                            key: JsValue::from_i32(idx as i32),
                            result_val: JsValue::UNDEFINED,
                            ret_dst: sp,
                            next_pc: pc,
                            caller: Caller { scope, ..self.save_caller() },
                        };
                        sync_to_self!();
                        match self.drive_update_op_with_old(uc, old) {
                            CoerceOutcome::Ready | CoerceOutcome::Called => {
                                sync_from_self!();
                                continue;
                            }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => {
                                sync_from_self!();
                                handle_throw!(err);
                            }
                        }
                    }
                }
                _ => unreachable!(),
            }
        }
    }
}
