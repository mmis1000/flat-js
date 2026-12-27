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
                sup.is_error = true;
                let ke = PropKey::Str(self.strings.intern_str("error"));
                let ks = PropKey::Str(self.strings.intern_str("suppressed"));
                let km = PropKey::Str(self.wk.message);
                let msg = JsValue::from_str(self.strings.intern_str("An error was suppressed during disposal."));
                prop_list_define(&mut sup.props, ke, PropDesc::method(err, false));
                prop_list_define(&mut sup.props, ks, PropDesc::method(prev, false));
                prop_list_define(&mut sup.props, km, PropDesc::method(msg, false));
                tf.value = JsValue::from_obj(self.heap.alloc(HeapObj::Object(sup)));
            } else {
                tf.resolve_kind = ResolveKind::Throw;
                tf.value = err;
            }
        }
    }

    /// `Await(value)` of a disposal, after which `DisposeResources` runs again
    pub(super) fn await_disposal(&mut self, value: JsValue, op_pc: usize) -> Option<StepResult> {
        if let Some(tf) = self.try_frames.last_mut() {
            tf.has_awaited = true;
        }
        self.begin_await(value, op_pc, AWAIT_DISPOSAL)
    }

    pub(super) fn finish_disposable_method(&mut self, dm: DisposableMethodCont, method: JsValue) {
        if !method.as_obj().is_some_and(|r| self.is_callable_ref(r)) {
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
