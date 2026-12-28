//! Throwing, returning and leaving `try` blocks

use super::*;

impl Vm {
    /// A generator that handles an error is no longer in the `yield`, `yield*` or `await` that failed
    fn leave_failed_yield(&mut self) {
        let Some(gc) = self.gen_callers.last().filter(|gc| gc.gen_frame_base == self.frames.len()) else { return };
        if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
            g.delegate = None;
            g.delegate_next = None;
            g.awaiting = AWAIT_NONE;
            g.pending_resume_kind = GEN_RESUME_NEXT;
            g.pending_resume_val = JsValue::UNDEFINED;
        }
    }

    /// Unwind the VM frames to handle a thrown JS exception.
    /// Returns `true` if caught/intercepted by a `TryFrame`, `false` if uncaught.
    pub(crate) fn throw_value(&mut self, value: JsValue) -> bool {
        self.note_error(value);
        self.pending_new_target = None;
        self.pending_instance_proto = None;
        loop {
            // Check if the current function frame has an active TryFrame
            if self.try_frames.len() > self.try_base {
                self.leave_failed_yield();
            }
            while self.try_frames.len() > self.try_base {
                let tf = self.try_frames.last_mut().unwrap();
                match tf.state {
                    TryState::Try => {
                        let catch_addr = tf.catch_addr;
                        let finally_addr = tf.finally_addr;
                        let exit_addr = tf.exit_addr;
                        let saved_scope = tf.saved_scope;
                        let saved_sp = tf.saved_sp;
                        let catch_var = tf.catch_var;

                        self.sp = saved_sp;
                        self.scope = saved_scope;
                        tf.resolve_kind = ResolveKind::Throw;
                        tf.value = value;

                        if catch_addr >= 0 {
                            tf.state = TryState::Catch;
                            if let Some(var_name) = catch_var {
                                let env = self.heap.alloc(HeapObj::Env(JsEnv::new(
                                    Some(saved_scope),
                                    &[var_name],
                                )));
                                let env_ref = self.heap.get_env_mut(env);
                                env_ref.set_slot(0, value);
                                env_ref.env_kind = ENV_CATCH;
                                self.scope = env;
                            }
                            self.pc = catch_addr as usize;
                            return true;
                        } else if finally_addr >= 0 {
                            tf.state = TryState::Finally;
                            tf.saved_eval_result = self.eval_result;
                            self.pc = finally_addr as usize;
                            return true;
                        } else {
                            self.try_frames.pop();
                            self.pc = exit_addr;
                            return true;
                        }
                    }
                    TryState::Catch => {
                        let finally_addr = tf.finally_addr;
                        let saved_scope = tf.saved_scope;
                        let saved_sp = tf.saved_sp;
                        self.sp = saved_sp;
                        self.scope = saved_scope;
                        if finally_addr >= 0 {
                            tf.state = TryState::Finally;
                            tf.resolve_kind = ResolveKind::Throw;
                            tf.value = value;
                            tf.saved_eval_result = self.eval_result;
                            self.pc = finally_addr as usize;
                            return true;
                        } else {
                            self.try_frames.pop();
                        }
                    }
                    TryState::Finally => {
                        let saved_sp = tf.saved_sp;
                        self.sp = saved_sp;
                        self.try_frames.pop();
                    }
                }
            }

            // Check if unwinding out of an active generator/async base frame
            if let Some(gc) = self.gen_callers.last().copied() {
                if self.frames.len() == gc.gen_frame_base {
                    self.gen_callers.pop();
                    let async_p = match self.heap.get_mut(gc.gen_ref) {
                        HeapObj::Generator(g) => {
                            g.state = GEN_COMPLETED;
                            g.saved_stack.clear();
                            g.async_promise.take()
                        }
                        _ => None,
                    };
                    self.restore_caller(gc.caller);
                    self.pc = gc.caller_pc;
                    self.sp = gc.ret_dst;
                    if let Some(ap) = async_p {
                        // Async function rejects its returned promise instead of throwing synchronously!
                        self.settle_promise(ap, true, value);
                        self.enqueue_async_gen_drain_if_needed(gc.gen_ref);
                        if let Some(cidx) = gc.cont_idx {
                            self.resume_native_continuation(cidx, JsValue::from_obj(ap));
                            return true;
                        }
                        self.ensure_stack(self.sp + 1);
                        self.stack[self.sp] = JsValue::from_obj(ap);
                        self.sp += 1;
                        if gc.caller_pc != usize::MAX {
                            return true;
                        }
                        self.last_result = JsValue::from_obj(ap);
                        self.pc = usize::MAX;
                        return true;
                    }
                    continue;
                }
            }

            // No TryFrame in current function — unwind to caller frame (or callback frame).
            if let Some(caller) = self.frames.pop() {
                if let FrameType::ModuleEval(mid) = caller.kind {
                    if let Some(m) = self.modules.get_mut(mid as usize) {
                        m.status = MOD_FAILED;
                        m.eval_error = value;
                    }
                }
                if let FrameType::NativeContinuation(cont_idx) = caller.kind {
                    if cont_idx < self.continuations.len() {
                        let cont = self.continuations.remove(cont_idx);
                        match cont {
                            NativeContinuation::ArrayCallback(cf) => {
                                self.restore_caller(cf.caller);
                                self.pc = cf.caller_pc;
                                self.sp = cf.ret_dst;
                            }
                            NativeContinuation::ClassInit(cif) => {
                                self.restore_caller(cif.caller);
                                self.pc = cif.caller_pc;
                                self.sp = cif.ret_dst;
                            }
                            NativeContinuation::YieldStarNext(ys) => {
                                self.restore_caller(ys.caller);
                                self.pc = ys.next_pc;
                                self.sp = ys.slot;
                            }
                            NativeContinuation::ArraySpread(sc) => {
                                self.restore_caller(sc.caller);
                                self.pc = sc.next_pc;
                                self.sp = sc.saved_sp;
                            }
                            NativeContinuation::DisposableMethod(dm) => {
                                self.restore_caller(dm.caller);
                                self.pc = dm.next_pc;
                                self.sp = dm.saved_sp;
                            }
                            NativeContinuation::DisposeResource(dc) => {
                                self.restore_dispose_resource_caller(&dc);
                                if dc.is_async && dc.is_fallback {
                                    let rej_p = self.alloc_promise(PROMISE_REJECTED, value);
                                    let _ = self.await_disposal(JsValue::from_obj(rej_p), dc.op_pc);
                                } else {
                                    self.record_disposal_error(value);
                                }
                                return true;
                            }
                            NativeContinuation::UpdateOp(uc) => {
                                self.restore_update_op_caller(&uc);
                            }
                            NativeContinuation::ApplyDecorators(dc) => {
                                self.restore_caller(dc.caller);
                                self.pc = dc.next_pc;
                                self.sp = dc.saved_sp;
                            }
                            NativeContinuation::InstanceOfCheck(ic) => {
                                self.restore_caller(ic.caller);
                                self.pc = ic.next_pc;
                                self.sp = ic.ret_slot;
                            }
                            NativeContinuation::WithUnscopables(wu) => {
                                self.restore_caller(wu.caller);
                                self.pc = wu.next_pc;
                                self.sp = wu.ret_dst;
                            }
                            NativeContinuation::ReflectSet(rs) => {
                                self.restore_caller(rs.caller);
                                self.pc = rs.caller_pc;
                                self.sp = rs.ret_dst;
                            }
                            NativeContinuation::IterClose(ic) => {
                                self.restore_caller(ic.caller);
                                self.pc = ic.next_pc;
                                self.sp = ic.saved_sp;
                                if ic.suppress {
                                    // Abrupt completion suppresses errors thrown during IteratorClose
                                    return true;
                                }
                            }
                            NativeContinuation::ToPrimitive(tp) => {
                                self.restore_caller(tp.caller);
                                self.pc = tp.op_pc;
                                self.sp = tp.saved_sp;
                            }
                            NativeContinuation::ProxyCallTrap(pc) => {
                                self.restore_caller(pc.caller);
                                self.pc = pc.caller_pc;
                                self.sp = pc.ret_dst;
                            }
                            NativeContinuation::CreateClassProto(cc) => {
                                self.restore_caller(cc.caller);
                                self.pc = cc.next_pc;
                                self.sp = cc.ret_dst;
                            }
                            NativeContinuation::CallAfterGet(cag) => {
                                self.restore_caller(cag.caller);
                                self.pc = cag.next_pc;
                                self.sp = cag.ret_dst;
                            }
                            NativeContinuation::PromiseResolveCtor(prc) => {
                                self.restore_caller(prc.caller);
                                self.pc = prc.next_pc;
                                self.sp = prc.saved_sp;
                                if matches!(prc.awaiting, AWAIT_DISPOSAL | AWAIT_RETURN_TO_DELEGATE) {
                                    self.fail_await(value, prc.next_pc, prc.awaiting);
                                    return true;
                                }
                            }
                            NativeContinuation::SettleThenGetter(stg) => {
                                self.restore_caller(stg.caller);
                                self.pc = stg.caller_pc;
                                self.sp = stg.saved_sp;
                                self.settle_promise_direct(stg.promise_ref, true, value);
                                return true;
                            }
                        }
                    }
                    continue;
                }
                self.prog_id = caller.prog_id;
                self.pc = caller.pc;
                self.scope = caller.scope;
                self.arg_base = caller.arg_base;
                self.arg_count = caller.arg_count;
                self.is_top_level = caller.is_top_level;
                self.is_eval = caller.is_eval;
                self.eval_result = caller.saved_eval_result;
                self.this_val = caller.this_val;
                self.callee = caller.callee;
                self.invoke_type = caller.invoke_type;
                self.strict = caller.strict;
                self.try_base = caller.try_base;
                self.switch_realm(caller.realm_id);
                if let FrameType::PromiseExecutor(p, reject) = caller.kind {
                    self.call_resolver(reject, value);
                    self.sp = caller.restore_sp;
                    if self.sp > 0 {
                        self.ensure_stack(self.sp);
                        self.stack[self.sp - 1] = JsValue::from_obj(p);
                    }
                    self.last_result = JsValue::from_obj(p);
                    return true;
                }
                self.sp = caller.ret_dst;
                continue;
            }
            self.uncaught = Some(value);
            return false;
        }
    }

    /// Initiate a `return` (potentially passing through `finally` blocks).
    /// Returns `Some(final_val)` if returning from top-level script.
    pub(super) fn execute_return(&mut self, value: JsValue) -> Option<JsValue> {
        // Check if we're inside a TryFrame with a pending finally
        while self.try_frames.len() > self.try_base {
            let tf = self.try_frames.last_mut().unwrap();
            let finally_addr = tf.finally_addr;
            let saved_scope = tf.saved_scope;
            let saved_sp = tf.saved_sp;
            self.scope = saved_scope;
            self.sp = saved_sp;
            match tf.state {
                TryState::Try | TryState::Catch if finally_addr >= 0 => {
                    tf.state = TryState::Finally;
                    tf.resolve_kind = ResolveKind::Return;
                    tf.value = value;
                    tf.saved_eval_result = self.eval_result;
                    self.pc = finally_addr as usize;
                    return None;
                }
                _ => {
                    self.try_frames.pop();
                }
            }
        }

        if self.is_top_level {
            self.last_result = self.eval_result;
            return Some(self.eval_result);
        }

        let is_derived_ctor = self.invoke_type == INVOKE_CONSTRUCT
            && self.callee.as_obj().map_or(false, |r| {
                matches!(self.heap.get(r), HeapObj::Fn(f) if f.fn_type == fn_type::DERIVED_CONSTRUCTOR)
            });
        let effective = if self.is_eval {
            self.eval_result
        } else if is_derived_ctor && !value.is_obj() {
            if !value.is_undefined() {
                let err_realm = self.caller_realm();
                let err = make_error_obj(
                    &mut self.heap,
                    &mut self.strings,
                    &self.wk,
                    err_realm.type_error_proto,
                    "TypeError",
                    "Derived constructors may only return object or undefined",
                );
                if !self.throw_value(err) {
                    self.last_error = err;
                    return Some(JsValue::UNDEFINED);
                }
                return None;
            }
            let bound_this = self
                .heap
                .env_resolve_opt(self.scope, self.wk.special_this)
                .map(|(er, slot)| self.heap.get_env(er).get_slot(slot))
                .unwrap_or(JsValue::EMPTY);
            if bound_this.is_empty() {
                let err_realm = self.caller_realm();
                let err = make_error_obj(
                    &mut self.heap,
                    &mut self.strings,
                    &self.wk,
                    err_realm.reference_error_proto,
                    "ReferenceError",
                    "Must call super constructor in derived class before accessing 'this' or returning from derived constructor",
                );
                if !self.throw_value(err) {
                    self.last_error = err;
                    return Some(JsValue::UNDEFINED);
                }
                return None;
            }
            bound_this
        } else if self.invoke_type == INVOKE_CONSTRUCT && !value.is_obj() {
            self.this_val
        } else {
            value
        };

        // Check if returning from a generator or async function's base frame!
        if let Some(gc) = self.gen_callers.last().copied() {
            if self.frames.len() == gc.gen_frame_base {
                self.gen_callers.pop();
                let (async_p, is_async_gen) = match self.heap.get_mut(gc.gen_ref) {
                    HeapObj::Generator(g) => {
                        g.state = GEN_COMPLETED;
                        g.saved_stack.clear();
                        (g.async_promise.take(), g.is_async_gen)
                    }
                    _ => (None, false),
                };
                self.restore_caller(gc.caller);
                self.pc = gc.caller_pc;
                if let Some(ap) = async_p {
                    let settle_val = if is_async_gen {
                        self.make_iter_result(effective, true)
                    } else {
                        effective
                    };
                    if let Some(cidx) = gc.cont_idx {
                        self.resume_native_continuation(cidx, JsValue::from_obj(ap));
                        self.resolve_after_leaving(ap, Some(settle_val));
                        self.enqueue_async_gen_drain_if_needed(gc.gen_ref);
                        return (self.pc == usize::MAX).then_some(self.last_result);
                    }
                    self.sp = gc.ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::from_obj(ap);
                    self.sp += 1;
                    if gc.caller_pc == usize::MAX {
                        self.last_result = JsValue::from_obj(ap);
                    }
                    self.resolve_after_leaving(ap, Some(settle_val));
                    self.enqueue_async_gen_drain_if_needed(gc.gen_ref);
                    // Resumed from microtask drain — finish microtask!
                    return (self.pc == usize::MAX).then_some(self.last_result);
                }
                if gc.caller_pc == usize::MAX {
                    return Some(JsValue::UNDEFINED);
                }
                let res_obj = self.make_iter_result(effective, true);
                if let Some(cidx) = gc.cont_idx {
                    self.resume_native_continuation(cidx, res_obj);
                    return None;
                }
                self.sp = gc.ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = res_obj;
                self.sp += 1;
                return None;
            }
        }

        // Unified in-VM trampoline dispatch for NativeContinuation frames
        if let Some(FrameType::NativeContinuation(cont_idx)) = self.frames.last().map(|f| f.kind) {
            let frame = self.frames.pop().unwrap();
            self.resume_native_in_realm(cont_idx, effective, frame.realm_id);
            return if self.pc == usize::MAX { Some(self.last_result) } else { None };
        }

        let caller = self.frames.pop().expect("call frame underflow");
        if let FrameType::ModuleEval(mid) = caller.kind {
            if let Some(m) = self.modules.get_mut(mid as usize) {
                if !m.has_tla {
                    m.status = MOD_EVALUATED;
                }
            }
        }
        let mismatch = match caller.kind {
            FrameType::ProxyConstructCheck if !effective.is_obj() => Some("'construct' on proxy: trap returned non-object"),
            FrameType::ProxyGet(target, key) => self.proxy_get_mismatch(target, key, effective),
            _ => None,
        };
        if let Some(message) = mismatch {
            self.switch_realm(caller.realm_id);
            let mut proto = self.realm.type_error_proto;
            if matches!(caller.kind, FrameType::ProxyConstructCheck) {
                // Older portable snapshots did not save the dispatching
                // realm's TypeError prototype in the pending result slot.
                if let Some(saved) = self.stack[caller.ret_dst].as_obj()
                    .filter(|p| self.realms.iter().any(|r| r.type_error_proto == *p))
                {
                    proto = saved;
                }
            }
            let err = make_error_obj(
                &mut self.heap, &mut self.strings, &self.wk,
                proto, "TypeError",
                message,
            );
            // Restore caller state first so throw_value unwinds from caller
            self.prog_id = caller.prog_id;
            self.pc = caller.pc;
            self.scope = caller.scope;
            self.arg_base = caller.arg_base;
            self.arg_count = caller.arg_count;
            self.is_top_level = caller.is_top_level;
            self.is_eval = caller.is_eval;
            self.eval_result = caller.saved_eval_result;
            self.this_val = caller.this_val;
            self.callee = caller.callee;
            self.invoke_type = caller.invoke_type;
            self.strict = caller.strict;
            self.try_base = caller.try_base;
            self.sp = caller.ret_dst;
            if !self.throw_value(err) {
                self.last_error = err;
                return Some(JsValue::UNDEFINED);
            }
            return None;
        }
        let effective = match caller.kind {
            FrameType::OverrideReturn(v) => v,
            FrameType::TypeofResult => JsValue::from_str(self.typeof_val(effective)),
            _ => effective,
        };
        let mut derived_init_after: Option<GcRef> = None;
        let mut derived_bind_this = false;
        if let FrameType::CompileSetProto(proto_ref) = caller.kind {
            if let Some(obj) = effective.as_obj() {
                self.heap.set_proto(obj, Some(proto_ref));
            }
        } else if let FrameType::DerivedClassInit { proto, ctor, bind_this } = caller.kind {
            derived_bind_this = bind_this;
            if let Some(obj) = effective.as_obj() {
                if let Some(p) = proto {
                    self.heap.set_proto(obj, Some(p));
                }
                derived_init_after = ctor;
            }
        }
        if caller.kind == FrameType::TopLevel || (caller.pc == usize::MAX && caller.is_top_level) {
            // Returning from a microtask / nested sync call sentinel!
            self.sp = caller.ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = effective;
            self.sp += 1;
            self.prog_id = caller.prog_id;
            self.pc = caller.pc;
            self.scope = caller.scope;
            self.arg_base = caller.arg_base;
            self.arg_count = caller.arg_count;
            self.is_top_level = caller.is_top_level;
            self.is_eval = caller.is_eval;
            self.this_val = caller.this_val;
            self.callee = caller.callee;
            self.invoke_type = caller.invoke_type;
            self.strict = caller.strict;
            self.try_base = caller.try_base;
            self.switch_realm(caller.realm_id);
            return Some(effective);
        }
        if caller.restore_sp > 0 {
            self.ensure_stack(caller.restore_sp);
            self.stack[caller.ret_dst] = effective;
            self.sp = caller.restore_sp;
        } else {
            self.sp = caller.ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = effective;
            self.sp += 1;
        }
        self.prog_id = caller.prog_id;
        self.pc = caller.pc;
        self.scope = caller.scope;
        self.arg_base = caller.arg_base;
        self.arg_count = caller.arg_count;
        self.is_top_level = caller.is_top_level;
        if self.is_eval {
            self.eval_result = caller.saved_eval_result;
        }
        self.is_eval = caller.is_eval;
        self.this_val = caller.this_val;
        self.callee = caller.callee;
        self.invoke_type = caller.invoke_type;
        self.strict = caller.strict;
        self.try_base = caller.try_base;
        self.switch_realm(caller.realm_id);
        if derived_bind_this {
            if let Some((er, slot)) = self.heap.env_resolve_opt(self.scope, self.wk.special_this) {
                if !self.heap.get_env(er).get_slot(slot).is_empty() {
                    let err = make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.reference_error_proto,
                        "ReferenceError",
                        "Super constructor may only be called once",
                    );
                    if !self.throw_value(err) {
                        self.last_error = err;
                        return Some(JsValue::UNDEFINED);
                    }
                    return None;
                }
                self.heap.get_env_mut(er).set_slot(slot, effective);
            }
            if effective.is_obj() {
                self.this_val = effective;
            }
        }
        if caller.kind == FrameType::WrapCustomIter {
            if let CallOutcome::Throw(err) = self.open_iterator(caller.ret_dst) {
                if !self.throw_value(err) {
                    self.last_error = err;
                    return Some(JsValue::UNDEFINED);
                }
            }
            return None;
        }
        if let Some(ctor) = derived_init_after {
            if let Some(obj) = effective.as_obj() {
                let inst_inits = self.clone_class_instance_inits(ctor);
                if !inst_inits.is_empty() {
                    let cif = ClassInitFrame {
                        receiver: obj,
                        items: inst_inits,
                        index: 0,
                        skip_finalize: false,
                        ret_dst: caller.ret_dst,
                        restore_sp: if caller.restore_sp > 0 { caller.restore_sp } else { caller.ret_dst + 1 },
                        push_receiver: true,
                        caller_pc: self.pc,
                        caller: self.save_caller(),
                    };
                    if let CallOutcome::Throw(err) = self.drive_class_init_frame(cif) {
                        self.throw_value(err);
                    }
                }
            }
        }
        None
    }

    pub(super) fn execute_break(&mut self) {
        let frame = self.try_frames.pop().expect("break without try frame");
        let mut depth = frame.break_depth;
        let break_addr = frame.break_addr;
        loop {
            depth -= 1;
            if depth <= 0 {
                self.pc = break_addr;
                return;
            }
            if let Some(next) = self.try_frames.last_mut() {
                let finally_addr = next.finally_addr;
                if finally_addr >= 0 && matches!(next.state, TryState::Try | TryState::Catch) {
                    self.scope = next.saved_scope;
                    self.sp = next.saved_sp;
                    next.state = TryState::Finally;
                    next.resolve_kind = ResolveKind::Break;
                    next.break_depth = depth;
                    next.break_addr = break_addr;
                    next.saved_eval_result = self.eval_result;
                    self.pc = finally_addr as usize;
                    return;
                } else {
                    self.scope = next.saved_scope;
                    self.sp = next.saved_sp;
                    self.try_frames.pop();
                }
            } else {
                self.pc = break_addr;
                return;
            }
        }
    }
}
