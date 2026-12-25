//! Variables and `with`

use super::*;

impl Vm {
    /// Reading, writing and declaring variables, and `with`
    pub(super) fn op_variable(&mut self, op: i32) -> StepResult {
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
                // 14: EnterWith
                14 => {
                    sp -= 1;
                    let val = self.stack[sp];
                    if val.is_nullish() {
                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object");
                        handle_throw!(err);
                    }
                    let obj_ref = if let Some(r) = val.as_obj() {
                        r
                    } else {
                        self.heap.alloc(HeapObj::Object(JsObject::new_boxed(Some(self.realm.object_proto), val)))
                    };
                    scope = self.heap.alloc(HeapObj::Env(JsEnv::new_with_obj(Some(scope), obj_ref)));
                }
                // 22: GetStatic | 23: GetStaticKeepCtx | 24: GetStaticUnchecked | 25: GetStaticUncheckedKeepCtx
                22 | 23 | 24 | 25 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    let env_ref = if depth == 0 {
                        scope
                    } else {
                        self.heap.env_outer(scope, depth)
                    };
                    let env = self.heap.get_env(env_ref);
                    if (op == 22 || op == 23) && (env.get_flag(idx) & SLOT_TDZ) != 0 {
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
                    let val = env.get_slot(idx);
                    if (op == 22 || op == 23) && val.is_empty() {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.reference_error_proto,
                            "ReferenceError",
                            "Must call super constructor in derived class before accessing 'this' or returning from derived constructor",
                        );
                        handle_throw!(err);
                    }
                    if op == 22 || op == 24 {
                        sp -= 2;
                    }
                    self.stack[sp] = val;
                    sp += 1;
                }
                // 26: SetInitialized
                26 => {
                    sp -= 3;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let val = self.stack[sp + 2];
                    if let Err(err) = self.set_property_or_env(target, key, val, true) {
                        handle_throw!(err);
                    }
                    self.stack[sp] = val;
                    sp += 1;
                }
                // 27: SetInitializedStatic | 29: SetStatic | 30: SetStaticUnchecked
                27 | 29 | 30 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    sp -= 2;
                    let val = self.stack[sp - 1];
                    let env_ref = if depth == 0 {
                        scope
                    } else {
                        self.heap.env_outer(scope, depth)
                    };
                    let env = self.heap.get_env_mut(env_ref);
                    let mut sync_global_name: Option<StrRef> = None;
                    if op == 27 {
                        env.set_flag(idx, env.get_flag(idx) & !SLOT_TDZ);
                        env.set_slot(idx, val);
                        if env_ref == self.root_env && (env.get_flag(idx) & SLOT_VAR) != 0 {
                            sync_global_name = Some(env.names()[idx]);
                        }
                    } else if op == 29 {
                        let f = env.get_flag(idx);
                        if (f & SLOT_TDZ) != 0 {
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
                        if (f & SLOT_FROZEN) != 0 {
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
                        if (f & SLOT_FN_NAME) != 0 {
                            if self.strict {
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
                        } else {
                            env.set_slot(idx, val);
                            if env_ref == self.root_env && (f & SLOT_VAR) != 0 {
                                sync_global_name = Some(env.names()[idx]);
                            }
                        }
                    } else {
                        env.set_slot(idx, val);
                        if env_ref == self.root_env && (env.get_flag(idx) & SLOT_VAR) != 0 {
                            sync_global_name = Some(env.names()[idx]);
                        }
                    }
                    if let Some(gname) = sync_global_name {
                        if let Some(props) = self.heap.own_props_mut(self.realm.global_obj) {
                            prop_list_set_data(props, PropKey::Str(gname), val);
                        }
                    }
                }
                // 37: ResolveScope | 38: ResolveScopeGetValue
                37 | 38 => {
                    let key = self.stack[sp - 1];
                    let target = self.stack[sp - 2];
                    if let Some(r) = target.as_obj() {
                        if matches!(self.heap.get(r), HeapObj::Env(_)) {
                            let name = self.to_str_key(key);
                            let base_slot = sp - 2;
                            let wu = WithUnscopablesCont {
                                wo: r,
                                name,
                                env_parent: None,
                                stage: 0,
                                resolve_mode: if op == 37 { 1 } else { 2 },
                                update_op: 0,
                                set_val: JsValue::UNDEFINED,
                                set_result_val: JsValue::UNDEFINED,
                                ret_dst: base_slot,
                                next_pc: pc,
                                caller: Caller { scope, ..self.save_caller() },
                            };
                            sync_to_self!();
                            self.continue_resolve_scope(Some(r), wu);
                            sync_from_self!();
                            if !self.last_error.is_undefined() {
                                let err = self.last_error;
                                self.last_error = JsValue::UNDEFINED;
                                return StepResult::Thrown(err);
                            }
                            continue;
                        }
                    }
                    let resolved = target;
                    self.stack[sp - 2] = resolved;
                    if op == 38 {
                        match self.get_property_or_env(resolved, key) {
                            Ok(PropGet::Value(val)) => {
                                self.stack[sp] = val;
                                sp += 1;
                            }
                            Ok(PropGet::Getter(getter, recv)) => {
                                let ret_dst = sp;
                                sync_to_self!();
                                match self.invoke_callable(
                                    JsValue::from_obj(getter),
                                    recv,
                                    ret_dst,
                                    0,
                                    ret_dst,
                                    INVOKE_APPLY,
                                    false,
                                ) {
                                    CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                }
                            }
                            Ok(PropGet::ProxyTrap { trap, handler, target: pt, key: pk, receiver }) => {
                                let ret_dst = sp;
                                self.ensure_stack(ret_dst + 4);
                                self.stack[ret_dst] = JsValue::from_obj(pt);
                                self.stack[ret_dst + 1] = pk;
                                self.stack[ret_dst + 2] = receiver;
                                sp = ret_dst + 3;
                                sync_to_self!();
                                match self.invoke_callable(
                                    JsValue::from_obj(trap),
                                    JsValue::from_obj(handler),
                                    ret_dst,
                                    3,
                                    ret_dst,
                                    INVOKE_APPLY,
                                    false,
                                ) {
                                    CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                }
                            }
                            Ok(PropGet::WithUnscopables { wo, name, env_parent, getter, recv, stage }) => {
                                let ret_dst = sp;
                                let wu = WithUnscopablesCont {
                                    wo,
                                    name,
                                    env_parent,
                                    stage,
                                    resolve_mode: 0,
                                    update_op: 0,
                                    set_val: JsValue::UNDEFINED,
                                    set_result_val: JsValue::UNDEFINED,
                                    ret_dst,
                                    next_pc: pc,
                                    caller: Caller { scope, ..self.save_caller() },
                                };
                                let arg_start = sp;
                                let argc = if stage == 2 || stage == 3 {
                                    self.ensure_stack(arg_start + 3);
                                    self.stack[arg_start] = JsValue::from_obj(wo);
                                    self.stack[arg_start + 1] = JsValue::from_str(name);
                                    sp = arg_start + 2;
                                    2
                                } else {
                                    0
                                };
                                sync_to_self!();
                                let saved_flen = self.frames.len();
                                let saved_glen = self.gen_callers.len();
                                match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, argc, ret_dst, INVOKE_APPLY, false) {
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
                }
                // 39: DeTDZ
                39 => {
                    let key = self.stack[sp - 1];
                    let target = self.stack[sp - 2];
                    if let Some(r) = target.as_obj() {
                        if matches!(self.heap.get(r), HeapObj::Env(_)) {
                            let name = self.to_str_key(key);
                            if let Some((er, slot)) = self.heap.env_resolve_opt(r, name) {
                                let env = self.heap.get_env_mut(er);
                                env.set_flag(slot, env.get_flag(slot) & !SLOT_TDZ);
                            }
                        }
                    }
                }
                // 40: DeTDZStatic
                40 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    sp -= 2;
                    let er = self.heap.env_outer(scope, depth);
                    let env = self.heap.get_env_mut(er);
                    env.set_flag(idx, env.get_flag(idx) & !SLOT_TDZ);
                }
                // 41: FreezeVariable
                41 => {
                    let key = self.stack[sp - 1];
                    let target = self.stack[sp - 2];
                    if let Some(r) = target.as_obj() {
                        if matches!(self.heap.get(r), HeapObj::Env(_)) {
                            let name = self.to_str_key(key);
                            if let Some((er, slot)) = self.heap.env_resolve_opt(r, name) {
                                let env = self.heap.get_env_mut(er);
                                env.set_flag(slot, env.get_flag(slot) | SLOT_FROZEN);
                            }
                        }
                    }
                }
                // 42: FreezeVariableStatic
                42 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    sp -= 2;
                    let er = self.heap.env_outer(scope, depth);
                    let env = self.heap.get_env_mut(er);
                    env.set_flag(idx, env.get_flag(idx) | SLOT_FROZEN);
                }
                // 58: Typeof
                58 => {
                    let v = self.stack[sp - 1];
                    self.stack[sp - 1] = JsValue::from_str(self.typeof_val(v));
                }
                // 60: TypeofReference
                60 => {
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
                    if let Some(tr) = target.as_obj() {
                        if matches!(self.heap.get(tr), HeapObj::Env(_)) {
                            let k = self.to_str_key(key);
                            let is_tdz = self
                                .heap
                                .env_resolve_opt(tr, k)
                                .map_or(false, |(er, slot)| (self.heap.get_env(er).get_flag(slot) & SLOT_TDZ) != 0);
                            if is_tdz {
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
                        }
                    }
                    match self.get_property_or_env(target, key) {
                        Ok(PropGet::Value(val)) => {
                            self.stack[sp] = JsValue::from_str(self.typeof_val(val));
                            sp += 1;
                        }
                        Ok(PropGet::Getter(getter, recv)) => {
                            let ret_dst = sp;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            match self.invoke_callable(JsValue::from_obj(getter), recv, ret_dst, 0, ret_dst, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    if self.frames.len() > saved_flen {
                                        self.frames[saved_flen].kind = FrameType::TypeofResult;
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let val = self.stack[ret_dst];
                                    self.stack[ret_dst] = JsValue::from_str(self.typeof_val(val));
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target: pt, key: pk, receiver }) => {
                            let ret_dst = sp;
                            self.ensure_stack(ret_dst + 4);
                            self.stack[ret_dst] = JsValue::from_obj(pt);
                            self.stack[ret_dst + 1] = pk;
                            self.stack[ret_dst + 2] = receiver;
                            sp = ret_dst + 3;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), ret_dst, 3, ret_dst, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    if self.frames.len() > saved_flen {
                                        self.frames[saved_flen].kind = FrameType::TypeofResult;
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let val = self.stack[ret_dst];
                                    self.stack[ret_dst] = JsValue::from_str(self.typeof_val(val));
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::WithUnscopables { .. }) => {
                            self.stack[sp] = JsValue::from_str(self.wk.typeof_undefined);
                            sp += 1;
                        }
                        Err(err) => {
                            if is_env {
                                self.stack[sp] = JsValue::from_str(self.wk.typeof_undefined);
                                sp += 1;
                            } else {
                                handle_throw!(err);
                            }
                        }
                    }
                }
                // 61: TypeofStaticReference | 62: TypeofStaticReferenceUnchecked
                61 | 62 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    sp -= 2;
                    let er = self.heap.env_outer(scope, depth);
                    let env = self.heap.get_env(er);
                    if op == 61 && (env.get_flag(idx) & SLOT_TDZ) != 0 {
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
                    let val = env.get_slot(idx);
                    self.stack[sp] = JsValue::from_str(self.typeof_val(val));
                    sp += 1;
                }
                // 163: ResolveFunctionVar
                163 => {
                    let name = self.stack[sp - 1].as_str_unchecked();
                    self.stack[sp - 1] = self.resolve_function_var(scope, name);
                }
                _ => unreachable!(),
            }
        }
    }
}
