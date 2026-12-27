//! `using` and `await using`

use super::*;

impl Vm {
    pub(super) fn restore_disposable_caller(&mut self, dm: &DisposableMethodCont) {
        self.restore_caller(dm.caller);
        self.pc = dm.next_pc;
        self.sp = dm.saved_sp;
    }

    pub(super) fn ensure_try_frame_disposables_id(&mut self) -> u32 {
        if let Some(tf) = self.try_frames.last_mut() {
            if tf.disposables_id == 0 {
                let id = self.next_disposables_id;
                self.next_disposables_id = self.next_disposables_id.wrapping_add(1).max(1);
                tf.disposables_id = id;
            }
            tf.disposables_id
        } else {
            0
        }
    }

    pub(super) fn restore_dispose_resource_caller(&mut self, dc: &DisposeResourceCont) {
        self.restore_caller(dc.caller);
        self.pc = dc.op_pc;
        self.sp = dc.saved_sp;
    }

    pub(super) fn record_disposal_error(&mut self, err: JsValue) {
        if let Some(tf) = self.try_frames.last_mut() {
            if tf.resolve_kind == ResolveKind::Throw {
                let prev = tf.value;
                let mut sup = JsObject::new(Some(self.realm.suppressed_error_proto));
                let ke = PropKey::Str(self.strings.intern_str("error"));
                let ks = PropKey::Str(self.strings.intern_str("suppressed"));
                let km = PropKey::Str(self.wk.message);
                let msg = JsValue::from_str(self.strings.intern_str("An error was suppressed during disposal."));
                prop_list_define(&mut sup.props, ke, PropDesc::data(err));
                prop_list_define(&mut sup.props, ks, PropDesc::data(prev));
                prop_list_define(&mut sup.props, km, PropDesc::method(msg, false));
                tf.value = JsValue::from_obj(self.heap.alloc(HeapObj::Object(sup)));
            } else {
                tf.resolve_kind = ResolveKind::Throw;
                tf.value = err;
            }
        }
    }

    pub(super) fn suspend_for_disposal_await(&mut self, awaited: JsValue, op_pc: usize) -> Option<JsValue> {
        let (awaited_p, value) = match awaited.as_obj() {
            Some(r) if matches!(self.heap.get(r), HeapObj::Promise(_)) => (r, None),
            _ => self.promise_to_await(awaited),
        };
        let done = self.suspend_until_disposed(awaited_p, op_pc);
        self.resolve_after_leaving(awaited_p, value);
        if self.pc == usize::MAX { done.or(Some(self.last_result)) } else { None }
    }

    fn suspend_until_disposed(&mut self, awaited_p: GcRef, op_pc: usize) -> Option<JsValue> {
        if let Some(tf) = self.try_frames.last_mut() {
            tf.awaiting_disposal = true;
        }
        if let Some(gc) = self.gen_callers.pop() {
            let saved_stack = self.stack[gc.gen_sp_base..self.sp].to_vec();
            let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(gc.gen_try_base..).map(|mut tf| {
                tf.saved_sp = tf.saved_sp.saturating_sub(gc.gen_sp_base);
                tf
            }).collect();
            let async_p = match self.heap.get_mut(gc.gen_ref) {
                HeapObj::Generator(g) => {
                    g.state = GEN_SUSPENDED_YIELD;
                    g.prog_id = self.prog_id;
                    g.pc = op_pc;
                    g.scope = self.scope;
                    g.strict = self.strict;
                    g.saved_stack = saved_stack;
                    g.saved_try_frames = saved_try_frames;
                    g.async_promise.unwrap_or(awaited_p)
                }
                _ => awaited_p,
            };
            self.attach_promise_reaction(awaited_p, PromiseReaction::ResumeAsync { gen_ref: gc.gen_ref });
            self.restore_caller(gc.caller);
            self.pc = gc.caller_pc;
            if let Some(cidx) = gc.cont_idx {
                self.resume_native_continuation(cidx, JsValue::from_obj(async_p));
                return None;
            }
            if self.pc == usize::MAX {
                return Some(JsValue::UNDEFINED);
            }
            self.sp = gc.ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = JsValue::from_obj(async_p);
            self.sp += 1;
            None
        } else {
            let saved_stack = self.stack[0..self.sp].to_vec();
            let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(..).collect();
            let tla_p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
            let gen_ref = self.heap.alloc(HeapObj::Generator(JsGenerator {
                state: GEN_SUSPENDED_YIELD,
                prog_id: self.prog_id,
                pc: op_pc,
                scope: self.scope,
                this_val: self.this_val,
                callee: self.callee,
                strict: self.strict,
                saved_args: Vec::new(),
                saved_stack,
                saved_try_frames,
                pending_resume_kind: GEN_RESUME_NEXT,
                pending_resume_val: JsValue::UNDEFINED,
                async_promise: Some(tla_p),
                async_queue: Vec::new(),
                delegate: None,
                delegate_next: None,
                is_async_gen: false,
                awaiting: AWAIT_NONE,
                proto: Some(self.realm.generator_proto),
            }));
            self.attach_promise_reaction(awaited_p, PromiseReaction::ResumeAsync { gen_ref });
            self.last_result = JsValue::from_obj(tla_p);
            self.pc = usize::MAX;
            Some(self.last_result)
        }
    }

