//! What the host reads and answers

use super::*;

impl Vm {
    pub(super) fn lookup_fn_source(&mut self, prog_id: usize, offset: usize) -> Option<StrRef> {
        let (src, spans) = if prog_id == 0 {
            (&self.main_source_utf16, &self.main_fn_spans)
        } else {
            let ep = self.extra_programs.get(prog_id - 1)?;
            (&ep.source_utf16, &ep.fn_spans)
        };
        let &(_, s, e) = spans.iter().find(|(pc, _, _)| *pc == offset)?;
        let start = s as usize;
        let end = e as usize;
        if end <= start || end > src.len() {
            return None;
        }
        Some(self.strings.intern_utf16(&src[start..end]))
    }

    pub fn last_result(&self) -> JsValue {
        self.last_result
    }

    pub fn last_error(&self) -> JsValue {
        self.last_error
    }

    pub fn pending_host_call(&self) -> Option<&PendingHostCall> {
        self.pending_host_call.as_ref()
    }

    /// Resume after `StepResult::HostCall` with a return value from the host.
    pub fn resume_host_return(&mut self, val: JsValue) -> Result<(), VmError> {
        let pending = self.pending_host_call.take().ok_or(VmError::TypeError)?;
        let val = if pending.host_id == HOST_ID_TIME {
            JsValue::from_number(crate::builtins::time_clip(val.to_f64()))
        } else {
            val
        };
        self.sp = pending.ret_dst;
        self.ensure_stack(self.sp + 1);
        self.stack[self.sp] = val;
        self.sp += 1;
        Ok(())
    }

    /// Goes on after `Atomics.wait` if that is over. Returns whether the VM can run.
    pub fn resume_wait(&mut self) -> bool {
        if !self.pending_host_call.as_ref().is_some_and(|p| p.host_id == HOST_ID_WAIT) {
            return true;
        }
        let Some((_, timed_out)) = crate::agents::next_ended(self.heap.agent, false) else { return false };
        let result = JsValue::from_str(self.strings.intern_str(if timed_out { "timed-out" } else { "ok" }));
        self.resume_host_return(result).is_ok()
    }

    /// A `SharedArrayBuffer` for memory that another VM may use too
    pub fn shared_buffer(&mut self, data: crate::agents::Bytes, max_byte_length: Option<usize>) -> JsValue {
        let proto = Some(self.realm.sab_proto);
        JsValue::from_obj(self.heap.alloc(HeapObj::ArrayBuffer(crate::heap::JsArrayBuffer { data, max_byte_length, shared: true, detached: false, immutable: false, proto })))
    }

    pub(super) fn next_microtask(&mut self) -> Option<Microtask> {
        // Another VM, or the time, can end the waits of `Atomics.waitAsync`
        while !self.heap.wait_resolvers.is_empty() {
            let Some((id, timed_out)) = crate::agents::next_ended(self.heap.agent, true) else { break };
            let Some(at) = self.heap.wait_resolvers.iter().position(|r| r.0 == id) else { continue };
            let (_, resolve) = self.heap.wait_resolvers.remove(at);
            let value = JsValue::from_str(self.strings.intern_str(if timed_out { "timed-out" } else { "ok" }));
            let target_promise = self.alloc_promise(0, JsValue::UNDEFINED);
            let script = self.active_script();
            self.microtasks.push_back(Microtask {
                reaction: PromiseReaction::Then { target_promise, on_fulfilled: resolve.as_obj(), on_rejected: None },
                is_rejected: false,
                value,
                script,
            });
        }
        if self.microtasks.is_empty() {
            self.queue_finalizer();
        }
        // This ends the job in which the targets of a `WeakRef` had to stay
        self.heap.release_kept();
        self.microtasks.pop_front()
    }

    /// Once everything else ran, call a `FinalizationRegistry` back for one object that is gone.
    pub(super) fn queue_finalizer(&mut self) {
        let Some((callback, held)) = self.heap.next_finalized() else { return };
        let target_promise = self.alloc_promise(0, JsValue::UNDEFINED);
        let script = self.active_script();
        self.microtasks.push_back(Microtask {
            reaction: PromiseReaction::Then { target_promise, on_fulfilled: callback.as_obj(), on_rejected: None },
            is_rejected: false,
            value: held,
            script,
        });
    }

    /// Resume after `StepResult::HostCall` by throwing a JS error value.
    pub fn resume_host_throw(&mut self, err: JsValue) -> StepResult {
        if self.pending_host_call.take().is_none() {
            return StepResult::Error(VmError::TypeError);
        }
        if self.throw_value(err) {
            StepResult::Yielded
        } else {
            self.last_error = err;
            StepResult::Thrown(err)
        }
    }
}
