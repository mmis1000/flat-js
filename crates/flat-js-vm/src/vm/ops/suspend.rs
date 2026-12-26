//! Generators and async functions

use super::*;

impl Vm {
    /// `yield` and `await`
    pub(super) fn op_suspend(&mut self, op: i32) -> StepResult {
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
                op::YIELD => {
                    sp -= 1;
                    let yielded_val = self.stack[sp];
                    let gc = self.gen_callers.pop().expect("yield outside generator");
                    let saved_stack = self.stack[gc.gen_sp_base..sp].to_vec();
                    let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(gc.gen_try_base..).map(|mut tf| {
                        tf.saved_sp = tf.saved_sp.saturating_sub(gc.gen_sp_base);
                        tf
                    }).collect();
                    let (is_ag, was_await_yield, resume_kind_after_await) = match self.heap.get_mut(gc.gen_ref) {
                        HeapObj::Generator(g) => {
                            let w = g.awaiting == AWAIT_YIELD;
                            let rk = g.pending_resume_kind;
                            if w {
                                g.awaiting = AWAIT_NONE;
                                g.pending_resume_kind = GEN_RESUME_NEXT;
                            }
                            (g.is_async_gen, w, rk)
                        }
                        _ => (false, false, GEN_RESUME_NEXT),
                    };
                    if was_await_yield && resume_kind_after_await == GEN_RESUME_THROW {
                        self.gen_callers.push(gc);
                        handle_throw!(yielded_val);
                    }
                    if is_ag && !was_await_yield {
                        // ES262 27.6.3.8 AsyncGeneratorYield step 5: Set value to ? Await(value).
                        let (awaited_p, need_settle) = if let Some(pr) = yielded_val.as_obj() {
                            if matches!(self.heap.get(pr), HeapObj::Promise(_)) {
                                (pr, false)
                            } else {
                                (self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED), true)
                            }
                        } else {
                            (self.alloc_promise(PROMISE_FULFILLED, yielded_val), false)
                        };
                        let async_p = match self.heap.get_mut(gc.gen_ref) {
                            HeapObj::Generator(g) => {
                                g.state = GEN_SUSPENDED_YIELD;
                                g.prog_id = self.prog_id;
                                g.pc = op_pc;
                                g.scope = scope;
                                g.strict = self.strict;
                                g.saved_stack = saved_stack;
                                g.saved_try_frames = saved_try_frames;
                                g.awaiting = AWAIT_YIELD;
                                g.async_promise.unwrap_or(awaited_p)
                            }
                            _ => awaited_p,
                        };
                        self.attach_promise_reaction(awaited_p, PromiseReaction::ResumeAsync { gen_ref: gc.gen_ref });
                        self.restore_caller(gc.caller);
                        scope = gc.caller.scope;
                        pc = gc.caller_pc;
                        let ret_val = JsValue::from_obj(async_p);
                        if let Some(cidx) = gc.cont_idx {
                            sync_to_self!();
                            if need_settle {
                                self.resolve_while_leaving(awaited_p, yielded_val);
                            }
                            self.resume_native_continuation(cidx, ret_val);
                            sync_from_self!();
                            continue;
                        }
                        sp = gc.ret_dst;
                        self.ensure_stack(sp + 1);
                        self.stack[sp] = ret_val;
                        sp += 1;
                        if need_settle {
                            sync_to_self!();
                            self.resolve_while_leaving(awaited_p, yielded_val);
                            sync_from_self!();
                        }
                        if pc == usize::MAX {
                            sync_to_self!();
                            return StepResult::Done(ret_val);
                        }
                        continue;
                    }
                    let async_gen_p = match self.heap.get_mut(gc.gen_ref) {
                        HeapObj::Generator(g) => {
                            g.state = GEN_SUSPENDED_YIELD;
                            g.prog_id = self.prog_id;
                            g.pc = pc;
                            g.scope = scope;
                            g.strict = self.strict;
                            g.saved_stack = saved_stack;
                            g.saved_try_frames = saved_try_frames;
                            if g.is_async_gen { g.async_promise.take() } else { None }
                        }
                        _ => None,
                    };
                    let res_obj = self.make_iter_result(yielded_val, false);
                    let ret_val = if let Some(ap) = async_gen_p {
                        self.settle_promise(ap, false, res_obj);
                        self.enqueue_async_gen_drain_if_needed(gc.gen_ref);
                        JsValue::from_obj(ap)
                    } else {
                        res_obj
                    };
                    self.restore_caller(gc.caller);
                    scope = gc.caller.scope;
                    pc = gc.caller_pc;
                    if let Some(cidx) = gc.cont_idx {
                        sync_to_self!();
                        self.resume_native_continuation(cidx, ret_val);
                        sync_from_self!();
                        continue;
                    }
                    sp = gc.ret_dst;
                    self.ensure_stack(sp + 1);
                    self.stack[sp] = ret_val;
                    sp += 1;
                    if pc == usize::MAX {
                        sync_to_self!();
                        return StepResult::Done(ret_val);
                    }
                }
                op::YIELD_RESUME => {
                    if let Some(gc) = self.gen_callers.last().copied() {
                        let (kind, val, is_ag, saved_aw) = match self.heap.get_mut(gc.gen_ref) {
                            HeapObj::Generator(g) => {
                                let k = g.pending_resume_kind;
                                let v = g.pending_resume_val;
                                let aw = g.awaiting;
                                g.pending_resume_kind = GEN_RESUME_NEXT;
                                if aw == AWAIT_RETURN { g.awaiting = AWAIT_NONE; }
                                (k, v, g.is_async_gen, aw)
                            }
                            _ => (GEN_RESUME_NEXT, JsValue::UNDEFINED, false, AWAIT_NONE),
                        };
                        if saved_aw == AWAIT_RETURN {
                            let awaited_val = if sp > gc.gen_sp_base { sp -= 1; self.stack[sp] } else { val };
                            if kind == GEN_RESUME_THROW {
                                handle_throw!(val);
                            } else {
                                sync_to_self!();
                                if let Some(final_val) = self.execute_return(awaited_val) {
                                    return StepResult::Done(final_val);
                                }
                                sync_from_self!();
                            }
                        } else if kind == GEN_RESUME_THROW {
                            sp -= 1;
                            handle_throw!(val);
                        } else if kind == GEN_RESUME_RETURN {
                            sp -= 1;
                            sync_to_self!();
                            if is_ag {
                                if let Some(final_val) = self.suspend_async_gen_await_return(val, op_pc) {
                                    return StepResult::Done(final_val);
                                }
                                sync_from_self!();
                            } else {
                                if let Some(final_val) = self.execute_return(val) {
                                    return StepResult::Done(final_val);
                                }
                                sync_from_self!();
                            }
                        }
                    }
                }
                // Supports both async functions/generators AND module top-level await
                op::AWAIT => {
                    sp -= 1;
                    let awaited = self.stack[sp];
                    let awaited_p = if let Some(r) = awaited.as_obj() {
                        if matches!(self.heap.get(r), HeapObj::Promise(_)) {
                            // ES262 27.2.4.7.1 PromiseResolve(%Promise%, x): check x.constructor
                            let ctor_key = JsValue::from_str(self.wk.constructor);
                            match self.get_property_or_env(awaited, ctor_key) {
                                Ok(PropGet::Value(cv)) => {
                                    if cv == JsValue::from_obj(self.realm.promise_ctor) {
                                        r
                                    } else {
                                        let p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                                        self.resolve_while_leaving(p, awaited);
                                        p
                                    }
                                }
                                Ok(PropGet::Getter(getter, recv)) => {
                                    let prc = PromiseResolveCtorCont {
                                        awaited,
                                        saved_sp: sp,
                                        next_pc: pc,
                                        caller: Caller { scope, ..self.save_caller() },
                                    };
                                    let arg_start = sp;
                                    self.ensure_stack(arg_start + 2);
                                    sync_to_self!();
                                    let saved_flen = self.frames.len();
                                    let saved_glen = self.gen_callers.len();
                                    match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, 0, arg_start, INVOKE_APPLY, false) {
                                        CallOutcome::EnteredFrame => {
                                            let cidx = self.continuations.len();
                                            self.continuations.push(NativeContinuation::PromiseResolveCtor(prc));
                                            self.attach_continuation(saved_flen, saved_glen, cidx);
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::Returned => {
                                            let cv = self.stack[arg_start];
                                            self.resume_promise_resolve_ctor(prc, cv);
                                            if self.pc == usize::MAX {
                                                return StepResult::Done(self.last_result);
                                            }
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => handle_throw!(err),
                                    }
                                }
                                Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver, .. }) => {
                                    let prc = PromiseResolveCtorCont {
                                        awaited,
                                        saved_sp: sp,
                                        next_pc: pc,
                                        caller: Caller { scope, ..self.save_caller() },
                                    };
                                    let arg_start = sp;
                                    self.ensure_stack(arg_start + 4);
                                    self.stack[arg_start] = JsValue::from_obj(target);
                                    self.stack[arg_start + 1] = key;
                                    self.stack[arg_start + 2] = receiver;
                                    sp = arg_start + 3;
                                    sync_to_self!();
                                    let saved_flen = self.frames.len();
                                    let saved_glen = self.gen_callers.len();
                                    match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, arg_start, INVOKE_APPLY, false) {
                                        CallOutcome::EnteredFrame => {
                                            let cidx = self.continuations.len();
                                            self.continuations.push(NativeContinuation::PromiseResolveCtor(prc));
                                            self.attach_continuation(saved_flen, saved_glen, cidx);
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::Returned => {
                                            let cv = self.stack[arg_start];
                                            self.resume_promise_resolve_ctor(prc, cv);
                                            if self.pc == usize::MAX {
                                                return StepResult::Done(self.last_result);
                                            }
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => handle_throw!(err),
                                    }
                                }
                                Err(err) => handle_throw!(err),
                                _ => {
                                    let p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                                    self.resolve_while_leaving(p, awaited);
                                    p
                                }
                            }
                        } else {
                            let p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                            self.resolve_while_leaving(p, awaited);
                            p
                        }
                    } else {
                        self.alloc_promise(PROMISE_FULFILLED, awaited)
                    };
                    sync_to_self!();
                    if let Some(done_val) = self.finish_await_on_promise(awaited_p) {
                        return StepResult::Done(done_val);
                    }
                    sync_from_self!();
                }
                _ => unreachable!(),
            }
        }
    }

    /// `yield*`
    pub(super) fn op_yield_star(&mut self, op: i32) -> StepResult {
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
                // `yield* iterable`
                op::YIELD_STAR => {
                    let gc = *self.gen_callers.last().expect("yield* outside generator");
                    let (existing_del, awaited) = match self.heap.get_mut(gc.gen_ref) {
                        HeapObj::Generator(g) => {
                            let aw = g.awaiting;
                            g.awaiting = AWAIT_NONE;
                            (g.delegate, aw)
                        }
                        _ => (None, AWAIT_NONE),
                    };
                    if awaited == AWAIT_RETURN {
                        let (r_kind, r_val) = match self.heap.get_mut(gc.gen_ref) {
                            HeapObj::Generator(g) => {
                                let k = g.pending_resume_kind;
                                let v = g.pending_resume_val;
                                g.pending_resume_kind = GEN_RESUME_NEXT;
                                g.pending_resume_val = JsValue::UNDEFINED;
                                (k, v)
                            }
                            _ => (GEN_RESUME_NEXT, JsValue::UNDEFINED),
                        };
                        let awaited_val = if sp > gc.gen_sp_base { sp -= 1; self.stack[sp] } else { r_val };
                        if r_kind == GEN_RESUME_THROW {
                            handle_throw!(r_val);
                        } else {
                            sync_to_self!();
                            if let Some(final_val) = self.execute_return(awaited_val) {
                                return StepResult::Done(final_val);
                            }
                            sync_from_self!();
                            continue;
                        }
                    }
                    if awaited == AWAIT_RETURN_TO_DELEGATE {
                        let (r_kind, r_val) = match self.heap.get_mut(gc.gen_ref) {
                            HeapObj::Generator(g) => {
                                let k = g.pending_resume_kind;
                                let v = g.pending_resume_val;
                                (k, v)
                            }
                            _ => (GEN_RESUME_NEXT, JsValue::UNDEFINED),
                        };
                        let awaited_val = if sp > gc.gen_sp_base { sp -= 1; self.stack[sp] } else { r_val };
                        if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
                            if r_kind == GEN_RESUME_THROW {
                                g.pending_resume_kind = GEN_RESUME_THROW;
                                g.pending_resume_val = r_val;
                            } else {
                                g.pending_resume_kind = GEN_RESUME_RETURN;
                                g.pending_resume_val = awaited_val;
                            }
                        }
                    }
                    if (AWAIT_DELEGATE..=AWAIT_DELEGATE_LAST).contains(&awaited) {
                        let (r_kind, r_val) = match self.heap.get_mut(gc.gen_ref) {
                            HeapObj::Generator(g) => {
                                let k = g.pending_resume_kind;
                                let v = g.pending_resume_val;
                                g.pending_resume_kind = GEN_RESUME_NEXT;
                                g.pending_resume_val = JsValue::UNDEFINED;
                                (k, v)
                            }
                            _ => (GEN_RESUME_NEXT, JsValue::UNDEFINED),
                        };
                        let mut awaited_val = JsValue::UNDEFINED;
                        if sp > gc.gen_sp_base {
                            sp -= 1;
                            awaited_val = self.stack[sp];
                        }
                        if r_kind == GEN_RESUME_THROW {
                            if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
                                g.delegate = None;
                            }
                            handle_throw!(r_val);
                        }
                        let slot = sp;
                        let ys = YieldStarCont {
                            gen_ref: gc.gen_ref,
                            stage: YS_STAGE_AWAITED,
                            target: awaited_val,
                            resume_kind: awaited - AWAIT_DELEGATE,
                            resume_val: JsValue::UNDEFINED,
                            has_arg: false,
                            done_flag: false,
                            op_pc,
                            next_pc: pc,
                            slot,
                            caller: Caller { scope, ..self.save_caller() },
                        };
                        sync_to_self!();
                        self.finish_yield_star_step(ys, awaited_val);
                        sync_from_self!();
                        continue;
                    }
                    let mut sent_val = JsValue::UNDEFINED;
                    let del_ref = if let Some(dr) = existing_del {
                        // Pop sent value pushed on resume (if any, and not already popped above)
                        if awaited != AWAIT_RETURN_TO_DELEGATE && sp > gc.gen_sp_base {
                            sp -= 1;
                            sent_val = self.stack[sp];
                        }
                        dr
                    } else {
                        sp -= 1;
                        let iterable = self.stack[sp];
                        let is_ag = matches!(self.heap.get(gc.gen_ref), HeapObj::Generator(g) if g.is_async_gen);
                        if iterable.is_nullish() {
                            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Value is not iterable");
                            handle_throw!(err);
                        }
                        // Get & call `[Symbol.iterator]()`, which may be a getter
                        let slot = sp;
                        self.ensure_stack(slot + 1);
                        let base_ys = YieldStarCont {
                            gen_ref: gc.gen_ref,
                            stage: YS_STAGE_GET_ITER,
                            target: iterable,
                            resume_kind: GEN_RESUME_NEXT,
                            resume_val: JsValue::UNDEFINED,
                            has_arg: false,
                            done_flag: false,
                            op_pc,
                            next_pc: pc,
                            slot,
                            caller: Caller { scope, ..self.save_caller() },
                        };
                        let mut im = JsValue::UNDEFINED;
                        if is_ag {
                            im = self.root_hook("[asyncIteratorOf]").map_or(JsValue::UNDEFINED, JsValue::from_obj);
                        }
                        if im.is_nullish() {
                            match self.get_property_or_env(iterable, JsValue::from_sym(SYM_ITERATOR)) {
                                Ok(PropGet::Value(v)) => { im = v; }
                                Ok(PropGet::Getter(getter, recv)) => {
                                    let mut ys = base_ys.clone();
                                    ys.stage = YS_STAGE_GET_SYNC_ITER_GETTER;
                                    sync_to_self!();
                                    let saved_flen = self.frames.len();
                                    let saved_glen = self.gen_callers.len();
                                    match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                                        CallOutcome::EnteredFrame => {
                                            let cidx = self.continuations.len();
                                            self.continuations.push(NativeContinuation::YieldStarNext(ys));
                                            self.attach_continuation(saved_flen, saved_glen, cidx);
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::Returned => {
                                            let gv = self.stack[slot];
                                            self.finish_yield_star_step(ys, gv);
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => handle_throw!(err),
                                    }
                                }
                                Err(err) => handle_throw!(err),
                                _ => {}
                            }
                        }
                        if !im.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Value is not iterable");
                            handle_throw!(err);
                        }
                        let ys = base_ys;
                        sync_to_self!();
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(im, iterable, slot, 0, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::YieldStarNext(ys));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                                sync_from_self!();
                                continue;
                            }
                            CallOutcome::Returned => {
                                let iter_res = self.stack[slot];
                                self.finish_yield_star_step(ys, iter_res);
                                sync_from_self!();
                                continue;
                            }
                            CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CallOutcome::CompileRequest => return StepResult::CompileRequest,
                            CallOutcome::Throw(err) => handle_throw!(err),
                        }
                    };
                    // ES262 27.6.3.7 AsyncGeneratorUnwrapYieldResumption: await return value before GetMethod(iterator, "return")
                    if awaited == AWAIT_NONE && existing_del.is_some() {
                        let ag_ret_val = match self.heap.get_mut(gc.gen_ref) {
                            HeapObj::Generator(g) if g.is_async_gen && g.pending_resume_kind == GEN_RESUME_RETURN => {
                                let v = g.pending_resume_val;
                                g.pending_resume_kind = GEN_RESUME_NEXT;
                                g.pending_resume_val = JsValue::UNDEFINED;
                                Some(v)
                            }
                            _ => None,
                        };
                        if let Some(rv) = ag_ret_val {
                            sync_to_self!();
                            if let Some(final_val) = self.suspend_async_gen_await_return_kind(rv, op_pc, AWAIT_RETURN_TO_DELEGATE, false) {
                                return StepResult::Done(final_val);
                            }
                            sync_from_self!();
                            continue;
                        }
                    }
                    // Advance built-in iterator directly (fast path for dense elements when resuming normally)
                    let is_normal_resume = matches!(self.heap.get(gc.gen_ref), HeapObj::Generator(g) if g.pending_resume_kind == GEN_RESUME_NEXT);
                    // Only when `next`, which the first step read, is the built-in one
                    let has_builtin_next = matches!(self.heap.get(gc.gen_ref), HeapObj::Generator(g) if g.delegate_next.map_or(false, |f| self.is_builtin_next(del_ref, f)));
                    let fast_iter = if is_normal_resume && has_builtin_next {
                        advance_builtin_iterator(del_ref, &mut self.heap, &mut self.strings, &self.realm)
                    } else {
                        None
                    };
                    if let Some((done, val)) = fast_iter {
                        if done {
                            if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
                                g.delegate = None;
                            }
                            self.stack[sp] = val;
                            sp += 1;
                        } else {
                            let mut yield_v = val;
                            let is_ag_cur = matches!(self.heap.get(gc.gen_ref), HeapObj::Generator(g) if g.is_async_gen);
                            if is_ag_cur {
                                if let Some(pr) = yield_v.as_obj() {
                                    if let HeapObj::Promise(p) = self.heap.get(pr) {
                                        if p.state == PROMISE_REJECTED {
                                            let reason = p.result;
                                            if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
                                                g.delegate = None;
                                            }
                                            handle_throw!(reason);
                                        } else if p.state == PROMISE_FULFILLED {
                                            yield_v = p.result;
                                        }
                                    }
                                }
                            }
                            // Suspend outer generator at `op_pc` so next `.next()` re-enters `YieldStar`!
                            let gc = self.gen_callers.pop().unwrap();
                            let saved_stack = self.stack[gc.gen_sp_base..sp].to_vec();
                            let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(gc.gen_try_base..).map(|mut tf| {
                                tf.saved_sp = tf.saved_sp.saturating_sub(gc.gen_sp_base);
                                tf
                            }).collect();
                            let async_gen_p = match self.heap.get_mut(gc.gen_ref) {
                                HeapObj::Generator(g) => {
                                    g.state = GEN_SUSPENDED_YIELD;
                                    g.prog_id = self.prog_id;
                                    g.pc = op_pc;
                                    g.scope = scope;
                                    g.strict = self.strict;
                                    g.saved_stack = saved_stack;
                                    g.saved_try_frames = saved_try_frames;
                                    if g.is_async_gen { g.async_promise.take() } else { None }
                                }
                                _ => None,
                            };
                            let res_obj = self.make_iter_result(yield_v, false);
                            let ret_val = if let Some(ap) = async_gen_p {
                                self.settle_promise(ap, false, res_obj);
                                self.enqueue_async_gen_drain_if_needed(gc.gen_ref);
                                JsValue::from_obj(ap)
                            } else {
                                res_obj
                            };
                            self.restore_caller(gc.caller);
                            scope = gc.caller.scope;
                            pc = gc.caller_pc;
                            if let Some(cidx) = gc.cont_idx {
                                sync_to_self!();
                                self.resume_native_continuation(cidx, ret_val);
                                sync_from_self!();
                                continue;
                            }
                            sp = gc.ret_dst;
                            self.ensure_stack(sp + 1);
                            self.stack[sp] = ret_val;
                            sp += 1;
                            if pc == usize::MAX {
                                sync_to_self!();
                                return StepResult::Done(ret_val);
                            }
                        }
                    } else {
                        // General delegate (nested Generator or custom iterator): forward next/throw/return
                        let (r_kind, r_val_raw) = match self.heap.get_mut(gc.gen_ref) {
                            HeapObj::Generator(g) => {
                                let k = g.pending_resume_kind;
                                let v = g.pending_resume_val;
                                g.pending_resume_kind = GEN_RESUME_NEXT;
                                g.pending_resume_val = JsValue::UNDEFINED;
                                (k, v)
                            }
                            _ => (GEN_RESUME_NEXT, JsValue::UNDEFINED),
                        };
                        let r_val = if r_kind == GEN_RESUME_NEXT { sent_val } else { r_val_raw };
                        let method_key = if r_kind == GEN_RESUME_THROW {
                            JsValue::from_str(self.strings.intern_str("throw"))
                        } else if r_kind == GEN_RESUME_RETURN {
                            JsValue::from_str(self.strings.intern_str("return"))
                        } else {
                            JsValue::from_str(self.wk.next)
                        };
                        let slot = sp;
                        let has_arg = existing_del.is_some() || r_kind != GEN_RESUME_NEXT;
                        let cached_next = if r_kind == GEN_RESUME_NEXT {
                            match self.heap.get(gc.gen_ref) {
                                HeapObj::Generator(g) => g.delegate_next,
                                _ => None,
                            }
                        } else {
                            None
                        };
                        let step_fn = if let Some(cn) = cached_next {
                            cn
                        } else {
                            let resolved_fn = match self.get_property_or_env(JsValue::from_obj(del_ref), method_key) {
                                Ok(PropGet::Value(v)) => v,
                                Ok(PropGet::Getter(getter, recv)) => {
                                    self.ensure_stack(slot + 3);
                                    let ys = YieldStarCont {
                                        gen_ref: gc.gen_ref,
                                        stage: YS_STAGE_GET_METHOD_GETTER,
                                        target: JsValue::from_obj(del_ref),
                                        resume_kind: r_kind,
                                        resume_val: r_val,
                                        has_arg,
                                        done_flag: false,
                                        op_pc,
                                        next_pc: pc,
                                        slot,
                                        caller: Caller { scope, ..self.save_caller() },
                                    };
                                    sync_to_self!();
                                    let saved_flen = self.frames.len();
                                    let saved_glen = self.gen_callers.len();
                                    match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                                        CallOutcome::EnteredFrame => {
                                            let cidx = self.continuations.len();
                                            self.continuations.push(NativeContinuation::YieldStarNext(ys));
                                            self.attach_continuation(saved_flen, saved_glen, cidx);
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::Returned => {
                                            let gv = self.stack[slot];
                                            self.finish_yield_star_step(ys, gv);
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => handle_throw!(err),
                                    }
                                }
                                Err(err) => handle_throw!(err),
                                _ => JsValue::UNDEFINED,
                            };
                            if r_kind == GEN_RESUME_NEXT {
                                if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
                                    g.delegate_next = Some(resolved_fn);
                                }
                            }
                            resolved_fn
                        };
                        if r_kind == GEN_RESUME_THROW && step_fn.is_nullish() {
                            let ys = YieldStarCont {
                                gen_ref: gc.gen_ref,
                                stage: YS_STAGE_CLOSE_GET_RETURN,
                                target: JsValue::from_obj(del_ref),
                                resume_kind: r_kind,
                                resume_val: r_val,
                                has_arg,
                                done_flag: false,
                                op_pc,
                                next_pc: pc,
                                slot,
                                caller: Caller { scope, ..self.save_caller() },
                            };
                            sync_to_self!();
                            self.start_yield_star_throw_close(ys);
                            sync_from_self!();
                            continue;
                        }
                        if r_kind == GEN_RESUME_RETURN && step_fn.is_nullish() {
                            let is_ag = matches!(self.heap.get(gc.gen_ref), HeapObj::Generator(g) if g.is_async_gen);
                            if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
                                g.delegate = None;
                                g.delegate_next = None;
                            }
                            sync_to_self!();
                            if is_ag {
                                if let Some(final_val) = self.suspend_async_gen_await_return(r_val, op_pc) {
                                    return StepResult::Done(final_val);
                                }
                                sync_from_self!();
                                continue;
                            }
                            if let Some(final_val) = self.execute_return(r_val) {
                                return StepResult::Done(final_val);
                            }
                            sync_from_self!();
                            continue;
                        }
                        self.ensure_stack(slot + 3);
                        let call_argc = if has_arg {
                            self.stack[slot] = r_val;
                            1
                        } else {
                            0
                        };
                        sp = slot + call_argc;
                        let ys = YieldStarCont {
                            gen_ref: gc.gen_ref,
                            stage: YS_STAGE_STEP,
                            target: JsValue::from_obj(del_ref),
                            resume_kind: r_kind,
                            resume_val: r_val,
                            has_arg,
                            done_flag: false,
                            op_pc,
                            next_pc: pc,
                            slot,
                            caller: Caller { scope, ..self.save_caller() },
                        };
                        sync_to_self!();
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(step_fn, JsValue::from_obj(del_ref), slot, call_argc, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::YieldStarNext(ys));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                                sync_from_self!();
                                continue;
                            }
                            CallOutcome::Returned => {
                                let iter_res = self.stack[slot];
                                self.finish_yield_star_step(ys, iter_res);
                                sync_from_self!();
                                continue;
                            }
                            CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CallOutcome::CompileRequest => return StepResult::CompileRequest,
                            CallOutcome::Throw(err) => handle_throw!(err),
                        }
                    }
                }
                _ => unreachable!(),
            }
        }
    }
}
