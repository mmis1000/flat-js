//! Array methods that call a function for each item

use super::*;

impl Vm {
    pub(super) fn array_like_len(&mut self, r: GcRef) -> usize {
        match self.heap.get(r) {
            HeapObj::Array(a) => return a.len(),
            HeapObj::TypedArray(t) => return t.effective_length(&self.heap).unwrap_or(0),
            HeapObj::Object(o) => {
                if let Some(pv) = o.primitive {
                    if let Some(sr) = pv.as_str() {
                        return self.strings.len_of(sr);
                    }
                }
            }
            _ => {}
        }
        if let Some(PropDesc { kind: PropKind::Data { value, .. }, .. }) =
            self.lookup_proto_prop(Some(r), PropKey::Str(self.wk.length))
        {
            let f = value_to_f64(value, &self.strings);
            if !f.is_finite() || f <= 0.0 {
                return if f == f64::INFINITY { 100_000 } else { 0 };
            }
            return (f.trunc() as usize).min(100_000);
        }
        0
    }

    pub(super) fn read_array_like_elem(&mut self, r: GcRef, idx: usize) -> Option<JsValue> {
        match self.heap.get(r) {
            HeapObj::Array(a) => a.get_present(idx),
            HeapObj::TypedArray(t) => {
                let len = t.effective_length(&self.heap).unwrap_or(0);
                if idx < len { Some(self.read_typed_array(r, idx)) } else { None }
            }
            HeapObj::Object(o) => {
                if let Some(pv) = o.primitive {
                    if let Some(sr) = pv.as_str() {
                        if let Some(u) = self.strings.get(sr).code_unit_at(idx) {
                            return Some(JsValue::from_str(self.strings.intern_utf16(&[u])));
                        }
                    }
                }
                let k = PropKey::Str(self.strings.intern_str(&idx.to_string()));
                self.lookup_proto_prop(Some(r), k).and_then(|d| match d.kind {
                    PropKind::Data { value, .. } => Some(value),
                    _ => None,
                })
            }
            _ => {
                let k = PropKey::Str(self.strings.intern_str(&idx.to_string()));
                self.lookup_proto_prop(Some(r), k).and_then(|d| match d.kind {
                    PropKind::Data { value, .. } => Some(value),
                    _ => None,
                })
            }
        }
    }

    pub(super) fn advance_callback_frame(&mut self, mut cf: ArrayCallbackFrame, cb_ret: JsValue) {
        let cur_idx = cf.index;
        let elem = self.read_array_like_elem(cf.array_ref, cur_idx).unwrap_or(JsValue::UNDEFINED);

        let mut early_done: Option<JsValue> = None;
        match cf.builtin_id {
            B_ARRAY_MAP => {
                if let Some(rr) = cf.result_arr {
                    if let HeapObj::Array(a) = self.heap.get_mut(rr) {
                        a.set(cur_idx, cb_ret);
                    }
                }
            }
            B_ARRAY_FILTER => {
                if self.is_truthy(cb_ret) {
                    if let Some(rr) = cf.result_arr {
                        if let HeapObj::Array(a) = self.heap.get_mut(rr) {
                            a.elements.push(elem);
                        }
                    }
                }
            }
            B_ARRAY_REDUCE => {
                cf.acc = cb_ret;
            }
            B_ARRAY_FOR_EACH => {}
            B_ARRAY_SOME => {
                if self.is_truthy(cb_ret) {
                    early_done = Some(JsValue::TRUE);
                }
            }
            B_ARRAY_EVERY => {
                if !self.is_truthy(cb_ret) {
                    early_done = Some(JsValue::FALSE);
                }
            }
            B_ARRAY_FIND => {
                if self.is_truthy(cb_ret) {
                    early_done = Some(elem);
                }
            }
            B_ARRAY_FIND_INDEX => {
                if self.is_truthy(cb_ret) {
                    early_done = Some(JsValue::from_i32(cur_idx as i32));
                }
            }
            _ => {}
        }

        cf.index += 1;
        if let Some(res) = early_done {
            self.finish_callback_frame(cf, res);
            return;
        }
        if cf.index >= cf.len {
            let final_res = match cf.builtin_id {
                B_ARRAY_MAP | B_ARRAY_FILTER => JsValue::from_obj(cf.result_arr.unwrap()),
                B_ARRAY_REDUCE => cf.acc,
                B_ARRAY_FOR_EACH | B_ARRAY_FIND => JsValue::UNDEFINED,
                B_ARRAY_SOME => JsValue::FALSE,
                B_ARRAY_EVERY => JsValue::TRUE,
                B_ARRAY_FIND_INDEX => JsValue::from_i32(-1),
                _ => JsValue::UNDEFINED,
            };
            self.finish_callback_frame(cf, final_res);
            return;
        }

        // Dispatch next iteration
        self.dispatch_callback_iteration(cf);
    }

