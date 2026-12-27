//! Objects and literals

use super::*;

impl Vm {
    /// `delete`, `in`, `instanceof` and conversions of objects
    pub(super) fn op_object(&mut self, op: i32) -> StepResult {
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
                op::INSTANCE_OF => {
                    sp -= 1;
                    let right = self.stack[sp];
                    let left = self.stack[sp - 1];
                    if !right.is_obj() {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Right-hand side of 'instanceof' is not an object",
                        );
                        handle_throw!(err);
                    }
                    let ic = InstanceOfCont {
                        left,
                        right,
                        calling_method: false,
                        ret_slot: sp - 1,
                        next_pc: pc,
                        caller: Caller { scope, ..self.save_caller() },
                    };
                    let slot = sp - 1;
                    let (getter, recv, argc) = match self.get_property_or_env(right, JsValue::from_sym(SYM_HAS_INSTANCE)) {
                        Err(err) => handle_throw!(err),
                        Ok(PropGet::Getter(getter, recv)) => (getter, recv, 0),
                        Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver, .. }) => {
                            self.ensure_stack(slot + 4);
                            self.stack[slot] = JsValue::from_obj(target);
                            self.stack[slot + 1] = key;
                            self.stack[slot + 2] = receiver;
                            (trap, JsValue::from_obj(handler), 3)
                        }
                        other => {
                            let method = if let Ok(PropGet::Value(v)) = other { v } else { JsValue::UNDEFINED };
                            sync_to_self!();
                            self.advance_instanceof(ic, method);
                            sync_from_self!();
                            continue;
                        }
                    };
                    sync_to_self!();
                    self.sp = slot + argc;
                    let saved_flen = self.frames.len();
                    let saved_glen = self.gen_callers.len();
                    match self.invoke_callable(JsValue::from_obj(getter), recv, slot, argc, slot, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame => {
                            let cidx = self.continuations.len();
                            self.continuations.push(NativeContinuation::InstanceOfCheck(ic));
                            self.attach_continuation(saved_flen, saved_glen, cidx);
                            sync_from_self!();
                        }
                        CallOutcome::Returned => {
                            let method = self.stack[slot];
                            self.advance_instanceof(ic, method);
                            sync_from_self!();
                        }
                        CallOutcome::Throw(err) => handle_throw!(err),
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                    }
                }
                op::B_IN => {
                    let right = self.stack[sp - 1];
                    let left = self.stack[sp - 2];
                    let Some(rr) = right.as_obj() else {
                        sp -= 2;
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Cannot use 'in' operator to search in non-object",
                        );
                        handle_throw!(err);
                    };
                    if let Some(br) = left.as_obj() {
                        if let HeapObj::PrivateBrand(pb) = self.heap.get(br) {
                            sp -= 1;
                            let has = pb.entries.get(rr.0).is_some();
                            self.stack[sp - 1] = JsValue::from_bool(has);
                            continue;
                        }
                        sync_to_self!();
                        match self.coerce_object_at(sp - 2, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 1;
                    let left = self.stack[sp - 1];
                    if let Some(idx) = self.typed_array_key(left) {
                        // A typed array that this inherits from has the last word about an index
                        let k = self.to_property_key(left);
                        if let Some(ta) = self.inherited_typed_array(rr, k) {
                            let has = idx.is_some_and(|i| i < self.typed_array_len(ta));
                            self.stack[sp - 1] = JsValue::from_bool(has);
                            continue;
                        }
                    }
                    let proxy_in_target = if matches!(self.heap.get(rr), HeapObj::Proxy(_)) {
                        Some(rr)
                    } else {
                        let k_probe = self.to_property_key(left);
                        let has_own = self.heap.own_props(rr).map_or(false, |p| prop_list_get(p, k_probe).is_some())
                            || self.exotic_own_prop(rr, k_probe).is_some()
                            // A typed array never looks further for an index
                            || matches!(self.heap.get(rr), HeapObj::TypedArray(_)) && self.typed_array_key(left).is_some();
                        if !has_own { self.find_proto_proxy(rr, k_probe) } else { None }
                    };
                    if let Some(pr) = proxy_in_target {
                        let hook_name = self.strings.intern_str("[proxyHas]");
                        let hook_fn = self
                            .heap
                            .env_resolve_opt(self.root_env, hook_name)
                            .map(|(er, slot)| self.heap.get_env(er).get_slot(slot))
                            .unwrap_or(JsValue::UNDEFINED);
                        if hook_fn.is_obj() {
                            let ret_dst = sp - 1;
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 3);
                            self.stack[arg_start] = JsValue::from_obj(pr);
                            self.stack[arg_start + 1] = left;
                            sp = arg_start + 2;
                            sync_to_self!();
                            match self.invoke_callable(hook_fn, JsValue::UNDEFINED, arg_start, 2, ret_dst, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                            continue;
                        }
                    }
                    let has = match self.heap.get(rr) {
                        HeapObj::Array(a) => {
                            if let Some(idx) = self.parse_array_index(left) {
                                if a.get_present(idx).is_some() {
                                    true
                                } else {
                                    let k = self.to_property_key(left);
                                    self.lookup_proto_prop(Some(rr), k).is_some()
                                }
                            } else {
                                let k = self.to_property_key(left);
                                k == PropKey::Str(self.wk.length) || self.lookup_proto_prop(Some(rr), k).is_some()
                            }
                        }
                        HeapObj::TypedArray(t) => {
                            if let Some(idx) = self.typed_array_key(left) {
                                t.effective_length(&self.heap).map_or(false, |len| idx.map_or(false, |i| i < len))
                            } else {
                                let k = self.to_property_key(left);
                                self.lookup_proto_prop(Some(rr), k).is_some()
                            }
                        }
                        HeapObj::Object(o) if o.primitive.and_then(|pv| pv.as_str()).is_some() => {
                            let sr = o.primitive.unwrap().as_str().unwrap();
                            if let Some(idx) = self.parse_array_index(left) {
                                if idx < self.strings.len_of(sr) {
                                    true
                                } else {
                                    let k = self.to_property_key(left);
                                    self.lookup_proto_prop(Some(rr), k).is_some()
                                }
                            } else {
                                let k = self.to_property_key(left);
                                k == PropKey::Str(self.wk.length) || self.lookup_proto_prop(Some(rr), k).is_some()
                            }
                        }
                        _ => {
                            let k = self.to_property_key(left);
                            let mns_has = if let PropKey::Str(ksr) = k {
                                match self.heap.get(rr) {
                                    HeapObj::Object(o) => o.module_ns.as_ref().map_or(false, |mns| mns.iter().any(|(en, _, _)| *en == ksr)),
                                    _ => false,
                                }
                            } else {
                                false
                            };
                            mns_has || self.lookup_proto_prop(Some(rr), k).is_some()
                        }
                    };
                    self.stack[sp - 1] = JsValue::from_bool(has);
                }
                op::DELETE => {
                    let target_peek = self.stack[sp - 2];
                    if target_peek.is_nullish() {
                        sp -= 2;
                        let err = make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Cannot convert undefined or null to object",
                        );
                        handle_throw!(err);
                    }
                    if target_peek.as_obj().map_or(false, |r| matches!(self.heap.get(r), HeapObj::SuperRef(_))) {
                        sp -= 2;
                        let err = make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.reference_error_proto, "ReferenceError",
                            "Unsupported reference to 'super'",
                        );
                        handle_throw!(err);
                    }
                    let is_env = target_peek.as_obj().map_or(false, |r| matches!(self.heap.get(r), HeapObj::Env(_)));
                    if !is_env && self.is_coercible_key(self.stack[sp - 1]) {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 1, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    if let (true, Some(r)) = (is_env, target_peek.as_obj()) {
                        let name = self.to_str_key(self.stack[sp - 1]);
                        if self.meets_with_object(r, name) {
                            // Find the object like any other use of the name does. Then this instruction runs again.
                            let wu = WithUnscopablesCont {
                                wo: r,
                                name,
                                env_parent: None,
                                stage: WithStage::HasBinding,
                                lookup_for: WithUse::ResolveScope,
                                update_op: None,
                                set_val: JsValue::UNDEFINED,
                                set_result_val: JsValue::UNDEFINED,
                                ret_dst: sp - 2,
                                next_pc: op_pc,
                                caller: Caller { scope, ..self.save_caller() },
                            };
                            pc = op_pc;
                            sync_to_self!();
                            self.continue_resolve_scope(Some(r), wu);
                            sync_from_self!();
                            if !self.last_error.is_undefined() {
                                let err = self.last_error;
                                self.last_error = JsValue::UNDEFINED;
                                return StepResult::Thrown(err);
                            }
                            continue;
                        }
                    }
                    sp -= 2;
                    let mut target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let mut ok = true;
                    if let Some(found) = target.as_obj().and_then(|r| match self.heap.get(r) {
                        HeapObj::Env(e) if e.parent.is_none() => e.with_obj,
                        _ => None,
                    }) {
                        target = JsValue::from_obj(found);
                    }
                    if let Some(mut r) = target.as_obj() {
                        if matches!(self.heap.get(r), HeapObj::SuperRef(_)) {
                            let err = make_error_obj(
                                &mut self.heap, &mut self.strings, &self.wk,
                                self.realm.reference_error_proto, "ReferenceError",
                                "Unsupported reference to 'super'",
                            );
                            handle_throw!(err);
                        }
                        if matches!(self.heap.get(r), HeapObj::Proxy(_)) {
                            let hook_name = self.strings.intern_str("[proxyDelete]");
                            let hook_fn = self
                                .heap
                                .env_resolve_opt(self.root_env, hook_name)
                                .map(|(er, slot)| self.heap.get_env(er).get_slot(slot))
                                .unwrap_or(JsValue::UNDEFINED);
                            if hook_fn.is_obj() {
                                let arg_start = sp;
                                self.ensure_stack(arg_start + 4);
                                self.stack[arg_start] = target;
                                self.stack[arg_start + 1] = key;
                                self.stack[arg_start + 2] = JsValue::from_bool(self.strict);
                                sp = arg_start + 3;
                                sync_to_self!();
                                match self.invoke_callable(hook_fn, JsValue::UNDEFINED, arg_start, 3, arg_start, INVOKE_APPLY, false) {
                                    CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                }
                                continue;
                            }
                        }
                        if let HeapObj::Proxy(px) = self.heap.get(r) {
                            let (pt, ph_opt) = (px.target, px.handler);
                            let Some(ph) = ph_opt else {
                                let err = make_error_obj(
                                    &mut self.heap, &mut self.strings, &self.wk,
                                    self.realm.type_error_proto, "TypeError",
                                    "Cannot perform 'deleteProperty' on a proxy that has been revoked",
                                );
                                handle_throw!(err);
                            };
                            let k_del = self.strings.intern_str("deleteProperty");
                            let trap_opt = self.lookup_proto_prop(Some(ph), PropKey::Str(k_del)).and_then(|d| match d.kind {
                                PropKind::Data { value, .. } if !value.is_nullish() => value.as_obj(),
                                _ => None,
                            });
                            if let Some(trap) = trap_opt {
                                let pk = if key.is_sym() { key } else { JsValue::from_str(self.to_str_key(key)) };
                                let arg_start = sp;
                                self.ensure_stack(arg_start + 3);
                                self.stack[arg_start] = JsValue::from_obj(pt);
                                self.stack[arg_start + 1] = pk;
                                sp = arg_start + 2;
                                sync_to_self!();
                                match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(ph), arg_start, 2, arg_start, INVOKE_APPLY, false) {
                                    CallOutcome::EnteredFrame | CallOutcome::Returned => {
                                        sync_from_self!();
                                        continue;
                                    }
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                }
                            }
                            r = pt;
                        }
                        match self.heap.get(r) {
                            HeapObj::Env(_) => {
                                let name = self.to_str_key(key);
                                let mut cur = Some(r);
                                let mut resolved = false;
                                while let Some(er) = cur {
                                    if let Some(ind) = &self.heap.get_env(er).indirect {
                                        if ind.iter().any(|(ln, _, _)| *ln == name) {
                                            ok = false;
                                            resolved = true;
                                            break;
                                        }
                                    }
                                    if let Some(slot) = self.heap.get_env(er).resolve_index(name) {
                                        let flags = self.heap.get_env(er).get_flag(slot);
                                        if er == self.root_env && (flags & SLOT_VAR) != 0 {
                                            ok = self.delete_global(name);
                                        } else if (flags & SLOT_DELETABLE) != 0 {
                                            self.heap.get_env_mut(er).delete_slot(slot);
                                            ok = true;
                                        } else if er == self.realm.root_env
                                            && (flags & (SLOT_VAR | SLOT_LEXICAL | SLOT_FUNC_DECL)) == 0
                                        {
                                            if let Some(props) = self.heap.own_props_mut(self.realm.global_obj) {
                                                ok = prop_list_delete(props, PropKey::Str(name));
                                            }
                                        } else {
                                            ok = false;
                                        }
                                        resolved = true;
                                        break;
                                    }
                                    cur = self.heap.get_env(er).parent;
                                }
                                if !resolved {
                                    if let Some(props) = self.heap.own_props_mut(self.realm.global_obj) {
                                        ok = prop_list_delete(props, PropKey::Str(name));
                                    } else {
                                        ok = true;
                                    }
                                }
                            }
                            HeapObj::Array(_) => {
                                if let Some(idx) = self.parse_array_index(key) {
                                    let k_idx = PropKey::Str(self.strings.intern_str(&idx.to_string()));
                                    if let Some(props) = self.heap.own_props_mut(r) {
                                        ok = prop_list_delete(props, k_idx);
                                    }
                                    if ok {
                                        if let HeapObj::Array(arr) = self.heap.get_mut(r) {
                                            arr.clear(idx);
                                        }
                                    }
                                } else {
                                    let k = self.to_property_key(key);
                                    if k == PropKey::Str(self.wk.length) {
                                        ok = false;
                                    } else if let Some(props) = self.heap.own_props_mut(r) {
                                        ok = prop_list_delete(props, k);
                                    }
                                }
                            }
                            HeapObj::TypedArray(_) if self.typed_array_key(key).is_some() => {
                                ok = self.typed_array_key(key).flatten().map_or(true, |i| i >= self.typed_array_len(r));
                            }
                            _ => {
                                let k = self.to_property_key(key);
                                let mns_del = if let PropKey::Str(ksr) = k {
                                    match self.heap.get(r) {
                                        HeapObj::Object(o) => o.module_ns.as_ref().map(|mns| !mns.iter().any(|(en, _, _)| *en == ksr)),
                                        _ => None,
                                    }
                                } else {
                                    None
                                };
                                if let Some(mns_ok) = mns_del {
                                    ok = mns_ok;
                                } else {
                                    if let (true, PropKey::Str(name)) = (r == self.realm.global_obj, k) {
                                        ok = self.delete_global(name);
                                    } else if let Some(props) = self.heap.own_props_mut(r) {
                                        ok = prop_list_delete(props, k);
                                    }
                                    if ok {
                                        if let HeapObj::Object(o) = self.heap.get_mut(r) {
                                            if let Some(ma) = &mut o.mapped_args {
                                                ma.1.retain(|(pk, _)| *pk != k);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if !ok && self.strict {
                        let err = make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Cannot delete property",
                        );
                        handle_throw!(err);
                    }
                    self.stack[sp] = JsValue::from_bool(ok);
                    sp += 1;
                }
                op::MAKE_SUPER_REFERENCE => {
                    let prop_key = self.stack[sp - 1];
                    let actual_this = self.stack[sp - 2];
                    let home_obj = self
                        .callee
                        .as_obj()
                        .and_then(|r| match self.heap.get(r) {
                            HeapObj::Fn(f) => f.home_object,
                            _ => None,
                        })
                        .or_else(|| {
                            self.heap
                                .env_resolve_opt(scope, self.wk.special_super_home)
                                .and_then(|(er, slot)| self.heap.get_env(er).get_slot(slot).as_obj())
                        });
                    let home_proto = home_obj.and_then(|h| self.heap.proto_of(h));
                    let sr = self.heap.alloc(HeapObj::SuperRef(JsSuperRef {
                        receiver: actual_this,
                        proto: home_proto,
                    }));
                    self.stack[sp - 2] = JsValue::from_obj(sr);
                    self.stack[sp - 1] = prop_key;
                }
                // ES262 ToString for template literal substitutions: ToPrimitive(..., "string")
                op::TO_STRING => {
                    let v = self.stack[sp - 1];
                    if v.is_obj() {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 1, "string", op_pc) {
                            CoerceOutcome::Ready => {
                                sync_from_self!();
                                let p = self.stack[sp - 1];
                                if p.is_sym() {
                                    let err = make_error_obj(
                                        &mut self.heap, &mut self.strings, &self.wk,
                                        self.realm.type_error_proto, "TypeError",
                                        "Cannot convert a Symbol value to a string",
                                    );
                                    handle_throw!(err);
                                }
                                let sr = value_to_string(p, &self.heap, &mut self.strings, &self.wk);
                                self.stack[sp - 1] = JsValue::from_str(sr);
                            }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    } else if v.is_sym() {
                        let err = make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Cannot convert a Symbol value to a string",
                        );
                        handle_throw!(err);
                    } else if !v.is_str() {
                        let sr = value_to_string(v, &self.heap, &mut self.strings, &self.wk);
                        self.stack[sp - 1] = JsValue::from_str(sr);
                    }
                }
                op::REQUIRE_OBJECT_COERCIBLE | op::REQUIRE_ITERATOR_RESULT => {
                    let v = self.stack[sp - 1];
                    let problem = if op == op::REQUIRE_OBJECT_COERCIBLE {
                        v.is_nullish().then_some("Cannot convert undefined or null to object")
                    } else {
                        (!v.is_obj()).then_some("Iterator result is not an object")
                    };
                    if let Some(msg) = problem {
                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", msg);
                        handle_throw!(err);
                    }
                }
                _ => unreachable!(),
            }
        }
    }

    /// Object, array, template and regular expression literals, and rest elements
    pub(super) fn op_literal(&mut self, op: i32) -> StepResult {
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
                op::OBJECT_REST => {
                    sp -= 1;
                    let excl_count = self.stack[sp].to_i32_fast() as usize;
                    let mut excluded = Vec::with_capacity(excl_count);
                    for _ in 0..excl_count {
                        sp -= 1;
                        excluded.push(self.to_property_key(self.stack[sp]));
                    }
                    let src = self.stack[sp - 1];
                    let mut out = JsObject::new(Some(self.realm.object_proto));
                    if src.is_str() {
                        let sr = src.as_str_unchecked();
                        let units: Vec<u16> = self.strings.get(sr).to_utf16();
                        for (i, u) in units.into_iter().enumerate() {
                            let k = PropKey::Str(self.strings.intern_str(&i.to_string()));
                            if !crate::limits::scanned(&excluded).contains(&k) {
                                let ch = JsValue::from_str(self.strings.intern_utf16(&[u]));
                                prop_list_set_data(&mut out.props, k, ch);
                            }
                        }
                    } else if let Some(sr) = src.as_obj() {
                        // Only plain data properties can be copied here. The rest may run code, or is not in the property list.
                        let is_plain = match self.heap.get(sr) {
                            HeapObj::Object(o) => o.primitive.is_none() && o.mapped_args.is_none() && o.module_ns.is_none()
                                && o.props.iter().all(|(_, d)| matches!(d.kind, PropKind::Data { .. })),
                            _ => false,
                        };
                        let hook = if is_plain { None } else { self.root_hook("[objectRest]") };
                        if let Some(hook) = hook {
                            let names = excluded.iter().map(|&k| match k {
                                PropKey::Str(s) => JsValue::from_str(s),
                                PropKey::Sym(s) => JsValue::from_sym(s),
                            });
                            let names = JsArray::from_vec(names.collect(), Some(self.realm.array_proto));
                            let names = self.heap.alloc(HeapObj::Array(names));
                            self.ensure_stack(sp + 2);
                            self.stack[sp] = src;
                            self.stack[sp + 1] = JsValue::from_obj(names);
                            let (args, dst) = (sp, sp - 1);
                            sp += 2;
                            sync_to_self!();
                            match self.invoke_callable(JsValue::from_obj(hook), JsValue::UNDEFINED, args, 2, dst, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                            continue;
                        }
                        if let Some(props) = self.heap.own_props(sr).cloned() {
                            // ES262 OrdinaryOwnPropertyKeys: ascending canonical array indices -> string keys -> symbol keys
                            let mut idx_props: Vec<(u32, PropKey, PropDesc)> = Vec::new();
                            let mut str_props: Vec<(PropKey, PropDesc)> = Vec::new();
                            let mut sym_props: Vec<(PropKey, PropDesc)> = Vec::new();
                            crate::limits::copied(props.len());
                            for (k, d) in props {
                                match k {
                                    PropKey::Str(ksr) => match self.strings.get(ksr).array_index() {
                                        Some(n) => idx_props.push((n as u32, k, d)),
                                        None => str_props.push((k, d)),
                                    },
                                    PropKey::Sym(_) => sym_props.push((k, d)),
                                }
                            }
                            idx_props.sort_by_key(|(n, _, _)| *n);
                            for (k, d) in idx_props.into_iter().map(|(_, k, d)| (k, d)).chain(str_props).chain(sym_props) {
                                if d.enumerable && !crate::limits::scanned(&excluded).contains(&k) {
                                    match d.kind {
                                        PropKind::Data { value, .. } => {
                                            prop_list_set_data(&mut out.props, k, value);
                                        }
                                        PropKind::Accessor { .. } => {}
                                    }
                                }
                            }
                        }
                    }
                    let out_ref = self.heap.alloc(HeapObj::Object(out));
                    self.stack[sp - 1] = JsValue::from_obj(out_ref);
                }
                op::OBJECT_SPREAD => {
                    sp -= 1;
                    let src = self.stack[sp];
                    let target = self.stack[sp - 1];
                    if !src.is_nullish() {
                        let fast_plain = src.as_obj().map_or(false, |sr| match self.heap.get(sr) {
                            HeapObj::Object(o) => o
                                .props
                                .iter()
                                .all(|(_, d)| !d.enumerable || matches!(d.kind, PropKind::Data { .. })),
                            _ => false,
                        });
                        if fast_plain {
                            if let (Some(tr), Some(sr)) = (target.as_obj(), src.as_obj()) {
                                let copied: Vec<(PropKey, JsValue)> = match self.heap.get(sr) {
                                    HeapObj::Object(o) => o
                                        .props
                                        .iter()
                                        .filter(|(_, d)| d.enumerable)
                                        .filter_map(|(k, d)| match d.kind {
                                            PropKind::Data { value, .. } => Some((*k, value)),
                                            _ => None,
                                        })
                                        .collect(),
                                    _ => Vec::new(),
                                };
                                crate::limits::copied(copied.len());
                                if let Some(props) = self.heap.own_props_mut(tr) {
                                    for (k, v) in copied {
                                        prop_list_define(props, k, PropDesc::data(v));
                                    }
                                }
                            }
                        } else {
                            let hook_name = self.strings.intern_str("[copyDataProps]");
                            let hook_fn = self
                                .heap
                                .env_resolve_opt(self.root_env, hook_name)
                                .map(|(er, slot)| self.heap.get_env(er).get_slot(slot))
                                .unwrap_or(JsValue::UNDEFINED);
                            if hook_fn.is_obj() {
                                let ret_dst = sp - 1;
                                let arg_start = sp;
                                self.ensure_stack(arg_start + 3);
                                self.stack[arg_start] = target;
                                self.stack[arg_start + 1] = src;
                                sp = arg_start + 2;
                                sync_to_self!();
                                match self.invoke_callable(hook_fn, JsValue::UNDEFINED, arg_start, 2, ret_dst, INVOKE_APPLY, false) {
                                    CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                }
                            }
                        }
                    }
                }
                op::REGEXP_LITERAL => {
                    sp -= 2;
                    let src_sr = value_to_string(self.stack[sp], &self.heap, &mut self.strings, &self.wk);
                    let flg_sr = value_to_string(self.stack[sp + 1], &self.heap, &mut self.strings, &self.wk);
                    let src_s = self.strings.get(src_sr).to_utf16();
                    let flg_s = self.strings.get(flg_sr).to_rust_string();
                    match JsRegExp::compile(&src_s, &flg_s, &mut self.strings, Some(self.realm.regexp_proto)) {
                        Ok(re) => {
                            let r = self.heap.alloc(HeapObj::RegExp(re));
                            self.stack[sp] = JsValue::from_obj(r);
                            sp += 1;
                        }
                        Err(msg) => {
                            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.syntax_error_proto, "SyntaxError", &msg);
                            handle_throw!(err);
                        }
                    }
                }
                // Supports String, Array, Set, TypedArray, and custom `[Symbol.iterator]`
                op::ARRAY_SPREAD => {
                    sp -= 1;
                    let iterable = self.stack[sp];
                    let arr_val = self.stack[sp - 1];
                    if let Some(ar) = arr_val.as_obj() {
                        if !iterable.is_nullish() {
                            let fast_items: Option<Vec<JsValue>> = match iterable.as_obj().map(|ir| (ir, self.heap.get(ir))) {
                                Some((ir, HeapObj::Array(src))) if self.is_plain_iterable(ir) => {
                                    // Iteration gives undefined for a hole
                                    let items = src.to_vec();
                                    Some(items.into_iter().map(|v| if v.is_empty() { JsValue::UNDEFINED } else { v }).collect())
                                }
                                _ => None,
                            };
                            if let Some(items) = fast_items {
                                if let HeapObj::Array(dst) = self.heap.get_mut(ar) {
                                    dst.elements.extend(items);
                                }
                            } else {
                                // Custom `[Symbol.iterator]()` protocol
                                let slot = sp;
                                let sc = ArraySpreadCont {
                                    dst_arr: ar,
                                    iterable,
                                    iter_obj: JsValue::UNDEFINED,
                                    next_fn: JsValue::EMPTY,
                                    step_res: JsValue::UNDEFINED,
                                    stage: SpreadStage::Iterator,
                                    slot,
                                    next_pc: pc,
                                    saved_sp: sp,
                                    caller: Caller { scope, ..self.save_caller() },
                                };
                                sync_to_self!();
                                if let Some((sc, method)) = self.read_for_array_spread(sc, iterable, JsValue::from_sym(SYM_ITERATOR), SpreadStage::IteratorMethod) {
                                    self.start_array_spread_with_method(sc, method);
                                }
                                sync_from_self!();
                                if !self.last_error.is_undefined() {
                                    let err = self.last_error;
                                    self.last_error = JsValue::UNDEFINED;
                                    handle_throw!(err);
                                }
                                continue;
                            }
                        } else {
                            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Value is not iterable");
                            handle_throw!(err);
                        }
                    }
                }
                // ES262 GetTemplateObject: per-realm cached, deeply frozen
                op::TEMPLATE_OBJECT => {
                    sp -= 1;
                    let count = self.stack[sp].to_i32_fast() as usize;
                    let cooked_start = sp - count;
                    let raw_start = cooked_start - count;
                    let templates = match self.prog_id {
                        0 => &self.templates,
                        n => &self.extra_programs[n - 1].templates,
                    };
                    if let Some(&(_, _, cached_ref)) = templates
                        .iter()
                        .find(|&&(rid, opc, _)| rid == self.cur_realm_id && opc == op_pc)
                    {
                        sp = raw_start;
                        self.stack[sp] = JsValue::from_obj(cached_ref);
                        sp += 1;
                        continue;
                    }
                    let mut cooked = JsArray::new(Some(self.realm.array_proto));
                    let mut raw = JsArray::new(Some(self.realm.array_proto));
                    cooked.extensible = false;
                    raw.extensible = false;
                    let mut cooked_props = PropList::with_capacity(count + 2);
                    let mut raw_props = PropList::with_capacity(count + 1);
                    for i in 0..count {
                        let cv = self.stack[cooked_start + i];
                        let rv = self.stack[raw_start + i];
                        cooked.elements.push(cv);
                        raw.elements.push(rv);
                        let ik = PropKey::Str(self.strings.intern_str(&i.to_string()));
                        prop_list_define(&mut cooked_props, ik, PropDesc::readonly(cv, true, false));
                        prop_list_define(&mut raw_props, ik, PropDesc::readonly(rv, true, false));
                    }
                    let len_val = JsValue::from_i32(count as i32);
                    prop_list_define(&mut cooked_props, PropKey::Str(self.wk.length), PropDesc::readonly(len_val, false, false));
                    prop_list_define(&mut raw_props, PropKey::Str(self.wk.length), PropDesc::readonly(len_val, false, false));
                    raw.props = Some(Box::new(raw_props));
                    let raw_ref = self.heap.alloc(HeapObj::Array(raw));
                    let raw_key = self.strings.intern_str("raw");
                    prop_list_define(&mut cooked_props, PropKey::Str(raw_key), PropDesc::readonly(JsValue::from_obj(raw_ref), false, false));
                    cooked.props = Some(Box::new(cooked_props));
                    let cooked_ref = self.heap.alloc(HeapObj::Array(cooked));
                    let templates = match self.prog_id {
                        0 => &mut self.templates,
                        n => &mut self.extra_programs[n - 1].templates,
                    };
                    templates.push((self.cur_realm_id, op_pc, cooked_ref));
                    sp = raw_start;
                    self.stack[sp] = JsValue::from_obj(cooked_ref);
                    sp += 1;
                }
                _ => unreachable!(),
            }
        }
    }
}
