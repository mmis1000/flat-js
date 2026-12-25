//! Built-in functions that need the VM

use super::*;

impl Vm {
    pub(super) fn invoke_native_dispatch(
        &mut self,
        id: u16,
        cr: GcRef,
        this_val: JsValue,
        arg_start: usize,
        arg_count: usize,
        ret_dst: usize,
        invoke_type: u8,
        direct_eval: bool,
        prev_realm: u16,
        target_realm: u16,
        eff_new_target: JsValue,
    ) -> CallOutcome {
                if invoke_type == INVOKE_CONSTRUCT && (!is_native_constructor(id) || matches!(id, B_SYMBOL_CTOR | B_BIGINT_CTOR)) {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Value is not a constructor",
                    ));
                }
                // Dynamic compilation trampoline for `eval(str)` and `Function(...args, body)`
                if id == B_GLOBAL_EVAL {
                    let direct_eval = direct_eval && target_realm == prev_realm;
                    if arg_count == 0 {
                        self.sp = ret_dst;
                        self.stack[self.sp] = JsValue::UNDEFINED;
                        self.sp += 1;
                        return CallOutcome::Returned;
                    }
                    let first = self.stack[arg_start];
                    if !first.is_str() {
                        self.sp = ret_dst;
                        self.stack[self.sp] = first;
                        self.sp += 1;
                        return CallOutcome::Returned;
                    }
                    let src = self.strings.get(first.as_str_unchecked()).to_wtf8();
                    let mut compile_flags: u32 = 0;
                    if !self.next_eval_is_script {
                        compile_flags |= eval_flag::RUNTIME_EVAL;
                    }
                    if direct_eval && self.strict {
                        compile_flags |= eval_flag::STRICT;
                    }
                    if direct_eval {
                        if self.heap.env_resolve_opt(self.scope, self.wk.special_new_target).map_or(false, |(er, _)| er != self.root_env) {
                            compile_flags |= eval_flag::NEW_TARGET;
                        }
                        if self.heap.env_resolve_opt(self.scope, self.wk.special_super_home).is_some() {
                            compile_flags |= eval_flag::SUPER_PROPERTY;
                        }
                        let k_ici = self.wk.special_in_class_init;
                        if let Some((er, slot)) = self.heap.env_resolve_opt(self.scope, k_ici) {
                            if self.heap.get_env(er).get_slot(slot) == JsValue::TRUE {
                                compile_flags |= eval_flag::IN_CLASS_INITIALIZER;
                            }
                        }
                    }
                    self.compile_requests += 1;
                    self.pending_compile = Some(PendingCompile {
                        source: src,
                        direct: direct_eval,
                        compile_flags,
                        ret_dst,
                        override_proto: None,
                        caller_realm_id: prev_realm,
                        target_realm_id: target_realm,
                        staging_code: Vec::new(),
                        staging_neg_zero: Vec::new(),
                    });
                    return CallOutcome::CompileRequest;
                }
                if matches!(
                    id,
                    B_FUNCTION_CTOR
                        | B_GENERATOR_FUNCTION_CTOR
                        | B_ASYNC_FUNCTION_CTOR
                        | B_ASYNC_GENERATOR_FUNCTION_CTOR
                ) {
                    let mut params = Vec::new();
                    let mut body = Vec::new();
                    if arg_count > 0 {
                        for i in 0..arg_count - 1 {
                            let sr = value_to_string(self.stack[arg_start + i], &self.heap, &mut self.strings, &self.wk);
                            params.push(self.strings.get(sr).to_wtf8());
                        }
                        let bsr = value_to_string(self.stack[arg_start + arg_count - 1], &self.heap, &mut self.strings, &self.wk);
                        body = self.strings.get(bsr).to_wtf8();
                    }
                    let prefix = match id {
                        B_GENERATOR_FUNCTION_CTOR => "function*",
                        B_ASYNC_FUNCTION_CTOR => "async function",
                        B_ASYNC_GENERATOR_FUNCTION_CTOR => "async function*",
                        _ => "function",
                    };
                    let start = format!("({prefix} anonymous(");
                    let src = [start.as_bytes(), &params.join(&b','), b"\n) {\n", &body, b"\n})"].concat();
                    // Support subclassing via super(): set [[Prototype]] to newTarget.prototype
                    let default_proto = match id {
                        B_GENERATOR_FUNCTION_CTOR => self.realm.generator_function_proto,
                        B_ASYNC_FUNCTION_CTOR => self.realm.async_function_proto,
                        B_ASYNC_GENERATOR_FUNCTION_CTOR => self.realm.async_generator_function_proto,
                        _ => self.realm.function_proto,
                    };
                    let override_proto = if invoke_type == INVOKE_CONSTRUCT {
                        eff_new_target
                            .as_obj()
                            .filter(|&nt| nt != cr)
                            .map(|nt| self.proto_from_new_target(nt, default_proto))
                    } else {
                        None
                    };
                    self.compile_requests += 1;
                    self.pending_compile = Some(PendingCompile {
                        source: src,
                        direct: false,
                        compile_flags: 0,
                        ret_dst,
                        override_proto,
                        caller_realm_id: prev_realm,
                        target_realm_id: target_realm,
                        staging_code: Vec::new(),
                        staging_neg_zero: Vec::new(),
                    });
                    return CallOutcome::CompileRequest;
                }

                // Default synthesized class constructor: forward to superclass if derived,
                // otherwise allocate instance with class's `.prototype`.
                if id == B_DEFAULT_CLASS_CTOR {
                    if invoke_type != INVOKE_CONSTRUCT {
                        return CallOutcome::Throw(make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Class constructor cannot be invoked without 'new'",
                        ));
                    }
                    let nt_ref = eff_new_target.as_obj().unwrap_or(cr);
                    let mut passed = Vec::new();
                    let ctor = self.effective_constructor(cr, &mut passed);
                    let inits = self.with_field_inits(passed);
                    if let Some(ctor) = ctor {
                        let before_frames = self.frames.len();
                        let is_hooked = self.needs_super_hook(ctor);
                        // Native constructors do not always look at `new.target`. Others may return any object.
                        let is_native = !is_hooked && matches!(self.heap.get(ctor), HeapObj::NativeFn(_));
                        let proto = if is_native { Some(self.class_instance_proto(nt_ref)) } else { None };
                        let outcome = if is_hooked {
                            let (hook, start) = self.stage_super_hook(ctor, arg_start, arg_count, eff_new_target);
                            self.invoke_callable(hook, JsValue::UNDEFINED, start, 3, ret_dst, INVOKE_APPLY, false)
                        } else {
                            self.pending_new_target = Some(eff_new_target);
                            self.invoke_callable(JsValue::from_obj(ctor), JsValue::UNDEFINED, arg_start, arg_count, ret_dst, INVOKE_CONSTRUCT, false)
                        };
                        match outcome {
                            CallOutcome::Returned => {
                                if let Some(inst) = self.stack[ret_dst].as_obj() {
                                    if proto.is_some() {
                                        self.heap.set_proto(inst, proto);
                                    }
                                    if let Some(inits) = inits {
                                        return self.init_class_fields(inst, inits, ret_dst);
                                    }
                                }
                            }
                            CallOutcome::CompileRequest => {
                                if let Some(pc) = self.pending_compile.as_mut() {
                                    if pc.override_proto.is_none() {
                                        pc.override_proto = proto;
                                    }
                                }
                            }
                            CallOutcome::EnteredFrame => {
                                if let Some(f) = self.frames.get_mut(before_frames).filter(|f| f.kind == FrameType::Normal) {
                                    f.kind = FrameType::DerivedClassInit { proto, ctor: inits, bind_this: false };
                                }
                            }
                            _ => {}
                        }
                        return outcome;
                    }
                    let inst = self.alloc_class_instance(nt_ref);
                    if let Some(inits) = inits {
                        return self.init_class_fields(inst, inits, ret_dst);
                    }
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::from_obj(inst);
                    self.sp += 1;
                    return CallOutcome::Returned;
                }

                // Proxy constructor & Proxy.revocable
                if id == B_PROXY_CTOR || id == B_PROXY_REVOCABLE {
                    if id == B_PROXY_CTOR && invoke_type != INVOKE_CONSTRUCT {
                        return CallOutcome::Throw(make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Constructor Proxy requires 'new'",
                        ));
                    }
                    let t_val = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                    let h_val = if arg_count >= 2 { self.stack[arg_start + 1] } else { JsValue::UNDEFINED };
                    let (Some(tr), Some(hr)) = (t_val.as_obj(), h_val.as_obj()) else {
                        return CallOutcome::Throw(make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Cannot create proxy with a non-object as target or handler",
                        ));
                    };
                    let px = self.heap.alloc(HeapObj::Proxy(JsProxy { target: tr, handler: Some(hr), unchecked: false }));
                    let out = if id == B_PROXY_REVOCABLE {
                        let rev = self.heap.alloc(HeapObj::ProxyRevoker(px));
                        let mut obj = JsObject::new(Some(self.realm.object_proto));
                        let k_p = self.strings.intern_str("proxy");
                        let k_r = self.strings.intern_str("revoke");
                        prop_list_define(&mut obj.props, PropKey::Str(k_p), PropDesc::data(JsValue::from_obj(px)));
                        prop_list_define(&mut obj.props, PropKey::Str(k_r), PropDesc::data(JsValue::from_obj(rev)));
                        JsValue::from_obj(self.heap.alloc(HeapObj::Object(obj)))
                    } else {
                        JsValue::from_obj(px)
                    };
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = out;
                    self.sp += 1;
                    return CallOutcome::Returned;
                }

                // Reflect.get / Reflect.set / Reflect.apply / Reflect.construct
                if id == B_REFLECT_GET {
                    let t_val = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                    if !t_val.is_obj() {
                        return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Reflect.get called on non-object"));
                    }
                    let key_val = if arg_count >= 2 { self.stack[arg_start + 1] } else { JsValue::UNDEFINED };
                    let recv = if arg_count >= 3 { self.stack[arg_start + 2] } else { t_val };
                    match self.get_property_or_env(t_val, key_val) {
                        Ok(PropGet::Value(v)) => {
                            self.sp = ret_dst;
                            self.stack[self.sp] = v;
                            self.sp += 1;
                            return CallOutcome::Returned;
                        }
                        Ok(PropGet::Getter(g, _)) => {
                            return self.invoke_callable(JsValue::from_obj(g), recv, ret_dst, 0, ret_dst, INVOKE_APPLY, false);
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target: pt, key: pk, .. }) => {
                            self.ensure_stack(ret_dst + 4);
                            self.stack[ret_dst] = JsValue::from_obj(pt);
                            self.stack[ret_dst + 1] = pk;
                            self.stack[ret_dst + 2] = recv;
                            self.sp = ret_dst + 3;
                            return self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), ret_dst, 3, ret_dst, INVOKE_APPLY, false);
                        }
                        Ok(PropGet::WithUnscopables { .. }) => {
                            self.sp = ret_dst;
                            self.stack[self.sp] = JsValue::UNDEFINED;
                            self.sp += 1;
                            return CallOutcome::Returned;
                        }
                        Err(e) => return CallOutcome::Throw(e),
                    }
                }
                if id == B_REFLECT_SET {
                    let t_val = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                    if !t_val.is_obj() {
                        return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Reflect.set called on non-object"));
                    }
                    let key_val = if arg_count >= 2 { self.stack[arg_start + 1] } else { JsValue::UNDEFINED };
                    let val = if arg_count >= 3 { self.stack[arg_start + 2] } else { JsValue::UNDEFINED };
                    let recv = if arg_count >= 4 { self.stack[arg_start + 3] } else { t_val };
                    // ES262 10.4.6.9 ModuleNamespace.[[Set]] always returns false
                    if let Some(tr) = t_val.as_obj() {
                        if matches!(self.heap.get(tr), HeapObj::Object(o) if o.module_ns.is_some()) {
                            let _ = self.to_property_key(key_val);
                            self.sp = ret_dst;
                            self.stack[self.sp] = JsValue::FALSE;
                            self.sp += 1;
                            return CallOutcome::Returned;
                        }
                        // ES262 10.1.9.2 OrdinarySetWithOwnDescriptor when Receiver != O and Receiver is a Proxy
                        if !matches!(self.heap.get(tr), HeapObj::Proxy(_)) && recv != t_val {
                            if let Some(rr) = recv.as_obj() {
                                if let HeapObj::Proxy(px) = self.heap.get(rr) {
                                    let (p_target, p_handler) = (px.target, px.handler);
                                    let pk = self.to_property_key(key_val);
                                    let own_or_proto = self.lookup_proto_prop(Some(tr), pk);
                                    let is_data_writable = match own_or_proto {
                                        None => true,
                                        Some(PropDesc { kind: PropKind::Data { writable: true, .. }, .. }) => true,
                                        _ => false,
                                    };
                                    if is_data_writable {
                                        let Some(handler) = p_handler else {
                                            return CallOutcome::Throw(make_error_obj(
                                                &mut self.heap, &mut self.strings, &self.wk,
                                                self.realm.type_error_proto, "TypeError",
                                                "Cannot perform 'getOwnPropertyDescriptor' on a proxy that has been revoked",
                                            ));
                                        };
                                        let rs = ReflectSetCont {
                                            stage: ReflectSetStage::GetOwnProperty,
                                            receiver_proxy: rr,
                                            key: key_val,
                                            val,
                                            ret_dst,
                                            caller_pc: self.pc,
                                            caller: self.save_caller(),
                                        };
                                        let k_gopd = self.strings.intern_str("getOwnPropertyDescriptor");
                                        if let Some(PropDesc { kind: PropKind::Data { value: tv, .. }, .. }) =
                                            self.lookup_proto_prop(Some(handler), PropKey::Str(k_gopd))
                                        {
                                            if let Some(trap) = tv.as_obj() {
                                                self.ensure_stack(ret_dst + 3);
                                                self.stack[ret_dst] = JsValue::from_obj(p_target);
                                                self.stack[ret_dst + 1] = key_val;
                                                self.sp = ret_dst + 2;
                                                let saved_flen = self.frames.len();
                                                let saved_glen = self.gen_callers.len();
                                                return match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), ret_dst, 2, ret_dst, INVOKE_APPLY, false) {
                                                    CallOutcome::EnteredFrame => {
                                                        let cidx = self.continuations.len();
                                                        self.continuations.push(NativeContinuation::ReflectSet(rs));
                                                        self.attach_continuation(saved_flen, saved_glen, cidx);
                                                        CallOutcome::EnteredFrame
                                                    }
                                                    CallOutcome::Returned => {
                                                        let gv = self.stack[ret_dst];
                                                        self.resume_reflect_set_cont(rs, gv);
                                                        CallOutcome::Returned
                                                    }
                                                    other => other,
                                                };
                                            }
                                        }
                                        // No getOwnPropertyDescriptor trap: inspect p_target own prop and proceed to defineProperty
                                        let existing = self.heap.own_props(p_target).and_then(|p| prop_list_get(p, pk).copied());
                                        let desc_val = if let Some(d) = existing {
                                            let dobj = self.heap.alloc(HeapObj::Object(JsObject::new(Some(self.realm.object_proto))));
                                            match d.kind {
                                                PropKind::Data { value, writable } => {
                                                    let kv = self.strings.intern_str("value");
                                                    let kw = self.strings.intern_str("writable");
                                                    self.heap.define_own_str_prop(dobj, kv, PropDesc::data(value));
                                                    self.heap.define_own_str_prop(dobj, kw, PropDesc::data(JsValue::from_bool(writable)));
                                                }
                                                PropKind::Accessor { get, set } => {
                                                    let kg = self.strings.intern_str("get");
                                                    let ks = self.strings.intern_str("set");
                                                    self.heap.define_own_str_prop(dobj, kg, PropDesc::data(get.map_or(JsValue::UNDEFINED, JsValue::from_obj)));
                                                    self.heap.define_own_str_prop(dobj, ks, PropDesc::data(set.map_or(JsValue::UNDEFINED, JsValue::from_obj)));
                                                }
                                            }
                                            JsValue::from_obj(dobj)
                                        } else {
                                            JsValue::UNDEFINED
                                        };
                                        self.resume_reflect_set_cont(rs, desc_val);
                                        return CallOutcome::Returned;
                                    }
                                }
                            }
                        }
                    }
                    match self.set_property_or_env(t_val, key_val, val, false) {
                        Ok(PropSet::Done) | Ok(PropSet::WithProxyHas { .. }) => {
                            self.sp = ret_dst;
                            self.stack[self.sp] = JsValue::TRUE;
                            self.sp += 1;
                            return CallOutcome::Returned;
                        }
                        Ok(PropSet::Setter(s, _, sval)) => {
                            self.ensure_stack(ret_dst + 2);
                            self.stack[ret_dst] = sval;
                            self.sp = ret_dst + 1;
                            return self.invoke_callable(JsValue::from_obj(s), recv, ret_dst, 1, ret_dst, INVOKE_APPLY, false);
                        }
                        Ok(PropSet::ProxyTrap { trap, handler, target: pt, key: pk, val: pv, .. }) => {
                            self.ensure_stack(ret_dst + 5);
                            self.stack[ret_dst] = JsValue::from_obj(pt);
                            self.stack[ret_dst + 1] = pk;
                            self.stack[ret_dst + 2] = pv;
                            self.stack[ret_dst + 3] = recv;
                            self.sp = ret_dst + 4;
                            return self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), ret_dst, 4, ret_dst, INVOKE_APPLY, false);
                        }
                        Err(_) => {
                            self.sp = ret_dst;
                            self.stack[self.sp] = JsValue::FALSE;
                            self.sp += 1;
                            return CallOutcome::Returned;
                        }
                    }
                }
                if id == B_REFLECT_APPLY || id == B_REFLECT_CONSTRUCT {
                    let target_fn = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                    let is_ctor = id == B_REFLECT_CONSTRUCT;
                    let (call_this, list_val) = if is_ctor {
                        (JsValue::UNDEFINED, if arg_count >= 2 { self.stack[arg_start + 1] } else { JsValue::UNDEFINED })
                    } else {
                        (
                            if arg_count >= 2 { self.stack[arg_start + 1] } else { JsValue::UNDEFINED },
                            if arg_count >= 3 { self.stack[arg_start + 2] } else { JsValue::UNDEFINED },
                        )
                    };
                    if is_ctor {
                        // Verify target and optional newTarget are constructors (not arrow/non-callable)
                        if !self.is_constructor_val(target_fn) {
                            return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Reflect.construct target is not a constructor"));
                        }
                        if arg_count >= 3 {
                            let nt = self.stack[arg_start + 2];
                            if !self.is_constructor_val(nt) {
                                return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Reflect.construct newTarget is not a constructor"));
                            }
                        }
                    }
                    let call_args: Vec<JsValue> = if let Some(lr) = list_val.as_obj() {
                        match self.array_like_args(lr) {
                            Ok(items) => items,
                            Err(err) => return CallOutcome::Throw(err),
                        }
                    } else {
                        return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "CreateListFromArrayLike called on non-object"));
                    };
                    let new_start = self.sp;
                    self.ensure_stack(new_start + call_args.len() + 2);
                    for (i, &v) in call_args.iter().enumerate() {
                        self.stack[new_start + i] = v;
                    }
                    self.sp = new_start + call_args.len();
                    if is_ctor && arg_count >= 3 {
                        self.pending_new_target = Some(self.stack[arg_start + 2]);
                    }
                    return self.invoke_callable(
                        target_fn,
                        call_this,
                        new_start,
                        call_args.len(),
                        ret_dst,
                        if is_ctor { INVOKE_CONSTRUCT } else { INVOKE_APPLY },
                        false,
                    );
                }

                // Promise builtins (non-reentrant!)
                if id == B_PROMISE_CTOR && invoke_type != INVOKE_CONSTRUCT {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap, &mut self.strings, &self.wk,
                        self.realm.type_error_proto, "TypeError",
                        "Promise constructor cannot be invoked without 'new'",
                    ));
                }
                if matches!(
                    id,
                    B_PROMISE_CTOR
                        | B_PROMISE_THEN
                        | crate::builtins::B_VM_PROMISE_THEN
                ) {
                    if id == B_PROMISE_CTOR {
                        self.pending_new_target = Some(eff_new_target);
                    }
                    return self.handle_promise_builtin(id, this_val, arg_start, arg_count, ret_dst);
                }

                // Constructors that must not be called as functions
                if invoke_type != INVOKE_CONSTRUCT
                    && matches!(
                        id,
                        crate::builtins::B_MAP_CTOR
                            | crate::builtins::B_SET_CTOR
                            | crate::builtins::B_WEAKREF_CTOR
                            | crate::builtins::B_FIN_REG_CTOR
                    )
                {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap, &mut self.strings, &self.wk,
                        self.realm.type_error_proto, "TypeError",
                        "Constructor requires 'new'",
                    ));
                }

                // Generator.prototype.next / return / throw
                let is_async = matches!(id, B_ASYNC_GEN_NEXT | B_ASYNC_GEN_RETURN | B_ASYNC_GEN_THROW);
                if is_async || matches!(id, B_GEN_NEXT | B_GEN_RETURN | B_GEN_THROW) {
                    let arg_val = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                    let kind = match id {
                        B_GEN_THROW | B_ASYNC_GEN_THROW => GEN_RESUME_THROW,
                        B_GEN_RETURN | B_ASYNC_GEN_RETURN => GEN_RESUME_RETURN,
                        _ => GEN_RESUME_NEXT,
                    };
                    let gen = this_val.as_obj().filter(|&r| matches!(self.heap.get(r), HeapObj::Generator(g) if g.is_async_gen == is_async));
                    let Some(gen) = gen else {
                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Generator method called on incompatible receiver");
                        if !is_async {
                            return CallOutcome::Throw(err);
                        }
                        let p = self.alloc_promise(PROMISE_REJECTED, err);
                        self.sp = ret_dst;
                        self.ensure_stack(self.sp + 1);
                        self.stack[self.sp] = JsValue::from_obj(p);
                        self.sp += 1;
                        return CallOutcome::Returned;
                    };
                    if let (B_ASYNC_GEN_RETURN, Some(p)) = (id, arg_val.as_obj()) {
                        // Reading `constructor` of a promise can run code or fail. The hook does it and calls back.
                        let waiting = matches!(self.heap.get(gen), HeapObj::Generator(g)
                            if g.async_promise.is_none() && g.state == GEN_SUSPENDED_YIELD && g.delegate.is_none());
                        if waiting && matches!(self.heap.get(p), HeapObj::Promise(_)) && !self.is_plain_promise(p) {
                            if let Some(hook) = self.root_hook("[returnToYield]") {
                                if arg_count < 2 || self.stack[arg_start + 1] != JsValue::from_obj(hook) {
                                    return self.invoke_callable(JsValue::from_obj(hook), this_val, arg_start, 1, ret_dst, INVOKE_APPLY, false);
                                }
                            }
                        }
                    }
                    if is_async && kind == GEN_RESUME_RETURN && arg_val.is_obj() {
                        if let HeapObj::Generator(g) = self.heap.get_mut(gen) {
                            if g.async_promise.is_none() && matches!(g.state, GEN_SUSPENDED_START | GEN_COMPLETED) {
                                g.state = GEN_COMPLETED;
                                // There is nothing to run, but the value is still awaited
                                if let Some(hook) = self.root_hook("[awaitReturn]") {
                                    return self.invoke_callable(JsValue::from_obj(hook), JsValue::UNDEFINED, arg_start, 1, ret_dst, INVOKE_APPLY, false);
                                }
                            }
                        }
                    }
                    return self.resume_generator(this_val, kind, arg_val, ret_dst, true);
                }

                // Handle Function.prototype.call / apply non-reentrantly
                // `__vm__.call(fn, thisArg, ...args)`
                if id == B_VM_CALL {
                    let arg = |i: usize| if i < arg_count { self.stack[arg_start + i] } else { JsValue::UNDEFINED };
                    let skip = arg_count.min(2);
                    return self.invoke_callable(arg(0), arg(1), arg_start + skip, arg_count - skip, ret_dst, INVOKE_APPLY, false);
                }
                if id == B_FN_CALL {
                    let target_this = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                    let new_arg_start = arg_start + if arg_count >= 1 { 1 } else { 0 };
                    let new_arg_count = arg_count.saturating_sub(1);
                    return self.invoke_callable(this_val, target_this, new_arg_start, new_arg_count, ret_dst, INVOKE_APPLY, false);
                }
                if id == B_FN_APPLY {
                    let target_this = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                    let mut expanded = Vec::new();
                    if arg_count >= 2 && !self.stack[arg_start + 1].is_nullish() {
                        let Some(ar) = self.stack[arg_start + 1].as_obj() else {
                            return CallOutcome::Throw(make_error_obj(
                                &mut self.heap, &mut self.strings, &self.wk,
                                self.realm.type_error_proto, "TypeError",
                                "CreateListFromArrayLike called on non-object",
                            ));
                        };
                        match self.array_like_args(ar) {
                            Ok(items) => expanded = items,
                            Err(err) => return CallOutcome::Throw(err),
                        }
                    }
                    let new_arg_start = ret_dst;
                    self.ensure_stack(new_arg_start + expanded.len() + 1);
                    for (i, &v) in expanded.iter().enumerate() {
                        self.stack[new_arg_start + i] = v;
                    }
                    self.sp = new_arg_start + expanded.len();
                    return self.invoke_callable(this_val, target_this, new_arg_start, expanded.len(), ret_dst, INVOKE_APPLY, false);
                }

                // Dynamic import / native module graph helpers: B_VM_CALLER_NAME, B_VM_MOD_INFO, B_VM_MOD_SET_STATUS, B_VM_EXEC_MOD_BODY
                if id == B_VM_CALLER_NAME {
                    let name = self.caller_program_name().unwrap_or("").to_string();
                    let name = JsValue::from_str(self.strings.intern_str(&name));
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = name;
                    self.sp += 1;
                    return CallOutcome::Returned;
                }
                if id == B_VM_MOD_INFO {
                    let mid = if arg_count >= 1 { self.stack[arg_start].to_i32_fast() as usize } else { usize::MAX };
                    let out = if let Some(m) = self.modules.get(mid) {
                        let status = m.status;
                        let has_tla = m.has_tla;
                        let deps = [m.eager_deps.clone(), m.async_deps.clone()];
                        let ns = m.namespace.map_or(JsValue::UNDEFINED, JsValue::from_obj);
                        let def_ns = m.deferred_namespace.map_or(JsValue::UNDEFINED, JsValue::from_obj);
                        let err = m.eval_error;
                        let [dep_ref, async_ref] = deps.map(|list| {
                            let elements = list.into_iter().map(|d| JsValue::from_i32(d as i32)).collect();
                            self.heap.alloc(HeapObj::Array(JsArray::from_vec(elements, Some(self.realm.array_proto))))
                        });
                        let mut info = JsArray::new(Some(self.realm.array_proto));
                        info.elements.push(JsValue::from_i32(status as i32));
                        info.elements.push(JsValue::from_bool(has_tla));
                        info.elements.push(JsValue::from_obj(dep_ref));
                        info.elements.push(ns);
                        info.elements.push(def_ns);
                        info.elements.push(err);
                        info.elements.push(JsValue::from_obj(async_ref));
                        JsValue::from_obj(self.heap.alloc(HeapObj::Array(info)))
                    } else {
                        JsValue::UNDEFINED
                    };
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = out;
                    self.sp += 1;
                    return CallOutcome::Returned;
                }
                if id == B_VM_MOD_SET_DEFERRED_NS && arg_count >= 2 {
                    if let Some(m) = self.modules.get_mut(self.stack[arg_start].to_i32_fast() as usize) {
                        m.deferred_namespace = self.stack[arg_start + 1].as_obj();
                    }
                    self.sp = ret_dst + 1;
                    self.stack[ret_dst] = JsValue::UNDEFINED;
                    return CallOutcome::Returned;
                }
                if id == B_VM_MOD_SET_STATUS {
                    let mid = if arg_count >= 1 { self.stack[arg_start].to_i32_fast() as usize } else { usize::MAX };
                    let st = if arg_count >= 2 { self.stack[arg_start + 1].to_i32_fast() as u8 } else { MOD_LINKED };
                    let err = if arg_count >= 3 { self.stack[arg_start + 2] } else { JsValue::UNDEFINED };
                    if let Some(m) = self.modules.get_mut(mid) {
                        m.status = st;
                        if st == MOD_FAILED {
                            m.eval_error = err;
                        }
                    }
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::UNDEFINED;
                    self.sp += 1;
                    return CallOutcome::Returned;
                }
                if id == B_VM_EXEC_MOD_BODY {
                    let mid = if arg_count >= 1 { self.stack[arg_start].to_i32_fast() as usize } else { usize::MAX };
                    let Some((m_prog_id, m_body_off, m_scope, m_has_tla)) = self.modules.get(mid).map(|m| {
                        (m.prog_id, m.body_offset, m.module_scope.unwrap_or(m.module_env), m.has_tla)
                    }) else {
                        self.sp = ret_dst;
                        self.ensure_stack(self.sp + 1);
                        self.stack[self.sp] = JsValue::UNDEFINED;
                        self.sp += 1;
                        return CallOutcome::Returned;
                    };
                    if m_has_tla {
                        let result_promise = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                        let gen_ref = self.heap.alloc(HeapObj::Generator(JsGenerator {
                            state: GEN_SUSPENDED_START,
                            prog_id: m_prog_id,
                            pc: m_body_off,
                            scope: m_scope,
                            this_val: JsValue::UNDEFINED,
                            callee: JsValue::UNDEFINED,
                            strict: true,
                            saved_args: Vec::new(),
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
                        }));
                        return self.resume_generator(JsValue::from_obj(gen_ref), GEN_RESUME_NEXT, JsValue::UNDEFINED, ret_dst, false);
                    }
                    self.frames.push(CallFrame {
                        kind: FrameType::ModuleEval(mid as u32),
                        prog_id: self.prog_id,
                        pc: self.pc,
                        scope: self.scope,
                        arg_base: self.arg_base,
                        arg_count: self.arg_count,
                        ret_dst,
                        restore_sp: ret_dst + 1,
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
                    self.prog_id = m_prog_id;
                    self.pc = m_body_off;
                    self.scope = m_scope;
                    self.arg_base = 0;
                    self.arg_count = 0;
                    self.is_top_level = false;
                    self.is_eval = false;
                    self.this_val = JsValue::UNDEFINED;
                    self.callee = JsValue::UNDEFINED;
                    self.invoke_type = INVOKE_APPLY;
                    self.strict = true;
                    self.try_base = self.try_frames.len();
                    self.sp = ret_dst;
                    return CallOutcome::EnteredFrame;
                }

                // Sloppy functions do not tell who called them
                if id == crate::builtins::B_THROW_TYPE_ERROR && this_val.as_obj().map_or(false, |r| self.is_legacy_function(r)) {
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::UNDEFINED;
                    self.sp += 1;
                    return CallOutcome::Returned;
                }

                // Handle B_FN_PROTO_TO_STRING lazily via static per-program source span table
                if id == B_FN_PROTO_TO_STRING {
                    if let Some(r) = this_val.as_obj() {
                        let lookup = match self.heap.get(r) {
                            HeapObj::Fn(f) if !f.is_builtin => Some((f.prog_id, f.entry)),
                            HeapObj::NativeFn(nf) if nf.id == B_DEFAULT_CLASS_CTOR => self.heap.class_ext(r).and_then(|c| c.site),
                            _ => None,
                        };
                        if let Some((pid, offset)) = lookup {
                            if let Some(sr) = self.lookup_fn_source(pid, offset) {
                                self.sp = ret_dst;
                                self.ensure_stack(self.sp + 1);
                                self.stack[self.sp] = JsValue::from_str(sr);
                                self.sp += 1;
                                return CallOutcome::Returned;
                            }
                        }
                    }
                }

                // is a RegExp and flags is undefined and pattern.constructor === RegExp, return pattern.
                if id == B_REGEXP_CTOR && invoke_type != INVOKE_CONSTRUCT && arg_count >= 1 {
                    let pat = self.stack[arg_start];
                    let flags_undef = arg_count < 2 || self.stack[arg_start + 1].is_undefined();
                    if flags_undef {
                        if let Some(pr) = pat.as_obj() {
                            if matches!(self.heap.get(pr), HeapObj::RegExp(_)) {
                                if let Ok(PropGet::Value(ctor)) = self.get_property_or_env(pat, JsValue::from_str(self.wk.constructor)) {
                                    if ctor == JsValue::from_obj(cr) {
                                        self.sp = ret_dst;
                                        self.ensure_stack(self.sp + 1);
                                        self.stack[self.sp] = pat;
                                        self.sp += 1;
                                        return CallOutcome::Returned;
                                    }
                                }
                            }
                        }
                    }
                }

                // Handle B_ITER_NEXT with slow-path getter/Proxy support for Array iterators
                if id == crate::builtins::B_VM_IS_CONSTRUCTOR {
                    let out = arg_count >= 1 && self.is_constructor_val(self.stack[arg_start]);
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::from_bool(out);
                    self.sp += 1;
                    return CallOutcome::Returned;
                }
                if id == crate::builtins::B_VM_CONSTRUCT_WITH {
                    // constructWith(F, args, newTarget, proto) with a JS function F that creates its own instance
                    let given: Vec<JsValue> = self.stack[arg_start..arg_start + arg_count].to_vec();
                    let &[f, list, new_target, proto] = given.as_slice() else { unreachable!() };
                    let call_args = match list.as_obj().map(|r| self.array_like_args(r)) {
                        Some(Ok(items)) => items,
                        Some(Err(err)) => return CallOutcome::Throw(err),
                        None => Vec::new(),
                    };
                    let new_start = self.sp;
                    self.ensure_stack(new_start + call_args.len() + 2);
                    self.stack[new_start..new_start + call_args.len()].copy_from_slice(&call_args);
                    self.sp = new_start + call_args.len();
                    self.pending_new_target = Some(new_target);
                    self.pending_instance_proto = proto.as_obj();
                    return self.invoke_callable(f, JsValue::UNDEFINED, new_start, call_args.len(), ret_dst, INVOKE_CONSTRUCT, false);
                }
                if matches!(id, B_VM_NEW_REALM | B_VM_REALM_HOOK | B_VM_COMPILE_INFO) {
                    let arg = |i: usize| if i < arg_count { self.stack[arg_start + i] } else { JsValue::UNDEFINED };
                    let out = match (id, arg(0).as_obj()) {
                        (B_VM_NEW_REALM, _) if self.realms.len() < u16::MAX as usize => Ok(self.create_realm()),
                        (B_VM_NEW_REALM, _) => Err("Too many realms"),
                        (B_VM_COMPILE_INFO, _) => {
                            let n = if arg(0) == JsValue::ZERO { self.compile_requests } else { self.compile_failed };
                            Ok(JsValue::from_f64(n as f64))
                        }
                        (_, Some(f)) if self.is_revoked_function(f) => Err("Cannot use a proxy that has been revoked"),
                        (_, Some(f)) => {
                            let realm = self.function_realm_id(f);
                            let root = if realm == self.cur_realm_id { self.root_env } else { self.realms[realm as usize].root_env };
                            Ok(self.heap.env_resolve_opt(root, arg(1).as_str_unchecked()).map_or(JsValue::UNDEFINED, |(env, slot)| self.heap.get_env(env).get_slot(slot)))
                        }
                        _ => Ok(JsValue::UNDEFINED),
                    };
                    let out = match out {
                        Ok(v) => v,
                        Err(msg) => return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", msg)),
                    };
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = out;
                    self.sp += 1;
                    return CallOutcome::Returned;
                }
                if id == crate::builtins::B_VM_REALM_PROTO {
                    let nt = if arg_count >= 1 { self.stack[arg_start].as_obj() } else { None };
                    let def = if arg_count >= 2 { self.stack[arg_start + 1] } else { JsValue::UNDEFINED };
                    if nt.map_or(false, |nt| self.is_revoked_function(nt)) {
                        return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot use a proxy that has been revoked as a constructor"));
                    }
                    let out = match (nt, def.as_obj()) {
                        (Some(nt), Some(d)) => JsValue::from_obj(self.realm_counterpart(d, self.function_realm_id(nt))),
                        _ => def,
                    };
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = out;
                    self.sp += 1;
                    return CallOutcome::Returned;
                }
                if matches!(
                    id,
                    B_ITER_NEXT
                        | crate::builtins::B_MAP_ITER_NEXT
                        | crate::builtins::B_SET_ITER_NEXT
                        | crate::builtins::B_STRING_ITER_NEXT
                ) {
                    use crate::builtins::{B_MAP_ITER_NEXT, B_SET_ITER_NEXT};
                    let ok = match this_val.as_obj().map(|r| self.heap.get(r)) {
                        Some(HeapObj::Iterator(it)) => match (&it.kind, id) {
                            (_, B_ITER_NEXT) => true,
                            (JsIterKind::Map(_) | JsIterKind::MapKeys(_) | JsIterKind::MapValues(_), i) => i == B_MAP_ITER_NEXT,
                            (JsIterKind::Set(_) | JsIterKind::SetEntries(_), i) => i == B_SET_ITER_NEXT,
                            (JsIterKind::String(_), i) => i != B_MAP_ITER_NEXT && i != B_SET_ITER_NEXT,
                            _ => false,
                        },
                        _ => false,
                    };
                    if !ok {
                        return CallOutcome::Throw(make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Iterator next called on incompatible receiver",
                        ));
                    }
                    return self.invoke_builtin_iter_next(this_val, ret_dst);
                }

                // Handle callback-taking Array.prototype methods non-reentrantly
                if matches!(
                    id,
                    B_ARRAY_MAP
                        | B_ARRAY_FILTER
                        | B_ARRAY_REDUCE
                        | B_ARRAY_FOR_EACH
                        | B_ARRAY_SOME
                        | B_ARRAY_EVERY
                        | B_ARRAY_FIND
                        | B_ARRAY_FIND_INDEX
                ) {
                    return self.start_array_callback(id, this_val, arg_start, arg_count, ret_dst);
                }

                // Leaf native builtin
                self.arg_scratch.clear();
                self.arg_scratch.extend_from_slice(&self.stack[arg_start..arg_start + arg_count]);
                let args = core::mem::take(&mut self.arg_scratch);
                let res = call_leaf_builtin(
                    id,
                    this_val,
                    &args,
                    &mut self.heap,
                    &mut self.strings,
                    &mut self.symbols,
                    &self.wk,
                    &self.realm,
                );
                self.arg_scratch = args;
                self.count_native_work(this_val, &res);
                if let (Ok(v), B_ERROR_CTOR..=B_AGGREGATE_ERROR_CTOR) = (&res, id) {
                    self.note_error(*v);
                }
                match res {
                    Ok(v) => {
                        let final_v = if invoke_type == INVOKE_CONSTRUCT {
                            match id {
                                B_NUMBER_CTOR => JsValue::from_obj(self.heap.alloc(HeapObj::Object(
                                    JsObject::new_boxed(Some(self.realm.number_proto), v),
                                ))),
                                B_STRING_CTOR => {
                                    if !self.arg_scratch.is_empty() && self.arg_scratch[0].is_sym() {
                                        let err = make_error_obj(
                                            &mut self.heap, &mut self.strings, &self.wk,
                                            self.realm.type_error_proto, "TypeError",
                                            "Cannot convert a Symbol value to a string",
                                        );
                                        return CallOutcome::Throw(err);
                                    }
                                    let mut obj = JsObject::new_boxed(Some(self.realm.string_proto), v);
                                    if v.is_str() {
                                        let units = self.strings.get(v.as_str_unchecked()).to_utf16();
                                        let len = units.len();
                                        for (i, &u) in units.iter().enumerate() {
                                            let k = PropKey::Str(self.strings.intern_str(&i.to_string()));
                                            let ch = self.strings.intern_utf16(&[u]);
                                            prop_list_define(&mut obj.props, k, PropDesc {
                                                kind: PropKind::Data { value: JsValue::from_str(ch), writable: false },
                                                enumerable: true,
                                                configurable: false,
                                            });
                                        }
                                        prop_list_define(&mut obj.props, PropKey::Str(self.wk.length), PropDesc {
                                            kind: PropKind::Data { value: JsValue::from_number(len as f64), writable: false },
                                            enumerable: false,
                                            configurable: false,
                                        });
                                    }
                                    JsValue::from_obj(self.heap.alloc(HeapObj::Object(obj)))
                                }
                                B_BOOLEAN_CTOR => JsValue::from_obj(self.heap.alloc(HeapObj::Object(
                                    JsObject::new_boxed(Some(self.realm.boolean_proto), v),
                                ))),
                                _ => v,
                            }
                        } else {
                            v
                        };
                        self.sp = ret_dst;
                        self.ensure_stack(self.sp + 1);
                        self.stack[self.sp] = final_v;
                        self.sp += 1;
                        CallOutcome::Returned
                    }
                    Err(err) => CallOutcome::Throw(err),
                }
    }
}
