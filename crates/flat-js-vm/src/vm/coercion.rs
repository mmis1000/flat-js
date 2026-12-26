//! Objects to primitive values

use super::*;

impl Vm {
    /// Non-reentrant ES262 `ToPrimitive` for an object at `self.stack[slot]` using
    /// `FrameType::NativeContinuation(ToPrimitiveCont)` (100% composable under nesting & Proxy traps).
    pub(super) fn coerce_object_at(&mut self, slot: usize, hint_str: &str, op_pc: usize) -> CoerceOutcome {
        let orig = self.stack[slot];
        if !orig.is_obj() {
            return CoerceOutcome::Ready;
        }
        let hint = match hint_str {
            "string" => Hint::String,
            "number" => Hint::Number,
            _ => Hint::Default,
        };
        let tp = ToPrimitiveCont {
            orig,
            hint,
            stage: TP_STAGE_GET_EXOTIC,
            slot,
            op_pc,
            saved_sp: self.sp,
            caller: self.save_caller(),
            then_update: None,
        };
        self.drive_to_primitive_from_step(tp, TP_STAGE_GET_EXOTIC, None)
    }

    pub(super) fn restore_to_primitive_caller(&mut self, tp: &ToPrimitiveCont) {
        self.restore_caller(tp.caller);
        self.pc = tp.op_pc;
        self.sp = tp.saved_sp;
    }

    pub(super) fn resume_to_primitive(&mut self, tp: ToPrimitiveCont, ret_val: JsValue) {
        self.restore_to_primitive_caller(&tp);
        let stage = tp.stage;
        match self.drive_to_primitive_from_step(tp, stage, Some(ret_val)) {
            CoerceOutcome::Ready | CoerceOutcome::Called => {}
            CoerceOutcome::Throw(err) => {
                if !self.throw_value(err) {
                    self.last_error = err;
                }
            }
            _ => {}
        }
    }

