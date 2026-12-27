//! Compound assignments, `++` and `--` on properties

use super::*;

impl Vm {
    pub(super) fn restore_update_op_caller(&mut self, uc: &UpdateOpCont) {
        self.restore_caller(uc.caller);
        self.pc = uc.next_pc;
        self.sp = uc.ret_dst;
    }

    pub(super) fn start_dynamic_update_op(&mut self, uc: UpdateOpCont) -> CoerceOutcome {
        let target = uc.target;
        self.update_after_reading(uc, target)
    }

    /// An update of a name that is a property of `wo`, the object of a `with` statement
    pub(super) fn start_with_update_op(&mut self, mut uc: UpdateOpCont, wo: GcRef) -> CoerceOutcome {
        // The write looks once more whether the object still has the property, which it does for such an environment
        uc.target = JsValue::from_obj(self.heap.alloc(HeapObj::Env(JsEnv::new_with_obj(None, wo))));
        self.update_after_reading(uc, JsValue::from_obj(wo))
    }

    fn update_after_reading(&mut self, mut uc: UpdateOpCont, source: JsValue) -> CoerceOutcome {
        match self.get_property_or_env(source, uc.key) {
            Ok(PropGet::Value(v)) => self.drive_update_op_with_old(uc, v),
            Ok(PropGet::Getter(getter, recv)) => {
                uc.stage = UpdateStage::Get;
                let slot = uc.ret_dst;
                self.ensure_stack(slot + 1);
                self.sp = slot;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::UpdateOp(uc));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        CoerceOutcome::Called
                    }
                    CallOutcome::Returned => {
                        let v = self.stack[slot];
                        self.drive_update_op_with_old(uc, v)
                    }
                    CallOutcome::HostCall(id) => CoerceOutcome::HostCall(id),
                    CallOutcome::CompileRequest => CoerceOutcome::CompileRequest,
                    CallOutcome::Throw(err) => {
                        self.restore_update_op_caller(&uc);
                        CoerceOutcome::Throw(err)
                    }
                }
            }
            Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver, .. }) => {
                uc.stage = UpdateStage::Get;
                let slot = uc.ret_dst;
                self.ensure_stack(slot + 4);
                self.stack[slot] = JsValue::from_obj(target);
                self.stack[slot + 1] = key;
                self.stack[slot + 2] = receiver;
                self.sp = slot + 3;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), slot, 3, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::UpdateOp(uc));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        CoerceOutcome::Called
                    }
                    CallOutcome::Returned => {
                        let v = self.stack[slot];
                        self.drive_update_op_with_old(uc, v)
                    }
                    CallOutcome::HostCall(id) => CoerceOutcome::HostCall(id),
                    CallOutcome::CompileRequest => CoerceOutcome::CompileRequest,
                    CallOutcome::Throw(err) => {
                        self.restore_update_op_caller(&uc);
                        CoerceOutcome::Throw(err)
                    }
                }
            }
            Ok(PropGet::WithUnscopables { wo, name, env_parent, getter, recv, stage }) => {
                let update_op = Some(match (uc.is_post, uc.is_inc) {
                    (true, false) => op::POST_FIX_MINUS_MINUS,
                    (true, true) => op::POST_FIX_PLUS_PLUS,
                    (false, true) => op::PREFIX_PLUS_PLUS,
                    (false, false) => op::PREFIX_MINUS_MINUS,
                });
                let wu = WithUnscopablesCont {
                    wo,
                    name,
                    env_parent,
                    stage,
                    lookup_for: WithUse::Get,
                    update_op,
                    set_val: JsValue::UNDEFINED,
                    set_result_val: JsValue::UNDEFINED,
                    ret_dst: uc.ret_dst,
                    next_pc: uc.next_pc,
                    caller: uc.caller,
                };
                let arg_start = uc.ret_dst;
                let argc = if matches!(stage, WithStage::HasBinding | WithStage::HasBeforeGet) {
                    self.ensure_stack(arg_start + 3);
                    self.stack[arg_start] = JsValue::from_obj(wo);
                    self.stack[arg_start + 1] = JsValue::from_str(name);
                    self.sp = arg_start + 2;
                    2
                } else {
                    self.sp = arg_start;
                    0
                };
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, argc, uc.ret_dst, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::WithUnscopables(wu));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        CoerceOutcome::Called
                    }
                    CallOutcome::Returned => {
                        let v = self.stack[uc.ret_dst];
                        self.resume_with_unscopables_cont(wu, v);
                        CoerceOutcome::Called
                    }
                    CallOutcome::HostCall(id) => CoerceOutcome::HostCall(id),
                    CallOutcome::CompileRequest => CoerceOutcome::CompileRequest,
                    CallOutcome::Throw(err) => {
                        self.restore_update_op_caller(&uc);
                        CoerceOutcome::Throw(err)
                    }
                }
            }
            Err(err) => {
                self.restore_update_op_caller(&uc);
                CoerceOutcome::Throw(err)
            }
        }
    }

    pub(super) fn drive_update_op_with_old(&mut self, uc: UpdateOpCont, old: JsValue) -> CoerceOutcome {
        if old.is_obj() {
            let tp = ToPrimitiveCont {
                orig: old,
                hint: Hint::Number,
                stage: TP_STAGE_GET_EXOTIC,
                slot: uc.ret_dst,
                op_pc: uc.next_pc,
                saved_sp: uc.ret_dst,
                caller: uc.caller,
                then_update: Some(Box::new(uc)),
            };
            self.drive_to_primitive_from_step(tp, TP_STAGE_GET_EXOTIC, None)
        } else {
            self.finish_update_op_with_prim(uc, old)
        }
    }

    pub(super) fn finish_update_op_with_prim(&mut self, mut uc: UpdateOpCont, prim: JsValue) -> CoerceOutcome {
        self.restore_update_op_caller(&uc);
        let (old_num, next) = if prim.is_sym() {
            let err = make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Cannot convert a Symbol value to a number",
            );
            return CoerceOutcome::Throw(err);
        } else if let Some(br) = prim.as_bigint() {
            let one = JsBigInt::from_i64(1);
            let res_bi = if let HeapObj::BigInt(bi) = self.heap.get(br) {
                if uc.is_inc { bi.add(&one) } else { bi.sub(&one) }
            } else {
                JsBigInt::zero()
            };
            let next_val = JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(res_bi)));
            (prim, next_val)
        } else if prim.is_int32() {
            let oi = prim.as_i32_unchecked();
            let n = if uc.is_inc {
                oi.checked_add(1).map_or_else(|| JsValue::from_f64(oi as f64 + 1.0), JsValue::from_i32)
            } else {
                oi.checked_sub(1).map_or_else(|| JsValue::from_f64(oi as f64 - 1.0), JsValue::from_i32)
            };
            (prim, n)
        } else {
            let of = value_to_f64(prim, &self.strings);
            let delta = if uc.is_inc { 1.0 } else { -1.0 };
            (JsValue::from_number(of), JsValue::from_number(of + delta))
        };
        uc.result_val = if uc.is_post { old_num } else { next };
        if uc.is_static {
            let env_ref = uc.target.as_obj().unwrap();
            let idx = uc.key.to_i32_fast() as usize;
            let is_frozen = uc.checked && (self.heap.get_env(env_ref).get_flag(idx) & SLOT_FROZEN) != 0;
            if is_frozen {
                let err = make_error_obj(
                    &mut self.heap,
                    &mut self.strings,
                    &self.wk,
                    self.realm.type_error_proto,
                    "TypeError",
                    "Assignment to constant variable.",
                );
                return CoerceOutcome::Throw(err);
            }
            self.heap.get_env_mut(env_ref).set_slot(idx, next);
            self.ensure_stack(uc.ret_dst + 1);
            self.stack[uc.ret_dst] = uc.result_val;
            self.sp = uc.ret_dst + 1;
            return CoerceOutcome::Called;
        }
        match self.set_property_or_env(uc.target, uc.key, next, false) {
            Ok(PropSet::Done) => {
                self.ensure_stack(uc.ret_dst + 1);
                self.stack[uc.ret_dst] = uc.result_val;
                self.sp = uc.ret_dst + 1;
                CoerceOutcome::Called
            }
            Ok(PropSet::Setter(setter, recv, val)) => {
                uc.stage = UpdateStage::Set;
                let slot = uc.ret_dst;
                self.ensure_stack(slot + 2);
                self.stack[slot] = val;
                self.sp = slot + 1;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(setter), recv, slot, 1, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::UpdateOp(uc));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        CoerceOutcome::Called
                    }
                    CallOutcome::Returned => {
                        self.restore_update_op_caller(&uc);
                        self.ensure_stack(uc.ret_dst + 1);
                        self.stack[uc.ret_dst] = uc.result_val;
                        self.sp = uc.ret_dst + 1;
                        CoerceOutcome::Called
                    }
                    CallOutcome::HostCall(id) => CoerceOutcome::HostCall(id),
                    CallOutcome::CompileRequest => CoerceOutcome::CompileRequest,
                    CallOutcome::Throw(err) => {
                        self.restore_update_op_caller(&uc);
                        CoerceOutcome::Throw(err)
                    }
                }
            }
            Ok(PropSet::ProxyTrap { trap, handler, target, key, val, receiver }) => {
                uc.stage = UpdateStage::ProxySet;
                let slot = uc.ret_dst;
                self.ensure_stack(slot + 5);
                self.stack[slot] = JsValue::from_obj(target);
                self.stack[slot + 1] = key;
                self.stack[slot + 2] = val;
                self.stack[slot + 3] = receiver;
                self.sp = slot + 4;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), slot, 4, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::UpdateOp(uc));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        CoerceOutcome::Called
                    }
                    CallOutcome::Returned => {
                        let trap_ret = self.stack[slot];
                        self.restore_update_op_caller(&uc);
                        if !self.is_truthy(trap_ret) && uc.caller.strict {
                            let err = make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.type_error_proto,
                                "TypeError",
                                "'set' on proxy: trap returned falsy",
                            );
                            return CoerceOutcome::Throw(err);
                        }
                        self.ensure_stack(uc.ret_dst + 1);
                        self.stack[uc.ret_dst] = uc.result_val;
                        self.sp = uc.ret_dst + 1;
                        CoerceOutcome::Called
                    }
                    CallOutcome::HostCall(id) => CoerceOutcome::HostCall(id),
                    CallOutcome::CompileRequest => CoerceOutcome::CompileRequest,
                    CallOutcome::Throw(err) => {
                        self.restore_update_op_caller(&uc);
                        CoerceOutcome::Throw(err)
                    }
                }
            }
            Ok(PropSet::WithProxyHas { wo, name, has_hook, val }) => {
                let wu = WithUnscopablesCont {
                    wo,
                    name,
                    env_parent: None,
                    stage: WithStage::HasBeforeSet,
                    lookup_for: WithUse::Set,
                    update_op: None,
                    set_val: val,
                    set_result_val: uc.result_val,
                    ret_dst: uc.ret_dst,
                    next_pc: uc.next_pc,
                    caller: uc.caller,
                };
                let slot = uc.ret_dst;
                self.ensure_stack(slot + 3);
                self.stack[slot] = JsValue::from_obj(wo);
                self.stack[slot + 1] = JsValue::from_str(name);
                self.sp = slot + 2;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(has_hook), JsValue::UNDEFINED, slot, 2, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::WithUnscopables(wu));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        CoerceOutcome::Called
                    }
                    CallOutcome::Returned => {
                        let vv = self.stack[slot];
                        self.resume_with_unscopables_cont(wu, vv);
                        CoerceOutcome::Called
                    }
                    CallOutcome::HostCall(id) => CoerceOutcome::HostCall(id),
                    CallOutcome::CompileRequest => CoerceOutcome::CompileRequest,
                    CallOutcome::Throw(err) => {
                        self.restore_update_op_caller(&uc);
                        CoerceOutcome::Throw(err)
                    }
                }
            }
            Err(err) => CoerceOutcome::Throw(err),
        }
    }

    pub(super) fn resume_update_op(&mut self, uc: UpdateOpCont, ret_val: JsValue) {
        match uc.stage {
            UpdateStage::Get => {
                if let CoerceOutcome::Throw(err) = self.drive_update_op_with_old(uc, ret_val) {
                    if !self.throw_value(err) {
                        self.last_error = err;
                    }
                }
            }
            UpdateStage::Set => {
                self.restore_update_op_caller(&uc);
                self.ensure_stack(uc.ret_dst + 1);
                self.stack[uc.ret_dst] = uc.result_val;
                self.sp = uc.ret_dst + 1;
            }
            UpdateStage::ProxySet => {
                self.restore_update_op_caller(&uc);
                if !self.is_truthy(ret_val) && uc.caller.strict {
                    let err = make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "'set' on proxy: trap returned falsy",
                    );
                    if !self.throw_value(err) {
                        self.last_error = err;
                    }
                    return;
                }
                self.ensure_stack(uc.ret_dst + 1);
                self.stack[uc.ret_dst] = uc.result_val;
                self.sp = uc.ret_dst + 1;
            }
        }
    }
}