    pub(super) fn finish_disposable_method(&mut self, dm: DisposableMethodCont, method: JsValue) {
        let is_callable = method.as_obj().map_or(false, |r| {
            matches!(self.heap.get(r), HeapObj::Fn(_) | HeapObj::NativeFn(_) | HeapObj::BoundFn(_) | HeapObj::AutoAccessorFn(_) | HeapObj::Proxy(_))
        });
        if !is_callable {
            self.restore_disposable_caller(&dm);
            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Invalid disposal method");
            if !self.throw_value(err) { self.last_error = err; }
            return;
        }
        let m_ref = method.as_obj().unwrap();
        let is_fallback = dm.is_async && dm.stage == DisposableStage::Sync;
        if let Some((_, list)) = self.disposables.iter_mut().find(|(i, _)| *i == dm.disposables_id) {
            list.push((dm.val, Some(m_ref), dm.is_async, is_fallback));
        } else {
            self.disposables.push((dm.disposables_id, vec![(dm.val, Some(m_ref), dm.is_async, is_fallback)]));
        }
        self.restore_disposable_caller(&dm);
    }

    pub(super) fn lookup_disposable_sym(&mut self, mut dm: DisposableMethodCont, sym_id: u32, stage: DisposableStage) {
        dm.stage = stage;
        match self.get_property_or_env(dm.val, JsValue::from_sym(sym_id)) {
            Ok(PropGet::Value(v)) => {
                self.advance_disposable_method(dm, v);
            }
            Ok(PropGet::Getter(getter, recv)) => {
                let slot = dm.slot;
                self.ensure_stack(slot + 2);
                self.sp = slot;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::DisposableMethod(dm));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                    }
                    CallOutcome::Returned => {
                        let v = self.stack[slot];
                        self.advance_disposable_method(dm, v);
                    }
                    CallOutcome::Throw(err) => {
                        self.restore_disposable_caller(&dm);
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                    _ => {}
                }
            }
            Ok(PropGet::ProxyTrap { handler, trap, target: pt, key, receiver, .. }) => {
                let slot = dm.slot;
                self.ensure_stack(slot + 5);
                self.stack[slot] = JsValue::from_obj(pt);
                self.stack[slot + 1] = key;
                self.stack[slot + 2] = receiver;
                self.sp = slot + 3;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), slot, 3, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::DisposableMethod(dm));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                    }
                    CallOutcome::Returned => {
                        let v = self.stack[slot];
                        self.advance_disposable_method(dm, v);
                    }
                    CallOutcome::Throw(err) => {
                        self.restore_disposable_caller(&dm);
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                    _ => {}
                }
            }
            Err(err) => {
                self.restore_disposable_caller(&dm);
                if !self.throw_value(err) { self.last_error = err; }
            }
            _ => {
                self.advance_disposable_method(dm, JsValue::UNDEFINED);
            }
        }
    }

    pub(super) fn advance_disposable_method(&mut self, dm: DisposableMethodCont, ret_val: JsValue) {
        if dm.stage == DisposableStage::Async && ret_val.is_nullish() {
            self.lookup_disposable_sym(dm, SYM_DISPOSE, DisposableStage::Sync);
        } else {
            self.finish_disposable_method(dm, ret_val);
        }
    }
}