    pub(super) fn drive_to_primitive_from_step(
        &mut self,
        mut tp: ToPrimitiveCont,
        mut stage: u8,
        mut pending_ret: Option<JsValue>,
    ) -> CoerceOutcome {
        let hint_str = match tp.hint {
            Hint::String => "string",
            Hint::Number => "number",
            Hint::Default => "default",
        };
        let prefer_string = tp.hint == Hint::String;
        let first_key = if prefer_string { self.wk.to_string } else { self.wk.value_of };
        let second_key = if prefer_string { self.wk.value_of } else { self.wk.to_string };

        loop {
            match stage {
                TP_STAGE_GET_EXOTIC => {
                    let exotic_val = if let Some(v) = pending_ret.take() {
                        v
                    } else {
                        match self.get_property_or_env(tp.orig, JsValue::from_sym(SYM_TO_PRIMITIVE)) {
                            Ok(PropGet::Value(v)) => v,
                            Ok(PropGet::Getter(g, recv)) => {
                                tp.stage = TP_STAGE_GET_EXOTIC;
                                match self.call_to_primitive_helper(tp.clone(), JsValue::from_obj(g), recv, &[]) {
                                    Ok(Some(v)) => v,
                                    Ok(None) => return CoerceOutcome::Called,
                                    Err(o) => return o,
                                }
                            }
                            Ok(PropGet::ProxyTrap { trap, target, handler, key, receiver, .. }) => {
                                tp.stage = TP_STAGE_GET_EXOTIC;
                                match self.call_to_primitive_helper(
                                    tp.clone(),
                                    JsValue::from_obj(trap),
                                    JsValue::from_obj(handler),
                                    &[JsValue::from_obj(target), key, receiver],
                                ) {
                                    Ok(Some(v)) => v,
                                    Ok(None) => return CoerceOutcome::Called,
                                    Err(o) => return o,
                                }
                            }
                            Err(err) => return CoerceOutcome::Throw(err),
                            _ => JsValue::UNDEFINED,
                        }
                    };
                    if !exotic_val.is_nullish() {
                        if !exotic_val.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Symbol.toPrimitive is not a function");
                            return CoerceOutcome::Throw(err);
                        }
                        let hs = JsValue::from_str(self.strings.intern_str(hint_str));
                        tp.stage = TP_STAGE_CALL_EXOTIC;
                        match self.call_to_primitive_helper(tp.clone(), exotic_val, tp.orig, &[hs]) {
                            Ok(Some(res)) => {
                                stage = TP_STAGE_CALL_EXOTIC;
                                pending_ret = Some(res);
                                continue;
                            }
                            Ok(None) => return CoerceOutcome::Called,
                            Err(o) => return o,
                        }
                    }
                    stage = TP_STAGE_GET_FIRST;
                }
                TP_STAGE_CALL_EXOTIC => {
                    let res = pending_ret.take().unwrap_or(JsValue::UNDEFINED);
                    if !res.is_obj() {
                        if let Some(uc) = tp.then_update.take() {
                            return self.finish_update_op_with_prim(*uc, res);
                        }
                        self.stack[tp.slot] = res;
                        self.sp = tp.saved_sp;
                        return CoerceOutcome::Ready;
                    }
                    let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot convert object to primitive value");
                    return CoerceOutcome::Throw(err);
                }
                TP_STAGE_GET_FIRST | TP_STAGE_GET_SECOND => {
                    let is_first = stage == TP_STAGE_GET_FIRST;
                    let key_sr = if is_first { first_key } else { second_key };
                    let method_val = if let Some(v) = pending_ret.take() {
                        v
                    } else {
                        match self.get_property_or_env(tp.orig, JsValue::from_str(key_sr)) {
                            Ok(PropGet::Value(v)) => v,
                            Ok(PropGet::Getter(g, recv)) => {
                                tp.stage = stage;
                                match self.call_to_primitive_helper(tp.clone(), JsValue::from_obj(g), recv, &[]) {
                                    Ok(Some(v)) => v,
                                    Ok(None) => return CoerceOutcome::Called,
                                    Err(o) => return o,
                                }
                            }
                            Ok(PropGet::ProxyTrap { trap, target, handler, key, receiver, .. }) => {
                                tp.stage = stage;
                                match self.call_to_primitive_helper(
                                    tp.clone(),
                                    JsValue::from_obj(trap),
                                    JsValue::from_obj(handler),
                                    &[JsValue::from_obj(target), key, receiver],
                                ) {
                                    Ok(Some(v)) => v,
                                    Ok(None) => return CoerceOutcome::Called,
                                    Err(o) => return o,
                                }
                            }
                            Err(err) => return CoerceOutcome::Throw(err),
                            _ => JsValue::UNDEFINED,
                        }
                    };
                    let call_stage = if is_first { TP_STAGE_CALL_FIRST } else { TP_STAGE_CALL_SECOND };
                    if let Some(mr) = method_val.as_obj() {
                        let is_default_vo = matches!(self.heap.get(mr), HeapObj::NativeFn(nf) if nf.id == B_OBJECT_PROTO_VALUE_OF);
                        if self.is_callable_ref(mr) && !is_default_vo {
                            tp.stage = call_stage;
                            match self.call_to_primitive_helper(tp.clone(), method_val, tp.orig, &[]) {
                                Ok(Some(res)) => {
                                    stage = call_stage;
                                    pending_ret = Some(res);
                                    continue;
                                }
                                Ok(None) => return CoerceOutcome::Called,
                                Err(o) => return o,
                            }
                        }
                    }
                    if is_first {
                        stage = TP_STAGE_GET_SECOND;
                    } else {
                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot convert object to primitive value");
                        return CoerceOutcome::Throw(err);
                    }
                }
                TP_STAGE_CALL_FIRST | TP_STAGE_CALL_SECOND => {
                    let res = pending_ret.take().unwrap_or(JsValue::UNDEFINED);
                    if !res.is_obj() {
                        if let Some(uc) = tp.then_update.take() {
                            return self.finish_update_op_with_prim(*uc, res);
                        }
                        self.stack[tp.slot] = res;
                        self.sp = tp.saved_sp;
                        return CoerceOutcome::Ready;
                    }
                    if stage == TP_STAGE_CALL_FIRST {
                        stage = TP_STAGE_GET_SECOND;
                    } else {
                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot convert object to primitive value");
                        return CoerceOutcome::Throw(err);
                    }
                }
                _ => {
                    let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot convert object to primitive value");
                    return CoerceOutcome::Throw(err);
                }
            }
        }
    }

    pub(super) fn is_coercible_key(&self, v: JsValue) -> bool {
        v.as_obj().map_or(false, |r| !matches!(self.heap.get(r), HeapObj::PrivateBrand(_)))
    }

    /// Invokes a JS helper for `ToPrimitiveCont` with arguments staged cleanly at `tp.saved_sp`.
    /// Returns `Ok(Some(val))` if synchronous, `Ok(None)` if a JS frame was entered (continuation attached),
    /// or `Err(CoerceOutcome)` on Throw/HostCall/CompileRequest.
    pub(super) fn call_to_primitive_helper(
        &mut self,
        tp: ToPrimitiveCont,
        callee: JsValue,
        this_val: JsValue,
        args: &[JsValue],
    ) -> Result<Option<JsValue>, CoerceOutcome> {
        let arg_start = tp.saved_sp;
        let ret_tmp = tp.saved_sp;
        self.ensure_stack(arg_start + args.len() + 2);
        for (i, &a) in args.iter().enumerate() {
            self.stack[arg_start + i] = a;
        }
        let orig_pc = self.pc;
        self.sp = arg_start + args.len();
        self.pc = tp.op_pc;
        let saved_flen = self.frames.len();
        let saved_glen = self.gen_callers.len();
        match self.invoke_callable(callee, this_val, arg_start, args.len(), ret_tmp, INVOKE_APPLY, false) {
            CallOutcome::EnteredFrame => {
                let cidx = self.continuations.len();
                self.continuations.push(NativeContinuation::ToPrimitive(tp));
                self.attach_continuation(saved_flen, saved_glen, cidx);
                Ok(None)
            }
            CallOutcome::Returned => {
                let v = self.stack[ret_tmp];
                self.sp = tp.saved_sp;
                self.pc = orig_pc;
                Ok(Some(v))
            }
            CallOutcome::HostCall(id) => Err(CoerceOutcome::HostCall(id)),
            CallOutcome::CompileRequest => Err(CoerceOutcome::CompileRequest),
            CallOutcome::Throw(err) => {
                self.sp = tp.saved_sp;
                self.pc = orig_pc;
                Err(CoerceOutcome::Throw(err))
            }
        }
    }
}
