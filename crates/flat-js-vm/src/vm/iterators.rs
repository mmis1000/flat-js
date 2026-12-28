//! Iterators, array spread and `yield*`

use super::*;

impl Vm {
    /// Read both temporaries without exposing the loop scope. The iterator
    /// record already captured the original next method in wrap_iterator.
    /// Only advance once the current element is known to be an own data value.
    #[inline(never)]
    pub(super) fn next_array_element(
        heap: &mut Heap,
        scope: GcRef,
        local: Option<&mut JsEnv>,
        entry: JsValue,
        iterator: JsValue,
    ) -> Option<()> {
        let env = local.as_deref().unwrap_or_else(|| heap.get_env(scope));
        if env.env_kind != crate::heap::ENV_BLOCK || env.with_obj.is_some() || env.indirect.is_some() {
            return None;
        }
        let dst = env.resolve_index(entry.as_str()?)?;
        let src = env.resolve_index(iterator.as_str()?)?;
        if env.get_flag(dst) & (SLOT_TDZ | SLOT_FROZEN | SLOT_FN_NAME) != 0 || env.get_flag(src) & SLOT_TDZ != 0 {
            return None;
        }
        let iter = env.get_slot(src).as_obj()?;
        let HeapObj::Iterator(it) = heap.get(iter) else { return None };
        let JsIterKind::Array(array) = it.kind else { return None };
        let HeapObj::Array(a) = heap.get(array) else { return None };
        let value = *a.elements.get(it.index)?;
        if it.done || value.is_empty() {
            return None;
        }
        let HeapObj::Iterator(it) = heap.get_mut(iter) else { unreachable!() };
        it.index += 1;
        local.unwrap_or_else(|| heap.get_env_mut(scope)).set_slot(dst, value);
        Some(())
    }

    /// For an uninterrupted for-of step the intermediate {value, done} object
    /// cannot escape. Keep the regular path for user iterators, holes and accessors.
    #[inline(never)]
    pub(super) fn next_loop_value(&mut self, scope: GcRef, sp: usize) -> Option<bool> {
        if sp < 4 || self.stack[sp - 3].as_obj() != Some(scope) || scope == self.root_env {
            return None;
        }
        let key = self.stack[sp - 2].as_str()?;
        if !matches!(self.strings.get(key), crate::heap::JsString::Latin1(bytes) if bytes == b"[entry]") {
            return None;
        }
        let env = self.heap.get_env(scope);
        let slot = env.resolve_index(key)?;
        if env.with_obj.is_some() || env.indirect.is_some() || env.get_flag(slot) & (SLOT_TDZ | SLOT_FROZEN | SLOT_FN_NAME) != 0 {
            return None;
        }
        let iter = self.stack[sp - 1].as_obj()?;
        if !matches!(self.heap.get(iter), HeapObj::Iterator(it) if !matches!(it.kind, JsIterKind::Custom(..))) {
            return None;
        }
        let (done, value) = advance_builtin_iterator(iter, &mut self.heap, &mut self.strings, &self.realm)?;
        if done || crate::limits::slice_is_over() {
            // Only ITERATOR_NEXT ran. The following instructions still need the result.
            self.stack[sp - 1] = self.make_iter_result(value, done);
            return Some(false);
        }
        self.heap.get_env_mut(scope).set_slot(slot, value);
        Some(true)
    }

    /// Whether `iter` is a built-in iterator and `f` its own `next`, so that the VM can do a step without the call.
    pub(super) fn is_builtin_next(&self, iter: GcRef, f: JsValue) -> bool {
        use crate::builtins::{B_MAP_ITER_NEXT, B_SET_ITER_NEXT, B_STRING_ITER_NEXT};
        let HeapObj::Iterator(it) = self.heap.get(iter) else { return false };
        let id = match it.kind {
            JsIterKind::Array(_) | JsIterKind::ArrayKeys(_) | JsIterKind::ArrayEntries(_) => B_ITER_NEXT,
            JsIterKind::Map(_) | JsIterKind::MapKeys(_) | JsIterKind::MapValues(_) => B_MAP_ITER_NEXT,
            JsIterKind::Set(_) | JsIterKind::SetEntries(_) => B_SET_ITER_NEXT,
            JsIterKind::String(_) => B_STRING_ITER_NEXT,
            JsIterKind::Keys(..) | JsIterKind::Custom(..) => return false,
        };
        matches!(f.as_obj().map(|r| self.heap.get(r)), Some(HeapObj::NativeFn(nf))
            if nf.id == id && nf.realm_id == self.cur_realm_id)
    }

    /// The iterator record of `GetIterator`. A built-in iterator is its own record, unless a program replaced its `next`.
    pub(super) fn wrap_iterator(&mut self, iter: JsValue) -> JsValue {
        let Some(ir) = iter.as_obj() else { return iter };
        let mut next = JsValue::EMPTY;
        if matches!(self.heap.get(ir), HeapObj::Iterator(_)) {
            if let Ok(PropGet::Value(v)) = self.get_property_or_env(iter, JsValue::from_str(self.wk.next)) {
                if self.is_builtin_next(ir, v) {
                    return iter;
                }
                next = v;
            }
        }
        JsValue::from_obj(self.heap.alloc(HeapObj::Iterator(JsIterator {
            kind: JsIterKind::Custom(ir, next),
            index: 0,
            done: false,
            proto: None,
        })))
    }

