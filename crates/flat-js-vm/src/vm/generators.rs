//! Generators and `await`

use super::*;

impl Vm {
    pub(super) fn enqueue_async_gen_drain_if_needed(&mut self, gen_ref: GcRef) {
        let has_queued = matches!(
            self.heap.get(gen_ref),
            HeapObj::Generator(g) if g.is_async_gen && g.async_promise.is_none() && !g.async_queue.is_empty()
        );
        if has_queued {
            let script = self.active_script();
            self.microtasks.push_front(Microtask {
                reaction: PromiseReaction::AsyncGenDrain { gen_ref },
                is_rejected: false,
                value: JsValue::UNDEFINED,
                script,
            });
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
            let out = if is_async_gen {
                JsValue::from_obj(self.alloc_promise(PROMISE_FULFILLED, res))
            } else { res };
            self.sp = ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = out;
            self.sp += 1;
            return CallOutcome::Returned;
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
                let res = self.make_iter_result(arg_val, true);
                let out = if is_async_gen {
                    JsValue::from_obj(self.alloc_promise(PROMISE_FULFILLED, res))
                } else { res };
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

    pub(super) fn suspend_async_gen_await_return(&mut self, val: JsValue, op_pc: usize) -> Option<JsValue> {
        self.suspend_async_gen_await_return_kind(val, op_pc, AWAIT_RETURN, true)
    }

    pub(super) fn suspend_async_gen_await_return_kind(&mut self, val: JsValue, op_pc: usize, awaiting: u8, clear_delegate: bool) -> Option<JsValue> {
        let gc = self.gen_callers.pop()?;
        let (awaited_p, need_settle) = if let Some(r) = val.as_obj() {
            if matches!(self.heap.get(r), HeapObj::Promise(_)) {
                (r, false)
            } else {
                (self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED), true)
            }
        } else {
            (self.alloc_promise(PROMISE_FULFILLED, val), false)
        };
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
                g.awaiting = awaiting;
                if clear_delegate {
                    g.delegate = None;
                    g.delegate_next = None;
                }
                g.async_promise.unwrap_or(awaited_p)
            }
            _ => awaited_p,
        };
        self.attach_promise_reaction(awaited_p, PromiseReaction::ResumeAsync { gen_ref: gc.gen_ref });
        self.restore_caller(gc.caller);
        self.pc = gc.caller_pc;
        let ret_val = JsValue::from_obj(async_p);
        if let Some(cidx) = gc.cont_idx {
            if need_settle {
                self.settle_promise(awaited_p, false, val);
            }
            self.resume_native_continuation(cidx, ret_val);
            return None;
        }
        self.sp = gc.ret_dst;
        self.ensure_stack(self.sp + 1);
        self.stack[self.sp] = ret_val;
        self.sp += 1;
        if need_settle {
            self.settle_promise(awaited_p, false, val);
        }
        if self.pc == usize::MAX { Some(ret_val) } else { None }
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
