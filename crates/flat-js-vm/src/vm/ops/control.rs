//! Control flow

use super::*;

impl Vm {
    /// Leaving functions and `try` blocks, `using`, and `debugger`
    pub(super) fn op_control(&mut self, op: i32) -> StepResult {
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
                op::RETURN | op::RETURN_IN_TRY_CATCH_FINALLY => {
                    sp -= 1;
                    let ret_val = self.stack[sp];
                    sync_to_self!();
                    if let Some(final_val) = self.execute_return(ret_val) {
                        return StepResult::Done(final_val);
                    }
                    sync_from_self!();
                }
                op::THROW | op::THROW_IN_TRY_CATCH_FINALLY => {
                    sp -= 1;
                    let err_val = self.stack[sp];
                    handle_throw!(err_val);
                }
                op::BREAK_IN_TRY_CATCH_FINALLY => {
                    sp -= 2;
                    let depth = self.stack[sp].to_i32_fast();
                    let break_addr = self.stack[sp + 1].to_i32_fast() as usize;
                    sync_to_self!();
                    if let Some(tf) = self.try_frames.last_mut() {
                        tf.break_addr = break_addr;
                        tf.break_depth = depth;
                        let finally_addr = tf.finally_addr;
                        self.scope = tf.saved_scope;
                        self.sp = tf.saved_sp;
                        if finally_addr >= 0 && matches!(tf.state, TryState::Try | TryState::Catch) {
                            tf.state = TryState::Finally;
                            tf.resolve_kind = ResolveKind::Break;
                            tf.saved_eval_result = self.eval_result;
                            self.pc = finally_addr as usize;
                        } else {
                            self.execute_break();
                        }
                    } else {
                        self.pc = break_addr;
                    }
                    sync_from_self!();
                }
                op::EXIT_TRY_CATCH_FINALLY => {
                    sync_to_self!();
                    let tf = *self.try_frames.last().expect("ExitTryCatchFinally without TryFrame");
                    self.scope = tf.saved_scope;
                    self.sp = tf.saved_sp;
                    match tf.state {
                        TryState::Finally => {
                            self.eval_result = tf.saved_eval_result;
                            match tf.resolve_kind {
                                ResolveKind::Normal => {
                                    self.try_frames.pop();
                                    self.pc = tf.exit_addr;
                                }
                                ResolveKind::Throw => {
                                    self.try_frames.pop();
                                    if !self.throw_value(tf.value) {
                                        self.last_error = tf.value;
                                        return StepResult::Thrown(tf.value);
                                    }
                                }
                                ResolveKind::Return => {
                                    self.try_frames.pop();
                                    if let Some(final_val) = self.execute_return(tf.value) {
                                        return StepResult::Done(final_val);
                                    }
                                }
                                ResolveKind::Break => {
                                    self.execute_break();
                                }
                            }
                        }
                        TryState::Try | TryState::Catch => {
                            if tf.finally_addr >= 0 {
                                let last = self.try_frames.last_mut().unwrap();
                                last.state = TryState::Finally;
                                last.resolve_kind = ResolveKind::Normal;
                                last.value = JsValue::UNDEFINED;
                                last.saved_eval_result = self.eval_result;
                                self.pc = tf.finally_addr as usize;
                            } else {
                                self.try_frames.pop();
                                self.pc = tf.exit_addr;
                            }
                        }
                    }
                    sync_from_self!();
                }
                op::INIT_TRY_CATCH => {
                    sp -= 4;
                    let exit_addr = self.stack[sp].to_i32_fast() as usize;
                    let catch_addr = self.stack[sp + 1].to_i32_fast();
                    let finally_addr = self.stack[sp + 2].to_i32_fast();
                    let catch_name = self.stack[sp + 3].as_str();
                    self.try_frames.push(TryFrame {
                        saved_scope: scope,
                        saved_sp: sp,
                        state: TryState::Try,
                        resolve_kind: ResolveKind::Normal,
                        value: JsValue::UNDEFINED,
                        exit_addr,
                        catch_addr,
                        finally_addr,
                        catch_var: catch_name,
                        break_addr: 0,
                        break_depth: 0,
                        saved_eval_result: JsValue::UNDEFINED,
                        disposables_id: 0,
                        awaiting_disposal: false,
                        needs_await: false,
                        has_awaited: false,
                    });
                }
                op::THROW_REFERENCE_ERROR => {
                    sp -= 1;
                    let msg_sr = value_to_string(self.stack[sp], &self.heap, &mut self.strings, &self.wk);
                    let msg = self.strings.get(msg_sr).to_rust_string();
                    let err = make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.reference_error_proto,
                        "ReferenceError",
                        &msg,
                    );
                    handle_throw!(err);
                }
                op::DEBUGGER => {
                    if self.debug_enabled {
                        self.pc = pc;
                        self.sp = sp;
                        self.scope = scope;
                        return StepResult::DebuggerPause;
                    }
                }
                // `using x = res` / `await using x = res`
                op::ADD_DISPOSABLE_RESOURCE => {
                    sp -= 1;
                    let is_async = self.is_truthy(self.stack[sp]);
                    let val = self.stack[sp - 1]; // peek, leave on stack
                    if val.is_nullish() {
                        if !is_async { continue; }
                        let disp_id = self.ensure_try_frame_disposables_id();
                        if let Some((_, list)) = self.disposables.iter_mut().find(|(i, _)| *i == disp_id) {
                            list.push((val, None, true, false));
                        } else {
                            self.disposables.push((disp_id, vec![(val, None, true, false)]));
                        }
                        continue;
                    }
                    if !val.is_obj() {
                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Invalid disposable resource");
                        handle_throw!(err);
                    }
                    let disposables_id = self.ensure_try_frame_disposables_id();
                    let dm = DisposableMethodCont {
                        val,
                        is_async,
                        stage: if is_async { DisposableStage::Async } else { DisposableStage::Sync },
                        disposables_id,
                        slot: sp,
                        next_pc: pc,
                        saved_sp: sp,
                        caller: Caller { scope, ..self.save_caller() },
                    };
                    sync_to_self!();
                    if is_async {
                        self.lookup_disposable_sym(dm, SYM_ASYNC_DISPOSE, DisposableStage::Async);
                    } else {
                        self.lookup_disposable_sym(dm, SYM_DISPOSE, DisposableStage::Sync);
                    }
                    sync_from_self!();
                    if !self.last_error.is_undefined() {
                        let err = self.last_error;
                        self.last_error = JsValue::UNDEFINED;
                        handle_throw!(err);
                    }
                    continue;
                }
                op::DISPOSE_RESOURCES => {
                    let disp_id = self.try_frames.last().map_or(0, |tf| tf.disposables_id);
                    let next_res = if disp_id != 0 {
                        self.disposables
                            .iter_mut()
                            .find(|(i, _)| *i == disp_id)
                            .and_then(|(_, list)| list.pop())
                    } else {
                        None
                    };
                    let must_await = self.try_frames.last().is_some_and(|tf| tf.needs_await && !tf.has_awaited);
                    if must_await && !matches!(next_res, Some((_, _, true, _))) {
                        if let (Some(resource), Some((_, list))) = (next_res, self.disposables.iter_mut().find(|(i, _)| *i == disp_id)) {
                            list.push(resource);
                        }
                        if let Some(tf) = self.try_frames.last_mut() {
                            tf.needs_await = false;
                        }
                        sync_to_self!();
                        if let Some(result) = self.begin_await(JsValue::UNDEFINED, op_pc, AWAIT_DISPOSAL) {
                            return result;
                        }
                        sync_from_self!();
                        continue;
                    }
                    if let Some((val, method_opt, is_async, is_fallback)) = next_res {
                        if let Some(m_ref) = method_opt {
                            pc = op_pc;
                            let slot = sp;
                            self.ensure_stack(slot + 1);
                            let dc = DisposeResourceCont {
                                is_async,
                                is_fallback,
                                op_pc,
                                saved_sp: slot,
                                caller: Caller { scope, ..self.save_caller() },
                            };
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(m_ref), val, slot, 0, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::DisposeResource(dc));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let ret_v = self.stack[slot];
                                    self.sp = slot;
                                    if is_async {
                                        let await_val = if is_fallback { JsValue::UNDEFINED } else { ret_v };
                                        if let Some(result) = self.await_disposal(await_val, op_pc) {
                                            return result;
                                        }
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => {
                                    self.sp = slot;
                                    if is_async && is_fallback {
                                        let rej_p = self.alloc_promise(PROMISE_REJECTED, err);
                                        if let Some(result) = self.await_disposal(JsValue::from_obj(rej_p), op_pc) {
                                            return result;
                                        }
                                    } else {
                                        self.record_disposal_error(err);
                                    }
                                    sync_from_self!();
                                }
                            }
                        } else {
                            if let Some(tf) = self.try_frames.last_mut() {
                                tf.needs_await = true;
                            }
                            pc = op_pc;
                        }
                    } else if disp_id != 0 {
                        self.disposables.retain(|(i, _)| *i != disp_id);
                        if let Some(tf) = self.try_frames.last_mut() {
                            tf.disposables_id = 0;
                            tf.needs_await = false;
                            tf.has_awaited = false;
                        }
                    }
                }
                op::PENDING_COMPLETION => {
                    let completion = match self.try_frames.last().map(|tf| tf.resolve_kind) {
                        Some(ResolveKind::Throw) => resolve_type::THROW,
                        Some(ResolveKind::Return) => resolve_type::RETURN,
                        _ => resolve_type::NORMAL,
                    };
                    self.ensure_stack(sp + 1);
                    self.stack[sp] = JsValue::from_i32(completion);
                    sp += 1;
                }
                _ => unreachable!(),
            }
        }
    }
}
