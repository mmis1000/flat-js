//! Properties

use super::*;

impl Vm {
    /// Reading, writing and defining properties
    pub(super) fn op_property(&mut self, op: i32) -> StepResult {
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
                op::SET | op::SET_KEEP_CTX => {
                    if !self.stack[sp - 3].is_nullish() && self.is_coercible_key(self.stack[sp - 2]) {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 2, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 3;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let val = self.stack[sp + 2];
                    if op == op::SET && target.as_obj().map_or(false, |r| matches!(self.heap.get(r), HeapObj::Proxy(_))) {
                        let hook_name = self.strings.intern_str("[proxySet]");
                        let hook_fn = self
                            .heap
                            .env_resolve_opt(self.root_env, hook_name)
                            .map(|(er, slot)| self.heap.get_env(er).get_slot(slot))
                            .unwrap_or(JsValue::UNDEFINED);
                        if hook_fn.is_obj() {
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 5);
                            self.stack[arg_start] = target;
                            self.stack[arg_start + 1] = key;
                            self.stack[arg_start + 2] = val;
                            self.stack[arg_start + 3] = JsValue::from_bool(self.strict);
                            sp = arg_start + 4;
                            sync_to_self!();
                            match self.invoke_callable(hook_fn, JsValue::UNDEFINED, arg_start, 4, arg_start, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                            continue;
                        }
                    }
                    let result_val = if op == op::SET { val } else { target };
                    match self.set_property_or_env(target, key, val, false) {
                        Ok(PropSet::Done) => {
                            self.stack[sp] = result_val;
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
                                            f.kind = FrameType::OverrideReturn(result_val);
                                        }
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    self.stack[arg_start] = result_val;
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
                                            f.kind = FrameType::OverrideReturn(result_val);
                                        }
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    self.stack[arg_start] = result_val;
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
                                set_result_val: result_val,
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
                op::SET_MULTIPLE => {
                    sp -= 1;
                    let env_val = self.stack[sp];
                    sp -= 1;
                    let count = self.stack[sp].to_i32_fast() as usize;
                    let env_ref = env_val.as_obj_unchecked();
                    for _ in 0..count {
                        sp -= 3;
                        let name = self.stack[sp].as_str_unchecked();
                        let val = self.stack[sp + 1];
                        let flag = self.stack[sp + 2].to_i32_fast();
                        let env = self.heap.get_env_mut(env_ref);
                        let mut sync_global_var = false;
                        if let Some(slot) = env.resolve_index(name) {
                            env.set_slot(slot, val);
                            let mut f = env.get_flag(slot);
                            if (flag & set_flag::DE_TDZ) != 0 { f &= !SLOT_TDZ; }
                            if (flag & set_flag::FREEZE) != 0 { f |= SLOT_FROZEN; }
                            env.set_flag(slot, f);
                            if env_ref == self.root_env && (f & SLOT_VAR) != 0 {
                                sync_global_var = true;
                            }
                        }
                        if sync_global_var {
                            if let Some(props) = self.heap.own_props_mut(self.realm.global_obj) {
                                prop_list_set_data(props, PropKey::Str(name), val);
                            }
                        }
                    }
                }
                op::DEFINE_KEEP_CTX => {
                    if !self.stack[sp - 3].is_nullish() && self.is_coercible_key(self.stack[sp - 2]) {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 2, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 3;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let val = self.stack[sp + 2];
                    if let Some(r) = target.as_obj() {
                        if matches!(self.heap.get(r), HeapObj::Proxy(_)) {
                            let k_obj = self.strings.intern_str("Object");
                            let k_def = self.strings.intern_str("defineProperty");
                            let obj_ctor_ref = self
                                .lookup_proto_prop(Some(self.realm.global_obj), PropKey::Str(k_obj))
                                .and_then(|d| match d.kind { PropKind::Data { value, .. } => value.as_obj(), _ => None });
                            if let Some(oc) = obj_ctor_ref {
                                if let Some(PropDesc { kind: PropKind::Data { value: def_fn, .. }, .. }) =
                                    self.lookup_proto_prop(Some(oc), PropKey::Str(k_def))
                                {
                                    let mut desc_obj = JsObject::new(Some(self.realm.object_proto));
                                    let kw = self.strings.intern_str("writable");
                                    let ke = self.strings.intern_str("enumerable");
                                    let kc = self.strings.intern_str("configurable");
                                    prop_list_define(&mut desc_obj.props, PropKey::Str(self.wk.value), PropDesc::data(val));
                                    prop_list_define(&mut desc_obj.props, PropKey::Str(kw), PropDesc::data(JsValue::TRUE));
                                    prop_list_define(&mut desc_obj.props, PropKey::Str(ke), PropDesc::data(JsValue::TRUE));
                                    prop_list_define(&mut desc_obj.props, PropKey::Str(kc), PropDesc::data(JsValue::TRUE));
                                    let desc_ref = self.heap.alloc(HeapObj::Object(desc_obj));
                                    let ret_dst = sp;
                                    let arg_start = sp;
                                    self.ensure_stack(arg_start + 4);
                                    self.stack[arg_start] = target;
                                    self.stack[arg_start + 1] = key;
                                    self.stack[arg_start + 2] = JsValue::from_obj(desc_ref);
                                    sp = arg_start + 3;
                                    sync_to_self!();
                                    match self.invoke_callable(
                                        def_fn,
                                        JsValue::from_obj(oc),
                                        arg_start,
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
                                    continue;
                                }
                            }
                        }
                        match self.heap.get(r) {
                            HeapObj::Array(_) => {
                                if let Some(idx) = self.parse_array_index(key) {
                                    if let HeapObj::Array(arr) = self.heap.get_mut(r) {
                                        arr.set(idx, val);
                                    }
                                } else {
                                    let k = self.to_property_key(key);
                                    self.heap.define_own_prop(r, k, PropDesc::data(val));
                                }
                            }
                            HeapObj::Env(_) => {
                                let k = self.to_str_key(key);
                                if let Some((er, slot)) = self.heap.env_resolve_opt(r, k) {
                                    let env = self.heap.get_env_mut(er);
                                    env.set_slot(slot, val);
                                    let is_gvar = er == self.root_env && (env.get_flag(slot) & SLOT_VAR) != 0;
                                    if is_gvar {
                                        if let Some(props) = self.heap.own_props_mut(self.realm.global_obj) {
                                            prop_list_set_data(props, PropKey::Str(k), val);
                                        }
                                    }
                                }
                            }
                            _ => {
                                let k = self.to_property_key(key);
                                if let Some(fr) = val.as_obj() {
                                    if matches!(self.heap.get(fr), HeapObj::NativeFn(nf) if nf.id == B_DEFAULT_CLASS_CTOR) {
                                        self.set_function_name_for_key(fr, k, "");
                                    }
                                }
                                self.heap.define_own_prop(r, k, PropDesc::data(val));
                            }
                        }
                    }
                    self.stack[sp] = target;
                    sp += 1;
                }
                op::SET_PROTOTYPE_KEEP_CTX => {
                    sp -= 2;
                    let target = self.stack[sp];
                    let proto_v = self.stack[sp + 1];
                    if let Some(r) = target.as_obj() {
                        if proto_v.is_null() {
                            self.heap.set_proto(r, None);
                        } else if let Some(pr) = proto_v.as_obj() {
                            self.heap.set_proto(r, Some(pr));
                        }
                    }
                    self.stack[sp] = target;
                    sp += 1;
                }
                op::GET | op::GET_KEEP_CTX => {
                    if !self.stack[sp - 2].is_nullish() && self.is_coercible_key(self.stack[sp - 1]) {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 1, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    let key = self.stack[sp - 1];
                    let target = self.stack[sp - 2];
                    if op == op::GET {
                        sp -= 2;
                    }
                    match self.get_property_or_env(target, key) {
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
                                CallOutcome::EnteredFrame | CallOutcome::Returned => {
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target, key: pk, receiver, direct }) => {
                            let (trap, pt) = direct.unwrap_or((trap, target));
                            let saved_flen = self.frames.len();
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
                                CallOutcome::EnteredFrame | CallOutcome::Returned => {
                                    if direct.is_some() {
                                        self.frames[saved_flen].kind = FrameType::ProxyGet(pt, pk);
                                    }
                                    sync_from_self!();
                                }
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
                                lookup_for: WithUse::Get,
                                update_op: None,
                                set_val: JsValue::UNDEFINED,
                                set_result_val: JsValue::UNDEFINED,
                                ret_dst,
                                next_pc: pc,
                                caller: Caller { scope, ..self.save_caller() },
                            };
                            let arg_start = sp;
                            let argc = if matches!(stage, WithStage::HasBinding | WithStage::HasBeforeGet) {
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
                op::TO_PROPERTY_KEY => {
                    if self.stack[sp - 1].is_obj() {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 1, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    let v = self.stack[sp - 1];
                    if !v.is_sym() {
                        let k = self.to_str_key(v);
                        self.stack[sp - 1] = JsValue::from_str(k);
                    }
                }
                _ => unreachable!(),
            }
        }
    }
}
