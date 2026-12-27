//! Promises and microtasks

use super::*;

impl Vm {
    pub(super) fn alloc_promise(&mut self, state: u8, result: JsValue) -> GcRef {
        let promise = self.heap.alloc(HeapObj::Promise(JsPromise {
            state,
            result,
            reactions: Vec::new(),
            proto: Some(self.realm.promise_proto),
            props: None,
            handled: false,
        }));
        if state == PROMISE_REJECTED {
            self.note_rejection(promise);
        }
        promise
    }

    /// The promise that `await value` waits for, if reading `value.constructor` is not needed or was done. The second value is
    /// what to resolve it with, by `resolve_after_leaving`.
    pub(super) fn promise_to_await(&mut self, value: JsValue) -> (GcRef, Option<JsValue>) {
        if value.is_obj() {
            (self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED), Some(value))
        } else {
            (self.alloc_promise(PROMISE_FULFILLED, value), None)
        }
    }

    /// Resolves `promise` after the frame that did so was suspended or left. If `value.then` is a getter, it is called as if
    /// by the code that runs next, so what comes after this must not depend on the stack or the position.
    pub(super) fn resolve_after_leaving(&mut self, promise: GcRef, value: Option<JsValue>) {
        let Some(value) = value else { return };
        if self.last_error.is_undefined() {
            self.settle_promise(promise, false, value);
        } else {
            // Nothing can be called on the way to the host
            let script = self.active_script();
            self.microtasks.push_back(Microtask {
                reaction: PromiseReaction::Then { target_promise: promise, on_fulfilled: None, on_rejected: None },
                is_rejected: false,
                value,
                script,
            });
        }
    }

    pub(super) fn settle_promise(&mut self, promise_ref: GcRef, is_reject: bool, value: JsValue) {
        // If resolving with another Promise, chain onto it!
        if !is_reject {
            if let Some(vr) = value.as_obj() {
                if vr == promise_ref {
                    let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Chaining cycle detected for promise");
                    self.settle_promise(promise_ref, true, err);
                    return;
                }
                // Check for custom thenable (`typeof value.then === 'function'`, including getters & Proxies!)
                let k_then = self.strings.intern_str("then");
                match self.get_property_or_env(value, JsValue::from_str(k_then)) {
                    Ok(PropGet::Value(then_val)) => {
                        if let Some(then_fn) = then_val.as_obj() {
                            if self.is_callable_ref(then_fn) {
                                let script = self.active_script();
                                self.microtasks.push_back(Microtask {
                                    reaction: PromiseReaction::ResolveThenable {
                                        target_promise: promise_ref,
                                        thenable: vr,
                                        then_fn,
                                    },
                                    is_rejected: false,
                                    value: JsValue::UNDEFINED,
                                    script,
                                });
                                return;
                            }
                        }
                    }
                    Ok(PropGet::Getter(getter, recv)) => {
                        let saved_sp = self.sp;
                        let stg = SettleThenGetterCont {
                            promise_ref,
                            thenable: vr,
                            saved_sp,
                            caller_pc: self.pc,
                            caller: self.save_caller(),
                        };
                        self.ensure_stack(saved_sp + 2);
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(JsValue::from_obj(getter), recv, saved_sp, 0, saved_sp, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::SettleThenGetter(stg));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                                return;
                            }
                            CallOutcome::Returned => {
                                let then_val = self.stack[saved_sp];
                                self.sp = saved_sp;
                                if let Some(then_fn) = then_val.as_obj() {
                                    if self.is_callable_ref(then_fn) {
                                        let script = self.active_script();
                                        self.microtasks.push_back(Microtask {
                                            reaction: PromiseReaction::ResolveThenable {
                                                target_promise: promise_ref,
                                                thenable: vr,
                                                then_fn,
                                            },
                                            is_rejected: false,
                                            value: JsValue::UNDEFINED,
                                            script,
                                        });
                                        return;
                                    }
                                }
                            }
                            CallOutcome::Throw(err) => {
                                self.sp = saved_sp;
                                self.settle_promise_direct(promise_ref, true, err);
                                return;
                            }
                            _ => {}
                        }
                    }
                    Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver, .. }) => {
                        let saved_sp = self.sp;
                        let stg = SettleThenGetterCont {
                            promise_ref,
                            thenable: vr,
                            saved_sp,
                            caller_pc: self.pc,
                            caller: self.save_caller(),
                        };
                        self.ensure_stack(saved_sp + 4);
                        self.stack[saved_sp] = JsValue::from_obj(target);
                        self.stack[saved_sp + 1] = key;
                        self.stack[saved_sp + 2] = receiver;
                        self.sp = saved_sp + 3;
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), saved_sp, 3, saved_sp, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::SettleThenGetter(stg));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                                return;
                            }
                            CallOutcome::Returned => {
                                let then_val = self.stack[saved_sp];
                                self.sp = saved_sp;
                                if let Some(then_fn) = then_val.as_obj() {
                                    if self.is_callable_ref(then_fn) {
                                        let script = self.active_script();
                                        self.microtasks.push_back(Microtask {
                                            reaction: PromiseReaction::ResolveThenable {
                                                target_promise: promise_ref,
                                                thenable: vr,
                                                then_fn,
                                            },
                                            is_rejected: false,
                                            value: JsValue::UNDEFINED,
                                            script,
                                        });
                                        return;
                                    }
                                }
                            }
                            CallOutcome::Throw(err) => {
                                self.sp = saved_sp;
                                self.settle_promise_direct(promise_ref, true, err);
                                return;
                            }
                            _ => {}
                        }
                    }
                    Err(err) => {
                        self.settle_promise_direct(promise_ref, true, err);
                        return;
                    }
                    _ => {}
                }
            }
        }
        self.settle_promise_direct(promise_ref, is_reject, value);
    }

    pub(super) fn settle_promise_direct(&mut self, promise_ref: GcRef, is_reject: bool, value: JsValue) {
        let reactions = match self.heap.get_mut(promise_ref) {
            HeapObj::Promise(p) => {
                if p.state != PROMISE_PENDING {
                    return;
                }
                p.state = if is_reject { PROMISE_REJECTED } else { PROMISE_FULFILLED };
                p.result = value;
                core::mem::take(&mut p.reactions)
            }
            _ => return,
        };
        if is_reject && reactions.is_empty() {
            self.note_rejection(promise_ref);
        }
        for reaction in reactions {
            let script = self.active_script();
            self.microtasks.push_back(Microtask {
                reaction,
                is_rejected: is_reject,
                value,
                script,
            });
        }
    }

    /// The resolve and reject functions of `promise`.
    pub(super) fn alloc_resolvers(&mut self, promise: GcRef) -> (GcRef, GcRef) {
        if self.heap.resolver_props.is_empty() {
            let hidden = |v| PropDesc::readonly(v, false, true);
            self.heap.resolver_props = PropList::from_iter([
                (PropKey::Str(self.wk.length), hidden(JsValue::from_i32(1))),
                (PropKey::Str(self.wk.name), hidden(JsValue::from_str(self.wk.empty))),
            ]);
        }
        let proto = Some(self.realm.function_proto);
        let new = |is_reject, partner| {
            HeapObj::PromiseResolver(JsPromiseResolver { promise, is_reject, partner, called: false, proto })
        };
        let resolve = self.heap.alloc(new(false, None));
        let reject = self.heap.alloc(new(true, Some(resolve)));
        if let HeapObj::PromiseResolver(p) = self.heap.get_mut(resolve) {
            p.partner = Some(reject);
        }
        (resolve, reject)
    }

    pub(super) fn call_resolver(&mut self, resolver: GcRef, value: JsValue) {
        let HeapObj::PromiseResolver(p) = self.heap.get_mut(resolver) else { return };
        let (promise, is_reject, partner) = (p.promise, p.is_reject, p.partner);
        if core::mem::replace(&mut p.called, true) {
            return;
        }
        if let Some(HeapObj::PromiseResolver(p)) = partner.map(|r| self.heap.get_mut(r)) {
            p.called = true;
        }
        self.settle_promise(promise, is_reject, value);
    }

    pub(super) fn attach_promise_reaction(&mut self, promise_ref: GcRef, reaction: PromiseReaction) {
        let settled = match self.heap.get_mut(promise_ref) {
            HeapObj::Promise(p) => {
                p.handled = true;
                if p.state == PROMISE_PENDING {
                    p.reactions.push(reaction);
                    None
                } else {
                    Some((p.state == PROMISE_REJECTED, p.result))
                }
            }
            _ => None,
        };
        if let Some((is_rejected, value)) = settled {
            let script = self.active_script();
            self.microtasks.push_back(Microtask {
                reaction,
                is_rejected,
                value,
                script,
            });
        }
    }

    pub(super) fn handle_promise_builtin(
        &mut self,
        id: u16,
        this_val: JsValue,
        arg_start: usize,
        arg_count: usize,
        ret_dst: usize,
    ) -> CallOutcome {
        let arg = |vm: &Vm, i: usize| {
            if i < arg_count { vm.stack[arg_start + i] } else { JsValue::UNDEFINED }
        };
        match id {
            B_PROMISE_CTOR => {
                let executor = arg(self, 0);
                if !executor.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                    return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Promise resolver is not a function"));
                }
                let new_target = self.pending_new_target
                    .take()
                    .and_then(|v| v.as_obj())
                    .or_else(|| self.new_target.as_obj())
                    .or_else(|| {
                        self.heap
                            .env_resolve_opt(self.scope, self.wk.special_new_target)
                            .and_then(|(er, slot)| self.heap.get_env(er).get_slot(slot).as_obj())
                    });
                if let Some(nt) = new_target.filter(|&nt| self.own_or_inherited_prototype(nt).is_none()) {
                    if self.is_revoked_function(nt) {
                        return CallOutcome::Throw(self.revoked_new_target_error());
                    }
                }
                let override_proto = new_target.map(|nt| self.proto_from_new_target(nt, self.realm.promise_proto));
                let p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                if let Some(op) = override_proto {
                    if let HeapObj::Promise(pr) = self.heap.get_mut(p) {
                        pr.proto = Some(op);
                    }
                }
                let (res_fn, rej_fn) = self.alloc_resolvers(p);
                // Invoke executor(resolve, reject) synchronously; result of `new Promise(...)` is `p`!
                // Place `p` at `ret_dst`, run executor at `ret_dst + 1` with `restore_sp = ret_dst + 1`!
                self.ensure_stack(ret_dst + 5);
                self.stack[ret_dst] = JsValue::from_obj(p);
                let ex_arg_start = ret_dst + 1;
                self.stack[ex_arg_start] = JsValue::from_obj(res_fn);
                self.stack[ex_arg_start + 1] = JsValue::from_obj(rej_fn);
                self.sp = ex_arg_start + 2;
                let before_frames = self.frames.len();
                match self.invoke_callable(executor, JsValue::UNDEFINED, ex_arg_start, 2, ex_arg_start, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        if let Some(f) = self.frames.get_mut(before_frames) {
                            f.restore_sp = ret_dst + 1;
                            f.kind = FrameType::PromiseExecutor(p, rej_fn);
                        }
                        CallOutcome::EnteredFrame
                    }
                    CallOutcome::Returned => {
                        self.sp = ret_dst + 1;
                        CallOutcome::Returned
                    }
                    CallOutcome::Throw(err) => {
                        self.call_resolver(rej_fn, err);
                        self.sp = ret_dst + 1;
                        CallOutcome::Returned
                    }
                    other => other,
                }
            }
            B_PROMISE_THEN | crate::builtins::B_VM_PROMISE_THEN => {
                // `__vm__.promiseThen` takes the promise as its first argument
                let first = if id == B_PROMISE_THEN { 0 } else { 1 };
                let this_val = if first == 0 { this_val } else { arg(self, 0) };
                let Some(pr) = this_val.as_obj() else {
                    return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Promise.prototype.then called on incompatible receiver"));
                };
                if !matches!(self.heap.get(pr), HeapObj::Promise(_)) {
                    return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Promise.prototype.then called on incompatible receiver"));
                }
                let handler = |v: JsValue| v.as_obj().filter(|&f| self.is_callable_ref(f));
                let (on_fulfilled, on_rejected) = (handler(arg(self, first)), handler(arg(self, first + 1)));
                let target_promise = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                self.attach_promise_reaction(
                    pr,
                    PromiseReaction::Then {
                        target_promise,
                        on_fulfilled,
                        on_rejected,
                    },
                );
                self.sp = ret_dst;
                self.stack[self.sp] = JsValue::from_obj(target_promise);
                self.sp += 1;
                CallOutcome::Returned
            }
            _ => CallOutcome::Returned,
        }
    }

    /// A built-in goes through its receiver, its first argument and its result about once.
    #[inline]
    pub(super) fn count_native_work(&self, this_val: JsValue, res: &Result<JsValue, JsValue>) {
        let len = |v: JsValue| {
            if v.is_str() {
                self.strings.len_of(v.as_str_unchecked())
            } else if let Some(r) = v.as_obj() {
                match self.heap.get(r) {
                    HeapObj::Array(a) => a.elements.len(),
                    HeapObj::TypedArray(a) => a.length,
                    _ => 0,
                }
            } else {
                0
            }
        };
        let first = self.arg_scratch.first().copied().unwrap_or(JsValue::UNDEFINED);
        let total = len(this_val) + len(first) + res.map_or(0, len);
        if total > crate::limits::LONG {
            // Most built-ins copy or look at a part only
            crate::limits::spend(total as u64 / 4);
        }
    }

    /// Settle a promise with what a reaction handler returned. Reading `then` may enter a getter, which runs here.
    pub(super) fn settle_from_microtask(&mut self, promise: GcRef, is_reject: bool, value: JsValue, fuel: u32) -> Option<StepResult> {
        self.sp = 0;
        self.frames.clear();
        self.try_frames.clear();
        self.gen_callers.clear();
        self.pc = usize::MAX;
        self.settle_promise(promise, is_reject, value);
        if self.frames.is_empty() {
            return None;
        }
        self.active_microtask_running = true;
        self.active_microtask_target = None;
        match self.step(fuel) {
            StepResult::Done(_) => {
                self.active_microtask_running = false;
                None
            }
            StepResult::Thrown(err) => {
                self.active_microtask_running = false;
                self.last_error = err;
                Some(StepResult::Thrown(err))
            }
            other => Some(other),
        }
    }

    /// Drain all queued Promise / async-await microtasks up to `fuel` instructions.
    pub fn drain_microtasks(&mut self, mut fuel: u32) -> StepResult {
        self.fuel_left = fuel;
        if self.active_microtask_running {
            match self.step(fuel) {
                StepResult::Done(v) => {
                    self.active_microtask_running = false;
                    if let Some(tp) = self.active_microtask_target.take() {
                        let rv = if self.sp > 0 { self.stack[0] } else { v };
                        if let Some(res) = self.settle_from_microtask(tp, false, rv, fuel) {
                            return res;
                        }
                    }
                    self.active_thenable_reject = None;
                }
                StepResult::Thrown(err) => {
                    self.active_microtask_running = false;
                    if let Some(tp) = self.active_microtask_target.take() {
                        self.settle_promise(tp, true, err);
                    } else if let Some(reject) = self.active_thenable_reject.take() {
                        self.call_resolver(reject, err);
                    } else {
                        self.last_error = err;
                        return StepResult::Thrown(err);
                    }
                }
                other => return other,
            }
        }
        while let Some(mt) = self.next_microtask() {
            self.job_script = mt.script;
            match mt.reaction {
                PromiseReaction::Then { target_promise, on_fulfilled, on_rejected } => {
                    let handler = if mt.is_rejected { on_rejected } else { on_fulfilled };
                    if let Some(h_ref) = handler {
                        // Execute `handler(mt.value)` in a clean top-level frame
                        self.sp = 0;
                        self.frames.clear();
                        self.try_frames.clear();
                        self.is_top_level = true;
                        self.is_eval = false;
                        self.ensure_stack(4);
                        self.stack[0] = mt.value;
                        self.sp = 1;
                        self.pc = usize::MAX;
                        match self.invoke_callable(JsValue::from_obj(h_ref), JsValue::UNDEFINED, 0, 1, 0, INVOKE_APPLY, false) {
                            CallOutcome::Returned => {
                                let res = self.stack[0];
                                if let Some(res) = self.settle_from_microtask(target_promise, false, res, fuel) {
                                    return res;
                                }
                            }
                            CallOutcome::Throw(err) => {
                                self.settle_promise(target_promise, true, err);
                            }
                            CallOutcome::EnteredFrame => {
                                if let Some(f) = self.frames.last_mut() {
                                    f.is_top_level = true;
                                }
                                self.active_microtask_running = true;
                                self.active_microtask_target = Some(target_promise);
                                match self.step(fuel) {
                                    StepResult::Done(v) => {
                                        self.active_microtask_running = false;
                                        self.active_microtask_target = None;
                                        let rv = if self.sp > 0 { self.stack[0] } else { v };
                                        if let Some(res) = self.settle_from_microtask(target_promise, false, rv, fuel) {
                                            return res;
                                        }
                                    }
                                    StepResult::Thrown(err) => {
                                        self.active_microtask_running = false;
                                        self.active_microtask_target = None;
                                        self.settle_promise(target_promise, true, err);
                                    }
                                    other => return other,
                                }
                            }
                            CallOutcome::HostCall(id) => {
                                self.active_microtask_running = true;
                                self.active_microtask_target = Some(target_promise);
                                return StepResult::HostCall(id);
                            }
                            CallOutcome::CompileRequest => {
                                self.active_microtask_running = true;
                                self.active_microtask_target = Some(target_promise);
                                return StepResult::CompileRequest;
                            }
                        }
                    } else {
                        if let Some(res) = self.settle_from_microtask(target_promise, mt.is_rejected, mt.value, fuel) {
                            return res;
                        }
                    }
                }
                PromiseReaction::ResolveThenable { target_promise, thenable, then_fn } => {
                    let (res_fn, rej_fn) = self.alloc_resolvers(target_promise);
                    self.sp = 0;
                    self.frames.clear();
                    self.try_frames.clear();
                    self.is_top_level = true;
                    self.is_eval = false;
                    self.ensure_stack(4);
                    self.stack[0] = JsValue::from_obj(res_fn);
                    self.stack[1] = JsValue::from_obj(rej_fn);
                    self.sp = 2;
                    self.pc = usize::MAX;
                    match self.invoke_callable(JsValue::from_obj(then_fn), JsValue::from_obj(thenable), 0, 2, 0, INVOKE_APPLY, false) {
                        CallOutcome::Returned => {}
                        CallOutcome::Throw(err) => self.call_resolver(rej_fn, err),
                        CallOutcome::EnteredFrame => {
                            if let Some(f) = self.frames.last_mut() {
                                f.is_top_level = true;
                            }
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            self.active_thenable_reject = Some(rej_fn);
                            match self.step(fuel) {
                                StepResult::Done(_) => {
                                    self.active_microtask_running = false;
                                    self.active_thenable_reject = None;
                                }
                                StepResult::Thrown(err) => {
                                    self.active_microtask_running = false;
                                    self.active_thenable_reject = None;
                                    self.call_resolver(rej_fn, err);
                                }
                                other => return other,
                            }
                        }
                        CallOutcome::HostCall(id) => {
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            self.active_thenable_reject = Some(rej_fn);
                            return StepResult::HostCall(id);
                        }
                        CallOutcome::CompileRequest => {
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            self.active_thenable_reject = Some(rej_fn);
                            return StepResult::CompileRequest;
                        }
                    }
                }
                PromiseReaction::ResumeAsync { gen_ref } => {
                    self.sp = 0;
                    self.frames.clear();
                    self.try_frames.clear();
                    self.gen_callers.clear();
                    self.pc = usize::MAX;
                    match self.resume_generator(JsValue::from_obj(gen_ref), GEN_RESUME_NEXT, mt.value, 0, false) {
                        CallOutcome::EnteredFrame => {
                            // `yield*` passes the rejection of the argument of `return` on to its iterator
                            let mut is_rejected = mt.is_rejected;
                            if let (true, HeapObj::Generator(g)) = (is_rejected, self.heap.get_mut(gen_ref)) {
                                if g.awaiting == AWAIT_RETURN_TO_DELEGATE {
                                    g.pending_resume_kind = GEN_RESUME_THROW;
                                    g.pending_resume_val = mt.value;
                                    is_rejected = false;
                                }
                            }
                            if is_rejected {
                                self.sp -= 1;
                                if self.try_frames.last().map_or(false, |tf| tf.awaiting_disposal) {
                                    if let Some(tf) = self.try_frames.last_mut() {
                                        tf.awaiting_disposal = false;
                                    }
                                    self.record_disposal_error(mt.value);
                                } else if !self.throw_value(mt.value) {
                                    self.last_error = mt.value;
                                    return StepResult::Thrown(mt.value);
                                } else if self.pc == usize::MAX {
                                    continue;
                                }
                            } else if self.try_frames.last().map_or(false, |tf| tf.awaiting_disposal) {
                                self.sp -= 1;
                                if let Some(tf) = self.try_frames.last_mut() {
                                    tf.awaiting_disposal = false;
                                }
                            }
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            match self.step(fuel) {
                                StepResult::Done(_) => {
                                    self.active_microtask_running = false;
                                }
                                StepResult::Thrown(err) => {
                                    self.active_microtask_running = false;
                                    self.last_error = err;
                                    return StepResult::Thrown(err);
                                }
                                other => return other,
                            }
                        }
                        CallOutcome::Returned => {}
                        CallOutcome::Throw(err) => {
                            self.last_error = err;
                            return StepResult::Thrown(err);
                        }
                        CallOutcome::HostCall(id) => {
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            return StepResult::HostCall(id);
                        }
                        CallOutcome::CompileRequest => {
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            return StepResult::CompileRequest;
                        }
                    }
                }
                PromiseReaction::AsyncGenDrain { gen_ref } => {
                    let next_req = match self.heap.get_mut(gen_ref) {
                        HeapObj::Generator(g) if g.is_async_gen && g.async_promise.is_none() && !g.async_queue.is_empty() => {
                            let req = g.async_queue.remove(0);
                            Some((g.state, req))
                        }
                        _ => None,
                    };
                    let Some((gstate, (rk, av, step_p))) = next_req else { continue; };
                    if gstate == GEN_COMPLETED {
                        if rk == GEN_RESUME_THROW {
                            self.settle_promise(step_p, true, av);
                        } else {
                            let v = if rk == GEN_RESUME_RETURN { av } else { JsValue::UNDEFINED };
                            let res = self.make_iter_result(v, true);
                            self.settle_promise(step_p, false, res);
                        }
                        self.enqueue_async_gen_drain_if_needed(gen_ref);
                        continue;
                    }
                    if gstate == GEN_SUSPENDED_START && (rk == GEN_RESUME_THROW || rk == GEN_RESUME_RETURN) {
                        if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
                            g.state = GEN_COMPLETED;
                        }
                        if rk == GEN_RESUME_THROW {
                            self.settle_promise(step_p, true, av);
                        } else {
                            let res = self.make_iter_result(av, true);
                            self.settle_promise(step_p, false, res);
                        }
                        self.enqueue_async_gen_drain_if_needed(gen_ref);
                        continue;
                    }
                    if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
                        g.async_promise = Some(step_p);
                    }
                    self.sp = 0;
                    self.frames.clear();
                    self.try_frames.clear();
                    self.gen_callers.clear();
                    self.pc = usize::MAX;
                    match self.resume_generator(JsValue::from_obj(gen_ref), rk, av, 0, false) {
                        CallOutcome::EnteredFrame => {
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            match self.step(fuel) {
                                StepResult::Done(_) => {
                                    self.active_microtask_running = false;
                                }
                                StepResult::Thrown(err) => {
                                    self.active_microtask_running = false;
                                    self.last_error = err;
                                    return StepResult::Thrown(err);
                                }
                                other => return other,
                            }
                        }
                        CallOutcome::Returned => {}
                        CallOutcome::Throw(err) => {
                            self.last_error = err;
                            return StepResult::Thrown(err);
                        }
                        CallOutcome::HostCall(id) => {
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            return StepResult::HostCall(id);
                        }
                        CallOutcome::CompileRequest => {
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            return StepResult::CompileRequest;
                        }
                    }
                }
            }
            // A script can queue callbacks forever, so running one costs something even if it is native.
            fuel = self.fuel_left.min(fuel).saturating_sub(20);
            if (fuel == 0 || crate::limits::slice_is_over()) && (!self.microtasks.is_empty() || self.heap.has_finalized()) {
                return self.end_slice();
            }
            self.fuel_left = fuel;
        }
        StepResult::Done(self.last_result)
    }

    pub(super) fn resume_promise_resolve_ctor(&mut self, prc: PromiseResolveCtorCont, ctor_val: JsValue) {
        self.restore_caller(prc.caller);
        self.pc = prc.next_pc;
        self.sp = prc.saved_sp;
        let (awaited_p, value) = if ctor_val == JsValue::from_obj(self.realm.promise_ctor) {
            (prc.awaited.as_obj().unwrap(), None)
        } else {
            self.promise_to_await(prc.awaited)
        };
        if let Some(done_val) = self.finish_await_on_promise(awaited_p, value) {
            self.last_result = done_val;
            self.pc = usize::MAX;
        }
    }
}
