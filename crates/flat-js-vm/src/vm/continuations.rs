//! What goes on after a script function that native code called

use super::*;

impl Vm {
    pub(super) fn attach_continuation(&mut self, saved_frames_len: usize, saved_gen_len: usize, cont_idx: usize) {
        if self.gen_callers.len() > saved_gen_len {
            self.gen_callers[saved_gen_len].cont_idx = Some(cont_idx);
        } else if let Some(f) = self.frames.get_mut(saved_frames_len) {
            f.kind = FrameType::NativeContinuation(cont_idx);
        }
    }

    pub(super) fn resume_native_continuation(&mut self, cont_idx: usize, ret_val: JsValue) {
        let cont = self.continuations.remove(cont_idx);
        match cont {
            NativeContinuation::ArrayCallback(cf) => self.advance_callback_frame(cf, ret_val),
            NativeContinuation::ClassInit(cif) => self.advance_class_init_frame(cif, ret_val),
            NativeContinuation::YieldStarNext(ys) => self.finish_yield_star_step(ys, ret_val),
            NativeContinuation::ArraySpread(mut sc) => {
                match sc.stage {
                    SpreadStage::IteratorMethod => {
                        self.start_array_spread_with_method(sc, ret_val);
                    }
                    SpreadStage::Iterator => {
                        sc.iter_obj = ret_val;
                        self.drive_array_spread(sc);
                    }
                    stage => {
                        if let Some(sc) = self.advance_array_spread(sc, stage, ret_val) {
                            self.drive_array_spread(sc);
                        }
                    }
                }
            }
            NativeContinuation::DisposableMethod(dm) => {
                self.advance_disposable_method(dm, ret_val);
            }
            NativeContinuation::DisposeResource(dc) => {
                self.restore_dispose_resource_caller(&dc);
                if dc.is_async {
                    let await_val = if dc.is_fallback { JsValue::UNDEFINED } else { ret_val };
                    let _ = self.suspend_for_disposal_await(await_val, dc.op_pc);
                }
            }
            NativeContinuation::UpdateOp(uc) => {
                self.resume_update_op(uc, ret_val);
            }
            NativeContinuation::ApplyDecorators(dc) => self.advance_apply_decorators(dc, ret_val),
            NativeContinuation::InstanceOfCheck(ic) => self.advance_instanceof(ic, ret_val),
            NativeContinuation::WithUnscopables(wu) => self.resume_with_unscopables_cont(wu, ret_val),
            NativeContinuation::ReflectSet(rs) => self.resume_reflect_set_cont(rs, ret_val),
            NativeContinuation::IterClose(ic) => {
                self.restore_caller(ic.caller);
                self.pc = ic.next_pc;
                self.sp = ic.saved_sp;
                if ic.stage == IterCloseStage::GetReturn {
                    // `get return()` finished -> invoke `ret_val` if non-nullish
                    let ret_fn = ret_val;
                    if !ret_fn.is_nullish() {
                        if !ret_fn.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                            if !ic.suppress {
                                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Iterator return is not a function");
                                if !self.throw_value(err) { self.last_error = err; }
                            }
                        } else {
                            let slot = ic.saved_sp;
                            self.ensure_stack(slot + 2);
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            let next_ic = IterCloseCont { stage: IterCloseStage::CallReturn, ..ic };
                            match self.invoke_callable(ret_fn, next_ic.iter_val, slot, 0, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::IterClose(next_ic));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                }
                                CallOutcome::Returned => {
                                    let res = self.stack[slot];
                                    self.sp = slot;
                                    if !next_ic.suppress && !res.is_obj() {
                                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Iterator result is not an object");
                                        if !self.throw_value(err) { self.last_error = err; }
                                    }
                                }
                                CallOutcome::Throw(err) => {
                                    if !next_ic.suppress {
                                        if !self.throw_value(err) { self.last_error = err; }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                } else {
                    // `return()` finished -> verify result is an object unless suppressed
                    if !ic.suppress && !ret_val.is_obj() {
                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Iterator result is not an object");
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                }
            }
            NativeContinuation::ToPrimitive(tp) => {
                self.resume_to_primitive(tp, ret_val);
            }
            NativeContinuation::ProxyCallTrap(pc) => {
                self.resume_proxy_call_trap(pc, ret_val);
            }
            NativeContinuation::CreateClassProto(cc) => {
                self.restore_caller(cc.caller);
                self.pc = cc.next_pc;
                let proto_parent = if ret_val.is_null() {
                    None
                } else if let Some(pr) = ret_val.as_obj() {
                    Some(pr)
                } else {
                    self.sp = cc.ret_dst;
                    let err = make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Class extends value does not have valid prototype property",
                    );
                    if !self.throw_value(err) { self.last_error = err; }
                    return;
                };
                let class_ref = self.finish_create_class(cc.ctor_val, Some(cc.super_ref), proto_parent, cc.name_val, cc.op_pc);
                self.sp = cc.ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = JsValue::from_obj(class_ref);
                self.sp += 1;
            }
            NativeContinuation::CallAfterGet(cag) => {
                self.resume_call_after_get(cag, ret_val);
            }
            NativeContinuation::PromiseResolveCtor(prc) => {
                self.resume_promise_resolve_ctor(prc, ret_val);
            }
            NativeContinuation::SettleThenGetter(stg) => {
                self.restore_caller(stg.caller);
                self.pc = stg.caller_pc;
                self.sp = stg.saved_sp;
                if let Some(then_fn) = ret_val.as_obj() {
                    if self.is_callable_ref(then_fn) {
                        self.microtasks.push_back(Microtask {
                            reaction: PromiseReaction::ResolveThenable {
                                target_promise: stg.promise_ref,
                                thenable: stg.thenable,
                                then_fn,
                            },
                            is_rejected: false,
                            value: JsValue::UNDEFINED,
                        });
                        return;
                    }
                }
                self.settle_promise_direct(stg.promise_ref, false, JsValue::from_obj(stg.thenable));
            }
        }
    }

    pub(super) fn resume_with_unscopables_cont(&mut self, mut wu: WithUnscopablesCont, ret_val: JsValue) {
        self.restore_caller(wu.caller);
        self.pc = wu.next_pc;

        let scratch_slot = if matches!(wu.lookup_for, WithUse::ResolveScope | WithUse::ResolveScopeGetValue) {
            wu.ret_dst + 2
        } else {
            wu.ret_dst
        };

        // SetMutableBinding(N, V, S) step 2 — Proxy.has(wo, name) result
        if wu.stage == WithStage::HasBeforeSet {
            if !self.is_truthy(ret_val) && self.strict {
                let nstr = self.strings.get(wu.name).to_rust_string();
                let err = make_error_obj(
                    &mut self.heap, &mut self.strings, &self.wk,
                    self.realm.reference_error_proto, "ReferenceError",
                    &format!("{nstr} is not defined"),
                );
                if !self.throw_value(err) { self.last_error = err; }
                return;
            }
            match self.set_property_or_env(
                JsValue::from_obj(wu.wo),
                JsValue::from_str(wu.name),
                wu.set_val,
                false,
            ) {
                Ok(PropSet::Done) => {
                    self.sp = wu.ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = wu.set_result_val;
                    self.sp += 1;
                }
                Ok(PropSet::Setter(setter, recv, sval)) => {
                    let arg_start = wu.ret_dst;
                    self.ensure_stack(arg_start + 2);
                    self.stack[arg_start] = sval;
                    self.sp = arg_start + 1;
                    let saved_flen = self.frames.len();
                    match self.invoke_callable(JsValue::from_obj(setter), recv, arg_start, 1, arg_start, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame => {
                            if let Some(f) = self.frames.get_mut(saved_flen) {
                                if f.kind == FrameType::Normal {
                                    f.kind = FrameType::OverrideReturn(wu.set_result_val);
                                }
                            }
                        }
                        CallOutcome::Returned => {
                            self.stack[arg_start] = wu.set_result_val;
                            self.sp = arg_start + 1;
                        }
                        CallOutcome::Throw(err) => {
                            if !self.throw_value(err) { self.last_error = err; }
                        }
                        _ => {}
                    }
                }
                Ok(PropSet::ProxyTrap { trap, handler, target: pt, key: pk, val: pv, receiver }) => {
                    let arg_start = wu.ret_dst;
                    self.ensure_stack(arg_start + 5);
                    self.stack[arg_start] = JsValue::from_obj(pt);
                    self.stack[arg_start + 1] = pk;
                    self.stack[arg_start + 2] = pv;
                    self.stack[arg_start + 3] = receiver;
                    self.sp = arg_start + 4;
                    let saved_flen = self.frames.len();
                    match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 4, arg_start, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame => {
                            if let Some(f) = self.frames.get_mut(saved_flen) {
                                if f.kind == FrameType::Normal {
                                    f.kind = FrameType::OverrideReturn(wu.set_result_val);
                                }
                            }
                        }
                        CallOutcome::Returned => {
                            self.stack[arg_start] = wu.set_result_val;
                            self.sp = arg_start + 1;
                        }
                        CallOutcome::Throw(err) => {
                            if !self.throw_value(err) { self.last_error = err; }
                        }
                        _ => {}
                    }
                }
                Ok(PropSet::WithProxyHas { .. }) => {
                    self.sp = wu.ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = wu.set_result_val;
                    self.sp += 1;
                }
                Err(err) => {
                    if !self.throw_value(err) { self.last_error = err; }
                }
            }
            return;
        }

        // GetBindingValue(N, S) step 2 — Proxy.has(wo, name) result
        if wu.stage == WithStage::HasBeforeGet {
            if !self.is_truthy(ret_val) {
                if self.strict {
                    let nstr = self.strings.get(wu.name).to_rust_string();
                    let err = make_error_obj(
                        &mut self.heap, &mut self.strings, &self.wk,
                        self.realm.reference_error_proto, "ReferenceError",
                        &format!("{nstr} is not defined"),
                    );
                    if !self.throw_value(err) { self.last_error = err; }
                } else if wu.update_op.is_some() {
                    let uc = UpdateOpCont {
                        is_static: false,
                        is_inc: wu.update_op.is_some_and(op::is_increment),
                        is_post: wu.update_op.is_some_and(op::is_postfix),
                        checked: false,
                        stage: UpdateStage::Get,
                        target: JsValue::from_obj(self.heap.alloc(HeapObj::Env(JsEnv::new_with_obj(None, wu.wo)))),
                        key: JsValue::from_str(wu.name),
                        result_val: JsValue::UNDEFINED,
                        ret_dst: wu.ret_dst,
                        next_pc: wu.next_pc,
                        caller: wu.caller,
                    };
                    match self.drive_update_op_with_old(uc, JsValue::UNDEFINED) {
                        CoerceOutcome::Throw(err) => {
                            if !self.throw_value(err) { self.last_error = err; }
                        }
                        _ => {}
                    }
                } else {
                    self.push_with_value(&wu, wu.ret_dst, JsValue::UNDEFINED);
                }
                return;
            }
            // HasProperty returned true -> Get(wo, name) (or UpdateOp)
            if wu.update_op.is_some() {
                let uc = UpdateOpCont {
                    is_static: false,
                    is_inc: wu.update_op.is_some_and(op::is_increment),
                    is_post: wu.update_op.is_some_and(op::is_postfix),
                    checked: false,
                    stage: UpdateStage::Get,
                    target: JsValue::from_obj(wu.wo),
                    key: JsValue::from_str(wu.name),
                    result_val: JsValue::UNDEFINED,
                    ret_dst: wu.ret_dst,
                    next_pc: wu.next_pc,
                    caller: wu.caller,
                };
                match self.start_with_update_op(uc, wu.wo) {
                    CoerceOutcome::Throw(err) => {
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                    _ => {}
                }
                return;
            }
            self.finish_with_get_value(JsValue::from_obj(wu.wo), wu.name, wu.ret_dst, &wu);
            return;
        }

        let is_unscopable = if wu.stage == WithStage::HasBinding {
            // Result of `Proxy.has(wo, name)`
            if !self.is_truthy(ret_val) {
                true
            } else {
                // Has returned true -> check `wo[Symbol.unscopables]` (data/getter/Proxy)
                match self.get_property_or_env(JsValue::from_obj(wu.wo), JsValue::from_sym(SYM_UNSCOPABLES)) {
                    Ok(PropGet::Value(v)) => {
                        if let Some(ur) = v.as_obj() {
                            match self.get_property_or_env(JsValue::from_obj(ur), JsValue::from_str(wu.name)) {
                                Ok(PropGet::Value(nv)) => self.is_truthy(nv),
                                Ok(PropGet::Getter(g2, r2)) => {
                                    wu.stage = WithStage::UnscopablesValue;
                                    let slot = scratch_slot;
                                    self.ensure_stack(slot + 1);
                                    let saved_flen = self.frames.len();
                                    let saved_glen = self.gen_callers.len();
                                    match self.invoke_callable(JsValue::from_obj(g2), r2, slot, 0, slot, INVOKE_APPLY, false) {
                                        CallOutcome::EnteredFrame => {
                                            let cidx = self.continuations.len();
                                            self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                            self.attach_continuation(saved_flen, saved_glen, cidx);
                                        }
                                        CallOutcome::Returned => {
                                            let vv = self.stack[slot];
                                            self.resume_with_unscopables_cont(wu, vv);
                                        }
                                        CallOutcome::Throw(err) => {
                                            if !self.throw_value(err) { self.last_error = err; }
                                        }
                                        _ => {}
                                    }
                                    return;
                                }
                                Err(err) => {
                                    if !self.throw_value(err) { self.last_error = err; }
                                    return;
                                }
                                _ => false,
                            }
                        } else {
                            false
                        }
                    }
                    Ok(PropGet::Getter(g, recv)) => {
                        wu.stage = WithStage::Unscopables;
                        let slot = scratch_slot;
                        self.ensure_stack(slot + 1);
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(JsValue::from_obj(g), recv, slot, 0, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                            }
                            CallOutcome::Returned => {
                                let vv = self.stack[slot];
                                self.resume_with_unscopables_cont(wu, vv);
                            }
                            CallOutcome::Throw(err) => {
                                if !self.throw_value(err) { self.last_error = err; }
                            }
                            _ => {}
                        }
                        return;
                    }
                    Ok(PropGet::ProxyTrap { trap, handler, target: pt, key: pk, receiver, .. }) => {
                        wu.stage = WithStage::Unscopables;
                        let slot = scratch_slot;
                        self.ensure_stack(slot + 4);
                        self.stack[slot] = JsValue::from_obj(pt);
                        self.stack[slot + 1] = pk;
                        self.stack[slot + 2] = receiver;
                        self.sp = slot + 3;
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), slot, 3, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                            }
                            CallOutcome::Returned => {
                                let vv = self.stack[slot];
                                self.resume_with_unscopables_cont(wu, vv);
                            }
                            CallOutcome::Throw(err) => {
                                if !self.throw_value(err) { self.last_error = err; }
                            }
                            _ => {}
                        }
                        return;
                    }
                    Err(err) => {
                        if !self.throw_value(err) { self.last_error = err; }
                        return;
                    }
                    _ => false,
                }
            }
        } else if wu.stage == WithStage::Unscopables {
            if let Some(ur) = ret_val.as_obj() {
                match self.get_property_or_env(JsValue::from_obj(ur), JsValue::from_str(wu.name)) {
                    Ok(PropGet::Value(v)) => self.is_truthy(v),
                    Ok(PropGet::Getter(g2, r2)) => {
                        wu.stage = WithStage::UnscopablesValue;
                        let slot = scratch_slot;
                        self.ensure_stack(slot + 1);
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(JsValue::from_obj(g2), r2, slot, 0, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                            }
                            CallOutcome::Returned => {
                                let v = self.stack[slot];
                                self.resume_with_unscopables_cont(wu, v);
                            }
                            CallOutcome::Throw(err) => {
                                if !self.throw_value(err) { self.last_error = err; }
                            }
                            _ => {}
                        }
                        return;
                    }
                    Err(err) => {
                        if !self.throw_value(err) { self.last_error = err; }
                        return;
                    }
                    _ => false,
                }
            } else {
                false
            }
        } else {
            self.is_truthy(ret_val)
        };

        if matches!(wu.lookup_for, WithUse::ResolveScope | WithUse::ResolveScopeGetValue) {
            if !is_unscopable {
                let bound_env = self.heap.alloc(HeapObj::Env(JsEnv::new_with_obj(None, wu.wo)));
                self.stack[wu.ret_dst] = JsValue::from_obj(bound_env);
                self.sp = wu.ret_dst + 2;
                if wu.lookup_for == WithUse::ResolveScopeGetValue {
                    let mut get_wu = wu.clone();
                    get_wu.lookup_for = WithUse::Get;
                    get_wu.ret_dst = wu.ret_dst + 2;
                    self.finish_with_get_value(JsValue::from_obj(bound_env), wu.name, wu.ret_dst + 2, &get_wu);
                }
            } else {
                self.continue_resolve_scope(wu.env_parent, wu);
            }
            return;
        }

        // Normal Get or UpdateOp: if HasBinding succeeded on `wo`, perform ES262 9.1.1.2.6 GetBindingValue step 2 (HasProperty)
        if !is_unscopable {
            if let HeapObj::Proxy(px) = self.heap.get(wu.wo) {
                if px.handler.is_none() {
                    let err = make_error_obj(
                        &mut self.heap, &mut self.strings, &self.wk,
                        self.realm.type_error_proto, "TypeError",
                        "Cannot perform 'has' on a proxy that has been revoked",
                    );
                    if !self.throw_value(err) { self.last_error = err; }
                    return;
                }
                let hook_name = self.strings.intern_str("[proxyHas]");
                if let Some((er_h, slot_h)) = self.heap.env_resolve_opt(self.root_env, hook_name) {
                    if let Some(has_hook) = self.heap.get_env(er_h).get_slot(slot_h).as_obj() {
                        wu.stage = WithStage::HasBeforeGet;
                        let slot = wu.ret_dst;
                        self.ensure_stack(slot + 3);
                        self.stack[slot] = JsValue::from_obj(wu.wo);
                        self.stack[slot + 1] = JsValue::from_str(wu.name);
                        self.sp = slot + 2;
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(JsValue::from_obj(has_hook), JsValue::UNDEFINED, slot, 2, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                            }
                            CallOutcome::Returned => {
                                let vv = self.stack[slot];
                                self.resume_with_unscopables_cont(wu, vv);
                            }
                            CallOutcome::Throw(err) => {
                                if !self.throw_value(err) { self.last_error = err; }
                            }
                            _ => {}
                        }
                        return;
                    }
                }
            } else if self.lookup_proto_prop(Some(wu.wo), PropKey::Str(wu.name)).is_none() {
                // Binding was deleted during get [Symbol.unscopables] (ES262 9.1.1.2.6 step 3)
                if self.strict {
                    let nstr = self.strings.get(wu.name).to_rust_string();
                    let err = make_error_obj(
                        &mut self.heap, &mut self.strings, &self.wk,
                        self.realm.reference_error_proto, "ReferenceError",
                        &format!("{nstr} is not defined"),
                    );
                    if !self.throw_value(err) { self.last_error = err; }
                    return;
                }
                if wu.update_op.is_none() {
                    self.push_with_value(&wu, wu.ret_dst, JsValue::UNDEFINED);
                    return;
                }
            }
        }

        let target = if is_unscopable {
            match wu.env_parent {
                Some(ep) => JsValue::from_obj(ep),
                None if wu.lookup_for == WithUse::Typeof => {
                    self.push_with_value(&wu, wu.ret_dst, JsValue::UNDEFINED);
                    return;
                }
                None => {
                    let nstr = self.strings.get(wu.name).to_rust_string();
                    let err = make_error_obj(
                        &mut self.heap, &mut self.strings, &self.wk,
                        self.realm.reference_error_proto, "ReferenceError",
                        &format!("{nstr} is not defined"),
                    );
                    if !self.throw_value(err) { self.last_error = err; }
                    return;
                }
            }
        } else {
            JsValue::from_obj(wu.wo)
        };

        if wu.update_op.is_some() {
            let uc = UpdateOpCont {
                is_static: false,
                is_inc: wu.update_op.is_some_and(op::is_increment),
                is_post: wu.update_op.is_some_and(op::is_postfix),
                checked: false,
                stage: UpdateStage::Get,
                target,
                key: JsValue::from_str(wu.name),
                result_val: JsValue::UNDEFINED,
                ret_dst: wu.ret_dst,
                next_pc: wu.next_pc,
                caller: wu.caller,
            };
            let outcome = if is_unscopable { self.start_dynamic_update_op(uc) } else { self.start_with_update_op(uc, wu.wo) };
            match outcome {
                CoerceOutcome::Throw(err) => {
                    if !self.throw_value(err) { self.last_error = err; }
                }
                _ => {}
            }
            return;
        }

        self.finish_with_get_value(target, wu.name, wu.ret_dst, &wu);
    }

    /// The value of a name, or its type if that is what the code asked for
    fn push_with_value(&mut self, wu: &WithUnscopablesCont, slot: usize, val: JsValue) {
        let val = if wu.lookup_for == WithUse::Typeof { JsValue::from_str(self.typeof_val(val)) } else { val };
        self.ensure_stack(slot + 1);
        self.stack[slot] = val;
        self.sp = slot + 1;
    }

    /// Call the getter or the trap that has the value of a name
    fn call_for_with_value(&mut self, wu: &WithUnscopablesCont, function: GcRef, this_val: JsValue, slot: usize, argc: usize) {
        self.sp = slot + argc;
        let saved_flen = self.frames.len();
        match self.invoke_callable(JsValue::from_obj(function), this_val, slot, argc, slot, INVOKE_APPLY, false) {
            CallOutcome::EnteredFrame => {
                if let (WithUse::Typeof, Some(frame)) = (wu.lookup_for, self.frames.get_mut(saved_flen)) {
                    frame.kind = FrameType::TypeofResult;
                }
            }
            CallOutcome::Returned => {
                let val = self.stack[slot];
                self.push_with_value(wu, slot, val);
            }
            CallOutcome::Throw(err) => {
                if !self.throw_value(err) { self.last_error = err; }
            }
            _ => {}
        }
    }

    /// Whether `typeof name` is "undefined" and not this error, which the lookup of the name gave
    pub(super) fn is_unknown_name(&self, env: JsValue, name: StrRef, err: JsValue) -> bool {
        let Some(env) = env.as_obj().filter(|&r| matches!(self.heap.get(r), HeapObj::Env(_))) else { return false };
        let is_uninitialized =
            self.heap.env_resolve_opt(env, name).is_some_and(|(env, slot)| self.heap.get_env(env).get_flag(slot) & SLOT_TDZ != 0);
        !is_uninitialized && err.as_obj().is_some_and(|err| self.heap.proto_of(err) == Some(self.realm.reference_error_proto))
    }

    pub(super) fn finish_with_get_value(&mut self, target: JsValue, name: StrRef, ret_dst: usize, template_wu: &WithUnscopablesCont) {
        match self.get_property_or_env(target, JsValue::from_str(name)) {
            Ok(PropGet::Value(val)) => self.push_with_value(template_wu, ret_dst, val),
            Ok(PropGet::Getter(getter, recv)) => self.call_for_with_value(template_wu, getter, recv, ret_dst, 0),
            Ok(PropGet::ProxyTrap { trap, handler, target: pt, key: pk, receiver, .. }) => {
                let slot = ret_dst;
                self.ensure_stack(slot + 4);
                self.stack[slot] = JsValue::from_obj(pt);
                self.stack[slot + 1] = pk;
                self.stack[slot + 2] = receiver;
                self.call_for_with_value(template_wu, trap, JsValue::from_obj(handler), slot, 3);
            }
            Ok(PropGet::WithUnscopables { wo, name, env_parent, getter, recv, stage }) => {
                let next_wu = WithUnscopablesCont { wo, name, env_parent, stage, ret_dst, ..template_wu.clone() };
                let slot = next_wu.ret_dst;
                let argc = if matches!(stage, WithStage::HasBinding | WithStage::HasBeforeGet) {
                    self.ensure_stack(slot + 3);
                    self.stack[slot] = JsValue::from_obj(wo);
                    self.stack[slot + 1] = JsValue::from_str(name);
                    self.sp = slot + 2;
                    2
                } else {
                    self.ensure_stack(slot + 1);
                    self.sp = slot;
                    0
                };
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(getter), recv, slot, argc, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::WithUnscopables(next_wu));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                    }
                    CallOutcome::Returned => {
                        let v = self.stack[slot];
                        self.resume_with_unscopables_cont(next_wu, v);
                    }
                    CallOutcome::Throw(err) => {
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                    _ => {}
                }
            }
            Err(err) => {
                if template_wu.lookup_for == WithUse::Typeof && self.is_unknown_name(target, name, err) {
                    self.push_with_value(template_wu, ret_dst, JsValue::UNDEFINED);
                } else if !self.throw_value(err) {
                    self.last_error = err;
                }
            }
        }
    }

    pub(super) fn continue_resolve_scope(&mut self, start_env: Option<GcRef>, wu: WithUnscopablesCont) {
        let name = wu.name;
        let base_slot = wu.ret_dst;
        let lookup_for = wu.lookup_for;
        let orig_target = self.stack[base_slot];
        let mut resolved = orig_target;
        let mut found = false;
        let mut cur = start_env;
        while let Some(er) = cur {
            let env_with = self.heap.get_env(er).with_obj;
            let env_parent = self.heap.get_env(er).parent;
            if let Some(wo) = env_with {
                if let HeapObj::Proxy(px) = self.heap.get(wo) {
                    if px.handler.is_none() {
                        let err = make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Cannot perform 'has' on a proxy that has been revoked",
                        );
                        if !self.throw_value(err) { self.last_error = err; }
                        return;
                    }
                    let hook_name = self.strings.intern_str("[proxyHas]");
                    if let Some((er_h, slot_h)) = self.heap.env_resolve_opt(self.root_env, hook_name) {
                        if let Some(has_hook) = self.heap.get_env(er_h).get_slot(slot_h).as_obj() {
                            let next_wu = WithUnscopablesCont { wo, name, env_parent, stage: WithStage::HasBinding, ..wu };
                            let slot = base_slot + 2;
                            self.ensure_stack(slot + 3);
                            self.stack[slot] = JsValue::from_obj(wo);
                            self.stack[slot + 1] = JsValue::from_str(name);
                            self.sp = slot + 2;
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(has_hook), JsValue::UNDEFINED, slot, 2, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::WithUnscopables(next_wu));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                }
                                CallOutcome::Returned => {
                                    let vv = self.stack[slot];
                                    self.resume_with_unscopables_cont(next_wu, vv);
                                }
                                CallOutcome::Throw(err) => {
                                    if !self.throw_value(err) { self.last_error = err; }
                                }
                                _ => {}
                            }
                            return;
                        }
                    }
                }
                if self.lookup_proto_prop(Some(wo), PropKey::Str(name)).is_some() {
                    if let Some(ud) = self.lookup_proto_prop(Some(wo), PropKey::Sym(SYM_UNSCOPABLES)) {
                        match ud.kind {
                            PropKind::Accessor { get: Some(getter), .. } => {
                                let next_wu = WithUnscopablesCont { wo, name, env_parent, stage: WithStage::Unscopables, ..wu };
                                let slot = base_slot + 2;
                                self.ensure_stack(slot + 1);
                                self.sp = slot;
                                let saved_flen = self.frames.len();
                                let saved_glen = self.gen_callers.len();
                                match self.invoke_callable(JsValue::from_obj(getter), JsValue::from_obj(wo), slot, 0, slot, INVOKE_APPLY, false) {
                                    CallOutcome::EnteredFrame => {
                                        let cidx = self.continuations.len();
                                        self.continuations.push(NativeContinuation::WithUnscopables(next_wu));
                                        self.attach_continuation(saved_flen, saved_glen, cidx);
                                    }
                                    CallOutcome::Returned => {
                                        let vv = self.stack[slot];
                                        self.resume_with_unscopables_cont(next_wu, vv);
                                    }
                                    CallOutcome::Throw(err) => {
                                        if !self.throw_value(err) { self.last_error = err; }
                                    }
                                    _ => {}
                                }
                                return;
                            }
                            PropKind::Data { value, .. } => {
                                if let Some(ur) = value.as_obj() {
                                    if let Some(nd) = self.lookup_proto_prop(Some(ur), PropKey::Str(name)) {
                                        match nd.kind {
                                            PropKind::Accessor { get: Some(g2), .. } => {
                                                let next_wu = WithUnscopablesCont { wo, name, env_parent, stage: WithStage::UnscopablesValue, ..wu };
                                                let slot = base_slot + 2;
                                                self.ensure_stack(slot + 1);
                                                self.sp = slot;
                                                let saved_flen = self.frames.len();
                                                let saved_glen = self.gen_callers.len();
                                                match self.invoke_callable(JsValue::from_obj(g2), value, slot, 0, slot, INVOKE_APPLY, false) {
                                                    CallOutcome::EnteredFrame => {
                                                        let cidx = self.continuations.len();
                                                        self.continuations.push(NativeContinuation::WithUnscopables(next_wu));
                                                        self.attach_continuation(saved_flen, saved_glen, cidx);
                                                    }
                                                    CallOutcome::Returned => {
                                                        let vv = self.stack[slot];
                                                        self.resume_with_unscopables_cont(next_wu, vv);
                                                    }
                                                    CallOutcome::Throw(err) => {
                                                        if !self.throw_value(err) { self.last_error = err; }
                                                    }
                                                    _ => {}
                                                }
                                                return;
                                            }
                                            PropKind::Data { value: nv, .. } => {
                                                if self.is_truthy(nv) {
                                                    cur = env_parent;
                                                    continue;
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    let bound_env = self.heap.alloc(HeapObj::Env(JsEnv::new_with_obj(None, wo)));
                    resolved = JsValue::from_obj(bound_env);
                    found = true;
                    break;
                }
                cur = env_parent;
                continue;
            }
            let env = self.heap.get_env(er);
            if env.resolve_index(name).is_some()
                || env.indirect.as_ref().map_or(false, |ind| ind.iter().any(|(ln, _, _)| *ln == name))
            {
                resolved = JsValue::from_obj(er);
                found = true;
                break;
            }
            cur = env_parent;
        }
        if !found {
            if lookup_for == WithUse::ResolveScope
                && self.strict
                && self.lookup_proto_prop(Some(self.realm.global_obj), PropKey::Str(name)).is_none()
            {
                resolved = JsValue::EMPTY;
            } else {
                resolved = JsValue::from_obj(self.root_env);
            }
        }
        self.stack[base_slot] = resolved;
        self.sp = base_slot + 2;
        if lookup_for == WithUse::ResolveScopeGetValue {
            let mut get_wu = wu;
            get_wu.lookup_for = WithUse::Get;
            get_wu.ret_dst = base_slot + 2;
            self.finish_with_get_value(resolved, name, base_slot + 2, &get_wu);
        }
    }

    pub(super) fn resume_reflect_set_cont(&mut self, mut rs: ReflectSetCont, ret_val: JsValue) {
        self.restore_caller(rs.caller);
        self.pc = rs.caller_pc;

        if rs.stage == ReflectSetStage::DefineOwnProperty {
            self.sp = rs.ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = JsValue::from_bool(self.is_truthy(ret_val));
            self.sp += 1;
            return;
        }

        // ret_val is existingDescriptor from Receiver.[[GetOwnProperty]](P)
        let desc_obj = self.heap.alloc(HeapObj::Object(JsObject::new(Some(self.realm.object_proto))));
        let k_val = self.strings.intern_str("value");
        self.heap.define_own_str_prop(desc_obj, k_val, PropDesc::data(rs.val));
        if ret_val.is_undefined() {
            let k_w = self.strings.intern_str("writable");
            let k_e = self.strings.intern_str("enumerable");
            let k_c = self.strings.intern_str("configurable");
            self.heap.define_own_str_prop(desc_obj, k_w, PropDesc::data(JsValue::TRUE));
            self.heap.define_own_str_prop(desc_obj, k_e, PropDesc::data(JsValue::TRUE));
            self.heap.define_own_str_prop(desc_obj, k_c, PropDesc::data(JsValue::TRUE));
        } else if let Some(dr) = ret_val.as_obj() {
            // Check if accessor or non-writable data descriptor
            let k_get = self.strings.intern_str("get");
            let k_set = self.strings.intern_str("set");
            let k_w = self.strings.intern_str("writable");
            let has_get = self.lookup_proto_prop(Some(dr), PropKey::Str(k_get))
                .map_or(false, |d| matches!(d.kind, PropKind::Data { value, .. } if !value.is_undefined()));
            let has_set = self.lookup_proto_prop(Some(dr), PropKey::Str(k_set))
                .map_or(false, |d| matches!(d.kind, PropKind::Data { value, .. } if !value.is_undefined()));
            let writable = self.lookup_proto_prop(Some(dr), PropKey::Str(k_w))
                .map_or(true, |d| match d.kind {
                    PropKind::Data { value, .. } => self.is_truthy(value),
                    _ => true,
                });
            if has_get || has_set || !writable {
                self.sp = rs.ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = JsValue::FALSE;
                self.sp += 1;
                return;
            }
        }

        // Now call Receiver.[[DefineOwnProperty]](P, desc_obj)
        let (p_target, p_handler) = match self.heap.get(rs.receiver_proxy) {
            HeapObj::Proxy(px) => (px.target, px.handler),
            _ => {
                self.sp = rs.ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = JsValue::FALSE;
                self.sp += 1;
                return;
            }
        };
        let Some(handler) = p_handler else {
            let err = make_error_obj(
                &mut self.heap, &mut self.strings, &self.wk,
                self.realm.type_error_proto, "TypeError",
                "Cannot perform 'defineProperty' on a proxy that has been revoked",
            );
            if !self.throw_value(err) { self.last_error = err; }
            return;
        };
        let k_dp = self.strings.intern_str("defineProperty");
        if let Some(PropDesc { kind: PropKind::Data { value: tv, .. }, .. }) =
            self.lookup_proto_prop(Some(handler), PropKey::Str(k_dp))
        {
            if let Some(trap) = tv.as_obj() {
                rs.stage = ReflectSetStage::DefineOwnProperty;
                let slot = rs.ret_dst;
                self.ensure_stack(slot + 4);
                self.stack[slot] = JsValue::from_obj(p_target);
                self.stack[slot + 1] = rs.key;
                self.stack[slot + 2] = JsValue::from_obj(desc_obj);
                self.sp = slot + 3;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), slot, 3, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::ReflectSet(rs));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                    }
                    CallOutcome::Returned => {
                        let vv = self.stack[slot];
                        self.resume_reflect_set_cont(rs, vv);
                    }
                    CallOutcome::Throw(err) => {
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                    _ => {}
                }
                return;
            }
        }
        // Fallback: define directly on p_target
        let pk = self.to_property_key(rs.key);
        let ok = if ret_val.is_undefined() {
            self.heap.define_own_prop(p_target, pk, PropDesc::data(rs.val));
            true
        } else if let Some(props) = self.heap.own_props_mut(p_target) {
            prop_list_set_data(props, pk, rs.val);
            true
        } else {
            false
        };
        self.sp = rs.ret_dst;
        self.ensure_stack(self.sp + 1);
        self.stack[self.sp] = JsValue::from_bool(ok);
        self.sp += 1;
    }

    pub(super) fn restore_instanceof_caller(&mut self, ic: &InstanceOfCont) {
        self.restore_caller(ic.caller);
        self.pc = ic.next_pc;
        self.sp = ic.ret_slot;
    }

    pub(super) fn finish_instanceof_bool(&mut self, ic: &InstanceOfCont, res: bool) {
        self.restore_instanceof_caller(ic);
        self.ensure_stack(self.sp + 1);
        self.stack[self.sp] = JsValue::from_bool(res);
        self.sp += 1;
    }

    pub(super) fn advance_instanceof(&mut self, mut ic: InstanceOfCont, mut ret: JsValue) {
        if ic.calling_method {
            let b = self.is_truthy(ret);
            self.finish_instanceof_bool(&ic, b);
            return;
        }
        if ret.is_nullish() {
            ret = self.root_hook("[ordinaryHasInstance]").map_or(JsValue::UNDEFINED, JsValue::from_obj);
        }
        ic.calling_method = true;
        let slot = ic.ret_slot;
        self.ensure_stack(slot + 2);
        self.stack[slot] = ic.left;
        self.sp = slot + 1;
        let saved_flen = self.frames.len();
        let saved_glen = self.gen_callers.len();
        match self.invoke_callable(ret, ic.right, slot, 1, slot, INVOKE_APPLY, false) {
            CallOutcome::EnteredFrame => {
                let cidx = self.continuations.len();
                self.continuations.push(NativeContinuation::InstanceOfCheck(ic));
                self.attach_continuation(saved_flen, saved_glen, cidx);
            }
            CallOutcome::Returned => {
                let b = self.is_truthy(self.stack[slot]);
                self.finish_instanceof_bool(&ic, b);
            }
            CallOutcome::Throw(err) => {
                self.restore_instanceof_caller(&ic);
                if !self.throw_value(err) { self.last_error = err; }
            }
            _ => {}
        }
    }

    pub(super) fn finish_proxy_call_trap(
        &mut self,
        p_target: GcRef,
        h: GcRef,
        invoke_type: u8,
        this_val: JsValue,
        args_vec: Vec<JsValue>,
        eff_new_target: JsValue,
        ret_dst: usize,
        tv: JsValue,
    ) -> CallOutcome {
        if !tv.is_nullish() {
            let Some(trap_ref) = tv.as_obj().filter(|&r| self.is_callable_ref(r)) else {
                return CallOutcome::Throw(make_error_obj(
                    &mut self.heap, &mut self.strings, &self.wk,
                    self.realm.type_error_proto, "TypeError",
                    "Proxy trap is not a function",
                ));
            };
            let args_arr = self.heap.alloc(HeapObj::Array(JsArray::from_vec(
                args_vec,
                Some(self.realm.array_proto),
            )));
            // Stage trap args at `self.sp` (NOT `ret_dst`) so live operands above `ret_dst` are never clobbered!
            let stage_base = self.sp.max(ret_dst + 1);
            self.ensure_stack(stage_base + 4);
            self.stack[stage_base] = JsValue::from_obj(p_target);
            if invoke_type == INVOKE_CONSTRUCT {
                self.stack[stage_base + 1] = JsValue::from_obj(args_arr);
                self.stack[stage_base + 2] = eff_new_target;
            } else {
                self.stack[stage_base + 1] = this_val;
                self.stack[stage_base + 2] = JsValue::from_obj(args_arr);
            }
            self.sp = stage_base + 3;
            let before_flen = self.frames.len();
            let outcome = self.invoke_callable(
                JsValue::from_obj(trap_ref),
                JsValue::from_obj(h),
                stage_base,
                3,
                ret_dst,
                INVOKE_APPLY,
                false,
            );
            if invoke_type == INVOKE_CONSTRUCT {
                match outcome {
                    CallOutcome::EnteredFrame => {
                        if let Some(f) = self.frames.get_mut(before_flen) {
                            if matches!(f.kind, FrameType::Normal) {
                                f.kind = FrameType::ProxyConstructCheck;
                            }
                        }
                    }
                    CallOutcome::Returned => {
                        if !self.stack[ret_dst].is_obj() {
                            return CallOutcome::Throw(make_error_obj(
                                &mut self.heap, &mut self.strings, &self.wk,
                                self.realm.type_error_proto, "TypeError",
                                "'construct' on proxy: trap returned non-object",
                            ));
                        }
                    }
                    _ => {}
                }
            }
            return outcome;
        }
        // Trap is null/undefined -> forward directly to `p_target` with staged args
        let stage_base = self.sp.max(ret_dst + 1);
        self.ensure_stack(stage_base + args_vec.len() + 2);
        for (i, &a) in args_vec.iter().enumerate() {
            self.stack[stage_base + i] = a;
        }
        self.sp = stage_base + args_vec.len();
        if invoke_type == INVOKE_CONSTRUCT {
            self.pending_new_target = Some(eff_new_target);
        }
        self.invoke_callable(
            JsValue::from_obj(p_target),
            this_val,
            stage_base,
            args_vec.len(),
            ret_dst,
            invoke_type,
            false,
        )
    }

    /// Prepare `super(...)` as a call of a built-in function that does it. Its result can then be handled like that of
    /// an ordinary constructor, whatever happens inside. Returns the function and where its 3 arguments are.
    pub(super) fn stage_super_hook(&mut self, ctor: GcRef, arg_start: usize, arg_count: usize, new_target: JsValue) -> (JsValue, usize) {
        let args = self.stack[arg_start..arg_start + arg_count].to_vec();
        let args = self.heap.alloc(HeapObj::Array(JsArray::from_vec(args, Some(self.realm.array_proto))));
        let start = self.sp.max(arg_start + arg_count);
        self.ensure_stack(start + 4);
        self.stack[start] = JsValue::from_obj(ctor);
        self.stack[start + 1] = JsValue::from_obj(args);
        self.stack[start + 2] = new_target;
        self.sp = start + 3;
        (self.root_hook("[construct]").map_or(JsValue::UNDEFINED, JsValue::from_obj), start)
    }

    pub(super) fn resume_proxy_call_trap(&mut self, pc: ProxyCallTrapCont, tv: JsValue) {
        self.restore_caller(pc.caller);
        self.pc = pc.caller_pc;
        let outcome = self.finish_proxy_call_trap(
            pc.p_target, pc.handler, pc.invoke_type, pc.this_val, pc.args, pc.new_target, pc.ret_dst, tv,
        );
        if let CallOutcome::Throw(err) = outcome {
            if !self.throw_value(err) {
                self.last_error = err;
            }
        }
    }

    pub(super) fn resume_call_after_get(&mut self, cag: CallAfterGetCont, method_val: JsValue) {
        self.restore_caller(cag.caller);
        self.pc = cag.next_pc;
        self.sp = cag.ret_dst + 1;
        if method_val.is_nullish() || !method_val.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
            let msg = match cag.method {
                IterMethod::Next => "Iterator next is not a function",
                IterMethod::Iterator => "Value is not iterable",
            };
            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", msg);
            if !self.throw_value(err) { self.last_error = err; }
            return;
        }
        if let Some(wr) = cag.cache_wrapper {
            if let HeapObj::Iterator(it) = self.heap.get_mut(wr) {
                if let JsIterKind::Custom(_, ref mut nf) = it.kind {
                    *nf = method_val;
                }
            }
        }
        let arg_start = self.sp;
        let saved_flen = self.frames.len();
        match self.invoke_callable(method_val, cag.receiver, arg_start, 0, cag.ret_dst, INVOKE_APPLY, false) {
            CallOutcome::EnteredFrame => {
                if cag.method == IterMethod::Iterator && self.frames.len() > saved_flen {
                    self.frames[saved_flen].kind = FrameType::WrapCustomIter;
                }
            }
            CallOutcome::Returned => {
                if cag.method == IterMethod::Iterator {
                    self.stack[cag.ret_dst] = self.wrap_iterator(self.stack[cag.ret_dst]);
                }
            }
            CallOutcome::Throw(err) => {
                if !self.throw_value(err) { self.last_error = err; }
            }
            _ => {}
        }
    }
}

