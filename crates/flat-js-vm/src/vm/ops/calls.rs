//! Functions and calls

use super::*;

impl Vm {
    /// Whether the built-in that just failed was called with the arguments that are still on the stack.
    /// `call`, `apply` and the like move them.
    fn can_call_again(&self, callee: JsValue, count: usize) -> bool {
        !self.heap.gc_suspended
            && self.arg_scratch.len() == count
            && callee.as_obj().is_some_and(|r| matches!(self.heap.get(r), HeapObj::NativeFn(_)))
    }

    /// Functions and calls
    pub(super) fn op_call(&mut self, op: i32) -> StepResult {
        let op_pc = self.pc;
        let mut pc = op_pc + 1;
        let mut sp = self.sp;
        let mut scope = self.scope;
        instruction_macros!($ self, pc, sp, scope);

        let mut done = false;
        // A built-in that lacked memory gets a second chance after a collection, with the same operands
        let start_sp = sp;
        let mut has_collected = false;
        macro_rules! retry_or_throw {
            ($err:expr, $callee:expr, $count:expr) => {{
                let err = $err;
                if crate::limits::take_shortage() && !has_collected && self.can_call_again($callee, $count) {
                    has_collected = true;
                    pc = op_pc;
                    sp = start_sp;
                    sync_to_self!();
                    self.collect_garbage();
                    if crate::limits::exceeded() {
                        return self.end_slice();
                    }
                    pc = op_pc + 1;
                    done = false;
                    continue;
                }
                handle_throw!(err)
            }};
        }

        crate::limits::take_shortage();
        loop {
            // `continue` in an opcode arm means "this instruction is finished".
            if done {
                sync_to_self!();
                return StepResult::Yielded;
            }
            done = true;

            match op {
                op::DEFINE_FUNCTION => {
                    maybe_gc!();
                    // Stack: [..., name, expectedArgCount, entry, bodyOffset, fnType]
                    let fn_type = self.stack[sp - 1].to_i32_fast() as u8;
                    let body_offset = self.stack[sp - 2].to_i32_fast() as usize;
                    let entry = self.stack[sp - 3].to_i32_fast() as usize;
                    let length = self.stack[sp - 4].to_i32_fast().max(0) as u32;
                    let name_val = self.stack[sp - 5];
                    sp -= 5;
                    let name = if name_val.is_str() {
                        name_val.as_str_unchecked()
                    } else if name_val.is_sym() {
                        let sid = name_val.as_sym_unchecked();
                        match self.symbols.description(sid) {
                            Some(dsr) => self.strings.enclose("[", dsr, "]"),
                            None => self.wk.empty,
                        }
                    } else if !name_val.is_undefined() && !name_val.is_null() {
                        self.to_str_key(name_val)
                    } else {
                        self.wk.empty
                    };
                    let mut fn_props = PropList::with_capacity(3);
                    prop_list_define(
                        &mut fn_props,
                        PropKey::Str(self.wk.length),
                        PropDesc::readonly(JsValue::from_i32(length as i32), false, true),
                    );
                    prop_list_define(
                        &mut fn_props,
                        PropKey::Str(self.wk.name),
                        PropDesc::readonly(JsValue::from_str(name), false, true),
                    );
                    let is_builtin = self.prog_id > 0 && self.prog_id <= self.stdlib_prog_count;
                    let is_gen = matches!(
                        fn_type,
                        fn_type::GENERATOR_DECLARATION | fn_type::GENERATOR_EXPRESSION | fn_type::GENERATOR_METHOD
                    );
                    let is_async_gen = matches!(
                        fn_type,
                        fn_type::ASYNC_GENERATOR_DECLARATION | fn_type::ASYNC_GENERATOR_EXPRESSION | fn_type::ASYNC_GENERATOR_METHOD
                    );
                    let is_async = matches!(
                        fn_type,
                        fn_type::ASYNC_FUNCTION_DECLARATION | fn_type::ASYNC_FUNCTION_EXPRESSION | fn_type::ASYNC_ARROW_FUNCTION | fn_type::ASYNC_METHOD
                    );
                    let fn_obj_proto = if is_gen {
                        self.realm.generator_function_proto
                    } else if is_async_gen {
                        self.realm.async_generator_function_proto
                    } else if is_async {
                        self.realm.async_function_proto
                    } else {
                        self.realm.function_proto
                    };
                    let synth_key = self.strings.intern_str("[syntheticScope]");
                    let mut capture_scope = scope;
                    while let Some(p) = self.heap.get_env(capture_scope).parent {
                        if self.heap.get_env(capture_scope).resolve_index(synth_key).is_some() {
                            capture_scope = p;
                        } else {
                            break;
                        }
                    }
                    let fn_ref = self.heap.alloc(HeapObj::Fn(JsFn {
                        prog_id: self.prog_id,
                        entry,
                        body_offset,
                        capture: capture_scope,
                        fn_type,
                        is_builtin,
                        in_class_init: false,
                        realm_id: 0,
                        name,
                        length,
                        proto: Some(fn_obj_proto),
                        home_object: None,
                        props: Some(Box::new(fn_props)),
                    }));
                    // Create `.prototype` for constructible functions & generators
                    if is_gen || is_async_gen {
                        let parent_proto = if is_async_gen {
                            self.realm.async_generator_proto
                        } else {
                            self.realm.generator_proto
                        };
                        let fn_proto = self
                            .heap
                            .alloc(HeapObj::Object(JsObject::new(Some(parent_proto))));
                        self.heap.define_own_str_prop(
                            fn_ref,
                            self.wk.prototype,
                            PropDesc {
                                kind: PropKind::Data {
                                    value: JsValue::from_obj(fn_proto),
                                    writable: true,
                                },
                                enumerable: false,
                                configurable: false,
                            },
                        );
                    } else if matches!(fn_type, fn_type::FUNCTION_DECLARATION | fn_type::FUNCTION_EXPRESSION | fn_type::CONSTRUCTOR | fn_type::DERIVED_CONSTRUCTOR) {
                        let fn_proto = self
                            .heap
                            .alloc(HeapObj::Object(JsObject::new(Some(self.realm.object_proto))));
                        self.heap.define_own_str_prop(
                            fn_proto,
                            self.wk.constructor,
                            PropDesc::method(JsValue::from_obj(fn_ref), false),
                        );
                        self.heap.define_own_str_prop(
                            fn_ref,
                            self.wk.prototype,
                            PropDesc {
                                kind: PropKind::Data {
                                    value: JsValue::from_obj(fn_proto),
                                    writable: true,
                                },
                                enumerable: false,
                                configurable: false,
                            },
                        );
                    }
                    self.stack[sp] = JsValue::from_obj(fn_ref);
                    sp += 1;
                }
                op::CALL | op::CALL_AS_EVAL => {
                    sp -= 1;
                    let count = self.stack[sp].to_i32_fast() as usize;
                    let arg_start = sp - count;
                    let key = self.stack[arg_start - 1];
                    let target = self.stack[arg_start - 2];
                    let ret_dst = arg_start - 2;
                    let callee = match self.get_property_or_env(target, key) {
                        Ok(PropGet::Value(v)) => v,
                        Ok(PropGet::Getter(_, _)) | Ok(PropGet::ProxyTrap { .. }) | Ok(PropGet::WithUnscopables { .. }) => JsValue::UNDEFINED,
                        Err(err) => handle_throw!(err),
                    };
                    let this_for_call = self.call_receiver(target);
                    sync_to_self!();
                    if let Some(outcome) = self.try_tail_call(callee, this_for_call, arg_start, count) {
                        match outcome {
                            CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                            CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CallOutcome::CompileRequest => return StepResult::CompileRequest,
                            CallOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                        continue;
                    }
                    match self.invoke_callable(callee, this_for_call, arg_start, count, ret_dst, INVOKE_APPLY, op == op::CALL_AS_EVAL) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => retry_or_throw!(err, callee, count),
                    }
                }
                op::CALL_RESOLVED | op::CALL_AS_EVAL_RESOLVED => {
                    let count = self.stack[sp - 1].to_i32_fast() as usize;
                    let arg_start = sp - 1 - count;
                    let callee = self.stack[arg_start - 1];
                    if count > 0 && self.stack[arg_start].is_obj() {
                        if let Some(cr) = callee.as_obj() {
                            if let HeapObj::NativeFn(nf) = self.heap.get(cr) {
                                let hint = match nf.id {
                                    B_NUMBER_CTOR | B_BIGINT_CTOR => Some("number"),
                                    _ => None,
                                };
                                if let Some(h) = hint {
                                    sync_to_self!();
                                    match self.coerce_object_at(arg_start, h, op_pc) {
                                        CoerceOutcome::Ready => {}
                                        CoerceOutcome::Called => { sync_from_self!(); continue; }
                                        CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                                    }
                                }
                            }
                        }
                    }
                    sp -= 1;
                    let target = self.stack[arg_start - 3];
                    let ret_dst = arg_start - 3;
                    let this_for_call = self.call_receiver(target);
                    sync_to_self!();
                    if let Some(outcome) = self.try_tail_call(callee, this_for_call, arg_start, count) {
                        match outcome {
                            CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                            CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CallOutcome::CompileRequest => return StepResult::CompileRequest,
                            CallOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                        continue;
                    }
                    match self.invoke_callable(callee, this_for_call, arg_start, count, ret_dst, INVOKE_APPLY, op == op::CALL_AS_EVAL_RESOLVED) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => retry_or_throw!(err, callee, count),
                    }
                }
                op::NEW => {
                    let count = self.stack[sp - 1].to_i32_fast() as usize;
                    let arg_start = sp - 1 - count;
                    let callee = self.stack[arg_start - 1];
                    if count > 0 && self.stack[arg_start].is_obj() {
                        if let Some(cr) = callee.as_obj() {
                            if let HeapObj::NativeFn(nf) = self.heap.get(cr) {
                                let hint = match nf.id {
                                    B_NUMBER_CTOR => Some("number"),
                                    _ => None,
                                };
                                if let Some(h) = hint {
                                    sync_to_self!();
                                    match self.coerce_object_at(arg_start, h, op_pc) {
                                        CoerceOutcome::Ready => {}
                                        CoerceOutcome::Called => { sync_from_self!(); continue; }
                                        CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                                    }
                                }
                            }
                        }
                    }
                    sp -= 1;
                    let ret_dst = arg_start - 1;
                    sync_to_self!();
                    match self.invoke_callable(callee, JsValue::UNDEFINED, arg_start, count, ret_dst, INVOKE_CONSTRUCT, false) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => retry_or_throw!(err, callee, count),
                    }
                }
                op::CALL_VALUE => {
                    let count = self.stack[sp - 1].to_i32_fast() as usize;
                    let arg_start = sp - 1 - count;
                    let callee = self.stack[arg_start - 1];
                    if count > 0 && self.stack[arg_start].is_obj() {
                        if let Some(cr) = callee.as_obj() {
                            if let HeapObj::NativeFn(nf) = self.heap.get(cr) {
                                let hint = match nf.id {
                                    B_NUMBER_CTOR | B_BIGINT_CTOR => Some("number"),
                                    _ => None,
                                };
                                if let Some(h) = hint {
                                    sync_to_self!();
                                    match self.coerce_object_at(arg_start, h, op_pc) {
                                        CoerceOutcome::Ready => {}
                                        CoerceOutcome::Called => { sync_from_self!(); continue; }
                                        CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                                    }
                                }
                            }
                        }
                    }
                    sp -= 1;
                    let ret_dst = arg_start - 1;
                    sync_to_self!();
                    match self.invoke_callable(callee, JsValue::UNDEFINED, arg_start, count, ret_dst, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => retry_or_throw!(err, callee, count),
                    }
                }
                op::EXPAND_ARGUMENT_ARRAY => {
                    sp -= 1;
                    let arr_val = self.stack[sp];
                    if let Some(ar) = arr_val.as_obj() {
                        if let HeapObj::Array(arr) = self.heap.get(ar) {
                            let elems = arr.to_vec();
                            let len = elems.len();
                            self.ensure_stack(sp + len + 1);
                            for e in elems {
                                self.stack[sp] = if e.is_empty() { JsValue::UNDEFINED } else { e };
                                sp += 1;
                            }
                            self.stack[sp] = JsValue::from_i32(len as i32);
                            sp += 1;
                            continue;
                        }
                    }
                    let err = make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "ExpandArgumentArray expects an array",
                    );
                    handle_throw!(err);
                }
                op::SUPER_CALL => {
                    sp -= 1;
                    let mut count = self.stack[sp].to_i32_fast() as usize;
                    let mut arg_start = sp - count;
                    let mut super_fn = self.stack[arg_start - 1];
                    let ret_dst = arg_start - 2;
                    if !self.is_constructor_val(super_fn) {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Super constructor is not a constructor",
                        );
                        handle_throw!(err);
                    }
                    let cur_nt = self.heap
                        .env_resolve_opt(scope, self.wk.special_new_target)
                        .map(|(er, slot)| self.heap.get_env(er).get_slot(slot))
                        .unwrap_or(JsValue::UNDEFINED);
                    let mut inits = Vec::new();
                    let ctor = match self.effective_constructor(super_fn.as_obj().unwrap(), &mut inits) {
                        Ok(ctor) => ctor,
                        Err(err) => handle_throw!(err),
                    };
                    inits.extend(self.heap
                        .env_resolve_opt(scope, self.wk.special_derived_ctor)
                        .and_then(|(er, slot)| self.heap.get_env(er).get_slot(slot).as_obj()));
                    let inits = self.with_field_inits(inits);
                    self.sp = sp;
                    let is_hooked = ctor.is_some_and(|c| self.needs_super_hook(c));
                    if let Some(ctor) = ctor {
                        super_fn = JsValue::from_obj(ctor);
                        if is_hooked {
                            (super_fn, arg_start) = self.stage_super_hook(ctor, arg_start, count, cur_nt);
                            count = 3;
                        } else if cur_nt.is_obj() {
                            self.pending_new_target = Some(cur_nt);
                        }
                    }
                    sp = self.sp;
                    sync_to_self!();
                    let before_frames = self.frames.len();
                    let outcome = if ctor.is_some() {
                        let how = if is_hooked { INVOKE_APPLY } else { INVOKE_CONSTRUCT };
                        self.invoke_callable(super_fn, JsValue::UNDEFINED, arg_start, count, ret_dst, how, false)
                    } else {
                        let new_target = cur_nt.as_obj().unwrap_or(super_fn.as_obj().unwrap());
                        self.stack[ret_dst] = JsValue::from_obj(self.alloc_class_instance(new_target));
                        self.sp = ret_dst + 1;
                        CallOutcome::Returned
                    };
                    match outcome {
                        CallOutcome::Returned => {
                            let inst = self.stack[ret_dst].as_obj().expect("a constructor gives an object");
                            // Native constructors do not always look at `new.target`
                            if let (false, Some(_), Some(nt)) = (is_hooked, ctor, cur_nt.as_obj()) {
                                let proto = self.lookup_proto_prop(Some(nt), PropKey::Str(self.wk.prototype)).and_then(|d| match d.kind {
                                    PropKind::Data { value, .. } => value.as_obj(),
                                    _ => None,
                                });
                                if proto.is_some() {
                                    self.heap.set_proto(inst, proto);
                                }
                            }
                            if let Some((er, slot)) = self.heap.env_resolve_opt(scope, self.wk.special_this) {
                                if !self.heap.get_env(er).get_slot(slot).is_empty() {
                                    let err = make_error_obj(
                                        &mut self.heap,
                                        &mut self.strings,
                                        &self.wk,
                                        self.realm.reference_error_proto,
                                        "ReferenceError",
                                        "Super constructor may only be called once",
                                    );
                                    handle_throw!(err);
                                }
                                self.heap.get_env_mut(er).set_slot(slot, JsValue::from_obj(inst));
                            }
                            self.this_val = JsValue::from_obj(inst);
                            if let Some(inits) = inits {
                                match self.init_class_fields(inst, inits, ret_dst) {
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    _ => {}
                                }
                            }
                            sync_from_self!();
                        }
                        CallOutcome::EnteredFrame => {
                            if let Some(f) = self.frames.get_mut(before_frames).filter(|f| f.kind == FrameType::Normal) {
                                f.kind = FrameType::DerivedClassInit { proto: None, ctor: inits, bind_this: true };
                            }
                            sync_from_self!();
                        }
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                _ => unreachable!(),
            }
        }
    }
}
