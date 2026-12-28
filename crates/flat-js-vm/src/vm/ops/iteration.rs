//! `for..in`, `for..of` and destructuring

use super::*;

impl Vm {
    /// Starting and advancing an iteration
    pub(super) fn op_iterator(&mut self, op: i32) -> StepResult {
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
                // `for..in`
                op::GET_PROPERTY_ITERATOR => {
                    let mut target = self.stack[sp - 1];
                    if !target.is_obj() && !target.is_nullish() {
                        target = JsValue::from_obj(self.box_primitive(target));
                        self.stack[sp - 1] = target;
                    }
                    let mut link = target.as_obj();
                    while let Some(r) = link {
                        if !matches!(self.heap.get(r), HeapObj::Proxy(_)) {
                            link = self.heap.proto_of(r);
                            continue;
                        }
                        let Some(hook) = self.root_hook("[forInKeys]") else { break };
                        sync_to_self!();
                        match self.invoke_callable(JsValue::from_obj(hook), JsValue::UNDEFINED, sp - 1, 1, sp - 1, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                            CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CallOutcome::CompileRequest => return StepResult::CompileRequest,
                            CallOutcome::Throw(err) => handle_throw!(err),
                        }
                        break;
                    }
                    if link.is_some() {
                        continue;
                    }
                    let mut keys: Vec<StrRef> = Vec::new();
                    let mut seen = crate::index::Names::default();
                    let mut mns_tdz_err: Option<StrRef> = None;
                    if let Some(mut cur) = target.as_obj() {
                        loop {
                            if let HeapObj::Object(o) = self.heap.get(cur) {
                                if let Some(mns) = &o.module_ns {
                                    for &(_, tenv, tname) in mns.iter() {
                                        let te = self.heap.get_env(tenv);
                                        if let Some(slot) = te.resolve_index(tname) {
                                            if (te.get_flag(slot) & SLOT_TDZ) != 0 {
                                                mns_tdz_err = Some(tname);
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                            if mns_tdz_err.is_some() {
                                break;
                            }
                            let mut idx_keys: Vec<(u32, StrRef)> = Vec::new();
                            let mut str_keys: Vec<StrRef> = Vec::new();
                            match self.heap.get(cur) {
                                HeapObj::Array(arr) => {
                                    seen.insert(self.wk.length);
                                    for (i, _) in arr.present() {
                                        let ks = self.strings.intern_index(i);
                                        if seen.insert(ks) {
                                            idx_keys.push((i as u32, ks));
                                        }
                                    }
                                }
                                HeapObj::TypedArray(ta) => {
                                    let live_len = ta.effective_length(&self.heap).unwrap_or(0);
                                    for i in 0..live_len {
                                        let ks = self.strings.intern_index(i);
                                        if seen.insert(ks) {
                                            idx_keys.push((i as u32, ks));
                                        }
                                    }
                                }
                                HeapObj::Object(o) => {
                                    if let Some(pv) = o.primitive {
                                        if pv.is_str() {
                                            seen.insert(self.wk.length);
                                            let slen = self.strings.get(pv.as_str_unchecked()).len();
                                            for i in 0..slen {
                                                let ks = self.strings.intern_index(i);
                                                if seen.insert(ks) {
                                                    idx_keys.push((i as u32, ks));
                                                }
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                            let is_mns = matches!(self.heap.get(cur), HeapObj::Object(o) if o.module_ns.is_some());
                            if let Some(props) = self.heap.own_props(cur) {
                                crate::limits::copied(props.len());
                                for (k, d) in props {
                                    if let PropKey::Str(sr) = k {
                                        if !seen.insert(*sr) || !d.enumerable {
                                            continue;
                                        }
                                        if !is_mns {
                                            if let Some(n) = self.strings.get(*sr).array_index() {
                                                idx_keys.push((n as u32, *sr));
                                                continue;
                                            }
                                        }
                                        str_keys.push(*sr);
                                    }
                                }
                            }
                            if is_mns {
                                str_keys.sort_by(|a, b| self.strings.get(*a).to_utf16().cmp(&self.strings.get(*b).to_utf16()));
                            } else {
                                idx_keys.sort_by_key(|&(n, _)| n);
                                for (_, ks) in idx_keys {
                                    keys.push(ks);
                                }
                            }
                            keys.extend(str_keys);
                            match self.heap.proto_of(cur) {
                                Some(next) => cur = next,
                                None => break,
                            }
                        }
                    }
                    if let Some(tname) = mns_tdz_err {
                        let nstr = self.strings.get(tname).to_rust_string();
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.reference_error_proto,
                            "ReferenceError",
                            &format!("Cannot access '{nstr}' before initialization"),
                        );
                        handle_throw!(err);
                    }
                    let it = self.heap.alloc(HeapObj::Iterator(JsIterator {
                        kind: JsIterKind::Keys(target.as_obj(), keys),
                        index: 0,
                        done: false,
                        proto: Some(self.realm.array_iterator_proto),
                    }));
                    self.stack[sp - 1] = JsValue::from_obj(it);
                }
                // `for..of`. Supports custom `[Symbol.iterator]` + built-ins + getters/Proxies
                op::GET_ITERATOR => {
                    let iterable = self.stack[sp - 1];
                    let slot = sp - 1;
                    let make_cag = |this: &Self, scope: GcRef, pc: usize| CallAfterGetCont {
                        receiver: iterable,
                        ret_dst: slot,
                        method: IterMethod::Iterator,
                        cache_wrapper: None,
                        next_pc: pc,
                        caller: Caller { scope, ..this.save_caller() },
                    };
                    let iter_method = match self.get_property_or_env(iterable, JsValue::from_sym(SYM_ITERATOR)) {
                        Ok(PropGet::Value(v)) => v,
                        Ok(PropGet::Getter(getter, recv)) => {
                            let cag = make_cag(self, scope, pc);
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 2);
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_framed(JsValue::from_obj(getter), recv, arg_start, 0, arg_start) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::CallAfterGet(cag));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::Returned => {
                                    let v = self.stack[arg_start];
                                    self.resume_call_after_get(cag, v);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver, .. }) => {
                            let cag = make_cag(self, scope, pc);
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 4);
                            self.stack[arg_start] = JsValue::from_obj(target);
                            self.stack[arg_start + 1] = key;
                            self.stack[arg_start + 2] = receiver;
                            sp = arg_start + 3;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_framed(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, arg_start) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::CallAfterGet(cag));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::Returned => {
                                    let v = self.stack[arg_start];
                                    self.resume_call_after_get(cag, v);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::WithUnscopables { .. }) => JsValue::UNDEFINED,
                        Err(err) => handle_throw!(err),
                    };
                    if iter_method.is_nullish() || !iter_method.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Value is not iterable",
                        );
                        handle_throw!(err);
                    }
                    sync_to_self!();
                    let saved_flen = self.frames.len();
                    match self.invoke_framed(iter_method, iterable, sp, 0, slot) {
                        CallOutcome::EnteredFrame => {
                            if self.frames.len() > saved_flen {
                                self.frames[saved_flen].kind = FrameType::WrapCustomIter;
                            }
                            sync_from_self!();
                        }
                        CallOutcome::Returned => {
                            if let CallOutcome::Throw(err) = self.open_iterator(slot) {
                                sync_from_self!();
                                handle_throw!(err);
                            }
                            sync_from_self!();
                        }
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                op::GET_ASYNC_ITERATOR | op::ASYNC_ITERATOR_RETURN => {
                    let mut iterable = self.stack[sp - 1];
                    let is_get = op == op::GET_ASYNC_ITERATOR;
                    let name = if is_get { "[asyncIteratorOf]" } else { "[asyncIteratorReturn]" };
                    if let Some(HeapObj::Iterator(JsIterator { kind: JsIterKind::Custom(iterator, _), .. })) = iterable.as_obj().filter(|_| !is_get).map(|r| self.heap.get(r)) {
                        iterable = JsValue::from_obj(*iterator);
                    }
                    let Some(hook) = self.root_hook(name) else { return StepResult::Error(VmError::TypeError) };
                    sync_to_self!();
                    let saved_flen = self.frames.len();
                    match self.invoke_framed(JsValue::from_obj(hook), iterable, sp, 0, sp - 1) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => {
                            if let Some(frame) = self.frames.get_mut(saved_flen).filter(|_| is_get) {
                                frame.kind = FrameType::WrapCustomIter;
                            }
                            sync_from_self!()
                        }
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                op::ITERATOR_NEXT | op::ASYNC_ITERATOR_NEXT | op::NEXT_ENTRY => {
                    let mut iter_val = self.stack[sp - 1];
                    let mut cache_wrapper: Option<GcRef> = None;
                    let mut cached_next_fn: Option<JsValue> = None;
                    // Fast path for built-in JsIterator (no frame push!)
                    if let Some(ir) = iter_val.as_obj() {
                        match self.heap.get(ir) {
                            HeapObj::Iterator(it) => match it.kind {
                                JsIterKind::Custom(inner, nf) => {
                                    iter_val = JsValue::from_obj(inner);
                                    if !nf.is_empty() {
                                        cached_next_fn = Some(nf);
                                    } else {
                                        cache_wrapper = Some(ir);
                                    }
                                }
                                // This record represents the built-in next method captured by
                                // GetIterator. A hole or getter must not cause another lookup.
                                _ => {
                                    sync_to_self!();
                                    match self.invoke_builtin_iter_next(iter_val, sp - 1) {
                                        CallOutcome::Returned | CallOutcome::EnteredFrame => sync_from_self!(),
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => handle_throw!(err),
                                    }
                                    continue;
                                }
                            },
                            _ => {}
                        }
                    }
                    let slot = sp - 1;
                    if let Some(nf) = cached_next_fn {
                        sync_to_self!();
                        match self.invoke_callable(nf, iter_val, sp, 0, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                            CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CallOutcome::CompileRequest => return StepResult::CompileRequest,
                            CallOutcome::Throw(err) => handle_throw!(err),
                        }
                        continue;
                    }
                    let make_cag = |this: &Self, scope: GcRef, pc: usize| CallAfterGetCont {
                        receiver: iter_val,
                        ret_dst: slot,
                        method: IterMethod::Next,
                        cache_wrapper,
                        next_pc: pc,
                        caller: Caller { scope, ..this.save_caller() },
                    };
                    // General path: invoke `iter.next()` non-reentrantly (covers Generators, custom iterators, getters & Proxies!)
                    let next_fn = match self.get_property_or_env(iter_val, JsValue::from_str(self.wk.next)) {
                        Ok(PropGet::Value(v)) => v,
                        Ok(PropGet::Getter(getter, recv)) => {
                            let cag = make_cag(self, scope, pc);
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 2);
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_framed(JsValue::from_obj(getter), recv, arg_start, 0, arg_start) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::CallAfterGet(cag));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::Returned => {
                                    let v = self.stack[arg_start];
                                    self.resume_call_after_get(cag, v);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver, .. }) => {
                            let cag = make_cag(self, scope, pc);
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 4);
                            self.stack[arg_start] = JsValue::from_obj(target);
                            self.stack[arg_start + 1] = key;
                            self.stack[arg_start + 2] = receiver;
                            sp = arg_start + 3;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_framed(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, arg_start) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::CallAfterGet(cag));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::Returned => {
                                    let v = self.stack[arg_start];
                                    self.resume_call_after_get(cag, v);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::WithUnscopables { .. }) => JsValue::UNDEFINED,
                        Err(err) => handle_throw!(err),
                    };
                    if let Some(wr) = cache_wrapper {
                        if let HeapObj::Iterator(it) = self.heap.get_mut(wr) {
                            if let JsIterKind::Custom(_, ref mut nf) = it.kind {
                                *nf = next_fn;
                            }
                        }
                    }
                    sync_to_self!();
                    match self.invoke_callable(next_fn, iter_val, sp, 0, slot, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                _ => unreachable!(),
            }
        }
    }

    /// Reading the result of an iteration and closing it
    pub(super) fn op_iterator_result(&mut self, op: i32) -> StepResult {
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
                op::ITERATOR_CLOSE => {
                    sp -= 2; // iteratorRecord, suppressErrors
                    let mut iter_val = self.stack[sp];
                    if let Some(ir) = iter_val.as_obj() {
                        if let HeapObj::Iterator(it) = self.heap.get(ir) {
                            if let JsIterKind::Custom(inner, _) = it.kind {
                                iter_val = JsValue::from_obj(inner);
                            }
                        }
                    }
                    let suppress = self.is_truthy(self.stack[sp + 1]);
                    let ret_key = JsValue::from_str(self.strings.intern_str("return"));
                    let saved_sp = sp;
                    match self.get_property_or_env(iter_val, ret_key) {
                        Ok(PropGet::Value(ret_fn)) => {
                            if !ret_fn.is_nullish() {
                                if !ret_fn.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                                    if !suppress {
                                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Iterator return is not a function");
                                        handle_throw!(err);
                                    }
                                } else {
                                    let ic = IterCloseCont {
                                        stage: IterCloseStage::CallReturn,
                                        iter_val,
                                        suppress,
                                        saved_sp,
                                        next_pc: pc,
                                        caller: Caller { scope, ..self.save_caller() },
                                    };
                                    sync_to_self!();
                                    let saved_flen = self.frames.len();
                                    let saved_glen = self.gen_callers.len();
                                    match self.invoke_framed(ret_fn, iter_val, saved_sp, 0, saved_sp) {
                                        CallOutcome::EnteredFrame => {
                                            let cidx = self.continuations.len();
                                            self.continuations.push(NativeContinuation::IterClose(ic));
                                            self.attach_continuation(saved_flen, saved_glen, cidx);
                                            sync_from_self!();
                                        }
                                        CallOutcome::Returned => {
                                            let res = self.stack[saved_sp];
                                            self.sp = saved_sp;
                                            sync_from_self!();
                                            if !suppress && !res.is_obj() {
                                                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Iterator result is not an object");
                                                handle_throw!(err);
                                            }
                                        }
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => {
                                            if !suppress {
                                                handle_throw!(err);
                                            }
                                            sync_from_self!();
                                        }
                                    }
                                }
                            }
                        }
                        Ok(PropGet::Getter(getter, recv)) => {
                            let ic = IterCloseCont {
                                stage: IterCloseStage::GetReturn,
                                iter_val,
                                suppress,
                                saved_sp,
                                next_pc: pc,
                                caller: Caller { scope, ..self.save_caller() },
                            };
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_framed(JsValue::from_obj(getter), recv, saved_sp, 0, saved_sp) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::IterClose(ic));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let ret_fn = self.stack[saved_sp];
                                    self.sp = saved_sp;
                                    self.resume_native_continuation_iter_close_from_getter(ic, ret_fn);
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => {
                                    if !suppress {
                                        handle_throw!(err);
                                    }
                                    sync_from_self!();
                                }
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, target, handler, .. }) => {
                            let ic = IterCloseCont {
                                stage: IterCloseStage::GetReturn,
                                iter_val,
                                suppress,
                                saved_sp,
                                next_pc: pc,
                                caller: Caller { scope, ..self.save_caller() },
                            };
                            self.ensure_stack(saved_sp + 4);
                            self.stack[saved_sp] = JsValue::from_obj(target);
                            self.stack[saved_sp + 1] = ret_key;
                            self.stack[saved_sp + 2] = iter_val;
                            sp = saved_sp + 3;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_framed(JsValue::from_obj(trap), JsValue::from_obj(handler), saved_sp, 3, saved_sp) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::IterClose(ic));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let ret_fn = self.stack[saved_sp];
                                    self.sp = saved_sp;
                                    self.resume_native_continuation_iter_close_from_getter(ic, ret_fn);
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => {
                                    if !suppress {
                                        handle_throw!(err);
                                    }
                                    sync_from_self!();
                                }
                            }
                        }
                        Err(err) => {
                            if !suppress {
                                handle_throw!(err);
                            }
                        }
                        _ => {}
                    }
                }
                op::ENTRY_IS_DONE => {
                    let entry = self.stack[sp - 1];
                    if !entry.is_obj() {
                        let err = make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Iterator result is not an object",
                        );
                        handle_throw!(err);
                    }
                    match self.get_property_or_env(entry, JsValue::from_str(self.wk.done)) {
                        Ok(PropGet::Value(v)) => {
                            self.stack[sp - 1] = JsValue::from_bool(self.is_truthy(v));
                        }
                        Ok(PropGet::Getter(getter, recv)) => {
                            let slot = sp - 1;
                            sync_to_self!();
                            match self.invoke_callable(JsValue::from_obj(getter), recv, sp, 0, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver, .. }) => {
                            let slot = sp - 1;
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 4);
                            self.stack[arg_start] = JsValue::from_obj(target);
                            self.stack[arg_start + 1] = key;
                            self.stack[arg_start + 2] = receiver;
                            sp = arg_start + 3;
                            sync_to_self!();
                            match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::WithUnscopables { .. }) => {
                            self.stack[sp - 1] = JsValue::FALSE;
                        }
                        Err(err) => handle_throw!(err),
                    }
                }
                op::ENTRY_GET_VALUE => {
                    let entry = self.stack[sp - 1];
                    match self.get_property_or_env(entry, JsValue::from_str(self.wk.value)) {
                        Ok(PropGet::Value(v)) => {
                            self.stack[sp - 1] = v;
                        }
                        Ok(PropGet::Getter(getter, recv)) => {
                            let slot = sp - 1;
                            sync_to_self!();
                            match self.invoke_callable(JsValue::from_obj(getter), recv, sp, 0, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver, .. }) => {
                            let slot = sp - 1;
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 4);
                            self.stack[arg_start] = JsValue::from_obj(target);
                            self.stack[arg_start + 1] = key;
                            self.stack[arg_start + 2] = receiver;
                            sp = arg_start + 3;
                            sync_to_self!();
                            match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::WithUnscopables { .. }) => {
                            self.stack[sp - 1] = JsValue::UNDEFINED;
                        }
                        Err(err) => handle_throw!(err),
                    }
                }
                _ => unreachable!(),
            }
        }
    }
}