impl NativeContinuation {
    /// The function that the native code works for, and where it goes on
    pub(crate) fn caller(&self) -> (&Caller, usize) {
        match self {
            NativeContinuation::ArrayCallback(c) => (&c.caller, c.caller_pc),
            NativeContinuation::ClassInit(c) => (&c.caller, c.caller_pc),
            NativeContinuation::YieldStarNext(c) => (&c.caller, c.next_pc),
            NativeContinuation::ArraySpread(c) => (&c.caller, c.next_pc),
            NativeContinuation::ApplyDecorators(c) => (&c.caller, c.next_pc),
            NativeContinuation::InstanceOfCheck(c) => (&c.caller, c.next_pc),
            NativeContinuation::WithUnscopables(c) => (&c.caller, c.next_pc),
            NativeContinuation::ReflectSet(c) => (&c.caller, c.caller_pc),
            NativeContinuation::IterClose(c) => (&c.caller, c.next_pc),
            // These two run the instruction again
            NativeContinuation::ToPrimitive(c) => (&c.caller, c.op_pc + 1),
            NativeContinuation::DisposeResource(c) => (&c.caller, c.op_pc + 1),
            NativeContinuation::ProxyCallTrap(c) => (&c.caller, c.caller_pc),
            NativeContinuation::CreateClassProto(c) => (&c.caller, c.next_pc),
            NativeContinuation::CallAfterGet(c) => (&c.caller, c.next_pc),
            NativeContinuation::SettleThenGetter(c) => (&c.caller, c.caller_pc),
            NativeContinuation::PromiseResolveCtor(c) => (&c.caller, c.next_pc),
            NativeContinuation::DisposableMethod(c) => (&c.caller, c.next_pc),
            NativeContinuation::UpdateOp(c) => (&c.caller, c.next_pc),
        }
    }

