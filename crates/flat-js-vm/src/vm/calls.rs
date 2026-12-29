//! Calling and entering functions

use super::*;

#[test]
fn proxy_construct_checks_distinguish_a_saved_prototype_from_an_old_receiver() {
    let mut vm = Vm::new();
    vm.create_realm();
    let local = vm.realm.type_error_proto;
    let foreign = vm.realms[1].type_error_proto;
    assert_ne!(local, foreign);
    for (restore_sp, expected) in [(0, local), (1, foreign)] {
        vm.reset_execution();
        // Both images have the same value in slot zero. Only the frame
        // that reserved it saved a prototype there for the result check.
        vm.stack[0] = JsValue::from_obj(foreign);
        vm.enter_plain_frame((0, 0, vm.root_env), JsValue::UNDEFINED, JsValue::UNDEFINED, 1, 0, 0, INVOKE_APPLY);
        let frame = vm.frames.last_mut().unwrap();
        frame.kind = FrameType::ProxyConstructCheck;
        frame.restore_sp = restore_sp;
        assert!(vm.execute_return(JsValue::NULL).is_some());
        assert_eq!(vm.heap.proto_of(vm.last_error.as_obj().unwrap()), Some(expected));
    }
}

impl Vm {
    pub(super) fn call_depth_error(&mut self) -> JsValue {
        make_error_obj(
            &mut self.heap,
            &mut self.strings,
            &self.wk,
            self.realm.range_error_proto,
            "RangeError",
            "Maximum call stack size exceeded",
        )
    }

    pub(super) fn save_caller(&self) -> Caller {
        Caller {
            prog_id: self.prog_id,
            scope: self.scope,
            arg_base: self.arg_base,
            arg_count: self.arg_count,
            is_top_level: self.is_top_level,
            is_eval: self.is_eval,
            this_val: self.this_val,
            callee: self.callee,
            invoke_type: self.invoke_type,
            strict: self.strict,
            try_base: self.try_base,
            realm_id: self.cur_realm_id,
        }
    }

    /// Native forwarding can cross several realms before calling JavaScript.
    /// The result must return to the original caller even after suspension.
    pub(super) fn finish_native_dispatch(&mut self, outcome: &CallOutcome, frames: usize, gen_callers: usize, realm_id: u16) {
        match outcome {
            CallOutcome::EnteredFrame => {}
            CallOutcome::CompileRequest => {
                if let Some(pending) = &mut self.pending_compile {
                    pending.caller_realm_id = realm_id;
                }
                return;
            }
            CallOutcome::Returned | CallOutcome::Throw(_) | CallOutcome::HostCall(_) => {
                self.switch_realm(realm_id);
                return;
            }
        }
        let generator = self.gen_callers.get_mut(gen_callers).filter(|gc| gc.gen_frame_base == frames);
        let (frame_realm, continuation) = if let Some(gc) = generator {
            (&mut gc.caller.realm_id, gc.cont_idx)
        } else if let Some(frame) = self.frames.get_mut(frames) {
            let index = match frame.kind {
                FrameType::NativeContinuation(index) => Some(index),
                _ => None,
            };
            (&mut frame.realm_id, index)
        } else {
            return;
        };
        if let Some(continuation) = continuation.and_then(|i| self.continuations.get_mut(i)) {
            continuation.caller_mut().realm_id = realm_id;
            // A proxy still has to create the trap arguments or throw in
            // the dispatching realm. Keep it on the getter's return frame.
            if matches!(continuation, NativeContinuation::ProxyCallTrap(_)) {
                return;
            }
        }
        *frame_realm = realm_id;
    }

    fn realm_by_id(&self, realm_id: u16) -> &Realm {
        if realm_id == self.cur_realm_id { &self.realm } else { self.realms.get(realm_id as usize).unwrap_or(&self.realm) }
    }

    pub(super) fn restore_caller(&mut self, caller: Caller) {
        self.prog_id = caller.prog_id;
        self.scope = caller.scope;
        self.arg_base = caller.arg_base;
        self.arg_count = caller.arg_count;
        self.is_top_level = caller.is_top_level;
        self.is_eval = caller.is_eval;
        self.this_val = caller.this_val;
        self.callee = caller.callee;
        self.invoke_type = caller.invoke_type;
        self.strict = caller.strict;
        self.try_base = caller.try_base;
        self.switch_realm(caller.realm_id);
    }

    /// Unified call invocation (JS function, native leaf builtin, callback builtin, or host trampoline).
    /// Returns `CallOutcome`.
    pub(crate) fn invoke_callable(
        &mut self,
        callee_val: JsValue,
        this_val: JsValue,
        arg_start: usize,
        arg_count: usize,
        ret_dst: usize,
        invoke_type: u8,
        direct_eval: bool,
    ) -> CallOutcome {
        if invoke_type == INVOKE_APPLY && self.try_enter_plain_function(callee_val, this_val, arg_start, arg_count, ret_dst) {
            return CallOutcome::EnteredFrame;
        }
        if self.native_depth >= MAX_NATIVE_DEPTH {
            return CallOutcome::Throw(self.call_depth_error());
        }
        self.native_depth += 1;
        let outcome = self.dispatch_call(callee_val, this_val, arg_start, arg_count, ret_dst, invoke_type, direct_eval);
        self.native_depth -= 1;
        outcome
    }

    /// Call a function so that, if anything is entered, it is one ordinary frame whose `kind` can say what to do with
    /// the result. Some callees enter something else first, or return a promise early: a built-in function calls those.
    pub(super) fn invoke_framed(&mut self, callee: JsValue, this_val: JsValue, arg_start: usize, arg_count: usize, ret_dst: usize) -> CallOutcome {
        use crate::builtins::*;
        let is_simple = match callee.as_obj().map(|r| self.heap.get(r)) {
            Some(HeapObj::Fn(f)) => match f.fn_type {
                fn_type::GENERATOR_DECLARATION | fn_type::GENERATOR_EXPRESSION | fn_type::GENERATOR_METHOD
                | fn_type::ASYNC_GENERATOR_DECLARATION | fn_type::ASYNC_GENERATOR_EXPRESSION | fn_type::ASYNC_GENERATOR_METHOD => f.body_offset <= f.entry,
                fn_type::ASYNC_FUNCTION_DECLARATION | fn_type::ASYNC_FUNCTION_EXPRESSION | fn_type::ASYNC_ARROW_FUNCTION | fn_type::ASYNC_METHOD => false,
                _ => true,
            },
            // A host or compiler request has no return frame of its own.
            // Use the same JS trampoline as for forwarding built-ins so the
            // operation that needs the result can attach its continuation.
            Some(HeapObj::NativeFn(f)) => !matches!(f.id, B_ARRAY_MAP | B_ARRAY_FILTER | B_ARRAY_REDUCE | B_ARRAY_FOR_EACH
                | B_ARRAY_SOME | B_ARRAY_EVERY | B_ARRAY_FIND | B_ARRAY_FIND_INDEX | B_FN_CALL | B_FN_APPLY | B_REFLECT_APPLY
                | B_REFLECT_CONSTRUCT | B_VM_CALL | B_DATE_NOW | B_VM_ATOMICS_WAIT | B_GLOBAL_EVAL | B_FUNCTION_CTOR
                | B_GENERATOR_FUNCTION_CTOR | B_ASYNC_FUNCTION_CTOR | B_ASYNC_GENERATOR_FUNCTION_CTOR),
            Some(HeapObj::BoundFn(_) | HeapObj::Proxy(_)) => false,
            _ => true,
        };
        let hook = if is_simple { None } else { self.root_hook("[call]") };
        let Some(hook) = hook else {
            return self.invoke_callable(callee, this_val, arg_start, arg_count, ret_dst, INVOKE_APPLY, false);
        };
        let args = JsArray::from_vec(self.stack[arg_start..arg_start + arg_count].to_vec(), Some(self.realm.array_proto));
        let args = JsValue::from_obj(self.heap.alloc(HeapObj::Array(args)));
        self.ensure_stack(arg_start + 4);
        self.stack[arg_start] = callee;
        self.stack[arg_start + 1] = this_val;
        self.stack[arg_start + 2] = args;
        self.sp = arg_start + 3;
        self.invoke_callable(JsValue::from_obj(hook), JsValue::UNDEFINED, arg_start, 3, ret_dst, INVOKE_APPLY, false)
    }

    pub(super) fn dispatch_call(
        &mut self,
        callee_val: JsValue,
        this_val: JsValue,
        arg_start: usize,
        arg_count: usize,
        ret_dst: usize,
        invoke_type: u8,
        direct_eval: bool,
    ) -> CallOutcome {
        // Host capability trampoline!
        if callee_val.is_host() {
            let host_id = callee_val.as_host_unchecked();
            let args = self.stack[arg_start..arg_start + arg_count].to_vec();
            self.pending_host_call = Some(PendingHostCall {
                host_id,
                this_val,
                args,
                ret_dst,
            });
            return CallOutcome::HostCall(host_id);
        }

        let eff_new_target = if invoke_type == INVOKE_CONSTRUCT {
            self.pending_new_target.take().unwrap_or(callee_val)
        } else {
            self.pending_new_target.take().unwrap_or(JsValue::UNDEFINED)
        };
        let Some(cr) = callee_val.as_obj() else {
            let val_s = self.format_value(callee_val);
            let msg = format!("Value is not a function (got {val_s})");
            let err = make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                &msg,
            );
            return CallOutcome::Throw(err);
        };