    /// Finish GetIterator for the iterator at `slot`: replace it by its record, and read `next`.
    pub(super) fn open_iterator(&mut self, slot: usize) -> CallOutcome {
        self.sp = slot + 1;
        let iter = self.stack[slot];
        if !iter.is_obj() {
            return CallOutcome::Throw(self.type_error("Result of the Symbol.iterator method is not an object"));
        }
        let record = self.wrap_iterator(iter);
        self.stack[slot] = record;
        match record.as_obj().map(|r| self.heap.get(r)) {
            Some(HeapObj::Iterator(JsIterator { kind: JsIterKind::Custom(_, next), .. })) if next.is_empty() => {}
            _ => return CallOutcome::Returned,
        }
        let (function, this_val, argc) = match self.get_property_or_env(iter, JsValue::from_str(self.wk.next)) {
            Ok(PropGet::Value(next)) => {
                self.set_iterator_next(record, next);
                return CallOutcome::Returned;
            }
            Ok(PropGet::Getter(getter, recv)) => (getter, recv, 0),
            Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver, .. }) => {
                self.ensure_stack(slot + 5);
                self.stack[slot + 1] = JsValue::from_obj(target);
                self.stack[slot + 2] = key;
                self.stack[slot + 3] = receiver;
                self.sp = slot + 4;
                (trap, JsValue::from_obj(handler), 3)
            }
            Ok(PropGet::WithUnscopables { .. }) => unreachable!(),
            Err(err) => return CallOutcome::Throw(err),
        };
        let cag = CallAfterGetCont {
            receiver: record,
            ret_dst: slot,
            method: IterMethod::OnlyNext,
            cache_wrapper: record.as_obj(),
            next_pc: self.pc,
            caller: self.save_caller(),
        };
        let (saved_flen, saved_glen) = (self.frames.len(), self.gen_callers.len());
        self.ensure_stack(slot + 2);
        let outcome = self.invoke_framed(JsValue::from_obj(function), this_val, slot + 1, argc, slot + 1);
        match outcome {
            CallOutcome::EnteredFrame => {
                let cidx = self.continuations.len();
                self.continuations.push(NativeContinuation::CallAfterGet(cag));
                self.attach_continuation(saved_flen, saved_glen, cidx);
            }
            CallOutcome::Returned => {
                let next = self.stack[slot + 1];
                self.resume_call_after_get(cag, next);
            }
            _ => {}
        }
        outcome
    }

    pub(super) fn set_iterator_next(&mut self, record: JsValue, next: JsValue) {
        if let Some(HeapObj::Iterator(JsIterator { kind: JsIterKind::Custom(_, cached), .. })) = record.as_obj().map(|r| self.heap.get_mut(r)) {
            *cached = next;
        }
    }

    /// Whether iterating the array `r` is certain to give its elements and to run no code of the program.
    pub(super) fn is_plain_iterable(&self, r: GcRef) -> bool {
        let HeapObj::Array(a) = self.heap.get(r) else { return false };
        a.proto == Some(self.realm.array_proto)
            && a.props.is_none()
            && (is_plain_array(a) || !self.inherits_indexes(a.proto))
            && self.has_builtin_array_iteration()
    }

    pub(super) fn has_builtin_array_iteration(&self) -> bool {
        self.has_native(self.realm.array_proto, PropKey::Sym(SYM_ITERATOR), crate::builtins::B_ARRAY_VALUES)
            && self.has_native(self.realm.array_iterator_proto, PropKey::Str(self.wk.next), B_ITER_NEXT)
    }

    /// Whether the value is the built-in function `id`.
    pub(super) fn is_native(&self, v: JsValue, id: u16) -> bool {
        matches!(v.as_obj().map(|r| self.heap.get(r)), Some(HeapObj::NativeFn(f)) if f.id == id)
    }

    /// Whether the own property `key` of `obj` is still an accessor with the built-in getter `id`.
    pub(super) fn has_native_getter(&self, obj: GcRef, key: PropKey, id: u16) -> bool {
        match self.heap.own_props(obj).and_then(|p| prop_list_get(p, key)).map(|d| d.kind) {
            Some(PropKind::Accessor { get: Some(g), .. }) => self.is_native(JsValue::from_obj(g), id),
            _ => false,
        }
    }

    /// Whether the own property `key` of `obj` is still the built-in function `id`.
    pub(super) fn has_native(&self, obj: GcRef, key: PropKey, id: u16) -> bool {
        self.heap.own_props(obj).and_then(|p| prop_list_get(p, key)).map_or(false, |d| match d.kind {
            PropKind::Data { value, .. } => value
                .as_obj()
                .map_or(false, |r| matches!(self.heap.get(r), HeapObj::NativeFn(nf) if nf.id == id)),
            _ => false,
        })
    }

    /// Reads `obj[key]` for `yield*`. Returns None if that threw, or if it entered a function, whose result then arrives in
    /// `finish_yield_star_step` with the stage of `ys`.
    pub(super) fn read_for_yield_star(&mut self, ys: &YieldStarCont, obj: JsValue, key: JsValue) -> Option<JsValue> {
        let slot = ys.slot;
        self.ensure_stack(slot + 5);
        let (function, this_val, argc) = match self.get_property_or_env(obj, key) {
            Ok(PropGet::Value(v)) => return Some(v),
            Ok(PropGet::WithUnscopables { .. }) => return Some(JsValue::UNDEFINED),
            Ok(PropGet::Getter(getter, receiver)) => (getter, receiver, 0),
            Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver, .. }) => {
                self.stack[slot] = JsValue::from_obj(target);
                self.stack[slot + 1] = key;
                self.stack[slot + 2] = receiver;
                (trap, JsValue::from_obj(handler), 3)
            }
            Err(err) => {
                self.pc = ys.next_pc;
                if !self.throw_value(err) { self.last_error = err; }
                return None;
            }
        };
        self.sp = slot + argc;
        let saved_flen = self.frames.len();
        let saved_glen = self.gen_callers.len();
        match self.invoke_framed(JsValue::from_obj(function), this_val, slot, argc, slot) {
            CallOutcome::EnteredFrame => {
                let cidx = self.continuations.len();
                self.continuations.push(NativeContinuation::YieldStarNext(ys.clone()));
                self.attach_continuation(saved_flen, saved_glen, cidx);
                None
            }
            CallOutcome::Returned => {
                self.sp = slot;
                Some(self.stack[slot])
            }
            CallOutcome::Throw(err) => {
                self.pc = ys.next_pc;
                if !self.throw_value(err) { self.last_error = err; }
                None
            }
            _ => None,
        }
    }

    /// Suspends the async generator until `awaited` is settled, and then goes on at the `yield*` as `awaiting` says.
    fn await_in_yield_star(&mut self, ys: &YieldStarCont, (awaited, value): (GcRef, Option<JsValue>), awaiting: u8) {
        let Some(gc) = self.gen_callers.pop() else { return };
        let saved_stack = self.stack[gc.gen_sp_base..ys.slot].to_vec();
        let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(gc.gen_try_base..).map(|mut tf| {
            tf.saved_sp = tf.saved_sp.saturating_sub(gc.gen_sp_base);
            tf
        }).collect();
        let async_p = match self.heap.get_mut(gc.gen_ref) {
            HeapObj::Generator(g) => {
                g.state = GEN_SUSPENDED_YIELD;
                g.prog_id = self.prog_id;
                g.pc = ys.op_pc;
                g.scope = self.scope;
                g.strict = self.strict;
                g.saved_stack = saved_stack;
                g.saved_try_frames = saved_try_frames;
                g.awaiting = awaiting;
                g.async_promise.unwrap_or(awaited)
            }
            _ => awaited,
        };
        self.attach_promise_reaction(awaited, PromiseReaction::ResumeAsync { gen_ref: gc.gen_ref });
        self.restore_caller(gc.caller);
        self.pc = gc.caller_pc;
        if gc.caller_pc != usize::MAX {
            self.sp = gc.ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = JsValue::from_obj(async_p);
            self.sp += 1;
        }
        if let Some(value) = value {
            self.settle_promise(awaited, false, value);
        }
    }

    /// `? Await(awaited)` for what a method of the delegate gave. `ys.stage` is `YS_STAGE_STEP` or `YS_STAGE_CLOSE_CALL_RETURN`.
    fn await_delegate(&mut self, mut ys: YieldStarCont, awaited: JsValue) {
        let is_promise = awaited.as_obj().is_some_and(|r| matches!(self.heap.get(r), HeapObj::Promise(_)));
        if !is_promise {
            let promise = self.promise_to_await(awaited);
            return self.await_in_yield_star(&ys, promise, ys.awaiting());
        }
        // PromiseResolve reads the constructor
        ys.target = awaited;
        ys.resume_kind = ys.awaiting() - AWAIT_DELEGATE;
        ys.stage = YS_STAGE_GET_CONSTRUCTOR;
        if let Some(constructor) = self.read_for_yield_star(&ys, awaited, JsValue::from_str(self.wk.constructor)) {
            self.finish_yield_star_step(ys, constructor);
        }
    }

    /// The error for a delegate without a `throw` method, after it was closed
    pub(super) fn finish_yield_star_closed(&mut self, next_pc: usize, result: JsValue) {
        let message = if result.is_obj() { "The iterator does not provide a 'throw' method." } else { "Iterator result is not an object" };
        let err = self.type_error(message);
        self.pc = next_pc;
        if !self.throw_value(err) { self.last_error = err; }
    }

    fn is_async_generator(&self, r: GcRef) -> bool {
        matches!(self.heap.get(r), HeapObj::Generator(g) if g.is_async_gen)
    }

    pub(super) fn finish_yield_star_step(&mut self, mut ys: YieldStarCont, iter_res: JsValue) {
        self.restore_caller(ys.caller);
        self.sp = ys.slot;

        // Stage 3: have iterator method `iter_res` (from `@@iterator`); invoke it
        if ys.stage == YS_STAGE_GET_SYNC_ITER_GETTER {
            if !iter_res.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Value is not iterable");
                self.pc = ys.next_pc;
                if !self.throw_value(err) { self.last_error = err; }
                return;
            }
            ys.stage = YS_STAGE_GET_ITER;
            let iterable = ys.target;
            self.ensure_stack(ys.slot + 1);
            let saved_flen = self.frames.len();
            let saved_glen = self.gen_callers.len();
            match self.invoke_framed(iter_res, iterable, ys.slot, 0, ys.slot) {
                CallOutcome::EnteredFrame => {
                    let cidx = self.continuations.len();
                    self.continuations.push(NativeContinuation::YieldStarNext(ys));
                    self.attach_continuation(saved_flen, saved_glen, cidx);
                }
                CallOutcome::Returned => {
                    let ir = self.stack[ys.slot];
                    self.finish_yield_star_step(ys, ir);
                }
                CallOutcome::Throw(err) => {
                    self.pc = ys.next_pc;
                    if !self.throw_value(err) { self.last_error = err; }
                }
                _ => {}
            }
            return;
        }

        // Stage 1: result of calling `@@asyncIterator()` / `@@iterator()`
        if ys.stage == YS_STAGE_GET_ITER {
            let Some(ir) = iter_res.as_obj() else {
                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Iterator result is not an object");
                self.pc = ys.next_pc;
                if !self.throw_value(err) { self.last_error = err; }
                return;
            };
            if let HeapObj::Generator(g) = self.heap.get_mut(ys.gen_ref) {
                g.delegate = Some(ir);
                g.delegate_next = None;
            }
            self.ensure_stack(ys.slot + 1);
            self.stack[ys.slot] = JsValue::UNDEFINED;
            self.sp = ys.slot + 1;
            self.pc = ys.op_pc;
            return;
        }

        // Stage 7: result of `get return()` during IteratorClose for missing `throw`
        if ys.stage == YS_STAGE_CLOSE_GET_RETURN {
            self.finish_yield_star_throw_close(ys, iter_res);
            return;
        }
        // Stage 8: result of calling `return()` during IteratorClose for missing `throw`
        if ys.stage == YS_STAGE_CLOSE_CALL_RETURN {
            if self.is_async_generator(ys.gen_ref) {
                self.await_delegate(ys, iter_res);
            } else {
                self.finish_yield_star_closed(ys.next_pc, iter_res);
            }
            return;
        }
        if ys.stage == YS_STAGE_GET_CONSTRUCTOR {
            let promise = match ys.target.as_obj() {
                Some(r) if iter_res == JsValue::from_obj(self.realm.promise_ctor) => (r, None),
                _ => self.promise_to_await(ys.target),
            };
            self.await_in_yield_star(&ys, promise, AWAIT_DELEGATE + ys.resume_kind);
            return;
        }

        // Stage 4: result of `get next()` / `get throw()` / `get return()`
        if ys.stage == YS_STAGE_GET_METHOD_GETTER {
            let step_fn = iter_res;
            if ys.resume_kind == GEN_RESUME_NEXT {
                if let HeapObj::Generator(g) = self.heap.get_mut(ys.gen_ref) {
                    g.delegate_next = Some(step_fn);
                }
            }
            if ys.resume_kind == GEN_RESUME_THROW && step_fn.is_nullish() {
                self.start_yield_star_throw_close(ys);
                return;
            }
            if ys.resume_kind == GEN_RESUME_RETURN && step_fn.is_nullish() {
                let is_ag = matches!(self.heap.get(ys.gen_ref), HeapObj::Generator(g) if g.is_async_gen);
                if let HeapObj::Generator(g) = self.heap.get_mut(ys.gen_ref) {
                    g.delegate = None;
                    g.delegate_next = None;
                }
                if is_ag {
                    let _ = self.begin_await(ys.resume_val, ys.op_pc, AWAIT_RETURN);
                    return;
                }
                self.pc = ys.next_pc;
                let _ = self.execute_return(ys.resume_val);
                return;
            }
            let del_val = ys.target;
            let slot = ys.slot;
            self.ensure_stack(slot + 3);
            let call_argc = if ys.has_arg {
                self.stack[slot] = ys.resume_val;
                1
            } else {
                0
            };
            self.sp = slot + call_argc;
            ys.stage = YS_STAGE_STEP;
            let saved_flen = self.frames.len();
            let saved_glen = self.gen_callers.len();
            match self.invoke_framed(step_fn, del_val, slot, call_argc, slot) {
                CallOutcome::EnteredFrame => {
                    let cidx = self.continuations.len();
                    self.continuations.push(NativeContinuation::YieldStarNext(ys));
                    self.attach_continuation(saved_flen, saved_glen, cidx);
                }
                CallOutcome::Returned => {
                    let res = self.stack[slot];
                    self.finish_yield_star_step(ys, res);
                }
                CallOutcome::Throw(err) => {
                    self.pc = ys.next_pc;
                    if !self.throw_value(err) { self.last_error = err; }
                }
                _ => {}
            }
            return;
        }

        // Stage 0: result of calling `next()`/`throw()`/`return()` (or Stage 9: after awaiting in async gen)
        let done = if ys.stage == YS_STAGE_STEP || ys.stage == YS_STAGE_AWAITED {
            if ys.stage == YS_STAGE_STEP && self.is_async_generator(ys.gen_ref) {
                self.await_delegate(ys, iter_res);
                return;
            }
            if !iter_res.is_obj() {
                let err = make_error_obj(
                    &mut self.heap, &mut self.strings, &self.wk,
                    self.realm.type_error_proto, "TypeError",
                    "Iterator result is not an object",
                );
                self.pc = ys.next_pc;
                if !self.throw_value(err) { self.last_error = err; }
                return;
            }
            ys.target = iter_res;
            ys.stage = YS_STAGE_GET_DONE_GETTER;
            match self.read_for_yield_star(&ys, iter_res, JsValue::from_str(self.wk.done)) {
                Some(v) => self.is_truthy(v),
                None => return,
            }
        } else if ys.stage == YS_STAGE_GET_DONE_GETTER {
            self.is_truthy(iter_res)
        } else {
            ys.done_flag
        };

        let is_async_gen_ys = matches!(self.heap.get(ys.gen_ref), HeapObj::Generator(g) if g.is_async_gen);
        if !done && !is_async_gen_ys {
            // ES262 15.5.5 step 7.b.iii: Sync yield* yields innerResult directly without reading .value
            if let Some(gc) = self.gen_callers.last().copied() {
                if self.frames.len() == gc.gen_frame_base {
                    self.gen_callers.pop();
                    let saved_stack = self.stack[gc.gen_sp_base..ys.slot].to_vec();
                    let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(gc.gen_try_base..).map(|mut tf| {
                        tf.saved_sp -= gc.gen_sp_base;
                        tf
                    }).collect();
                    if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
                        g.state = GEN_SUSPENDED_YIELD;
                        g.prog_id = self.prog_id;
                        g.pc = ys.op_pc;
                        g.scope = self.scope;
                        g.strict = self.strict;
                        g.saved_stack = saved_stack;
                        g.saved_try_frames = saved_try_frames;
                    }
                    let out_val = ys.target;
                    self.restore_caller(gc.caller);
                    self.pc = gc.caller_pc;
                    if let Some(cidx) = gc.cont_idx {
                        self.resume_native_continuation(cidx, out_val);
                    } else if gc.caller_pc != usize::MAX {
                        self.sp = gc.ret_dst;
                        self.ensure_stack(self.sp + 1);
                        self.stack[self.sp] = out_val;
                        self.sp += 1;
                    }
                }
            }
            return;
        }

        let val = if ys.stage == YS_STAGE_GET_VALUE_GETTER {
            iter_res
        } else {
            ys.done_flag = done;
            ys.stage = YS_STAGE_GET_VALUE_GETTER;
            match self.read_for_yield_star(&ys, ys.target, JsValue::from_str(self.wk.value)) {
                Some(v) => v,
                None => return,
            }
                };

        if done {
            if let HeapObj::Generator(g) = self.heap.get_mut(ys.gen_ref) {
                g.delegate = None;
            }
            self.pc = ys.next_pc;
            if ys.resume_kind == GEN_RESUME_RETURN {
                let _ = self.execute_return(val);
                return;
            }
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = val;
            self.sp += 1;
        } else {
            let gc = self.gen_callers.pop().unwrap();
            let saved_stack = self.stack[gc.gen_sp_base..self.sp].to_vec();
            let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(gc.gen_try_base..).map(|mut tf| {
                tf.saved_sp = tf.saved_sp.saturating_sub(gc.gen_sp_base);
                tf
            }).collect();
            let async_p = match self.heap.get_mut(gc.gen_ref) {
                HeapObj::Generator(g) => {
                    g.state = GEN_SUSPENDED_YIELD;
                    g.prog_id = self.prog_id;
                    g.pc = ys.op_pc;
                    g.scope = self.scope;
                    g.strict = self.strict;
                    g.saved_stack = saved_stack;
                    g.saved_try_frames = saved_try_frames;
                    if g.is_async_gen { g.async_promise.take() } else { None }
                }
                _ => None,
            };
            let res_obj = self.make_iter_result(val, false);
            let out_val = if let Some(ap) = async_p {
                self.settle_promise(ap, false, res_obj);
                self.enqueue_async_gen_drain_if_needed(gc.gen_ref);
                JsValue::from_obj(ap)
            } else {
                res_obj
            };
            self.restore_caller(gc.caller);
            self.pc = gc.caller_pc;
            if let Some(cidx) = gc.cont_idx {
                self.resume_native_continuation(cidx, out_val);
                return;
            }
            self.sp = gc.ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = out_val;
            self.sp += 1;
        }
    }

    pub(super) fn start_yield_star_throw_close(&mut self, mut ys: YieldStarCont) {
        if let HeapObj::Generator(g) = self.heap.get_mut(ys.gen_ref) {
            g.delegate = None;
        }
        let ret_key = JsValue::from_str(self.strings.intern_str("return"));
        ys.stage = YS_STAGE_CLOSE_GET_RETURN;
        let Some(ret_fn) = self.read_for_yield_star(&ys, ys.target, ret_key) else { return };
        self.finish_yield_star_throw_close(ys, ret_fn);
    }

    pub(super) fn finish_yield_star_throw_close(&mut self, mut ys: YieldStarCont, ret_fn: JsValue) {
        if ret_fn.is_nullish() {
            let err = make_error_obj(
                &mut self.heap, &mut self.strings, &self.wk,
                self.realm.type_error_proto, "TypeError",
                "The iterator does not provide a 'throw' method.",
            );
            self.pc = ys.next_pc;
            if !self.throw_value(err) { self.last_error = err; }
            return;
        }
        if !ret_fn.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
            let err = make_error_obj(
                &mut self.heap, &mut self.strings, &self.wk,
                self.realm.type_error_proto, "TypeError",
                "Iterator return is not a function",
            );
            self.pc = ys.next_pc;
            if !self.throw_value(err) { self.last_error = err; }
            return;
        }
        let slot = ys.slot;
        self.ensure_stack(slot + 3);
        let del_val = ys.target;
        ys.stage = YS_STAGE_CLOSE_CALL_RETURN;
        let saved_flen = self.frames.len();
        let saved_glen = self.gen_callers.len();
        match self.invoke_framed(ret_fn, del_val, slot, 0, slot) {
            CallOutcome::EnteredFrame => {
                let cidx = self.continuations.len();
                self.continuations.push(NativeContinuation::YieldStarNext(ys));
                self.attach_continuation(saved_flen, saved_glen, cidx);
            }
            CallOutcome::Returned => {
                let res = self.stack[slot];
                self.finish_yield_star_step(ys, res);
            }
            CallOutcome::Throw(err) => {
                self.pc = ys.next_pc;
                if !self.throw_value(err) { self.last_error = err; }
            }
            _ => {}
        }
    }

    pub(super) fn resume_native_continuation_iter_close_from_getter(&mut self, ic: IterCloseCont, ret_fn: JsValue) {
        if ret_fn.is_nullish() {
            return;
        }
        if !ret_fn.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
            if !ic.suppress {
                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Iterator return is not a function");
                if !self.throw_value(err) { self.last_error = err; }
            }
            return;
        }
        let slot = ic.saved_sp;
        self.ensure_stack(slot + 2);
        let saved_flen = self.frames.len();
        let saved_glen = self.gen_callers.len();
        let next_ic = IterCloseCont { stage: IterCloseStage::CallReturn, ..ic };
        match self.invoke_framed(ret_fn, next_ic.iter_val, slot, 0, slot) {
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

    pub(super) fn invoke_builtin_iter_next(&mut self, this_val: JsValue, ret_dst: usize) -> CallOutcome {
        let (done, value) = match this_val.as_obj() {
            None => (true, JsValue::UNDEFINED),
            Some(ir) => match advance_builtin_iterator(ir, &mut self.heap, &mut self.strings, &self.realm) {
                Some(step) => step,
                None => match self.slow_array_step(ir) {
                    Ok(Some(step)) => step,
                    Ok(None) => return self.call_array_step(ir, ret_dst),
                    Err(err) => return CallOutcome::Throw(err),
                },
            },
        };
        let res = self.make_iter_result(value, done);
        self.sp = ret_dst;
        self.ensure_stack(self.sp + 1);
        self.stack[self.sp] = res;
        self.sp += 1;
        CallOutcome::Returned
    }

    /// The array, index and kind (0 values, 1 keys, 2 entries) of an array iterator.
    pub(super) fn array_iter_state(&self, ir: GcRef) -> Option<(GcRef, usize, i32)> {
        match self.heap.get(ir) {
            HeapObj::Iterator(it) => match it.kind {
                JsIterKind::Array(ar) => Some((ar, it.index, ARRAY_STEP_VALUES)),
                JsIterKind::ArrayKeys(ar) => Some((ar, it.index, ARRAY_STEP_KEYS)),
                JsIterKind::ArrayEntries(ar) => Some((ar, it.index, ARRAY_STEP_ENTRIES)),
                _ => None,
            },
            _ => None,
        }
    }

    /// A step over a hole, or over something that isn't an array. Returns None if this has to call a function.
    pub(super) fn slow_array_step(&mut self, ir: GcRef) -> Result<Option<(bool, JsValue)>, JsValue> {
        let Some((ar, idx, kind)) = self.array_iter_state(ir) else { return Ok(Some((true, JsValue::UNDEFINED))) };
        let len = match self.heap.get(ar) {
            HeapObj::Array(a) => a.len(),
            HeapObj::TypedArray(t) => match t.effective_length(&self.heap) {
                Some(len) => len,
                None => {
                    return Err(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "TypedArray buffer is detached or out of bounds",
                    ));
                }
            },
            _ => match self.get_property_or_env(JsValue::from_obj(ar), JsValue::from_str(self.wk.length))? {
                PropGet::Value(v) if !v.is_obj() && !v.is_sym() && !v.is_bigint() => {
                    let f = value_to_f64(v, &self.strings);
                    if f > 0.0 { f as usize } else { 0 }
                }
                _ => return Ok(None),
            },
        };
        if idx >= len {
            if let HeapObj::Iterator(it) = self.heap.get_mut(ir) {
                it.done = true;
            }
            return Ok(Some((true, JsValue::UNDEFINED)));
        }
        let index = JsValue::from_number(idx as f64);
        let value = if kind == ARRAY_STEP_KEYS {
            index
        } else {
            let PropGet::Value(v) = self.get_property_or_env(JsValue::from_obj(ar), index)? else { return Ok(None) };
            if kind == ARRAY_STEP_ENTRIES {
                let mut pair = JsArray::new(Some(self.realm.array_proto));
                pair.elements.extend([index, v]);
                JsValue::from_obj(self.heap.alloc(HeapObj::Array(pair)))
            } else {
                v
            }
        };
        if let HeapObj::Iterator(it) = self.heap.get_mut(ir) {
            it.index += 1;
        }
        Ok(Some((false, value)))
    }

    /// A step that calls a getter or a proxy trap. This is a JS function and not a continuation, because the caller
    /// of `next` may attach a continuation to the frame that this enters.
    pub(super) fn call_array_step(&mut self, ir: GcRef, ret_dst: usize) -> CallOutcome {
        let Some((ar, idx, kind)) = self.array_iter_state(ir) else { return CallOutcome::Throw(JsValue::UNDEFINED) };
        let hook = self.root_hook("[arrayStep]").map_or(JsValue::UNDEFINED, JsValue::from_obj);
        let slot = self.sp;
        self.ensure_stack(slot + 6);
        self.stack[slot] = JsValue::from_obj(ir);
        self.stack[slot + 1] = JsValue::from_obj(ar);
        self.stack[slot + 2] = JsValue::from_number(idx as f64);
        self.stack[slot + 3] = JsValue::from_i32(kind);
        self.sp = slot + 4;
        self.invoke_callable(hook, JsValue::UNDEFINED, slot, 4, ret_dst, INVOKE_APPLY, false)
    }

    pub(super) fn push_spread_dst(&mut self, dst: GcRef, val: JsValue) -> Result<(), JsValue> {
        match self.heap.get(dst) {
            HeapObj::Array(_) => {
                if let HeapObj::Array(a) = self.heap.get_mut(dst) {
                    a.elements.push(val);
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub(super) fn restore_array_spread_caller(&mut self, sc: &ArraySpreadCont) {
        self.restore_caller(sc.caller);
        self.pc = sc.next_pc;
        self.sp = sc.saved_sp;
    }

    pub(super) fn start_array_spread_with_method(&mut self, mut sc: ArraySpreadCont, im: JsValue) {
        if !im.is_obj() {
            self.restore_array_spread_caller(&sc);
            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Value is not iterable");
            if !self.throw_value(err) { self.last_error = err; }
            return;
        }
        let slot = sc.slot;
        let iterable = sc.iterable;
        sc.stage = SpreadStage::Iterator;
        self.ensure_stack(slot + 2);
        self.sp = slot;
        let saved_flen = self.frames.len();
        let saved_glen = self.gen_callers.len();
        match self.invoke_framed(im, iterable, slot, 0, slot) {
            CallOutcome::EnteredFrame => {
                let cidx = self.continuations.len();
                self.continuations.push(NativeContinuation::ArraySpread(sc));
                self.attach_continuation(saved_flen, saved_glen, cidx);
            }
            CallOutcome::Returned => {
                sc.iter_obj = self.stack[slot];
                self.drive_array_spread(sc);
            }
            CallOutcome::Throw(err) => {
                self.restore_array_spread_caller(&sc);
                if !self.throw_value(err) { self.last_error = err; }
            }
            _ => {}
        }
    }

    pub(super) fn throw_from_array_spread(&mut self, sc: &ArraySpreadCont, err: JsValue) {
        self.restore_array_spread_caller(sc);
        if !self.throw_value(err) { self.last_error = err; }
    }

    /// Reads `obj[key]`. Returns None if that threw, or if it entered a function, whose result
    /// then arrives in `resume_native_continuation` with `stage`.
    pub(super) fn read_for_array_spread(&mut self, mut sc: ArraySpreadCont, obj: JsValue, key: JsValue, stage: SpreadStage) -> Option<(ArraySpreadCont, JsValue)> {
        let slot = sc.slot;
        self.ensure_stack(slot + 5);
        let (f, this_val, argc) = match self.get_property_or_env(obj, key) {
            Ok(PropGet::Value(v)) => return Some((sc, v)),
            Ok(PropGet::WithUnscopables { .. }) => return Some((sc, JsValue::UNDEFINED)),
            Ok(PropGet::Getter(getter, recv)) => (getter, recv, 0),
            Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver, .. }) => {
                self.stack[slot] = JsValue::from_obj(target);
                self.stack[slot + 1] = key;
                self.stack[slot + 2] = receiver;
                (trap, JsValue::from_obj(handler), 3)
            }
            Err(err) => {
                self.throw_from_array_spread(&sc, err);
                return None;
            }
        };
        self.sp = slot + argc;
        let saved_flen = self.frames.len();
        let saved_glen = self.gen_callers.len();
        match self.invoke_framed(JsValue::from_obj(f), this_val, slot, argc, slot) {
            CallOutcome::EnteredFrame => {
                sc.stage = stage;
                let cidx = self.continuations.len();
                self.continuations.push(NativeContinuation::ArraySpread(sc));
                self.attach_continuation(saved_flen, saved_glen, cidx);
                None
            }
            CallOutcome::Returned => {
                let v = self.stack[slot];
                Some((sc, v))
            }
            CallOutcome::Throw(err) => {
                self.throw_from_array_spread(&sc, err);
                None
            }
            _ => None,
        }
    }

    /// Goes on after `next()`, `done`, `value` or `next` gave `val`. Returns the state if the next step
    /// is due. The caller loops then, because a call from here would nest once for each element.
    pub(super) fn advance_array_spread(&mut self, mut sc: ArraySpreadCont, mut stage: SpreadStage, mut val: JsValue) -> Option<ArraySpreadCont> {
        if stage == SpreadStage::NextMethod {
            sc.next_fn = val;
            return Some(sc);
        }
        if stage == SpreadStage::Next {
            if !val.is_obj() {
                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Iterator result is not an object");
                self.throw_from_array_spread(&sc, err);
                return None;
            }
            sc.step_res = val;
            (sc, val) = self.read_for_array_spread(sc, val, JsValue::from_str(self.wk.done), SpreadStage::Done)?;
            stage = SpreadStage::Done;
        }
        if stage == SpreadStage::Done {
            if self.is_truthy(val) {
                self.restore_array_spread_caller(&sc);
                return None;
            }
            let step_res = sc.step_res;
            (sc, val) = self.read_for_array_spread(sc, step_res, JsValue::from_str(self.wk.value), SpreadStage::Value)?;
        }
        if let Err(err) = self.push_spread_dst(sc.dst_arr, val) {
            self.throw_from_array_spread(&sc, err);
            return None;
        }
        Some(sc)
    }

    pub(super) fn drive_array_spread(&mut self, mut sc: ArraySpreadCont) {
        loop {
            if sc.next_fn.is_empty() {
                let iter_obj = sc.iter_obj;
                if !iter_obj.is_obj() {
                    let err = self.type_error("Result of the Symbol.iterator method is not an object");
                    self.throw_from_array_spread(&sc, err);
                    return;
                }
                let Some((next_sc, next_fn)) = self.read_for_array_spread(sc, iter_obj, JsValue::from_str(self.wk.next), SpreadStage::NextMethod) else { return };
                sc = next_sc;
                sc.next_fn = next_fn;
            }
            if let Some(it_ref) = sc.iter_obj.as_obj() {
                if self.is_builtin_next(it_ref, sc.next_fn) {
                    if let Some((done, val)) = advance_builtin_iterator(it_ref, &mut self.heap, &mut self.strings, &self.realm) {
                        if done {
                            self.restore_array_spread_caller(&sc);
                            return;
                        }
                        if let Err(err) = self.push_spread_dst(sc.dst_arr, val) {
                            self.throw_from_array_spread(&sc, err);
                            return;
                        }
                        continue;
                    }
                }
            }
            let slot = sc.slot;
            self.ensure_stack(slot + 2);
            self.sp = slot;
            let saved_flen = self.frames.len();
            let saved_glen = self.gen_callers.len();
            match self.invoke_framed(sc.next_fn, sc.iter_obj, slot, 0, slot) {
                CallOutcome::EnteredFrame => {
                    sc.stage = SpreadStage::Next;
                    let cidx = self.continuations.len();
                    self.continuations.push(NativeContinuation::ArraySpread(sc));
                    self.attach_continuation(saved_flen, saved_glen, cidx);
                    return;
                }
                CallOutcome::Returned => {
                    let step_res = self.stack[slot];
                    match self.advance_array_spread(sc, SpreadStage::Next, step_res) {
                        Some(next) => sc = next,
                        None => return,
                    }
                }
                CallOutcome::Throw(err) => {
                    self.throw_from_array_spread(&sc, err);
                    return;
                }
                _ => return,
            }
        }
    }

    pub(super) fn make_iter_result(&mut self, value: JsValue, done: bool) -> JsValue {
        let mut entry = JsObject::new(Some(self.realm.object_proto));
        entry.props = PropList::with_capacity(2).into();
        entry.props.push((PropKey::Str(self.wk.value), PropDesc::data(value)));
        entry.props.push((PropKey::Str(self.wk.done), PropDesc::data(JsValue::from_bool(done))));
        JsValue::from_obj(self.heap.alloc(HeapObj::Object(entry)))
    }
}