    /// What the debugger shows for the native code
    pub(crate) fn debug_name(&self) -> &'static str {
        match self {
            NativeContinuation::ArrayCallback(c) => match c.builtin_id {
                B_ARRAY_MAP => "map",
                B_ARRAY_FILTER => "filter",
                B_ARRAY_REDUCE => "reduce",
                B_ARRAY_FOR_EACH => "forEach",
                B_ARRAY_SOME => "some",
                B_ARRAY_EVERY => "every",
                B_ARRAY_FIND => "find",
                B_ARRAY_FIND_INDEX => "findIndex",
                _ => "array callback",
            },
            NativeContinuation::ClassInit(_) => "class fields",
            NativeContinuation::YieldStarNext(_) => "yield*",
            NativeContinuation::ArraySpread(_) => "spread",
            NativeContinuation::ApplyDecorators(_) => "decorators",
            NativeContinuation::InstanceOfCheck(_) => "instanceof",
            NativeContinuation::WithUnscopables(_) => "with",
            NativeContinuation::ReflectSet(_) => "set",
            NativeContinuation::IterClose(_) => "close iterator",
            NativeContinuation::ToPrimitive(_) => "convert to primitive",
            NativeContinuation::ProxyCallTrap(_) => "proxy call",
            NativeContinuation::CreateClassProto(_) => "class extends",
            NativeContinuation::CallAfterGet(_) => "get iterator",
            NativeContinuation::SettleThenGetter(_) => "resolve promise",
            NativeContinuation::PromiseResolveCtor(_) => "await",
            NativeContinuation::DisposableMethod(_) | NativeContinuation::DisposeResource(_) => "using",
            NativeContinuation::UpdateOp(c) => if c.is_inc { "++" } else { "--" },
        }
    }
}