        enum Dispatch {
            Js { prog_id: usize, entry: usize, body_offset: usize, capture: GcRef, fn_type: u8, realm_id: u16 },
            Native { id: u16, realm_id: u16, fb_mode: u32 },
            Bound { target: GcRef, bound_this: JsValue, bound_args: Vec<JsValue> },
            PromiseResolver,
            Proxy { target: GcRef, handler: Option<GcRef> },
            ProxyRevoker(GcRef),
            AutoAccessor { storage: GcRef, is_setter: bool },
            NotCallable,
        }
        let disp = match self.heap.get(cr) {
            HeapObj::Fn(f) => Dispatch::Js {
                prog_id: f.prog_id,
                entry: f.entry,
                body_offset: f.body_offset,
                capture: f.capture,
                fn_type: f.fn_type,
                realm_id: f.realm_id,
            },
            HeapObj::NativeFn(nf) => Dispatch::Native { id: nf.id, realm_id: nf.realm_id, fb_mode: nf.fb_mode },
            HeapObj::BoundFn(bf) => Dispatch::Bound {
                target: bf.target,
                bound_this: bf.bound_this,
                bound_args: bf.bound_args.clone(),
            },
            HeapObj::PromiseResolver(_) => Dispatch::PromiseResolver,
            HeapObj::Proxy(px) => Dispatch::Proxy {
                target: px.target,
                handler: px.handler,
            },
            HeapObj::ProxyRevoker(pr) => Dispatch::ProxyRevoker(*pr),
            HeapObj::AutoAccessorFn(af) => Dispatch::AutoAccessor {
                storage: af.storage,
                is_setter: af.is_setter,
            },
            _ => Dispatch::NotCallable,
        };

