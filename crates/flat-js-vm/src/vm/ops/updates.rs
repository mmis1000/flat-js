//! Compound assignments, `++` and `--`

use super::*;

impl Vm {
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
                // 99, 102, 105, 108, 111: Dynamic compound assignments
                99 | 102 | 105 | 108 | 111 => {
                    if op == 99 {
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
                    let res = if op == 99 {
                        match self.js_add(a, b) {
                            Ok(v) => v,
                            Err(err) => handle_throw!(err),
                        }
                    } else if a.is_bigint() || b.is_bigint() {
                        let bi_op = match op {
                            102 => 80,
                            105 => 96,
                            108 => 95,
                            111 => {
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
                            102 => JsValue::from_f64(value_to_f64(a, &self.strings) - value_to_f64(b, &self.strings)),
                            105 => JsValue::from_f64(value_to_f64(a, &self.strings) / value_to_f64(b, &self.strings)),
                            108 => JsValue::from_f64(value_to_f64(a, &self.strings) * value_to_f64(b, &self.strings)),
                            111 => {
                                let au = to_uint32_f64(value_to_f64(a, &self.strings));
                                let bu = to_uint32_f64(value_to_f64(b, &self.strings)) & 0x1F;
                                JsValue::from_number((au >> bu) as f64)
                            }
                            _ => unreachable!(),
                        }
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
                            match self.invoke_callable(
                                JsValue::from_obj(setter),
                                recv,
                                arg_start,
                                1,
                                arg_start,
                                INVOKE_APPLY,
                                false,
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
                            match self.invoke_callable(
                                JsValue::from_obj(trap),
                                JsValue::from_obj(handler),
                                arg_start,
                                4,
                                arg_start,
                                INVOKE_APPLY,
                                false,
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
                                stage: 4,
                                resolve_mode: 3,
                                update_op: 0,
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
                            match self.invoke_callable(JsValue::from_obj(has_hook), JsValue::UNDEFINED, arg_start, 2, ret_dst, INVOKE_APPLY, false) {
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
                // 100, 101, 103, 104, 106, 107, 109, 110, 112, 113: Static compound assignments
                100 | 101 | 103 | 104 | 106 | 107 | 109 | 110 | 112 | 113 => {
                    if matches!(op, 100 | 101) {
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

                    let res = if matches!(op, 100 | 101) {
                        match self.js_add(a, b) {
                            Ok(v) => v,
                            Err(err) => handle_throw!(err),
                        }
                    } else if a.is_bigint() || b.is_bigint() {
                        let bi_op = match op {
                            103 | 104 => 80,
                            106 | 107 => 96,
                            109 | 110 => 95,
                            112 | 113 => {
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
                            103 | 104 => {
                                if JsValue::both_int32(a, b) {
                                    match a.as_i32_unchecked().checked_sub(b.as_i32_unchecked()) {
                                        Some(v) => JsValue::from_i32(v),
                                        None => JsValue::from_f64(a.as_i32_unchecked() as f64 - b.as_i32_unchecked() as f64),
                                    }
                                } else {
                                    JsValue::from_f64(value_to_f64(a, &self.strings) - value_to_f64(b, &self.strings))
                                }
                            }
                            106 | 107 => JsValue::from_f64(value_to_f64(a, &self.strings) / value_to_f64(b, &self.strings)),
                            109 | 110 => JsValue::from_f64(value_to_f64(a, &self.strings) * value_to_f64(b, &self.strings)),
                            112 | 113 => {
                                let au = to_uint32_f64(value_to_f64(a, &self.strings));
                                let bu = to_uint32_f64(value_to_f64(b, &self.strings)) & 0x1F;
                                JsValue::from_number((au >> bu) as f64)
                            }
                            _ => unreachable!(),
                        }
                    };

                    let env_ref = if depth == 0 { scope } else { self.heap.env_outer(scope, depth) };
                    let checked = matches!(op, 100 | 103 | 106 | 109 | 112);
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
                    env.set_slot(idx, res);
                    self.stack[sp] = res;
                    sp += 1;
                }
                // 116, 119, 126, 129: Dynamic ++ / -- (postfix & prefix)
                116 | 119 | 126 | 129 => {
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
                        is_inc: op == 119 || op == 126,
                        is_post: op == 116 || op == 119,
                        checked: false,
                        stage: 0,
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
                // 117, 118, 120, 121, 127, 128, 130, 131: Static ++ / -- (postfix & prefix)
                117 | 118 | 120 | 121 | 127 | 128 | 130 | 131 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    sp -= 2;
                    let env_ref = if depth == 0 { scope } else { self.heap.env_outer(scope, depth) };
                    let checked = matches!(op, 117 | 120 | 127 | 130);
                    let is_inc = matches!(op, 120 | 121 | 127 | 128);
                    let is_post = matches!(op, 117 | 118 | 120 | 121);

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
                            stage: 0,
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