    pub(super) fn finish_callback_frame(&mut self, cf: ArrayCallbackFrame, result: JsValue) {
        self.sp = cf.ret_dst;
        self.ensure_stack(self.sp + 1);
        self.stack[self.sp] = result;
        self.sp += 1;
        self.restore_caller(cf.caller);
        self.pc = cf.caller_pc;
    }

    pub(super) fn dispatch_callback_iteration(&mut self, mut cf: ArrayCallbackFrame) {
        let skip_holes = !matches!(cf.builtin_id, B_ARRAY_FIND | B_ARRAY_FIND_INDEX);
        let elem = loop {
            if cf.index >= cf.len {
                let final_res = match cf.builtin_id {
                    B_ARRAY_MAP | B_ARRAY_FILTER => JsValue::from_obj(cf.result_arr.unwrap()),
                    B_ARRAY_REDUCE => cf.acc,
                    B_ARRAY_FOR_EACH | B_ARRAY_FIND => JsValue::UNDEFINED,
                    B_ARRAY_SOME => JsValue::FALSE,
                    B_ARRAY_EVERY => JsValue::TRUE,
                    B_ARRAY_FIND_INDEX => JsValue::from_i32(-1),
                    _ => JsValue::UNDEFINED,
                };
                self.finish_callback_frame(cf, final_res);
                return;
            }
            if let Some(v) = self.read_array_like_elem(cf.array_ref, cf.index) {
                break v;
            }
            if !skip_holes {
                break JsValue::UNDEFINED;
            }
            cf.index += 1;
        };
        let idx = cf.index;
        let arg_start = cf.ret_dst;
        self.ensure_stack(arg_start + 5);
        let arg_count = if cf.builtin_id == B_ARRAY_REDUCE {
            self.stack[arg_start] = cf.acc;
            self.stack[arg_start + 1] = elem;
            self.stack[arg_start + 2] = JsValue::from_i32(idx as i32);
            self.stack[arg_start + 3] = JsValue::from_obj(cf.array_ref);
            4
        } else {
            self.stack[arg_start] = elem;
            self.stack[arg_start + 1] = JsValue::from_i32(idx as i32);
            self.stack[arg_start + 2] = JsValue::from_obj(cf.array_ref);
            3
        };
        self.sp = arg_start + arg_count;

        let callback_val = JsValue::from_obj(cf.callback);
        let this_arg = cf.this_arg;
        let saved_flen = self.frames.len();
        let saved_glen = self.gen_callers.len();
        match self.invoke_callable(callback_val, this_arg, arg_start, arg_count, arg_start, INVOKE_APPLY, false) {
            CallOutcome::EnteredFrame => {
                let cont_idx = self.continuations.len();
                self.continuations.push(NativeContinuation::ArrayCallback(cf));
                self.attach_continuation(saved_flen, saved_glen, cont_idx);
            }
            CallOutcome::Returned => {
                let cb_ret = self.stack[arg_start];
                self.advance_callback_frame(cf, cb_ret);
            }
            CallOutcome::Throw(err) => {
                self.finish_callback_frame(cf, JsValue::UNDEFINED);
                if !self.throw_value(err) {
                    self.last_error = err;
                }
            }
            _ => {}
        }
    }