        match disp {
            Dispatch::AutoAccessor { storage, is_setter } => {
                let Some(tr) = this_val.as_obj() else {
                    return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Invalid accessor receiver"));
                };
                if is_setter {
                    let v = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                    if let HeapObj::PrivateBrand(pb) = self.heap.get_mut(storage) {
                        if pb.entries.get(tr.0).is_some() {
                            pb.entries.set(tr.0, v);
                            self.sp = ret_dst;
                            self.ensure_stack(self.sp + 1);
                            self.stack[self.sp] = JsValue::UNDEFINED;
                            self.sp += 1;
                            return CallOutcome::Returned;
                        }
                    }
                    return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Invalid accessor receiver"));
                } else {
                    if let HeapObj::PrivateBrand(pb) = self.heap.get(storage) {
                        if let Some(v) = pb.entries.get(tr.0) {
                            self.sp = ret_dst;
                            self.ensure_stack(self.sp + 1);
                            self.stack[self.sp] = v;
                            self.sp += 1;
                            return CallOutcome::Returned;
                        }
                    }
                    return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Invalid accessor receiver"));
                }
            }
            Dispatch::ProxyRevoker(proxy_ref) => {
                if let HeapObj::Proxy(px) = self.heap.get_mut(proxy_ref) {
                    px.handler = None;
                }
                self.sp = ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = JsValue::UNDEFINED;
                self.sp += 1;
                CallOutcome::Returned
            }
            Dispatch::Proxy { target: p_target, handler } => {
                if invoke_type == INVOKE_CONSTRUCT && !self.is_constructor_ref(p_target) {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Proxy target is not a constructor",
                    ));
                }
                if invoke_type == INVOKE_APPLY && !self.is_callable_ref(p_target) {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Proxy target is not a function",
                    ));
                }
                let Some(h) = handler else {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Cannot perform 'apply' on a proxy that has been revoked",
                    ));
                };
                let trap_name = if invoke_type == INVOKE_CONSTRUCT { "construct" } else { "apply" };
                let k_trap = self.strings.intern_str(trap_name);
                let args_vec = self.stack[arg_start..arg_start + arg_count].to_vec();
                match self.get_property_or_env(JsValue::from_obj(h), JsValue::from_str(k_trap)) {
                    Ok(PropGet::Value(tv)) => {
                        self.finish_proxy_call_trap(p_target, h, invoke_type, this_val, args_vec, eff_new_target, ret_dst, tv)
                    }
                    Ok(PropGet::Getter(getter, recv)) => {
                        let pc_cont = ProxyCallTrapCont {
                            p_target,
                            handler: h,
                            invoke_type,
                            this_val,
                            args: args_vec,
                            new_target: eff_new_target,
                            ret_dst,
                            caller_pc: self.pc,
                            caller: self.save_caller(),
                        };
                        let slot = self.sp;
                        self.ensure_stack(slot + 2);
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_framed(JsValue::from_obj(getter), recv, slot, 0, slot) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::ProxyCallTrap(pc_cont));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                                CallOutcome::EnteredFrame
                            }
                            CallOutcome::Returned => {
                                let tv = self.stack[slot];
                                self.finish_proxy_call_trap(pc_cont.p_target, pc_cont.handler, pc_cont.invoke_type, pc_cont.this_val, pc_cont.args, pc_cont.new_target, pc_cont.ret_dst, tv)
                            }
                            other => other,
                        }
                    }
                    Ok(PropGet::ProxyTrap { trap, target, handler: h2, key, receiver, .. }) => {
                        let pc_cont = ProxyCallTrapCont {
                            p_target,
                            handler: h,
                            invoke_type,
                            this_val,
                            args: args_vec,
                            new_target: eff_new_target,
                            ret_dst,
                            caller_pc: self.pc,
                            caller: self.save_caller(),
                        };
                        let slot = self.sp;
                        self.ensure_stack(slot + 4);
                        self.stack[slot] = JsValue::from_obj(target);
                        self.stack[slot + 1] = key;
                        self.stack[slot + 2] = receiver;
                        self.sp = slot + 3;
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_framed(JsValue::from_obj(trap), JsValue::from_obj(h2), slot, 3, slot) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::ProxyCallTrap(pc_cont));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                                CallOutcome::EnteredFrame
                            }
                            CallOutcome::Returned => {
                                let tv = self.stack[slot];
                                self.finish_proxy_call_trap(pc_cont.p_target, pc_cont.handler, pc_cont.invoke_type, pc_cont.this_val, pc_cont.args, pc_cont.new_target, pc_cont.ret_dst, tv)
                            }
                            other => other,
                        }
                    }
                    Err(err) => CallOutcome::Throw(err),
                    _ => self.finish_proxy_call_trap(p_target, h, invoke_type, this_val, args_vec, eff_new_target, ret_dst, JsValue::UNDEFINED),
                }
            }
            Dispatch::PromiseResolver => {
                if invoke_type == INVOKE_CONSTRUCT {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap, &mut self.strings, &self.wk,
                        self.realm.type_error_proto, "TypeError",
                        "Promise resolver is not a constructor",
                    ));
                }
                let arg_v = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                self.ensure_stack(ret_dst + 1);
                self.stack[ret_dst] = JsValue::UNDEFINED;
                self.sp = ret_dst + 1;
                let frames = self.frames.len();
                self.call_resolver(cr, arg_v);
                // Reading a `then` getter runs before the caller goes on
                if self.frames.len() > frames { CallOutcome::EnteredFrame } else { CallOutcome::Returned }
            }
            Dispatch::Bound { target, bound_this, bound_args } => {
                if invoke_type == INVOKE_CONSTRUCT {
                    if !self.is_constructor_ref(target) {
                        return CallOutcome::Throw(make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Value is not a constructor",
                        ));
                    }
                    if eff_new_target == JsValue::from_obj(cr) {
                        self.pending_new_target = Some(JsValue::from_obj(target));
                    } else {
                        self.pending_new_target = Some(eff_new_target);
                    }
                }
                let mut combined = bound_args;
                combined.extend_from_slice(&self.stack[arg_start..arg_start + arg_count]);
                let new_start = ret_dst;
                self.ensure_stack(new_start + combined.len() + 1);
                for (i, &v) in combined.iter().enumerate() {
                    self.stack[new_start + i] = v;
                }
                self.sp = new_start + combined.len();
                self.invoke_callable(
                    JsValue::from_obj(target),
                    if invoke_type == INVOKE_CONSTRUCT { this_val } else { bound_this },
                    new_start,
                    combined.len(),
                    ret_dst,
                    invoke_type,
                    false,
                )
            }
            Dispatch::Js { prog_id, entry, body_offset, capture, fn_type, realm_id } => {
                if invoke_type == INVOKE_CONSTRUCT && !matches!(fn_type, fn_type::FUNCTION_DECLARATION | fn_type::FUNCTION_EXPRESSION | fn_type::CONSTRUCTOR | fn_type::DERIVED_CONSTRUCTOR) {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Value is not a constructor",
                    ));
                }
                if invoke_type != INVOKE_CONSTRUCT && eff_new_target.is_undefined() && matches!(fn_type, 9 | fn_type::DERIVED_CONSTRUCTOR) {
                    let type_error_proto = self.realm_by_id(realm_id).type_error_proto;
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        type_error_proto,
                        "TypeError",
                        "Class constructor cannot be invoked without 'new'",
                    ));
                }
                // Generator (sync or async) function call evaluates its parameter prologue
                // synchronously (`entry..body_offset`) and suspends at `body_offset` returning the Generator!
                if matches!(
                    fn_type,
                    fn_type::GENERATOR_DECLARATION
                        | fn_type::GENERATOR_EXPRESSION
                        | fn_type::GENERATOR_METHOD
                        | fn_type::ASYNC_GENERATOR_DECLARATION
                        | fn_type::ASYNC_GENERATOR_EXPRESSION
                        | fn_type::ASYNC_GENERATOR_METHOD
                ) {
                    let is_async_gen = matches!(
                        fn_type,
                        fn_type::ASYNC_GENERATOR_DECLARATION | fn_type::ASYNC_GENERATOR_EXPRESSION | fn_type::ASYNC_GENERATOR_METHOD
                    );
                    let fn_realm = self.realm_by_id(realm_id);
                    let default_gen_proto = if is_async_gen {
                        fn_realm.async_generator_proto
                    } else {
                        fn_realm.generator_proto
                    };
                    let gen_proto = self
                        .lookup_proto_prop(Some(cr), PropKey::Str(self.wk.prototype))
                        .and_then(|d| match d.kind {
                            PropKind::Data { value, .. } => value.as_obj(),
                            _ => None,
                        })
                        .unwrap_or(default_gen_proto);
                    let saved_args = self.stack[arg_start..arg_start + arg_count].to_vec();
                    let gen_ref = self.heap.alloc(HeapObj::Generator(Box::new(JsGenerator {
                        state: GEN_SUSPENDED_START,
                        prog_id,
                        pc: entry,
                        scope: capture,
                        this_val,
                        callee: callee_val,
                        strict: self.strict,
                        saved_args,
                        saved_stack: Vec::new(),
                        saved_try_frames: Vec::new(),
                        pending_resume_kind: GEN_RESUME_NEXT,
                        pending_resume_val: JsValue::UNDEFINED,
                        async_promise: None,
                        async_queue: Vec::new(),
                        delegate: None,
                        delegate_next: None,
                        is_async_gen,
                        awaiting: AWAIT_NONE,
                        proto: Some(gen_proto),
                    })));
                    if body_offset > entry {
                        // Run prologue synchronously until `pc == body_offset` at generator base frame depth.
                        let gen_sp_base = self.sp;
                        self.gen_callers.push(GenCallerFrame {
                            gen_ref,
                            gen_sp_base,
                            gen_frame_base: self.frames.len(),
                            gen_try_base: self.try_frames.len(),
                            ret_dst,
                            caller_pc: self.pc,
                            caller: self.save_caller(),
                            stop_at_pc: body_offset,
                            cont_idx: None,
                        });
                        self.switch_realm(realm_id);
                        if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
                            g.state = GEN_EXECUTING;
                        }
                        self.prog_id = prog_id;
                        self.pc = entry;
                        self.scope = capture;
                        self.this_val = this_val;
                        self.callee = callee_val;
                        self.invoke_type = INVOKE_APPLY;
                        self.is_top_level = false;
                        self.is_eval = false;
                        self.try_base = self.try_frames.len();
                        self.ensure_stack(gen_sp_base + arg_count + 4);
                        for i in 0..arg_count {
                            self.stack[gen_sp_base + i] = self.stack[arg_start + i];
                        }
                        self.arg_base = gen_sp_base;
                        self.arg_count = arg_count;
                        self.sp = gen_sp_base + arg_count;
                        return CallOutcome::EnteredFrame;
                    }
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::from_obj(gen_ref);
                    self.sp += 1;
                    return CallOutcome::Returned;
                }
                // Async function: create promise + internal generator frame and execute immediately until first `await`!
                if matches!(fn_type, fn_type::ASYNC_FUNCTION_DECLARATION | fn_type::ASYNC_FUNCTION_EXPRESSION | fn_type::ASYNC_ARROW_FUNCTION | fn_type::ASYNC_METHOD) {
                    let caller_realm = self.switch_realm(realm_id);
                    let result_promise = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                    self.switch_realm(caller_realm);
                    let saved_args = self.stack[arg_start..arg_start + arg_count].to_vec();
                    let gen_ref = self.heap.alloc(HeapObj::Generator(Box::new(JsGenerator {
                        state: GEN_SUSPENDED_START,
                        prog_id,
                        pc: entry,
                        scope: capture,
                        this_val,
                        callee: callee_val,
                        strict: self.strict,
                        saved_args,
                        saved_stack: Vec::new(),
                        saved_try_frames: Vec::new(),
                        pending_resume_kind: GEN_RESUME_NEXT,
                        pending_resume_val: JsValue::UNDEFINED,
                        async_promise: Some(result_promise),
                        async_queue: Vec::new(),
                        delegate: None,
                        delegate_next: None,
                        is_async_gen: false,
                        awaiting: AWAIT_NONE,
                        proto: Some(self.realm.generator_proto),
                    })));
                    return self.resume_generator(JsValue::from_obj(gen_ref), GEN_RESUME_NEXT, JsValue::UNDEFINED, ret_dst, false);
                }
                let effective_this = if invoke_type == INVOKE_CONSTRUCT {
                    let nt_ref = eff_new_target.as_obj().unwrap_or(cr);
                    let proto_src = self.forwarded_target(nt_ref);
                    let known_proto = self.pending_instance_proto.take();
                    // The constructors of the JS built-ins read it themselves
                    let is_builtin = matches!(self.heap.get(cr), HeapObj::Fn(f) if f.is_builtin);
                    if known_proto.is_none() && !is_builtin && fn_type != fn_type::DERIVED_CONSTRUCTOR && self.has_exotic_prototype(proto_src) {
                        if let Some(hook) = self.root_hook("[constructScript]") {
                            let mut args = JsArray::new(Some(self.realm.array_proto));
                            args.elements.extend_from_slice(&self.stack[arg_start..arg_start + arg_count]);
                            let args = self.heap.alloc(HeapObj::Array(args));
                            self.ensure_stack(ret_dst + 4);
                            self.stack[ret_dst] = callee_val;
                            self.stack[ret_dst + 1] = JsValue::from_obj(args);
                            self.stack[ret_dst + 2] = eff_new_target;
                            self.sp = ret_dst + 3;
                            return self.invoke_callable(JsValue::from_obj(hook), JsValue::UNDEFINED, ret_dst, 3, ret_dst, INVOKE_APPLY, false);
                        }
                    }
                    let proto = known_proto.or_else(|| self.own_or_inherited_prototype(proto_src));
                    if proto.is_none() && !is_builtin && fn_type != fn_type::DERIVED_CONSTRUCTOR && self.is_revoked_function(nt_ref) {
                        return CallOutcome::Throw(self.revoked_new_target_error());
                    }
                    let proto = proto.unwrap_or_else(|| self.realm_by_id(self.function_realm_id(nt_ref)).object_proto);
                    JsValue::from_obj(self.heap.alloc(HeapObj::Object(JsObject::new(Some(proto)))))
                } else {
                    this_val
                };

                let prev_realm = self.cur_realm_id;
                self.frames.push(CallFrame {
                    kind: FrameType::Normal,
                    prog_id: self.prog_id,
                    pc: self.pc,
                    scope: self.scope,
                    arg_base: self.arg_base,
                    arg_count: self.arg_count,
                    ret_dst,
                    restore_sp: 0,
                    is_top_level: self.is_top_level,
                    is_eval: self.is_eval,
                    saved_eval_result: self.eval_result,
                    this_val: self.this_val,
                    callee: self.callee,
                    invoke_type: self.invoke_type,
                    strict: self.strict,
                    try_base: self.try_base,
                    realm_id: prev_realm,
                });
                self.switch_realm(realm_id);
                self.prog_id = prog_id;
                self.pc = entry;
                self.scope = capture;
                self.arg_base = arg_start;
                self.arg_count = arg_count;
                self.is_top_level = false;
                self.is_eval = false;
                self.this_val = effective_this;
                self.callee = callee_val;
                self.new_target = eff_new_target;
                self.invoke_type = invoke_type;
                self.try_base = self.try_frames.len();
                if invoke_type == INVOKE_CONSTRUCT && fn_type != fn_type::DERIVED_CONSTRUCTOR {
                    let inst_inits = self.clone_class_instance_inits(cr);
                    if !inst_inits.is_empty() {
                        if let Some(inst_ref) = effective_this.as_obj() {
                            let cif = ClassInitFrame {
                                receiver: inst_ref,
                                items: inst_inits,
                                index: 0,
                                skip_finalize: false,
                                ret_dst: self.sp,
                                restore_sp: self.sp,
                                push_receiver: false,
                                caller_pc: self.pc,
                                caller: self.save_caller(),
                            };
                            let _ = self.drive_class_init_frame(cif);
                        }
                    }
                }
                CallOutcome::EnteredFrame
            }
            Dispatch::Native { id, realm_id, fb_mode } => {
                if fb_mode != 0 && (invoke_type != INVOKE_CONSTRUCT || is_native_constructor(id) && !matches!(id, B_SYMBOL_CTOR | B_BIGINT_CTOR)) {
                    if fb_mode & crate::heap::FB_LAZY_GLOBALS != 0 && arg_count > 0 && self.stack[arg_start] == JsValue::from_obj(self.realm.global_obj) {
                        if let Some(hook) = self.root_hook("[loadGlobals]") {
                            let native = JsValue::from_obj(cr);
                            return self.invoke_callable(JsValue::from_obj(hook), native, arg_start, arg_count, ret_dst, INVOKE_APPLY, false);
                        }
                    }
                    if let Some(fb) = self.native_fallback(cr, id, fb_mode, this_val, arg_start, arg_count, eff_new_target) {
                        if invoke_type == INVOKE_CONSTRUCT {
                            self.pending_new_target = Some(eff_new_target);
                        }
                        return self.invoke_callable(
                            JsValue::from_obj(fb), this_val, arg_start, arg_count, ret_dst, invoke_type, false,
                        );
                    }
                }
                if invoke_type == INVOKE_CONSTRUCT && !is_native_constructor(id) {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Value is not a constructor",
                    ));
                }
                // A wait deadline uses the host's monotonic clock even when Date.now is virtual.
                let wait_clock = id == crate::builtins::B_VM_ATOMICS_WAIT && arg_count == 1;
                if id == crate::builtins::B_DATE_NOW || wait_clock {
                    let args = if wait_clock { vec![JsValue::UNDEFINED] } else { Vec::new() };
                    self.pending_host_call = Some(PendingHostCall { host_id: HOST_ID_TIME, this_val: JsValue::UNDEFINED, args, ret_dst });
                    return CallOutcome::HostCall(HOST_ID_TIME);
                }
                if id == crate::builtins::B_VM_ATOMICS_WAIT && self.heap.can_block && arg_count >= 4 {
                    let args = &self.stack[arg_start..arg_start + arg_count];
                    if let Some(HeapObj::ArrayBuffer(b)) = args[0].as_obj().map(|r| self.heap.get(r)) {
                        let (expected, width) = crate::builtins::wait_expected(&self.heap, args);
                        let at = args[1].to_f64() as usize;
                        let deadline = args[2].to_f64();
                        if deadline == f64::NEG_INFINITY {
                            let result = if b.data.matches(at, width, expected) { "timed-out" } else { "not-equal" };
                            self.stack[ret_dst] = JsValue::from_str(self.strings.intern_str(result));
                            self.sp = ret_dst + 1;
                            return CallOutcome::Returned;
                        }
                        if !crate::agents::wait_async(&b.data, at, self.heap.agent, 0, deadline, expected, width) {
                            self.stack[ret_dst] = JsValue::from_str(self.strings.intern_str("not-equal"));
                            self.sp = ret_dst + 1;
                            return CallOutcome::Returned;
                        }
                    }
                    self.pending_host_call = Some(PendingHostCall { host_id: HOST_ID_WAIT, this_val: JsValue::UNDEFINED, args: Vec::new(), ret_dst });
                    return CallOutcome::HostCall(HOST_ID_WAIT);
                }
                // `Proxy` does not read the prototype, and the other two always throw
                if invoke_type == INVOKE_CONSTRUCT && eff_new_target != callee_val && !matches!(id, B_PROXY_CTOR | B_SYMBOL_CTOR | B_BIGINT_CTOR) {
                    use crate::builtins::*;
                    // These check their arguments before they read the prototype
                    let is_strict_first = matches!(id, B_NUMBER_CTOR | B_STRING_CTOR | B_WEAKREF_CTOR | B_FIN_REG_CTOR | B_FUNCTION_CTOR | B_GENERATOR_FUNCTION_CTOR
                        | B_ASYNC_FUNCTION_CTOR | B_ASYNC_GENERATOR_FUNCTION_CTOR);
                    if let Some(hook) = eff_new_target.as_obj()
                        .filter(|&nt| self.has_exotic_prototype(nt))
                        .and_then(|_| self.root_hook(if is_strict_first { "[constructThenRead]" } else { "[constructExotic]" }))
                    {
                        let mut args = JsArray::new(Some(self.realm.array_proto));
                        args.elements.extend_from_slice(&self.stack[arg_start..arg_start + arg_count]);
                        let args = self.heap.alloc(HeapObj::Array(args));
                        self.ensure_stack(ret_dst + 4);
                        self.stack[ret_dst] = callee_val;
                        self.stack[ret_dst + 1] = JsValue::from_obj(args);
                        self.stack[ret_dst + 2] = eff_new_target;
                        self.sp = ret_dst + 3;
                        return self.invoke_callable(JsValue::from_obj(hook), JsValue::UNDEFINED, ret_dst, 3, ret_dst, INVOKE_APPLY, false);
                    }
                }
                let prev_realm = self.switch_realm(realm_id);
                let (saved_flen, saved_glen) = (self.frames.len(), self.gen_callers.len());
                let new_target = eff_new_target
                    .as_obj()
                    .filter(|&nt| invoke_type == INVOKE_CONSTRUCT && nt != cr && !matches!(id, B_DEFAULT_CLASS_CTOR | B_PROXY_CTOR));
                // `Object` as a superclass ignores its argument
                let arg_count = if id == crate::builtins::B_OBJECT_CTOR && new_target.is_some() { 0 } else { arg_count };
                let mut outcome = self.invoke_native_dispatch(
                    id, cr, this_val, arg_start, arg_count, ret_dst, invoke_type, direct_eval, prev_realm, realm_id, eff_new_target,
                );
                if let (Some(nt), CallOutcome::Returned) = (new_target, &outcome) {
                    if self.own_or_inherited_prototype(nt).is_none() && self.is_revoked_function(nt) {
                        outcome = CallOutcome::Throw(self.revoked_new_target_error());
                    } else if let Some(inst) = self.stack[ret_dst].as_obj() {
                        if let Some(default) = self.heap.proto_of(inst) {
                            let proto = self.proto_from_new_target(nt, default);
                            self.heap.set_proto(inst, Some(proto));
                        }
                    }
                }
                self.finish_native_dispatch(&outcome, saved_flen, saved_glen, prev_realm);
                outcome
            }
            Dispatch::NotCallable => {
                let msg = String::from("Value is not a function (object)");
                let err = make_error_obj(
                    &mut self.heap,
                    &mut self.strings,
                    &self.wk,
                    self.realm.type_error_proto,
                    "TypeError",
                    &msg,
                );
                CallOutcome::Throw(err)
            }
        }
    }

    /// The JS fallback of the native function `cr`, if this call needs it (see `FB_*`).
    pub(super) fn native_fallback(
        &self,
        cr: GcRef,
        id: u16,
        mode: u32,
        this_val: JsValue,
        arg_start: usize,
        arg_count: usize,
        new_target: JsValue,
    ) -> Option<GcRef> {
        use crate::heap::*;
        let args = &self.stack[arg_start..arg_start + arg_count];
        let needs_js = |v: JsValue| v.is_obj() || v.is_sym() || (v.is_bigint() && mode & FB_BIGINT_OK == 0);
        // A list the native code reads without running user code
        let is_array = |v: JsValue| match v.as_obj().map(|r| self.heap.get(r)) {
            Some(HeapObj::Array(a)) => a.sparse.is_none() && !a.elements.iter().any(|v| v.is_empty()),
            Some(HeapObj::Object(o)) if o.cls == CLS_ARGUMENTS => {
                let length = match prop_list_get(&o.props, PropKey::Str(self.wk.length)).map(|d| d.kind) {
                    Some(PropKind::Data { value, .. }) if value.is_int32() => value.as_i32_unchecked().max(0) as usize,
                    _ => return false,
                };
                // CreateListFromArrayLike only reads length and indices below
                // it. In particular, strict arguments have a throwing callee.
                if length > o.props.len() { return false; }
                if !self.debug_enabled && length <= 64 && o.mapped_args.is_none()
                    && (0..length).all(|i| self.argument_at(o, i).is_some())
                {
                    return true;
                }
                let mut present = 0;
                crate::limits::scan(o.props.len());
                let is_data = o.props.iter().all(|(k, d)| {
                    if matches!(k, PropKey::Str(s) if self.strings.get(*s).array_index().is_some_and(|i| i < length)) {
                        present += 1;
                    }
                    matches!(d.kind, PropKind::Data { .. })
                });
                is_data && present == length
            }
            _ => false,
        };
        let hit = (mode & FB_ARG_OBJ != 0 && args.iter().any(|&a| needs_js(a)))
            || (mode & FB_THIS_OBJ != 0 && (needs_js(this_val) || this_val.is_nullish()))
            || (mode & FB_THIS_PRIM != 0 && !this_val.is_obj())
            || (mode & FB_SPECIES != 0 && this_val.as_obj().map_or(false, |r| !self.is_plain_promise(r)))
            || (mode & FB_ARG0_OBJ != 0 && args.first().map_or(false, |v| v.is_obj()))
            || (mode & FB_ARG0_PRIM != 0 && !args.first().map_or(false, |v| v.is_obj()))
            || (mode & FB_BIND != 0 && !self.is_plain_bind_target(this_val))
            || (mode & FB_NOW != 0 && (args.is_empty() || new_target.is_undefined()))
            || (mode & FB_LIST_1 != 0 && args.get(1).map_or(false, |&v| v.is_obj() && !is_array(v)))
            || (mode & FB_LIST_2 != 0 && args.get(2).map_or(false, |&v| v.is_obj() && !is_array(v)))
            || (mode & FB_THIS_NOT_ARRAY != 0 && {
                match this_val.as_obj().map(|r| self.heap.get(r)) {
                    Some(HeapObj::Array(a)) => {
                        !a.extensible
                            || a.sparse.is_some()
                            || a.props.as_ref().map_or(false, |p| !p.is_empty())
                            || (mode & FB_HOLES != 0
                                && if id == crate::builtins::B_ARRAY_POP {
                                    a.elements.last().map_or(false, |v| v.is_empty())
                                } else {
                                    a.elements.iter().any(|v| v.is_empty())
                                })
                            || (mode & FB_ELEM_OBJ != 0 && a.elements.iter().any(|v| v.is_obj() || v.is_sym()))
                            // New elements can run into setters and read-only properties of Array.prototype
                            || (matches!(id, crate::builtins::B_ARRAY_PUSH | crate::builtins::B_ARRAY_UNSHIFT)
                                && self.inherits_indexes(a.proto))
                    }
                    _ => true,
                }
            })
            || (mode & FB_CTOR_ITERABLE != 0
                && args.first().map_or(false, |v| !v.is_nullish())
                && !(new_target == JsValue::from_obj(cr) && self.plain_iterable(id, args[0])));
        let hit = hit || (mode & FB_NOT_PLAIN != 0 && !self.is_plain_call(cr, id, this_val, args));
        if !hit {
            return None;
        }
        match self.heap.get(cr) {
            HeapObj::NativeFn(nf) => nf.fallback,
            _ => None,
        }
    }

    /// Whether a method can only do what it does with untouched built-ins, for the methods with `FB_NOT_PLAIN`.
    fn is_plain_call(&self, method: GcRef, id: u16, this_val: JsValue, args: &[JsValue]) -> bool {
        use crate::builtins::*;
        use crate::heap::*;
        // The checks are about the intrinsics of this realm
        if matches!(self.heap.get(method), HeapObj::NativeFn(f) if f.realm_id != self.cur_realm_id) {
            return false;
        }
        let object = |v: JsValue| v.as_obj().map(|r| self.heap.get(r));
        let is_set = |v: JsValue| match object(v) {
            Some(HeapObj::Set(s)) => s.proto == Some(self.realm.set_proto) && s.props.as_ref().map_or(true, |p| p.is_empty()),
            _ => false,
        };
        match id {
            B_SET_UNION | B_SET_INTERSECTION | B_SET_DIFFERENCE | B_SET_SYM_DIFF | B_SET_IS_SUBSET | B_SET_IS_SUPERSET
            | B_SET_IS_DISJOINT => {
                // These two may stop early and then close the iterator
                let closes = matches!(id, B_SET_IS_SUPERSET | B_SET_IS_DISJOINT);
                let return_ = PropKey::Str(self.wk.return_);
                let iterator = self.realm.set_iterator_proto;
                return matches!(object(this_val), Some(HeapObj::Set(_)))
                    && !(closes && (self.lookup_proto_prop(Some(iterator), return_).is_some() || self.find_proto_proxy(iterator, return_).is_some()))
                    && args.first().is_some_and(|&v| is_set(v))
                    && self.has_native_getter(self.realm.set_proto, PropKey::Str(self.wk.size), B_SET_SIZE_GET)
                    && self.has_native(self.realm.set_proto, PropKey::Str(self.wk.has), B_SET_HAS)
                    && self.has_native(self.realm.set_proto, PropKey::Str(self.wk.keys), B_SET_ITER)
                    && self.has_native(self.realm.set_iterator_proto, PropKey::Str(self.wk.next), B_SET_ITER_NEXT);
            }
            B_ARRAY_FROM => {
                let has_mapper = args.get(1).is_some_and(|v| !v.is_undefined());
                return !has_mapper
                    && matches!(object(this_val), Some(HeapObj::NativeFn(f)) if f.id == B_ARRAY_CTOR && f.realm_id == self.cur_realm_id)
                    && args.first().is_some_and(|&v| match object(v) {
                        Some(HeapObj::Array(a)) => {
                            a.proto == Some(self.realm.array_proto) && is_plain_array(a) && self.has_builtin_array_iteration()
                        }
                        _ => {
                            is_set(v)
                                && self.has_native(self.realm.set_proto, PropKey::Sym(SYM_ITERATOR), B_SET_ITER)
                                && self.has_native(self.realm.set_iterator_proto, PropKey::Str(self.wk.next), B_SET_ITER_NEXT)
                        }
                    });
            }
            _ => {}
        }
        let is_plain = |v: JsValue| match object(v) {
            Some(HeapObj::Array(a)) => {
                a.proto == Some(self.realm.array_proto)
                    && a.extensible
                    && a.sparse.is_none()
                    && a.props.as_ref().map_or(true, |p| p.is_empty())
            }
            _ => false,
        };
        let is_index = |i: usize| args.get(i).map_or(true, |v| v.is_number() || v.is_undefined());
        // Without elements on the prototypes, a missing element reads as undefined and can be made
        if !is_plain(this_val) || self.inherits_indexes(Some(self.realm.array_proto)) {
            return false;
        }
        match id {
            B_ARRAY_AT | B_ARRAY_WITH => is_index(0),
            B_ARRAY_TO_REVERSED => true,
            B_ARRAY_INCLUDES | B_ARRAY_LAST_INDEX_OF => is_index(1),
            B_ARRAY_FILL => is_index(1) && is_index(2),
            B_ARRAY_COPY_WITHIN => is_index(0) && is_index(1) && is_index(2),
            B_ARRAY_TO_SPLICED => is_index(0) && is_index(1),
            B_ARRAY_SLICE | B_ARRAY_SPLICE => is_index(0) && is_index(1) && self.has_builtin_array_species(),
            B_ARRAY_CONCAT => {
                let is_spreadable = PropKey::Sym(SYM_IS_CONCAT_SPREADABLE);
                self.has_builtin_array_species()
                    && args.iter().all(|&v| !v.is_obj() || is_plain(v))
                    && self.lookup_proto_prop(Some(self.realm.array_proto), is_spreadable).is_none()
                    && self.find_proto_proxy(self.realm.array_proto, is_spreadable).is_none()
            }
            B_ARRAY_FLAT => {
                is_index(0) && self.has_builtin_array_species() && {
                    let depth = match args.first() {
                        Some(v) if v.is_number() => v.to_f64(),
                        _ => 1.0,
                    };
                    self.is_plain_to_flatten(this_val, depth, 0)
                }
            }
            _ => false,
        }
    }

    /// Whether the arrays in an array, down to `depth`, have only plain elements
    fn is_plain_to_flatten(&self, array: JsValue, depth: f64, level: usize) -> bool {
        let Some(HeapObj::Array(a)) = array.as_obj().map(|r| self.heap.get(r)) else { return false };
        // Ends the run when it is too much
        if !crate::limits::spend(a.elements.len() as u64 + 1) {
            return true;
        }
        if !(depth >= 1.0) {
            return true;
        }
        level < 500
            && a.elements.iter().all(|&v| match v.as_obj().map(|r| self.heap.get(r)) {
                Some(HeapObj::Array(inner)) => {
                    crate::heap::is_plain_array(inner) && self.is_plain_to_flatten(v, depth - 1.0, level + 1)
                }
                Some(HeapObj::Proxy(_)) => false,
                _ => true,
            })
    }

    /// Whether ArraySpeciesCreate certainly makes an ordinary array for an array without a `constructor` of its own
    fn has_builtin_array_species(&self) -> bool {
        let constructor = PropKey::Str(self.wk.constructor);
        self.has_native(self.realm.array_proto, constructor, crate::builtins::B_ARRAY_CTOR)
            && self
                .heap
                .own_props(self.realm.array_proto)
                .and_then(|p| prop_list_get(p, constructor))
                .and_then(|d| match d.kind {
                    PropKind::Data { value, .. } => value.as_obj(),
                    _ => None,
                })
                .is_some_and(|c| self.has_native_getter(c, PropKey::Sym(crate::heap::SYM_SPECIES), crate::builtins::B_ITER_SELF))
    }

    /// Whether `new Map(v)` / `new Set(v)` can copy the array `v` without anyone noticing.
    pub(super) fn plain_iterable(&self, id: u16, v: JsValue) -> bool {
        use crate::builtins::{B_MAP_CTOR, B_MAP_SET, B_SET_ADD};
        let is_map = id == B_MAP_CTOR;
        let Some(HeapObj::Array(a)) = v.as_obj().map(|r| self.heap.get(r)) else { return false };
        let (proto, adder, want) = if is_map {
            (self.realm.map_proto, self.wk.set, B_MAP_SET)
        } else {
            (self.realm.set_proto, self.wk.add, B_SET_ADD)
        };
        a.proto == Some(self.realm.array_proto)
            && is_plain_array(a)
            && (!is_map
                || a.elements.iter().all(|e| {
                    matches!(e.as_obj().map(|r| self.heap.get(r)), Some(HeapObj::Array(p)) if p.elements.len() >= 2 && is_plain_array(p))
                }))
            && self.has_native(proto, PropKey::Str(adder), want)
            && self.has_builtin_array_iteration()
    }

    /// A function whose name and length are still the ones it was made with
    pub(super) fn is_plain_bind_target(&self, v: JsValue) -> bool {
        let Some(r) = v.as_obj() else { return false };
        let (name, length) = match self.heap.get(r) {
            HeapObj::Fn(f) => (f.name, f.length),
            HeapObj::NativeFn(f) => (f.name, f.length),
            _ => return false,
        };
        let has = |key, expected: JsValue| {
            self.heap.own_props(r).and_then(|p| prop_list_get(p, PropKey::Str(key))).is_some_and(
                |d| matches!(d.kind, PropKind::Data { value, .. } if value == expected),
            )
        };
        has(self.wk.name, JsValue::from_str(name)) && has(self.wk.length, JsValue::from_i32(length as i32))
    }

    /// Fresh unmapped arguments start with their indices in order. Deletion or
    /// redefinition can change both the position and the kind of a property.
    fn argument_at(&self, o: &JsObject, i: usize) -> Option<JsValue> {
        match o.props.at(i)? {
            (PropKey::Str(key), PropDesc { kind: PropKind::Data { value, .. }, .. })
                if self.strings.get(*key).array_index() == Some(i) => Some(*value),
            _ => None,
        }
    }

    /// CreateListFromArrayLike after `FB_LIST_1` or `FB_LIST_2` ruled out observable reads.
    pub(super) fn array_like_args(&mut self, list: GcRef) -> Result<Vec<JsValue>, JsValue> {
        if let HeapObj::Array(a) = self.heap.get(list) {
            return Ok(a.elements.iter().map(|&v| if v.is_empty() { JsValue::UNDEFINED } else { v }).collect());
        }
        if let HeapObj::Object(o) = self.heap.get(list) {
            if o.cls == crate::heap::CLS_ARGUMENTS && o.mapped_args.is_none() {
                if let Some(PropKind::Data { value, .. }) = o.props.kind(self.wk.length) {
                    if value.is_int32() && (0..=64).contains(&value.as_i32_unchecked()) {
                        let n = value.as_i32_unchecked() as usize;
                        let data = (0..n).map(|i| self.argument_at(o, i)).collect::<Option<Vec<_>>>();
                        if let Some(items) = data { return Ok(items); }
                    }
                }
            }
        }
        let list = JsValue::from_obj(list);
        let len = match self.get_property_or_env(list, JsValue::from_str(self.wk.length))? {
            PropGet::Value(v) => value_to_f64(v, &self.strings),
            _ => 0.0,
        };
        let len = if len > 0.0 { len.min(1_000_000.0) as i32 } else { 0 };
        let mut items = Vec::with_capacity(len as usize);
        for i in 0..len {
            items.push(match self.get_property_or_env(list, JsValue::from_i32(i))? {
                PropGet::Value(v) => v,
                _ => JsValue::UNDEFINED,
            });
        }
        Ok(items)
    }

    /// Whether `promise.constructor[Symbol.species]` is certainly the intrinsic Promise.
    pub(super) fn is_plain_promise(&self, r: GcRef) -> bool {
        let HeapObj::Promise(p) = self.heap.get(r) else { return true };
        let own = |obj: GcRef, key: PropKey| self.heap.own_props(obj).and_then(|p| prop_list_get(p, key)).map(|d| d.kind);
        let native = |r: GcRef| match self.heap.get(r) {
            HeapObj::NativeFn(nf) => nf.id,
            _ => u16::MAX,
        };
        let Some(PropKind::Data { value, .. }) = own(self.realm.promise_proto, PropKey::Str(self.wk.constructor)) else {
            return false;
        };
        p.props.as_ref().map_or(true, |l| l.is_empty())
            && p.proto == Some(self.realm.promise_proto)
            && value.as_obj().map_or(false, |c| {
                c == self.realm.promise_ctor
                    && matches!(own(c, PropKey::Sym(crate::heap::SYM_SPECIES)), Some(PropKind::Accessor { get: Some(g), .. })
                        if native(g) == crate::builtins::B_ITER_SELF)
            })
    }

    /// The namespace of a deferred module is a proxy here, but has to act like a non-extensible object
    pub(super) fn takes_private_members(&self, r: GcRef) -> bool {
        self.heap.is_extensible(r) && !self.modules.iter().any(|m| m.deferred_namespace == Some(r))
    }

    /// `this` of a call through the reference `target`
    pub(super) fn call_receiver(&self, target: JsValue) -> JsValue {
        match target.as_obj().map(|r| self.heap.get(r)) {
            // A name found in the object of a `with` statement
            Some(HeapObj::Env(e)) if e.parent.is_none() => e.with_obj.map_or(JsValue::UNDEFINED, JsValue::from_obj),
            Some(HeapObj::Env(_)) => JsValue::UNDEFINED,
            Some(HeapObj::SuperRef(sr)) => sr.receiver,
            _ => target,
        }
    }

    /// The realm that a return goes to
    pub(super) fn caller_realm(&self) -> Realm {
        match self.frames.last() {
            Some(f) if f.realm_id != self.cur_realm_id => self.realms[f.realm_id as usize],
            _ => self.realm,
        }
    }

    /// Whether `r` is a function that may have `caller` and `arguments`: sloppy, and no arrow or method
    pub(super) fn is_legacy_function(&self, r: GcRef) -> bool {
        let HeapObj::Fn(f) = self.heap.get(r) else { return false };
        if f.is_builtin || f.home_object.is_some() || !matches!(f.fn_type, fn_type::FUNCTION_DECLARATION | fn_type::FUNCTION_EXPRESSION) {
            return false;
        }
        let code: &[i32] = if f.prog_id == 0 { &self.code } else { &self.extra_programs[f.prog_id - 1].code };
        // Strictness is the last operand of the `EnterFunction` that the function starts with
        let mut pc = f.entry;
        let mut strict = true;
        loop {
            match code.get(pc) {
                Some(1) => {
                    strict = code.get(pc + 1) != Some(&0);
                    pc += 2;
                }
                Some(2 | 3) => pc += 1,
                Some(11) => return !strict,
                _ => return false,
            }
        }
    }

    /// Whether the realm of a function can't be found because of a revoked proxy
    pub(super) fn is_revoked_function(&self, mut cur: GcRef) -> bool {
        for _ in 0..10_000 {
            match self.heap.get(cur) {
                HeapObj::BoundFn(bf) => cur = bf.target,
                HeapObj::Proxy(px) if px.handler.is_none() => return true,
                HeapObj::Proxy(px) => cur = px.target,
                _ => break,
            }
        }
        false
    }

    /// ES262 7.3.22 GetFunctionRealm, as an index into `realms`.
    pub(super) fn function_realm_id(&self, mut cur: GcRef) -> u16 {
        for _ in 0..10_000 {
            match self.heap.get(cur) {
                HeapObj::Fn(f) => return f.realm_id,
                HeapObj::NativeFn(nf) => return nf.realm_id,
                HeapObj::BoundFn(bf) => cur = bf.target,
                HeapObj::Proxy(px) => cur = px.target,
                _ => break,
            }
        }
        self.cur_realm_id
    }

    /// The object in realm `realm_id` that plays the role `intrinsic` has in its own realm.
    pub(super) fn realm_counterpart(&self, intrinsic: GcRef, realm_id: u16) -> GcRef {
        let roots_of = |id: usize| {
            let mut out = Vec::new();
            let realm = if id == self.cur_realm_id as usize { &self.realm } else { &self.realms[id] };
            realm.push_roots(&mut out);
            out
        };
        if (realm_id as usize) < self.realms.len() {
            for id in 0..self.realms.len() {
                if let Some(i) = roots_of(id).iter().position(|&r| r == intrinsic) {
                    return roots_of(realm_id as usize)[i];
                }
            }
        }
        intrinsic
    }

    /// ES262 10.1.14 GetPrototypeFromConstructor for a `prototype` that is a data property.
    /// Whether reading `new_target.prototype` can run user code or fail
    pub(super) fn has_exotic_prototype(&self, new_target: GcRef) -> bool {
        matches!(self.heap.get(new_target), HeapObj::Proxy(_))
            || match self.lookup_proto_prop(Some(new_target), PropKey::Str(self.wk.prototype)) {
                Some(d) => matches!(d.kind, PropKind::Accessor { .. }),
                None => self.find_proto_proxy(new_target, PropKey::Str(self.wk.prototype)).is_some(),
            }
    }

    /// The end of a chain of proxies that only forward `get`
    pub(super) fn forwarded_target(&mut self, start: GcRef) -> GcRef {
        let k_get = PropKey::Str(self.strings.intern_str("get"));
        let mut cur = start;
        while let HeapObj::Proxy(px) = self.heap.get(cur) {
            let trapped = px.handler.map_or(true, |h| match self.lookup_proto_prop(Some(h), k_get) {
                Some(PropDesc { kind: PropKind::Data { value, .. }, .. }) => !value.is_nullish(),
                Some(_) => true,
                None => matches!(self.heap.get(h), HeapObj::Proxy(_)),
            });
            if trapped {
                break;
            }
            cur = px.target;
        }
        cur
    }

    /// `function.prototype` if that is an object that needs no call to read
    pub(super) fn own_or_inherited_prototype(&self, function: GcRef) -> Option<GcRef> {
        self.lookup_proto_prop(Some(function), PropKey::Str(self.wk.prototype)).and_then(|d| match d.kind {
            PropKind::Data { value, .. } => value.as_obj(),
            _ => None,
        })
    }

    /// Why an object can't be made for a `new.target` that `is_revoked_function` and has no `prototype`
    pub(super) fn revoked_new_target_error(&mut self) -> JsValue {
        make_error_obj(
            &mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError",
            "Cannot use a proxy that has been revoked as a constructor",
        )
    }

    pub(super) fn proto_from_new_target(&self, new_target: GcRef, default: GcRef) -> GcRef {
        self.own_or_inherited_prototype(new_target)
            .unwrap_or_else(|| self.realm_counterpart(default, self.function_realm_id(new_target)))
    }

    #[inline]
    pub(super) fn pop_names_and_flags(&mut self, sp: &mut usize) {
        *sp -= 1;
        let count = self.stack[*sp].to_i32_fast() as usize;
        self.name_scratch.clear();
        self.flag_scratch.clear();
        for _ in 0..count {
            *sp -= 2;
            let name_val = self.stack[*sp];
            let var_type = self.stack[*sp + 1].to_i32_fast();
            self.name_scratch.push(name_val.as_str_unchecked());
            let flag = match var_type {
                var_type::LET | var_type::CONST => SLOT_TDZ | SLOT_LEXICAL,
                var_type::PARAMETER => SLOT_TDZ,
                var_type::VAR => SLOT_VAR,
                var_type::FUNCTION => SLOT_VAR | SLOT_FUNC_DECL,
                var_type::BLOCK_FUNCTION => SLOT_BLOCK_FUNC,
                _ => 0,
            };
            self.flag_scratch.push(flag);
        }
    }

    pub(super) fn is_callable_ref(&self, r: GcRef) -> bool {
        self.heap.is_callable(r)
    }

    pub(crate) fn is_constructor_ref(&self, mut r: GcRef) -> bool {
        loop {
            match self.heap.get(r) {
                HeapObj::Fn(f) => return matches!(f.fn_type, fn_type::FUNCTION_DECLARATION | fn_type::FUNCTION_EXPRESSION | fn_type::CONSTRUCTOR | fn_type::DERIVED_CONSTRUCTOR),
                HeapObj::NativeFn(nf) => return is_native_constructor(nf.id),
                HeapObj::BoundFn(bf) => r = bf.target,
                HeapObj::Proxy(p) => r = p.target,
                _ => return false,
            }
        }
    }

    pub(crate) fn is_constructor_val(&self, v: JsValue) -> bool {
        v.as_obj().map_or(false, |r| self.is_constructor_ref(r))
    }

    pub(super) fn set_function_name_for_key(&mut self, fn_ref: GcRef, key: PropKey, prefix: &str) {
        let should_set = match self.heap.get(fn_ref) {
            HeapObj::Fn(f) => !prefix.is_empty() || f.name == self.wk.empty,
            HeapObj::NativeFn(nf) => nf.id == B_DEFAULT_CLASS_CTOR && (!prefix.is_empty() || nf.name == self.wk.empty),
            _ => false,
        };
        if !should_set {
            return;
        }
        let base = match key {
            PropKey::Str(sr) => sr,
            PropKey::Sym(sid) => match self.symbols.description(sid) {
                Some(dsr) => self.strings.enclose("[", dsr, "]"),
                None => self.wk.empty,
            },
        };
        let name_sr = if prefix.is_empty() { base } else { self.strings.enclose(prefix, base, "") };
        match self.heap.get_mut(fn_ref) {
            HeapObj::Fn(f) => f.name = name_sr,
            HeapObj::NativeFn(nf) => nf.name = name_sr,
            _ => {}
        }
        self.heap.define_own_str_prop(
            fn_ref,
            self.wk.name,
            PropDesc::readonly(JsValue::from_str(name_sr), false, true),
        );
    }

    /// CreateMappedArgumentsObject / CreateUnmappedArgumentsObject for the current activation.
    #[inline(never)]
    pub(super) fn create_arguments_object(
        &mut self,
        strict: bool,
        simple_param_list: bool,
        scope: GcRef,
        param_keys: &[StrRef],
        param_slots: &[usize],
    ) -> GcRef {
        let (arg_base, arg_count) = (self.arg_base, self.arg_count);
        let mut args_obj = JsObject::new(Some(self.realm.object_proto));
        // All indices are fresh. The three fixed properties are distinct
        // from the indices and from one another.
        let mut props = PropList::with_capacity(arg_count + 3);
        for i in 0..arg_count {
            let idx_k = self.strings.intern_index(i);
            props.push((PropKey::Str(idx_k), PropDesc::data(self.stack[arg_base + i])));
        }
        props.push((
            PropKey::Str(self.wk.length),
            PropDesc::method(JsValue::from_i32(arg_count as i32), false),
        ));
        args_obj.cls = crate::heap::CLS_ARGUMENTS;
        let values = JsValue::from_obj(self.realm.array_values);
        props.push((PropKey::Sym(SYM_ITERATOR), PropDesc::method(values, false)));
        let callee_k = self.wk.callee;
        if !strict && simple_param_list {
            props.push((PropKey::Str(callee_k), PropDesc::method(self.callee, false)));
            if !param_keys.is_empty() && arg_count > 0 {
                let mut seen: Vec<StrRef> = Vec::with_capacity(param_keys.len());
                let mut map: Vec<(PropKey, usize)> = Vec::with_capacity(param_keys.len().min(arg_count));
                // Of parameters with the same name only the last one counts, even if there is no argument for it
                for i in (0..param_keys.len()).rev() {
                    let pk = param_keys[i];
                    if crate::limits::scanned(&seen).contains(&pk) {
                        continue;
                    }
                    seen.push(pk);
                    if i < arg_count {
                        let idx_k = self.strings.intern_index(i);
                        map.push((PropKey::Str(idx_k), param_slots[i]));
                    }
                }
                args_obj.mapped_args = Some(Box::new((scope, map)));
            }
        } else {
            let tte = self.realm.throw_type_error;
            props.push((
                PropKey::Str(callee_k),
                PropDesc {
                    kind: PropKind::Accessor { get: Some(tte), set: Some(tte) },
                    enumerable: false,
                    configurable: false,
                },
            ));
        }
        args_obj.props = props.into();
        self.heap.alloc(HeapObj::Object(args_obj))
    }

    /// Opcode 11 (`EnterFunction`) at `self.pc`: build the activation's environment.
    #[inline(never)]
    pub(super) fn enter_function(&mut self) -> Result<(), JsValue> {
        // First, while every operand is still a root on the stack.
        if self.gc_due() {
            self.collect_at_safepoint();
        }
        let op_pc = self.pc;
        let mut sp = self.sp;
        let mut scope = self.scope;
        sp -= 2;
        let strict = self.is_truthy(self.stack[sp + 1]);
        let fn_type = self.stack[sp].to_i32_fast() as u8;
        self.strict = strict;
        // Errors below unwind from the instruction after this one.
        self.pc = op_pc + 1;
        if self.frames.len() + self.gen_callers.len() > self.max_depth {
            return Err(self.call_depth_error());
        }

        self.pop_names_and_flags(&mut sp);
        sp -= 1;
        let rest_idx = self.stack[sp].to_i32_fast();
        sp -= 1;
        let has_param_exprs = self.is_truthy(self.stack[sp]);
        sp -= 1;
        let simple_param_list = self.is_truthy(self.stack[sp]);
        sp -= 1;
        let param_count = self.stack[sp].to_i32_fast();
        let is_global_script = scope == self.root_env && ((self.is_top_level && !self.is_eval) || self.is_script_eval);
        let private_scope = if is_global_script { self.private_scope.take() } else { None };
        let new_scope = if is_global_script {
            self.instantiate_global_declarations()?
        } else {
            if self.is_eval && !strict {
                self.instantiate_eval_declarations(scope)?
            } else {
                let parent_for_binding = if !self.is_eval && has_param_exprs {
                    let mut act = JsEnv::new(Some(scope), &[]);
                    act.env_kind = ENV_VAR;
                    self.heap.alloc(HeapObj::Env(act))
                } else {
                    scope
                };
                let mut env = JsEnv::new_with_flags(
                    Some(parent_for_binding),
                    &self.name_scratch,
                    &self.flag_scratch,
                );
                if self.is_eval && strict {
                    env.env_kind = ENV_VAR;
                } else if !self.is_eval && fn_type >= fn_type::FUNCTION_DECLARATION {
                    env.env_kind = if has_param_exprs { ENV_PARAM } else { ENV_VAR };
                }
                self.heap.alloc(HeapObj::Env(env))
            }
        };
        let activation_scope = if !is_global_script && !self.is_eval && has_param_exprs {
            self.heap.get_env(new_scope).parent.unwrap_or(new_scope)
        } else {
            new_scope
        };
        scope = new_scope;

        let arg_base = self.arg_base;
        let arg_count = self.arg_count;

        let binds_arguments = fn_type >= fn_type::FUNCTION_DECLARATION
            && fn_type != fn_type::ARROW_FUNCTION
            && fn_type != fn_type::ASYNC_ARROW_FUNCTION
            && self.needs_arguments(op_pc);
        let mut param_keys: Vec<StrRef> = Vec::new();
        let mut param_slots: Vec<usize> = Vec::new();
        for i in 0..param_count {
            sp -= 1;
            let key = self.stack[sp].as_str_unchecked();
            let val = if rest_idx >= 0 && i == rest_idx {
                let mut rest_arr = JsArray::new(Some(self.realm.array_proto));
                let start = rest_idx as usize;
                if start < arg_count {
                    rest_arr
                        .elements
                        .extend_from_slice(&self.stack[arg_base + start..arg_base + arg_count]);
                }
                JsValue::from_obj(self.heap.alloc(HeapObj::Array(rest_arr)))
            } else if (i as usize) < arg_count {
                self.stack[arg_base + i as usize]
            } else {
                JsValue::UNDEFINED
            };
            let slot_idx = self.heap.get_env_mut(scope).push_binding(key, val, 0);
            if binds_arguments && simple_param_list && !strict {
                param_keys.push(key);
                param_slots.push(slot_idx);
            }
        }

        let mut self_slot = None;
        // Bind immutable self-name for named function expressions (`FunctionExpression`,
        // `GeneratorExpression`, `AsyncGeneratorExpression`, `AsyncFunctionExpression`).
        if matches!(
            fn_type,
            4 | fn_type::GENERATOR_EXPRESSION | fn_type::ASYNC_GENERATOR_EXPRESSION | fn_type::ASYNC_FUNCTION_EXPRESSION
        ) {
            if let Some(cr) = self.callee.as_obj() {
                if let HeapObj::Fn(f) = self.heap.get(cr) {
                    let self_name = f.name;
                    if self_name != self.wk.empty {
                        // The compiler picks another type if something in the function hides the name
                        self_slot = Some(self.heap.get_env_mut(scope).push_binding(self_name, self.callee, SLOT_FN_NAME));
                    }
                }
            }
        }

        let mut plain_arguments = false;
        // Bind `[this]`, `[newTarget]`, `[super]` (for derived ctors), and `arguments`
        if fn_type != fn_type::ARROW_FUNCTION && fn_type != fn_type::ASYNC_ARROW_FUNCTION {
            let effective_this = if strict {
                self.this_val
            } else if self.this_val.is_nullish() {
                JsValue::from_obj(self.realm.global_obj)
            } else if self.this_val.is_obj() {
                self.this_val
            } else {
                JsValue::from_obj(self.box_primitive(self.this_val))
            };
            let this_key = self.wk.special_this;
            let nt_key = self.wk.special_new_target;
            let nt_val = if self.invoke_type == INVOKE_CONSTRUCT {
                if self.new_target.is_obj() { self.new_target } else { self.callee }
            } else {
                JsValue::UNDEFINED
            };
            let super_key = self.wk.special_super;
            let args_key = self.wk.arguments;
            let args_needed = binds_arguments
                && !param_keys.contains(&args_key)
                && !(!has_param_exprs
                    && self.name_scratch.iter().zip(self.flag_scratch.iter()).any(|(&n, &fl)| {
                        n == args_key && ((fl & SLOT_FUNC_DECL) != 0 || (fl & SLOT_LEXICAL) != 0)
                    }));
            // Bind spec-compliant `arguments` object for real functions when not shadowed
            if args_needed {
                // No parameter aliases an element in either case.
                plain_arguments = simple_param_list && (strict || param_count == 0);
                let args_ref = self.create_arguments_object(
                    strict, simple_param_list, scope, &param_keys, &param_slots,
                );
                self.heap.get_env_mut(activation_scope).push_binding(args_key, JsValue::from_obj(args_ref), 0);
            }
            let super_home_val = self.callee.as_obj().and_then(|r| match self.heap.get(r) {
                HeapObj::Fn(f) => f.home_object,
                _ => None,
            });
            let callee_in_class_init = self.callee.as_obj().map_or(false, |r| match self.heap.get(r) {
                HeapObj::Fn(f) => f.in_class_init,
                _ => false,
            });
            let k_ici = self.wk.special_in_class_init;
            let super_home_key = self.wk.special_super_home;
            let derived_ctor_key = self.wk.special_derived_ctor;
            let inherit_eval_this = self.is_eval && self.heap.env_resolve_opt(scope, this_key).is_some();
            let env = self.heap.get_env_mut(activation_scope);
            if !inherit_eval_this {
                let init_this = if fn_type == fn_type::DERIVED_CONSTRUCTOR {
                    JsValue::EMPTY
                } else {
                    effective_this
                };
                env.push_binding(this_key, init_this, 0);
                env.push_binding(nt_key, nt_val, 0);
            }
            // Only direct eval reads this, so the `arguments` analysis covers it too.
            if fn_type < fn_type::FUNCTION_DECLARATION || binds_arguments {
                env.push_binding(k_ici, if callee_in_class_init { JsValue::TRUE } else { JsValue::FALSE }, 0);
            }
            if fn_type == fn_type::DERIVED_CONSTRUCTOR {
                // Reading it gives the current parent of `[derivedConstructor]`
                env.push_binding(super_key, JsValue::EMPTY, 0);
            }
            if let Some(sh) = super_home_val.filter(|_| !inherit_eval_this) {
                env.push_binding(super_home_key, JsValue::from_obj(sh), 0);
            }
            if fn_type == fn_type::DERIVED_CONSTRUCTOR {
                env.push_binding(derived_ctor_key, self.callee, 0);
            }
        }
        if !self.is_eval && !self.is_top_level && !self.debug_enabled
            && (self.invoke_type == INVOKE_APPLY || self.new_target == self.callee)
            && (!binds_arguments || plain_arguments) && !has_param_exprs && rest_idx < 0
            && (matches!(fn_type, fn_type::FUNCTION_DECLARATION | fn_type::ARROW_FUNCTION
                | fn_type::METHOD_DECLARATION | fn_type::GET_ACCESSOR | fn_type::SET_ACCESSOR)
                || fn_type == fn_type::FUNCTION_EXPRESSION && self_slot.is_some())
        {
            self.remember_function(op_pc, scope, param_count as usize, sp, self_slot, plain_arguments);
        }
        self.sp = sp;
        self.scope = private_scope.unwrap_or(scope);
        Ok(())
    }

    /// The fast call and the forwarding built-ins must agree on exactly
    /// which functions can enter without a realm switch or a continuation.
    #[inline(always)]
    fn plain_target(&self, callee: JsValue) -> Option<(usize, usize, GcRef)> {
        let HeapObj::Fn(f) = self.heap.get(callee.as_obj()?) else { return None };
        if !matches!(f.fn_type, fn_type::FUNCTION_DECLARATION..=fn_type::SET_ACCESSOR)
            || f.realm_id != self.cur_realm_id || self.pending_new_target.is_some()
        {
            return None;
        }
        Some((f.prog_id, f.entry, f.capture))
    }

    /// Forward a short list of own data properties without a temporary
    /// allocation. Keep every operand intact until all reads have succeeded.
    /// Observable reads, tail calls and other realms use normal dispatch.
    #[inline(never)]
    pub(super) fn forward_plain(
        &mut self, callee: JsValue, receiver: JsValue, start: usize, count: usize, dst: usize,
    ) -> Option<()> {
        use crate::heap::{CLS_ARGUMENTS, FB_LIST_1, FB_LIST_2};
        let HeapObj::NativeFn(f) = self.heap.get(callee.as_obj()?) else { return None };
        if !matches!(f.id, B_FN_CALL | B_FN_APPLY | B_REFLECT_APPLY)
            || f.realm_id != self.cur_realm_id || self.native_depth >= MAX_NATIVE_DEPTH
            || self.debug_enabled || self.strict && self.returns_next(self.pc)
        {
            return None;
        }
        let args = &self.stack[start..start + count];
        let (func, this, list, base) = match f.id {
            B_FN_CALL if f.fb_mode == 0 => {
                let this = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                let len = count.saturating_sub(1);
                return self.try_enter_plain_function(receiver, this, self.sp - len, len, dst).then_some(());
            }
            B_FN_APPLY if f.fb_mode & !FB_LIST_1 == 0 && count >= 2 => (receiver, args[0], args[1], dst),
            B_REFLECT_APPLY if f.fb_mode & !FB_LIST_2 == 0 && count >= 3 => (args[0], args[1], args[2], self.sp),
            _ => return None,
        };
        let target = self.plain_target(func)?;
        const MAX: usize = 16;
        let mut items = [JsValue::UNDEFINED; MAX];
        let len = match self.heap.get(list.as_obj()?) {
            HeapObj::Array(a) if a.sparse.is_none() && a.len() <= MAX && !a.elements.iter().any(|v| v.is_empty()) => {
                items[..a.len()].copy_from_slice(&a.elements);
                a.len()
            }
            HeapObj::Object(o) if o.cls == CLS_ARGUMENTS && o.mapped_args.is_none() => {
                let PropKind::Data { value, .. } = o.props.kind(self.wk.length)? else { return None };
                if !value.is_int32() { return None; }
                let n = value.as_i32_unchecked() as usize;
                for (i, slot) in items.get_mut(..n)?.iter_mut().enumerate() {
                    *slot = self.argument_at(o, i)?;
                }
                n
            }
            _ => return None,
        };
        self.ensure_stack(base + len + if f.id == B_FN_APPLY { 1 } else { 2 });
        self.stack[base..base + len].copy_from_slice(&items[..len]);
        self.sp = base + len;
        self.enter_plain_frame(target, func, this, base, len, dst, INVOKE_APPLY);
        Some(())
    }

    /// Enter a plain (non-generator, non-async, non-constructor) JS function of the current realm.
    /// Returns `false`, having changed nothing, when `invoke_callable` must handle the call.
    #[inline(always)]
    pub(super) fn try_enter_plain_function(
        &mut self,
        callee_val: JsValue,
        this_val: JsValue,
        arg_start: usize,
        arg_count: usize,
        ret_dst: usize,
    ) -> bool {
        let Some(target) = self.plain_target(callee_val) else { return false };
        self.enter_plain_frame(target, callee_val, this_val, arg_start, arg_count, ret_dst, INVOKE_APPLY);
        true
    }

    /// Ordinary same-realm constructors whose own prototype is a data property.
    /// Reflect.construct, class initializers and proxies keep the general call path.
    #[inline(never)]
    pub(super) fn plain_constructor_proto(&self, callee: JsValue) -> Option<GcRef> {
        let r = callee.as_obj()?;
        let HeapObj::Fn(f) = self.heap.get(r) else { return None };
        if self.debug_enabled || self.native_depth >= MAX_NATIVE_DEPTH || self.pending_new_target.is_some()
            || self.pending_instance_proto.is_some() || f.is_builtin || f.realm_id != self.cur_realm_id
            || !matches!(f.fn_type, fn_type::FUNCTION_DECLARATION | fn_type::FUNCTION_EXPRESSION)
            || self.heap.class_ext(r).is_some()
        {
            return None;
        }
        let Some(PropKind::Data { value, .. }) = f.props.as_ref()
            .and_then(|p| p.get(PropKey::Str(self.wk.prototype))).map(|d| d.kind)
        else { return None };
        Some(value.as_obj().unwrap_or(self.realm.object_proto))
    }

    pub(super) fn enter_constructor(&mut self, callee: JsValue, proto: GcRef, arg_start: usize, count: usize) {
        let HeapObj::Fn(f) = self.heap.get(callee.as_obj().unwrap()) else { unreachable!() };
        let target = (f.prog_id, f.entry, f.capture);
        let receiver = JsValue::from_obj(self.heap.alloc(HeapObj::Object(JsObject::new(Some(proto)))));
        self.enter_plain_frame(target, callee, receiver, arg_start, count, arg_start - 1, INVOKE_CONSTRUCT);
    }

    #[inline(always)]
    fn enter_plain_frame(
        &mut self,
        (prog_id, entry, capture): (usize, usize, GcRef),
        callee_val: JsValue,
        this_val: JsValue,
        arg_start: usize,
        arg_count: usize,
        ret_dst: usize,
        invoke: u8,
    ) {
        self.frames.push(CallFrame {
            kind: FrameType::Normal,
            prog_id: self.prog_id,
            pc: self.pc,
            scope: self.scope,
            arg_base: self.arg_base,
            arg_count: self.arg_count,
            ret_dst,
            restore_sp: 0,
            is_top_level: self.is_top_level,
            is_eval: self.is_eval,
            saved_eval_result: self.eval_result,
            this_val: self.this_val,
            callee: self.callee,
            invoke_type: self.invoke_type,
            strict: self.strict,
            try_base: self.try_base,
            realm_id: self.cur_realm_id,
        });
        self.prog_id = prog_id;
        self.pc = entry;
        self.scope = capture;
        self.arg_base = arg_start;
        self.arg_count = arg_count;
        self.is_top_level = false;
        self.is_eval = false;
        self.this_val = this_val;
        self.callee = callee_val;
        self.new_target = if invoke == INVOKE_CONSTRUCT { callee_val } else { JsValue::UNDEFINED };
        self.invoke_type = invoke;
        self.try_base = self.try_frames.len();
    }

    /// Return from a frame pushed for an ordinary same-realm call with nothing left to unwind.
    /// Returns `false`, having changed nothing, when `execute_return` must handle it.
    #[inline(always)]
    pub(super) fn try_return_to_plain_frame(&mut self, value: JsValue) -> bool {
        if self.is_top_level
            || self.is_eval
            || self.try_frames.len() > self.try_base
            || self.gen_callers.last().map_or(false, |gc| gc.gen_frame_base == self.frames.len())
        {
            return false;
        }
        let Some(caller) = self.frames.last() else { return false };
        if !matches!(caller.kind, FrameType::Normal)
            || caller.pc == usize::MAX
            || caller.restore_sp != 0
            || caller.realm_id != self.cur_realm_id
        {
            return false;
        }
        let value = if self.invoke_type == INVOKE_CONSTRUCT {
            if self.debug_enabled || !matches!(self.callee.as_obj().map(|r| self.heap.get(r)),
                Some(HeapObj::Fn(f)) if matches!(f.fn_type, fn_type::FUNCTION_DECLARATION | fn_type::FUNCTION_EXPRESSION))
            {
                return false;
            }
            if value.is_obj() { value } else { self.this_val }
        } else {
            value
        };
        self.sp = caller.ret_dst + 1;
        self.prog_id = caller.prog_id;
        self.pc = caller.pc;
        self.scope = caller.scope;
        self.arg_base = caller.arg_base;
        self.arg_count = caller.arg_count;
        self.is_top_level = caller.is_top_level;
        self.is_eval = caller.is_eval;
        self.this_val = caller.this_val;
        self.callee = caller.callee;
        self.invoke_type = caller.invoke_type;
        self.strict = caller.strict;
        self.try_base = caller.try_base;
        self.frames.pop();
        self.ensure_stack(self.sp);
        self.stack[self.sp - 1] = value;
        true
    }
}
