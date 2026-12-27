//! Generators and `await`

use super::*;

impl Vm {
    pub(super) fn enqueue_async_gen_drain_if_needed(&mut self, gen_ref: GcRef) {
        let has_queued = matches!(
            self.heap.get(gen_ref),
            HeapObj::Generator(g) if g.is_async_gen && g.async_promise.is_none() && !g.async_queue.is_empty()
        );
        if has_queued {
            let job = self.new_job(PromiseReaction::AsyncGenDrain { gen_ref }, false, JsValue::UNDEFINED);
            self.microtasks.push_front(job);
        }
    }

    pub(super) fn resume_generator(&mut self, this_val: JsValue, resume_kind: u8, arg_val: JsValue, ret_dst: usize, queue_if_busy: bool) -> CallOutcome {
        let Some(gen_ref) = this_val.as_obj() else {
            return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Method Generator.prototype.next called on incompatible receiver"));
        };
        let (state, prog_id, gpc, gscope, gthis, gcallee, gstrict, gargs, gstack, gtrys, is_async_gen, has_async_p) = match self.heap.get(gen_ref) {
            HeapObj::Generator(g) => (
                g.state,
                g.prog_id,
                g.pc,
                g.scope,
                g.this_val,
                g.callee,
                g.strict,
                g.saved_args.clone(),
                g.saved_stack.clone(),
                g.saved_try_frames.clone(),
                g.is_async_gen,
                g.async_promise.is_some(),
            ),
            _ => {
                return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Method Generator.prototype.next called on incompatible receiver"));
            }
        };

        if is_async_gen && queue_if_busy && (state == GEN_EXECUTING || has_async_p) {
            let step_p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
            if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
                g.async_queue.push((resume_kind, arg_val, step_p));
            }
            self.sp = ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = JsValue::from_obj(step_p);
            self.sp += 1;
            return CallOutcome::Returned;
        }
        if state == GEN_EXECUTING {
            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Generator is already running");
            if is_async_gen {
                let p = self.alloc_promise(PROMISE_REJECTED, err);
                self.sp = ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = JsValue::from_obj(p);
                self.sp += 1;
                return CallOutcome::Returned;
            }
            return CallOutcome::Throw(err);
        }
        if is_async_gen && resume_kind == GEN_RESUME_RETURN && matches!(state, GEN_COMPLETED | GEN_SUSPENDED_START) {
            let promise = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
            let (hook, request) = self.async_gen_return_request(gen_ref, arg_val, promise);
            let slot = self.sp;
            self.ensure_stack(slot + 1);
            self.stack[slot] = request;
            self.sp = slot + 1;
            let hook = hook.map_or(JsValue::UNDEFINED, JsValue::from_obj);
            return self.invoke_callable(hook, JsValue::UNDEFINED, slot, 1, ret_dst, INVOKE_APPLY, false);
        }
        if state == GEN_COMPLETED {
            if resume_kind == GEN_RESUME_THROW {
                if is_async_gen {
                    let p = self.alloc_promise(PROMISE_REJECTED, arg_val);
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::from_obj(p);
                    self.sp += 1;
                    return CallOutcome::Returned;
                }
                return CallOutcome::Throw(arg_val);
            }
            let v = if resume_kind == GEN_RESUME_RETURN { arg_val } else { JsValue::UNDEFINED };
            let res = self.make_iter_result(v, true);
            self.sp = ret_dst;
            self.ensure_stack(self.sp + 1);
            self.sp += 1;
            if !is_async_gen {
                self.stack[ret_dst] = res;
                return CallOutcome::Returned;
            }
            let promise = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
            self.stack[ret_dst] = JsValue::from_obj(promise);
            let frames = self.frames.len();
            self.settle_promise(promise, false, res);
            // Reading an inherited `then` can run a getter
            return if self.frames.len() > frames { CallOutcome::EnteredFrame } else { CallOutcome::Returned };
        }
        if state == GEN_SUSPENDED_START {
            if resume_kind == GEN_RESUME_THROW {
                if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
                    g.state = GEN_COMPLETED;
                }
                if is_async_gen {
                    let p = self.alloc_promise(PROMISE_REJECTED, arg_val);
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::from_obj(p);
                    self.sp += 1;
                    return CallOutcome::Returned;
                }
                return CallOutcome::Throw(arg_val);
            }
            if resume_kind == GEN_RESUME_RETURN {
                if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
                    g.state = GEN_COMPLETED;
                }
                let out = self.make_iter_result(arg_val, true);
                self.sp = ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = out;
                self.sp += 1;
                return CallOutcome::Returned;
            }
        }
        if is_async_gen && !has_async_p {
            let step_p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
            if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
                g.async_promise = Some(step_p);
            }
        }

        // Save caller state and enter generator
        let gen_sp_base = self.sp;
        self.gen_callers.push(GenCallerFrame {
            gen_ref,
            gen_sp_base,
            gen_frame_base: self.frames.len(),
            gen_try_base: self.try_frames.len(),
            ret_dst,
            caller_pc: self.pc,
            caller: self.save_caller(),
            stop_at_pc: usize::MAX,
            cont_idx: None,
        });
        if let Some(function) = gcallee.as_obj() {
            self.switch_realm(self.function_realm_id(function));
        }

        if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
            g.state = GEN_EXECUTING;
            g.pending_resume_kind = resume_kind;
            g.pending_resume_val = arg_val;
        }

        self.prog_id = prog_id;
        self.pc = gpc;
        self.scope = gscope;
        self.this_val = gthis;
        self.callee = gcallee;
        self.strict = gstrict;
        self.invoke_type = INVOKE_APPLY;
        self.is_top_level = false;
        self.is_eval = false;
        self.try_base = self.try_frames.len();

        if state == GEN_SUSPENDED_START {
            self.ensure_stack(gen_sp_base + gargs.len() + 4);
            for (i, &a) in gargs.iter().enumerate() {
                self.stack[gen_sp_base + i] = a;
            }
            self.arg_base = gen_sp_base;
            self.arg_count = gargs.len();
            self.sp = gen_sp_base + gargs.len();
        } else {
            self.ensure_stack(gen_sp_base + gstack.len() + 4);
            for (i, &v) in gstack.iter().enumerate() {
                self.stack[gen_sp_base + i] = v;
            }
            self.sp = gen_sp_base + gstack.len();
            self.stack[self.sp] = arg_val;
            self.sp += 1;
            self.arg_base = gen_sp_base;
            self.arg_count = 0;
            for mut tf in gtrys {
                tf.saved_sp += gen_sp_base;
                self.try_frames.push(tf);
            }
        }
        CallOutcome::EnteredFrame
    }

    /// `Await(awaited)`, where the operand is no longer on the stack. The code goes on at `resume_pc` with the value on the stack,
    /// and `awaiting` tells it what it waited for. The result is what an instruction has to return, if anything.
    pub(super) fn begin_await(&mut self, awaited: JsValue, resume_pc: usize, awaiting: u8) -> Option<StepResult> {
        if !awaited.as_obj().is_some_and(|r| matches!(self.heap.get(r), HeapObj::Promise(_))) {
            let promise = self.promise_to_await(awaited);
            return self.await_promise(promise, resume_pc, awaiting);
        }
        // PromiseResolve(%Promise%, awaited) reads the constructor
        let slot = self.sp;
        let prc = PromiseResolveCtorCont { awaited, saved_sp: slot, next_pc: resume_pc, awaiting, caller: self.save_caller() };
        self.ensure_stack(slot + 5);
        let (function, this_val, argc) = match self.get_property_or_env(awaited, JsValue::from_str(self.wk.constructor)) {
            Ok(PropGet::Value(v)) => return self.await_with_constructor(prc, v),
            Ok(PropGet::WithUnscopables { .. }) => return self.await_with_constructor(prc, JsValue::UNDEFINED),
            Ok(PropGet::Getter(getter, receiver)) => (getter, receiver, 0),
            Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver, .. }) => {
                self.stack[slot] = JsValue::from_obj(target);
                self.stack[slot + 1] = key;
                self.stack[slot + 2] = receiver;
                (trap, JsValue::from_obj(handler), 3)
            }
            Err(err) => return self.fail_await(err, resume_pc, awaiting),
        };
        self.sp = slot + argc;
        let (saved_flen, saved_glen) = (self.frames.len(), self.gen_callers.len());
        match self.invoke_callable(JsValue::from_obj(function), this_val, slot, argc, slot, INVOKE_APPLY, false) {
            CallOutcome::EnteredFrame => {
                let cidx = self.continuations.len();
                self.continuations.push(NativeContinuation::PromiseResolveCtor(prc));
                self.attach_continuation(saved_flen, saved_glen, cidx);
                None
            }
            CallOutcome::Returned => {
                let constructor = self.stack[slot];
                self.sp = slot;
                self.await_with_constructor(prc, constructor)
            }
            CallOutcome::HostCall(id) => Some(StepResult::HostCall(id)),
            CallOutcome::CompileRequest => Some(StepResult::CompileRequest),
            CallOutcome::Throw(err) => {
                self.sp = slot;
                self.fail_await(err, resume_pc, awaiting)
            }
        }
    }

    fn await_with_constructor(&mut self, prc: PromiseResolveCtorCont, constructor: JsValue) -> Option<StepResult> {
        let promise = match prc.awaited.as_obj() {
            Some(r) if constructor == JsValue::from_obj(self.realm.promise_ctor) => (r, None),
            _ => self.promise_to_await(prc.awaited),
        };
        self.await_promise(promise, prc.next_pc, prc.awaiting)
    }

    fn await_promise(&mut self, (promise, value): (GcRef, Option<JsValue>), resume_pc: usize, awaiting: u8) -> Option<StepResult> {
        self.pc = resume_pc;
        if awaiting == AWAIT_DISPOSAL {
            if let Some(tf) = self.try_frames.last_mut() {
                tf.awaiting_disposal = true;
            }
        } else if awaiting != AWAIT_NONE {
            self.set_awaiting(awaiting);
        }
        self.finish_await_on_promise(promise, value).map(StepResult::Done)
    }

    fn set_awaiting(&mut self, awaiting: u8) {
        let Some(gc) = self.gen_callers.last() else { return };
        if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
            g.awaiting = awaiting;
            if awaiting == AWAIT_RETURN {
                g.delegate = None;
                g.delegate_next = None;
            }
        }
    }

    /// Goes on after an error of `Await` itself. Nothing was suspended.
    pub(super) fn fail_await(&mut self, err: JsValue, resume_pc: usize, awaiting: u8) -> Option<StepResult> {
        self.pc = resume_pc;
        match awaiting {
            AWAIT_DISPOSAL => self.record_disposal_error(err),
            AWAIT_RETURN_TO_DELEGATE => {
                // As if the promise had been rejected
                self.set_awaiting(awaiting);
                if let Some(HeapObj::Generator(g)) = self.gen_callers.last().map(|gc| gc.gen_ref).map(|r| self.heap.get_mut(r)) {
                    g.pending_resume_kind = GEN_RESUME_THROW;
                    g.pending_resume_val = err;
                }
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = JsValue::UNDEFINED;
                self.sp += 1;
            }
            _ => {
                if !self.throw_value(err) {
                    self.last_error = err;
                    return Some(StepResult::Thrown(err));
                }
            }
        }
        None
    }

    pub(super) fn resume_promise_resolve_ctor(&mut self, prc: PromiseResolveCtorCont, constructor: JsValue) {
        self.restore_caller(prc.caller);
        self.pc = prc.next_pc;
        self.sp = prc.saved_sp;
        if let Some(StepResult::Done(value)) = self.await_with_constructor(prc, constructor) {
            self.last_result = value;
            self.pc = usize::MAX;
        }
    }

    /// The hook that awaits the argument of `return()` for an async generator that has nothing left to run, and its argument
    pub(super) fn async_gen_return_request(&mut self, gen_ref: GcRef, value: JsValue, promise: GcRef) -> (Option<GcRef>, JsValue) {
        if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
            g.state = GEN_COMPLETED;
            // Until this is settled, other requests wait
            g.async_promise = Some(promise);
        }
        let (resolve, reject) = self.alloc_resolvers(promise);
        let mut request = JsArray::new(Some(self.realm.array_proto));
        request.elements.extend([gen_ref, resolve, reject, promise].map(JsValue::from_obj));
        request.elements.push(value);
        let request = JsValue::from_obj(self.heap.alloc(HeapObj::Array(request)));
        (self.root_hook("[asyncGenReturn]"), request)
    }

    /// Suspends until `awaited_p` is settled, and resolves it with `value` if there is one.
    pub(super) fn finish_await_on_promise(&mut self, awaited_p: GcRef, value: Option<JsValue>) -> Option<JsValue> {
        let done = self.suspend_until_settled(awaited_p);
        self.resolve_after_leaving(awaited_p, value);
        if self.pc == usize::MAX { done.or(Some(self.last_result)) } else { None }
    }

    fn suspend_until_settled(&mut self, awaited_p: GcRef) -> Option<JsValue> {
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
                    g.pc = self.pc;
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
                return if self.pc == usize::MAX { Some(self.last_result) } else { None };
            }
            self.sp = gc.ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = JsValue::from_obj(async_p);
            self.sp += 1;
            if self.pc == usize::MAX {
                self.last_result = JsValue::from_obj(async_p);
                return Some(JsValue::from_obj(async_p));
            }
            None
        } else {
            let saved_stack = self.stack[0..self.sp].to_vec();
            let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(..).collect();
            let gen_ref = self.heap.alloc(HeapObj::Generator(JsGenerator {
                state: GEN_SUSPENDED_YIELD,
                prog_id: self.prog_id,
                pc: self.pc,
                scope: self.scope,
                this_val: self.this_val,
                callee: self.callee,
                strict: self.strict,
                saved_args: Vec::new(),
                saved_stack,
                saved_try_frames,
                pending_resume_kind: GEN_RESUME_NEXT,
                pending_resume_val: JsValue::UNDEFINED,
                async_promise: None,
                async_queue: Vec::new(),
                delegate: None,
                delegate_next: None,
                is_async_gen: false,
                awaiting: AWAIT_NONE,
                proto: Some(self.realm.generator_proto),
            }));
            self.attach_promise_reaction(awaited_p, PromiseReaction::ResumeAsync { gen_ref });
            self.last_result = JsValue::UNDEFINED;
            self.pc = usize::MAX;
            Some(JsValue::UNDEFINED)
        }
    }

    /// A generator's parameter prologue has reached its body: park it and return it to the caller.
    #[inline(never)]
    pub(super) fn suspend_after_generator_prologue(&mut self) {
        let gc = self.gen_callers[self.gen_callers.len() - 1];
        let (pc, sp, scope) = (self.pc, self.sp, self.scope);
        self.gen_callers.pop();
        let saved_stack = self.stack[gc.gen_sp_base..sp].to_vec();
        let mut saved_trys = self.try_frames.split_off(gc.gen_try_base);
        for tf in &mut saved_trys {
            tf.saved_sp -= gc.gen_sp_base;
        }
        // ES262: Generator object's [[Prototype]] is read from callee.prototype AFTER
        // parameter declaration instantiation (so mutations during param defaults apply).
        let refreshed_proto = if let HeapObj::Generator(g) = self.heap.get(gc.gen_ref) {
            let is_ag = g.is_async_gen;
            let callee_obj = g.callee.as_obj();
            let r_id = callee_obj.and_then(|cr| match self.heap.get(cr) {
                HeapObj::Fn(f) => Some(f.realm_id),
                _ => None,
            });
            let fn_realm = r_id.and_then(|id| self.realms.get(id as usize)).unwrap_or(&self.realm);
            let default_p = if is_ag { fn_realm.async_generator_proto } else { fn_realm.generator_proto };
            callee_obj
                .and_then(|cr| self.lookup_proto_prop(Some(cr), PropKey::Str(self.wk.prototype)))
                .and_then(|d| match d.kind {
                    PropKind::Data { value, .. } => value.as_obj(),
                    _ => None,
                })
                .or(Some(default_p))
        } else {
            None
        };
        if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
            g.state = GEN_SUSPENDED_START;
            g.pc = pc;
            g.scope = scope;
            g.strict = self.strict;
            g.saved_args.clear();
            g.saved_stack = saved_stack;
            g.saved_try_frames = saved_trys;
            if let Some(rp) = refreshed_proto {
                g.proto = Some(rp);
            }
        }
        self.restore_caller(gc.caller);
        self.pc = gc.caller_pc;
        if let Some(cidx) = gc.cont_idx {
            // The continuation expects the suspended generator's registers.
            self.pc = pc;
            self.sp = sp;
            self.scope = scope;
            self.resume_native_continuation(cidx, JsValue::from_obj(gc.gen_ref));
            return;
        }
        self.sp = gc.ret_dst;
        self.ensure_stack(self.sp + 1);
        self.stack[self.sp] = JsValue::from_obj(gc.gen_ref);
        self.sp += 1;
    }
}