    pub(super) fn start_array_callback(
        &mut self,
        id: u16,
        this_val: JsValue,
        arg_start: usize,
        arg_count: usize,
        ret_dst: usize,
    ) -> CallOutcome {
        if this_val.is_nullish() {
            return CallOutcome::Throw(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Array.prototype method called on null or undefined",
            ));
        }
        let arr_ref = if let Some(r) = this_val.as_obj() {
            r
        } else {
            let proto = if this_val.is_str() {
                self.realm.string_proto
            } else if this_val.is_number() {
                self.realm.number_proto
            } else if this_val.is_bool() {
                self.realm.boolean_proto
            } else {
                self.realm.object_proto
            };
            self.heap.alloc(HeapObj::Object(JsObject::new_boxed(Some(proto), this_val)))
        };
        let len = self.array_like_len(arr_ref);
        let cb_val = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
        let Some(cb_ref) = cb_val.as_obj() else {
            return CallOutcome::Throw(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Callback is not a function",
            ));
        };
        if !matches!(self.heap.get(cb_ref), HeapObj::Fn(_) | HeapObj::NativeFn(_) | HeapObj::BoundFn(_) | HeapObj::Proxy(_)) {
            return CallOutcome::Throw(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Callback is not a function",
            ));
        }

        let result_arr = if matches!(id, B_ARRAY_MAP | B_ARRAY_FILTER) {
            let mut arr = JsArray::new(Some(self.realm.array_proto));
            if id == B_ARRAY_MAP {
                arr.resize(len);
            }
            Some(self.heap.alloc(HeapObj::Array(arr)))
        } else {
            None
        };

        let (start_idx, acc, this_arg) = if id == B_ARRAY_REDUCE {
            if arg_count >= 2 {
                (0, self.stack[arg_start + 1], JsValue::UNDEFINED)
            } else {
                let mut found = None;
                for i in 0..len {
                    if let Some(v) = self.read_array_like_elem(arr_ref, i) {
                        found = Some((i + 1, v));
                        break;
                    }
                }
                if let Some((si, first)) = found {
                    (si, first, JsValue::UNDEFINED)
                } else {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Reduce of empty array with no initial value",
                    ));
                }
            }
        } else {
            let ta = if arg_count >= 2 { self.stack[arg_start + 1] } else { JsValue::UNDEFINED };
            (0, JsValue::UNDEFINED, ta)
        };

        if start_idx >= len {
            let val = match id {
                B_ARRAY_MAP | B_ARRAY_FILTER => JsValue::from_obj(result_arr.unwrap()),
                B_ARRAY_REDUCE => acc,
                B_ARRAY_FOR_EACH | B_ARRAY_FIND => JsValue::UNDEFINED,
                B_ARRAY_SOME => JsValue::FALSE,
                B_ARRAY_EVERY => JsValue::TRUE,
                B_ARRAY_FIND_INDEX => JsValue::from_i32(-1),
                _ => JsValue::UNDEFINED,
            };
            self.sp = ret_dst;
            self.stack[self.sp] = val;
            self.sp += 1;
            return CallOutcome::Returned;
        }

        let cf = ArrayCallbackFrame {
            builtin_id: id,
            array_ref: arr_ref,
            callback: cb_ref,
            this_arg,
            index: start_idx,
            len,
            result_arr,
            acc,
            ret_dst,
            caller_pc: self.pc,
            caller: self.save_caller(),
        };
        self.dispatch_callback_iteration(cf);
        CallOutcome::EnteredFrame
    }
}
