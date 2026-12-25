//! The instructions that `step` does not run itself

use super::*;

impl Vm {
    /// Execute the single instruction at `self.pc`, covering every opcode that `step` does not fully handle.
    /// Returns `Yielded` when `step` should go on with the next instruction.
    pub(super) fn step_slow(&mut self) -> StepResult {
        let mut pc = self.pc;
        let mut sp = self.sp;
        let mut scope = self.scope;

        macro_rules! sync_to_self {
            () => {{
                self.pc = pc;
                self.sp = sp;
                self.scope = scope;
            }};
        }

        macro_rules! sync_from_self {
            () => {{
                pc = self.pc;
                sp = self.sp;
                scope = self.scope;
            }};
        }

        // GC safepoint. Only use it where every live value is reachable from `self` (as the
        // first thing in an opcode, or once its operands are consumed): a `StrRef` or `GcRef`
        // held in a Rust local is not a root.
        macro_rules! maybe_gc {
            () => {
                if self.gc_due() {
                    sync_to_self!();
                    self.collect_garbage();
                    if crate::limits::exceeded() {
                        return self.end_slice();
                    }
                }
            };
        }

        macro_rules! handle_throw {
            ($err:expr) => {{
                let err_val = $err;
                sync_to_self!();
                if self.throw_value(err_val) {
                    sync_from_self!();
                    continue;
                } else {
                    self.last_error = err_val;
                    return StepResult::Thrown(err_val);
                }
            }};
        }

        macro_rules! ensure_primitive {
            ($slot:expr, $hint:expr, $op_pc:expr) => {{
                if self.stack[$slot].is_obj() {
                    sync_to_self!();
                    match self.coerce_object_at($slot, $hint, $op_pc) {
                        CoerceOutcome::Ready => {
                            sp = self.sp;
                            scope = self.scope;
                            pc = $op_pc + 1;
                        }
                        CoerceOutcome::Called => {
                            sync_from_self!();
                            continue;
                        }
                        CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                        CoerceOutcome::Throw(err) => handle_throw!(err),
                    }
                }
            }};
        }
        macro_rules! ensure_numeric {
            ($slot:expr, $op_pc:expr) => {{
                ensure_primitive!($slot, "number", $op_pc);
                if self.stack[$slot].is_sym() {
                    let err = make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Cannot convert a Symbol value to a number",
                    );
                    handle_throw!(err);
                }
            }};
        }

        let mut done = false;
        loop {
            // `continue` in an opcode arm means "this instruction is finished".
            if done {
                sync_to_self!();
                return StepResult::Yielded;
            }
            done = true;

            let op_pc = pc;
            let op = if self.prog_id == 0 {
                self.code[pc]
            } else {
                self.extra_programs[self.prog_id - 1].code[pc]
            };
            pc += 1;

            match op {
                // 14: EnterWith
                14 => {
                    sp -= 1;
                    let val = self.stack[sp];
                    if val.is_nullish() {
                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object");
                        handle_throw!(err);
                    }
                    let obj_ref = if let Some(r) = val.as_obj() {
                        r
                    } else {
                        self.heap.alloc(HeapObj::Object(JsObject::new_boxed(Some(self.realm.object_proto), val)))
                    };
                    scope = self.heap.alloc(HeapObj::Env(JsEnv::new_with_obj(Some(scope), obj_ref)));
                }
                // 22: GetStatic | 23: GetStaticKeepCtx | 24: GetStaticUnchecked | 25: GetStaticUncheckedKeepCtx
                22 | 23 | 24 | 25 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    let env_ref = if depth == 0 {
                        scope
                    } else {
                        self.heap.env_outer(scope, depth)
                    };
                    let env = self.heap.get_env(env_ref);
                    if (op == 22 || op == 23) && (env.get_flag(idx) & SLOT_TDZ) != 0 {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.reference_error_proto,
                            "ReferenceError",
                            "Cannot access variable before initialization",
                        );
                        handle_throw!(err);
                    }
                    let val = env.get_slot(idx);
                    if (op == 22 || op == 23) && val.is_empty() {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.reference_error_proto,
                            "ReferenceError",
                            "Must call super constructor in derived class before accessing 'this' or returning from derived constructor",
                        );
                        handle_throw!(err);
                    }
                    if op == 22 || op == 24 {
                        sp -= 2;
                    }
                    self.stack[sp] = val;
                    sp += 1;
                }
                // 26: SetInitialized
                26 => {
                    sp -= 3;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let val = self.stack[sp + 2];
                    if let Err(err) = self.set_property_or_env(target, key, val, true) {
                        handle_throw!(err);
                    }
                    self.stack[sp] = val;
                    sp += 1;
                }
                // 27: SetInitializedStatic | 29: SetStatic | 30: SetStaticUnchecked
                27 | 29 | 30 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    sp -= 2;
                    let val = self.stack[sp - 1];
                    let env_ref = if depth == 0 {
                        scope
                    } else {
                        self.heap.env_outer(scope, depth)
                    };
                    let env = self.heap.get_env_mut(env_ref);
                    let mut sync_global_name: Option<StrRef> = None;
                    if op == 27 {
                        env.set_flag(idx, env.get_flag(idx) & !SLOT_TDZ);
                        env.set_slot(idx, val);
                        if env_ref == self.root_env && (env.get_flag(idx) & SLOT_VAR) != 0 {
                            sync_global_name = Some(env.names()[idx]);
                        }
                    } else if op == 29 {
                        let f = env.get_flag(idx);
                        if (f & SLOT_TDZ) != 0 {
                            let err = make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.reference_error_proto,
                                "ReferenceError",
                                "Cannot access variable before initialization",
                            );
                            handle_throw!(err);
                        }
                        if (f & SLOT_FROZEN) != 0 {
                            let err = make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.type_error_proto,
                                "TypeError",
                                "Assignment to constant variable.",
                            );
                            handle_throw!(err);
                        }
                        if (f & SLOT_FN_NAME) != 0 {
                            if self.strict {
                                let err = make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.type_error_proto,
                                    "TypeError",
                                    "Assignment to constant variable.",
                                );
                                handle_throw!(err);
                            }
                        } else {
                            env.set_slot(idx, val);
                            if env_ref == self.root_env && (f & SLOT_VAR) != 0 {
                                sync_global_name = Some(env.names()[idx]);
                            }
                        }
                    } else {
                        env.set_slot(idx, val);
                        if env_ref == self.root_env && (env.get_flag(idx) & SLOT_VAR) != 0 {
                            sync_global_name = Some(env.names()[idx]);
                        }
                    }
                    if let Some(gname) = sync_global_name {
                        if let Some(props) = self.heap.own_props_mut(self.realm.global_obj) {
                            prop_list_set_data(props, PropKey::Str(gname), val);
                        }
                    }
                }
                // 28: Set | 31: SetKeepCtx
                28 | 31 => {
                    if !self.stack[sp - 3].is_nullish() && self.is_coercible_key(self.stack[sp - 2]) {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 2, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 3;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let val = self.stack[sp + 2];
                    if op == 28 && target.as_obj().map_or(false, |r| matches!(self.heap.get(r), HeapObj::Proxy(_))) {
                        let hook_name = self.strings.intern_str("[proxySet]");
                        let hook_fn = self
                            .heap
                            .env_resolve_opt(self.root_env, hook_name)
                            .map(|(er, slot)| self.heap.get_env(er).get_slot(slot))
                            .unwrap_or(JsValue::UNDEFINED);
                        if hook_fn.is_obj() {
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 5);
                            self.stack[arg_start] = target;
                            self.stack[arg_start + 1] = key;
                            self.stack[arg_start + 2] = val;
                            self.stack[arg_start + 3] = JsValue::from_bool(self.strict);
                            sp = arg_start + 4;
                            sync_to_self!();
                            match self.invoke_callable(hook_fn, JsValue::UNDEFINED, arg_start, 4, arg_start, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                            continue;
                        }
                    }
                    let result_val = if op == 28 { val } else { target };
                    match self.set_property_or_env(target, key, val, false) {
                        Ok(PropSet::Done) => {
                            self.stack[sp] = result_val;
                            sp += 1;
                        }
                        Ok(PropSet::Setter(setter, recv, sval)) => {
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 2);
                            self.stack[arg_start] = sval;
                            sp = arg_start + 1;
                            let saved_flen = self.frames.len();
                            sync_to_self!();
                            match self.invoke_callable(
                                JsValue::from_obj(setter),
                                recv,
                                arg_start,
                                1,
                                arg_start,
                                INVOKE_APPLY,
                                false,
                            ) {
                                CallOutcome::EnteredFrame => {
                                    if let Some(f) = self.frames.get_mut(saved_flen) {
                                        if f.kind == FrameType::Normal {
                                            f.kind = FrameType::OverrideReturn(result_val);
                                        }
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    self.stack[arg_start] = result_val;
                                    self.sp = arg_start + 1;
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropSet::ProxyTrap { trap, handler, target: pt, key: pk, val: pv, receiver }) => {
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 5);
                            self.stack[arg_start] = JsValue::from_obj(pt);
                            self.stack[arg_start + 1] = pk;
                            self.stack[arg_start + 2] = pv;
                            self.stack[arg_start + 3] = receiver;
                            sp = arg_start + 4;
                            let saved_flen = self.frames.len();
                            sync_to_self!();
                            match self.invoke_callable(
                                JsValue::from_obj(trap),
                                JsValue::from_obj(handler),
                                arg_start,
                                4,
                                arg_start,
                                INVOKE_APPLY,
                                false,
                            ) {
                                CallOutcome::EnteredFrame => {
                                    if let Some(f) = self.frames.get_mut(saved_flen) {
                                        if f.kind == FrameType::Normal {
                                            f.kind = FrameType::OverrideReturn(result_val);
                                        }
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    self.stack[arg_start] = result_val;
                                    self.sp = arg_start + 1;
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropSet::WithProxyHas { wo, name, has_hook, val }) => {
                            let ret_dst = sp;
                            let wu = WithUnscopablesCont {
                                wo,
                                name,
                                env_parent: None,
                                stage: 4,
                                resolve_mode: 3,
                                update_op: 0,
                                set_val: val,
                                set_result_val: result_val,
                                ret_dst,
                                next_pc: pc,
                                caller: Caller { scope, ..self.save_caller() },
                            };
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 3);
                            self.stack[arg_start] = JsValue::from_obj(wo);
                            self.stack[arg_start + 1] = JsValue::from_str(name);
                            sp = arg_start + 2;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(has_hook), JsValue::UNDEFINED, arg_start, 2, ret_dst, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let gv = self.stack[ret_dst];
                                    self.resume_with_unscopables_cont(wu, gv);
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Err(err) => handle_throw!(err),
                    }
                }
                // 32: SetMultiple
                32 => {
                    sp -= 1;
                    let env_val = self.stack[sp];
                    sp -= 1;
                    let count = self.stack[sp].to_i32_fast() as usize;
                    let env_ref = env_val.as_obj_unchecked();
                    for _ in 0..count {
                        sp -= 3;
                        let name = self.stack[sp].as_str_unchecked();
                        let val = self.stack[sp + 1];
                        let flag = self.stack[sp + 2].to_i32_fast();
                        let env = self.heap.get_env_mut(env_ref);
                        let mut sync_global_var = false;
                        if let Some(slot) = env.resolve_index(name) {
                            env.set_slot(slot, val);
                            let mut f = env.get_flag(slot);
                            if (flag & 1) != 0 { f &= !SLOT_TDZ; }
                            if (flag & 2) != 0 { f |= SLOT_FROZEN; }
                            env.set_flag(slot, f);
                            if env_ref == self.root_env && (f & SLOT_VAR) != 0 {
                                sync_global_var = true;
                            }
                        }
                        if sync_global_var {
                            if let Some(props) = self.heap.own_props_mut(self.realm.global_obj) {
                                prop_list_set_data(props, PropKey::Str(name), val);
                            }
                        }
                    }
                }
                // 33: DefineKeepCtx
                33 => {
                    if !self.stack[sp - 3].is_nullish() && self.is_coercible_key(self.stack[sp - 2]) {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 2, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 3;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let val = self.stack[sp + 2];
                    if let Some(r) = target.as_obj() {
                        if matches!(self.heap.get(r), HeapObj::Proxy(_)) {
                            let k_obj = self.strings.intern_str("Object");
                            let k_def = self.strings.intern_str("defineProperty");
                            let obj_ctor_ref = self
                                .lookup_proto_prop(Some(self.realm.global_obj), PropKey::Str(k_obj))
                                .and_then(|d| match d.kind { PropKind::Data { value, .. } => value.as_obj(), _ => None });
                            if let Some(oc) = obj_ctor_ref {
                                if let Some(PropDesc { kind: PropKind::Data { value: def_fn, .. }, .. }) =
                                    self.lookup_proto_prop(Some(oc), PropKey::Str(k_def))
                                {
                                    let mut desc_obj = JsObject::new(Some(self.realm.object_proto));
                                    let kw = self.strings.intern_str("writable");
                                    let ke = self.strings.intern_str("enumerable");
                                    let kc = self.strings.intern_str("configurable");
                                    prop_list_define(&mut desc_obj.props, PropKey::Str(self.wk.value), PropDesc::data(val));
                                    prop_list_define(&mut desc_obj.props, PropKey::Str(kw), PropDesc::data(JsValue::TRUE));
                                    prop_list_define(&mut desc_obj.props, PropKey::Str(ke), PropDesc::data(JsValue::TRUE));
                                    prop_list_define(&mut desc_obj.props, PropKey::Str(kc), PropDesc::data(JsValue::TRUE));
                                    let desc_ref = self.heap.alloc(HeapObj::Object(desc_obj));
                                    let ret_dst = sp;
                                    let arg_start = sp;
                                    self.ensure_stack(arg_start + 4);
                                    self.stack[arg_start] = target;
                                    self.stack[arg_start + 1] = key;
                                    self.stack[arg_start + 2] = JsValue::from_obj(desc_ref);
                                    sp = arg_start + 3;
                                    sync_to_self!();
                                    match self.invoke_callable(
                                        def_fn,
                                        JsValue::from_obj(oc),
                                        arg_start,
                                        3,
                                        ret_dst,
                                        INVOKE_APPLY,
                                        false,
                                    ) {
                                        CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => handle_throw!(err),
                                    }
                                    continue;
                                }
                            }
                        }
                        match self.heap.get(r) {
                            HeapObj::Array(_) => {
                                if let Some(idx) = self.parse_array_index(key) {
                                    if let HeapObj::Array(arr) = self.heap.get_mut(r) {
                                        arr.set(idx, val);
                                    }
                                } else {
                                    let k = self.to_property_key(key);
                                    self.heap.define_own_prop(r, k, PropDesc::data(val));
                                }
                            }
                            HeapObj::Env(_) => {
                                let k = self.to_str_key(key);
                                if let Some((er, slot)) = self.heap.env_resolve_opt(r, k) {
                                    let env = self.heap.get_env_mut(er);
                                    env.set_slot(slot, val);
                                    let is_gvar = er == self.root_env && (env.get_flag(slot) & SLOT_VAR) != 0;
                                    if is_gvar {
                                        if let Some(props) = self.heap.own_props_mut(self.realm.global_obj) {
                                            prop_list_set_data(props, PropKey::Str(k), val);
                                        }
                                    }
                                }
                            }
                            _ => {
                                let k = self.to_property_key(key);
                                if let Some(fr) = val.as_obj() {
                                    if matches!(self.heap.get(fr), HeapObj::NativeFn(nf) if nf.id == B_DEFAULT_CLASS_CTOR) {
                                        self.set_function_name_for_key(fr, k, "");
                                    }
                                }
                                self.heap.define_own_prop(r, k, PropDesc::data(val));
                            }
                        }
                    }
                    self.stack[sp] = target;
                    sp += 1;
                }
                // 34: SetPrototypeKeepCtx
                34 => {
                    sp -= 2;
                    let target = self.stack[sp];
                    let proto_v = self.stack[sp + 1];
                    if let Some(r) = target.as_obj() {
                        if proto_v.is_null() {
                            self.heap.set_proto(r, None);
                        } else if let Some(pr) = proto_v.as_obj() {
                            self.heap.set_proto(r, Some(pr));
                        }
                    }
                    self.stack[sp] = target;
                    sp += 1;
                }
                // 35: Get | 36: GetKeepCtx
                35 | 36 => {
                    if !self.stack[sp - 2].is_nullish() && self.is_coercible_key(self.stack[sp - 1]) {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 1, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    let key = self.stack[sp - 1];
                    let target = self.stack[sp - 2];
                    if op == 35 {
                        sp -= 2;
                    }
                    match self.get_property_or_env(target, key) {
                        Ok(PropGet::Value(val)) => {
                            self.stack[sp] = val;
                            sp += 1;
                        }
                        Ok(PropGet::Getter(getter, recv)) => {
                            let ret_dst = sp;
                            sync_to_self!();
                            match self.invoke_callable(
                                JsValue::from_obj(getter),
                                recv,
                                ret_dst,
                                0,
                                ret_dst,
                                INVOKE_APPLY,
                                false,
                            ) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => {
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target: pt, key: pk, receiver }) => {
                            let ret_dst = sp;
                            self.ensure_stack(ret_dst + 4);
                            self.stack[ret_dst] = JsValue::from_obj(pt);
                            self.stack[ret_dst + 1] = pk;
                            self.stack[ret_dst + 2] = receiver;
                            sp = ret_dst + 3;
                            sync_to_self!();
                            match self.invoke_callable(
                                JsValue::from_obj(trap),
                                JsValue::from_obj(handler),
                                ret_dst,
                                3,
                                ret_dst,
                                INVOKE_APPLY,
                                false,
                            ) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => {
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::WithUnscopables { wo, name, env_parent, getter, recv, stage }) => {
                            let ret_dst = sp;
                            let wu = WithUnscopablesCont {
                                wo,
                                name,
                                env_parent,
                                stage,
                                resolve_mode: 0,
                                update_op: 0,
                                set_val: JsValue::UNDEFINED,
                                set_result_val: JsValue::UNDEFINED,
                                ret_dst,
                                next_pc: pc,
                                caller: Caller { scope, ..self.save_caller() },
                            };
                            let arg_start = sp;
                            let argc = if stage == 2 || stage == 3 {
                                self.ensure_stack(arg_start + 3);
                                self.stack[arg_start] = JsValue::from_obj(wo);
                                self.stack[arg_start + 1] = JsValue::from_str(name);
                                sp = arg_start + 2;
                                2
                            } else {
                                0
                            };
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, argc, ret_dst, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let gv = self.stack[ret_dst];
                                    self.resume_with_unscopables_cont(wu, gv);
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Err(err) => handle_throw!(err),
                    }
                }
                // 37: ResolveScope | 38: ResolveScopeGetValue
                37 | 38 => {
                    let key = self.stack[sp - 1];
                    let target = self.stack[sp - 2];
                    if let Some(r) = target.as_obj() {
                        if matches!(self.heap.get(r), HeapObj::Env(_)) {
                            let name = self.to_str_key(key);
                            let base_slot = sp - 2;
                            let wu = WithUnscopablesCont {
                                wo: r,
                                name,
                                env_parent: None,
                                stage: 0,
                                resolve_mode: if op == 37 { 1 } else { 2 },
                                update_op: 0,
                                set_val: JsValue::UNDEFINED,
                                set_result_val: JsValue::UNDEFINED,
                                ret_dst: base_slot,
                                next_pc: pc,
                                caller: Caller { scope, ..self.save_caller() },
                            };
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
                    let resolved = target;
                    self.stack[sp - 2] = resolved;
                    if op == 38 {
                        match self.get_property_or_env(resolved, key) {
                            Ok(PropGet::Value(val)) => {
                                self.stack[sp] = val;
                                sp += 1;
                            }
                            Ok(PropGet::Getter(getter, recv)) => {
                                let ret_dst = sp;
                                sync_to_self!();
                                match self.invoke_callable(
                                    JsValue::from_obj(getter),
                                    recv,
                                    ret_dst,
                                    0,
                                    ret_dst,
                                    INVOKE_APPLY,
                                    false,
                                ) {
                                    CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                }
                            }
                            Ok(PropGet::ProxyTrap { trap, handler, target: pt, key: pk, receiver }) => {
                                let ret_dst = sp;
                                self.ensure_stack(ret_dst + 4);
                                self.stack[ret_dst] = JsValue::from_obj(pt);
                                self.stack[ret_dst + 1] = pk;
                                self.stack[ret_dst + 2] = receiver;
                                sp = ret_dst + 3;
                                sync_to_self!();
                                match self.invoke_callable(
                                    JsValue::from_obj(trap),
                                    JsValue::from_obj(handler),
                                    ret_dst,
                                    3,
                                    ret_dst,
                                    INVOKE_APPLY,
                                    false,
                                ) {
                                    CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                }
                            }
                            Ok(PropGet::WithUnscopables { wo, name, env_parent, getter, recv, stage }) => {
                                let ret_dst = sp;
                                let wu = WithUnscopablesCont {
                                    wo,
                                    name,
                                    env_parent,
                                    stage,
                                    resolve_mode: 0,
                                    update_op: 0,
                                    set_val: JsValue::UNDEFINED,
                                    set_result_val: JsValue::UNDEFINED,
                                    ret_dst,
                                    next_pc: pc,
                                    caller: Caller { scope, ..self.save_caller() },
                                };
                                let arg_start = sp;
                                let argc = if stage == 2 || stage == 3 {
                                    self.ensure_stack(arg_start + 3);
                                    self.stack[arg_start] = JsValue::from_obj(wo);
                                    self.stack[arg_start + 1] = JsValue::from_str(name);
                                    sp = arg_start + 2;
                                    2
                                } else {
                                    0
                                };
                                sync_to_self!();
                                let saved_flen = self.frames.len();
                                let saved_glen = self.gen_callers.len();
                                match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, argc, ret_dst, INVOKE_APPLY, false) {
                                    CallOutcome::EnteredFrame => {
                                        let cidx = self.continuations.len();
                                        self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                        self.attach_continuation(saved_flen, saved_glen, cidx);
                                        sync_from_self!();
                                    }
                                    CallOutcome::Returned => {
                                        let gv = self.stack[ret_dst];
                                        self.resume_with_unscopables_cont(wu, gv);
                                        sync_from_self!();
                                    }
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                }
                            }
                            Err(err) => handle_throw!(err),
                        }
                    }
                }
                // 39: DeTDZ
                39 => {
                    let key = self.stack[sp - 1];
                    let target = self.stack[sp - 2];
                    if let Some(r) = target.as_obj() {
                        if matches!(self.heap.get(r), HeapObj::Env(_)) {
                            let name = self.to_str_key(key);
                            if let Some((er, slot)) = self.heap.env_resolve_opt(r, name) {
                                let env = self.heap.get_env_mut(er);
                                env.set_flag(slot, env.get_flag(slot) & !SLOT_TDZ);
                            }
                        }
                    }
                }
                // 40: DeTDZStatic
                40 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    sp -= 2;
                    let er = self.heap.env_outer(scope, depth);
                    let env = self.heap.get_env_mut(er);
                    env.set_flag(idx, env.get_flag(idx) & !SLOT_TDZ);
                }
                // 41: FreezeVariable
                41 => {
                    let key = self.stack[sp - 1];
                    let target = self.stack[sp - 2];
                    if let Some(r) = target.as_obj() {
                        if matches!(self.heap.get(r), HeapObj::Env(_)) {
                            let name = self.to_str_key(key);
                            if let Some((er, slot)) = self.heap.env_resolve_opt(r, name) {
                                let env = self.heap.get_env_mut(er);
                                env.set_flag(slot, env.get_flag(slot) | SLOT_FROZEN);
                            }
                        }
                    }
                }
                // 42: FreezeVariableStatic
                42 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    sp -= 2;
                    let er = self.heap.env_outer(scope, depth);
                    let env = self.heap.get_env_mut(er);
                    env.set_flag(idx, env.get_flag(idx) | SLOT_FROZEN);
                }
                // 43: DefineFunction
                43 => {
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
                            Some(dsr) => {
                                let d = self.strings.get(dsr).to_rust_string();
                                self.strings.intern_str(&format!("[{d}]"))
                            }
                            None => self.wk.empty,
                        }
                    } else if !name_val.is_undefined() && !name_val.is_null() {
                        self.to_str_key(name_val)
                    } else {
                        self.wk.empty
                    };
                    let mut fn_props = Vec::with_capacity(3);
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
                        FN_TYPE_GEN_DECL | FN_TYPE_GEN_EXPR | FN_TYPE_GEN_METHOD
                    );
                    let is_async_gen = matches!(
                        fn_type,
                        FN_TYPE_ASYNC_GEN_DECL | FN_TYPE_ASYNC_GEN_EXPR | FN_TYPE_ASYNC_GEN_METHOD
                    );
                    let is_async = matches!(
                        fn_type,
                        FN_TYPE_ASYNC_DECL | FN_TYPE_ASYNC_EXPR | FN_TYPE_ASYNC_ARROW | FN_TYPE_ASYNC_METHOD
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
                    } else if matches!(fn_type, 3 | 4 | 9 | FN_TYPE_DERIVED_CTOR) {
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
                // 44: Return | 45: ReturnInTryCatchFinally
                44 | 45 => {
                    sp -= 1;
                    let ret_val = self.stack[sp];
                    sync_to_self!();
                    if let Some(final_val) = self.execute_return(ret_val) {
                        return StepResult::Done(final_val);
                    }
                    sync_from_self!();
                }
                // 46: Throw | 47: ThrowInTryCatchFinally
                46 | 47 => {
                    sp -= 1;
                    let err_val = self.stack[sp];
                    handle_throw!(err_val);
                }
                // 48: BreakInTryCatchFinally
                48 => {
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
                // 49: ExitTryCatchFinally
                49 => {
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
                // 50: InitTryCatch
                50 => {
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
                    });
                }
                // 51: Call | 53: CallAsEval
                51 | 53 => {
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
                    match self.invoke_callable(callee, this_for_call, arg_start, count, ret_dst, INVOKE_APPLY, op == 53) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                // 52: CallResolved | 54: CallAsEvalResolved
                52 | 54 => {
                    let count = self.stack[sp - 1].to_i32_fast() as usize;
                    let arg_start = sp - 1 - count;
                    let callee = self.stack[arg_start - 1];
                    if count > 0 && self.stack[arg_start].is_obj() {
                        if let Some(cr) = callee.as_obj() {
                            if let HeapObj::NativeFn(nf) = self.heap.get(cr) {
                                let hint = match nf.id {
                                    B_NUMBER_CTOR | B_BIGINT_CTOR => Some("number"),
                                    B_STRING_CTOR | B_SYMBOL_CTOR | B_SYMBOL_FOR => Some("string"),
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
                    match self.invoke_callable(callee, this_for_call, arg_start, count, ret_dst, INVOKE_APPLY, op == 54) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                // 55: New
                55 => {
                    let count = self.stack[sp - 1].to_i32_fast() as usize;
                    let arg_start = sp - 1 - count;
                    let callee = self.stack[arg_start - 1];
                    if count > 0 && self.stack[arg_start].is_obj() {
                        if let Some(cr) = callee.as_obj() {
                            if let HeapObj::NativeFn(nf) = self.heap.get(cr) {
                                let hint = match nf.id {
                                    B_NUMBER_CTOR => Some("number"),
                                    B_STRING_CTOR => Some("string"),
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
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                // 56: CallValue
                56 => {
                    let count = self.stack[sp - 1].to_i32_fast() as usize;
                    let arg_start = sp - 1 - count;
                    let callee = self.stack[arg_start - 1];
                    if count > 0 && self.stack[arg_start].is_obj() {
                        if let Some(cr) = callee.as_obj() {
                            if let HeapObj::NativeFn(nf) = self.heap.get(cr) {
                                let hint = match nf.id {
                                    B_NUMBER_CTOR | B_BIGINT_CTOR => Some("number"),
                                    B_STRING_CTOR | B_SYMBOL_CTOR | B_SYMBOL_FOR => Some("string"),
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
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                // 57: ExpandArgumentArray
                57 => {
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
                // 58: Typeof
                58 => {
                    let v = self.stack[sp - 1];
                    self.stack[sp - 1] = JsValue::from_str(self.typeof_val(v));
                }
                // 59: ToPropertyKey
                59 => {
                    if self.stack[sp - 1].is_obj() {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 1, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    let v = self.stack[sp - 1];
                    if !v.is_sym() {
                        let k = self.to_str_key(v);
                        self.stack[sp - 1] = JsValue::from_str(k);
                    }
                }
                // 60: TypeofReference
                60 => {
                    let target_peek = self.stack[sp - 2];
                    let is_env = target_peek.as_obj().map_or(false, |r| matches!(self.heap.get(r), HeapObj::Env(_)));
                    if !target_peek.is_nullish() && !is_env && self.is_coercible_key(self.stack[sp - 1]) {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 1, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 2;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    if let Some(tr) = target.as_obj() {
                        if matches!(self.heap.get(tr), HeapObj::Env(_)) {
                            let k = self.to_str_key(key);
                            let is_tdz = self
                                .heap
                                .env_resolve_opt(tr, k)
                                .map_or(false, |(er, slot)| (self.heap.get_env(er).get_flag(slot) & SLOT_TDZ) != 0);
                            if is_tdz {
                                let err = make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.reference_error_proto,
                                    "ReferenceError",
                                    "Cannot access variable before initialization",
                                );
                                handle_throw!(err);
                            }
                        }
                    }
                    match self.get_property_or_env(target, key) {
                        Ok(PropGet::Value(val)) => {
                            self.stack[sp] = JsValue::from_str(self.typeof_val(val));
                            sp += 1;
                        }
                        Ok(PropGet::Getter(getter, recv)) => {
                            let ret_dst = sp;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            match self.invoke_callable(JsValue::from_obj(getter), recv, ret_dst, 0, ret_dst, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    if self.frames.len() > saved_flen {
                                        self.frames[saved_flen].kind = FrameType::TypeofResult;
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let val = self.stack[ret_dst];
                                    self.stack[ret_dst] = JsValue::from_str(self.typeof_val(val));
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target: pt, key: pk, receiver }) => {
                            let ret_dst = sp;
                            self.ensure_stack(ret_dst + 4);
                            self.stack[ret_dst] = JsValue::from_obj(pt);
                            self.stack[ret_dst + 1] = pk;
                            self.stack[ret_dst + 2] = receiver;
                            sp = ret_dst + 3;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), ret_dst, 3, ret_dst, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    if self.frames.len() > saved_flen {
                                        self.frames[saved_flen].kind = FrameType::TypeofResult;
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let val = self.stack[ret_dst];
                                    self.stack[ret_dst] = JsValue::from_str(self.typeof_val(val));
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::WithUnscopables { .. }) => {
                            self.stack[sp] = JsValue::from_str(self.wk.typeof_undefined);
                            sp += 1;
                        }
                        Err(err) => {
                            if is_env {
                                self.stack[sp] = JsValue::from_str(self.wk.typeof_undefined);
                                sp += 1;
                            } else {
                                handle_throw!(err);
                            }
                        }
                    }
                }
                // 61: TypeofStaticReference | 62: TypeofStaticReferenceUnchecked
                61 | 62 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    sp -= 2;
                    let er = self.heap.env_outer(scope, depth);
                    let env = self.heap.get_env(er);
                    if op == 61 && (env.get_flag(idx) & SLOT_TDZ) != 0 {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.reference_error_proto,
                            "ReferenceError",
                            "Cannot access variable before initialization",
                        );
                        handle_throw!(err);
                    }
                    let val = env.get_slot(idx);
                    self.stack[sp] = JsValue::from_str(self.typeof_val(val));
                    sp += 1;
                }
                // 63: InstanceOf
                63 => {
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
                        Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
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
                // 64: GetPropertyIterator (for..in)
                64 => {
                    let target = self.stack[sp - 1];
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
                    let mut seen: Vec<StrRef> = Vec::new();
                    let mut mns_tdz_err: Option<StrRef> = None;
                    if target.is_str() {
                        let slen = self.strings.get(target.as_str_unchecked()).len();
                        for i in 0..slen {
                            let ks = self.strings.intern_str(&i.to_string());
                            seen.push(ks);
                            keys.push(ks);
                        }
                    } else if let Some(mut cur) = target.as_obj() {
                        for _ in 0..64 {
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
                                    let present: Vec<u32> = arr.present().map(|(i, _)| i as u32).collect();
                                    for i in present {
                                        let ks = self.strings.intern_str(&i.to_string());
                                        if !crate::limits::scanned(&seen).contains(&ks) {
                                            seen.push(ks);
                                            idx_keys.push((i, ks));
                                        }
                                    }
                                }
                                HeapObj::TypedArray(ta) => {
                                    let live_len = ta.effective_length(&self.heap).unwrap_or(0);
                                    for i in 0..live_len {
                                        let ks = self.strings.intern_str(&i.to_string());
                                        if !crate::limits::scanned(&seen).contains(&ks) {
                                            seen.push(ks);
                                            idx_keys.push((i as u32, ks));
                                        }
                                    }
                                }
                                HeapObj::Object(o) => {
                                    if let Some(pv) = o.primitive {
                                        if pv.is_str() {
                                            let slen = self.strings.get(pv.as_str_unchecked()).len();
                                            for i in 0..slen {
                                                let ks = self.strings.intern_str(&i.to_string());
                                                if !crate::limits::scanned(&seen).contains(&ks) {
                                                    seen.push(ks);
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
                                for (k, d) in props {
                                    if let PropKey::Str(sr) = k {
                                        if seen.contains(sr) {
                                            continue;
                                        }
                                        seen.push(*sr);
                                        if !d.enumerable {
                                            continue;
                                        }
                                        if !is_mns {
                                            let s = self.strings.get(*sr).to_rust_string();
                                            if let Ok(n) = s.parse::<u32>() {
                                                if n < u32::MAX && n.to_string() == s {
                                                    idx_keys.push((n, *sr));
                                                    continue;
                                                }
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
                // 65: GetIterator (for..of — supports custom `[Symbol.iterator]` + built-ins + getters/Proxies)
                65 => {
                    let iterable = self.stack[sp - 1];
                    let slot = sp - 1;
                    let make_cag = |this: &Self, scope: GcRef, pc: usize| CallAfterGetCont {
                        receiver: iterable,
                        ret_dst: slot,
                        err_kind: 0,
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
                            match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, 0, arg_start, INVOKE_APPLY, false) {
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
                        Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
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
                            match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, arg_start, INVOKE_APPLY, false) {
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
                    match self.invoke_callable(iter_method, iterable, sp, 0, slot, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame => {
                            if self.frames.len() > saved_flen {
                                self.frames[saved_flen].kind = FrameType::WrapCustomIter;
                            }
                            sync_from_self!();
                        }
                        CallOutcome::Returned => {
                            self.stack[slot] = self.wrap_iterator(self.stack[slot]);
                            sync_from_self!();
                        }
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                // 66: GetAsyncIterator | 162: AsyncIteratorReturn
                66 | 162 => {
                    let iterable = self.stack[sp - 1];
                    let name = if op == 66 { "[asyncIteratorOf]" } else { "[asyncIteratorReturn]" };
                    let Some(hook) = self.root_hook(name) else { return StepResult::Error(VmError::TypeError) };
                    sync_to_self!();
                    match self.invoke_callable(JsValue::from_obj(hook), iterable, sp, 0, sp - 1, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                // 67: IteratorNext | 68: AsyncIteratorNext | 70: NextEntry
                67 | 68 | 70 => {
                    let mut iter_val = self.stack[sp - 1];
                    let mut cache_wrapper: Option<GcRef> = None;
                    let mut cached_next_fn: Option<JsValue> = None;
                    // Fast path for built-in JsIterator (no frame push!)
                    if let Some(ir) = iter_val.as_obj() {
                        let iter_target = match self.heap.get(ir) {
                            HeapObj::Iterator(it) => match it.kind {
                                JsIterKind::Custom(inner, nf) => {
                                    iter_val = JsValue::from_obj(inner);
                                    if !nf.is_empty() {
                                        cached_next_fn = Some(nf);
                                    } else {
                                        cache_wrapper = Some(ir);
                                    }
                                    None
                                }
                                _ => Some(ir),
                            },
                            _ => None,
                        };
                        if let Some(builtin_ir) = iter_target {
                            if let Some((done, val)) = advance_builtin_iterator(builtin_ir, &mut self.heap, &mut self.strings, &self.realm) {
                                self.stack[sp - 1] = self.make_iter_result(val, done);
                                continue;
                            }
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
                        err_kind: 2,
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
                            match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, 0, arg_start, INVOKE_APPLY, false) {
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
                        Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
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
                            match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, arg_start, INVOKE_APPLY, false) {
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
                // 69: IteratorClose
                69 => {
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
                                        stage: 1,
                                        iter_val,
                                        suppress,
                                        saved_sp,
                                        next_pc: pc,
                                        caller: Caller { scope, ..self.save_caller() },
                                    };
                                    sync_to_self!();
                                    let saved_flen = self.frames.len();
                                    let saved_glen = self.gen_callers.len();
                                    match self.invoke_callable(ret_fn, iter_val, saved_sp, 0, saved_sp, INVOKE_APPLY, false) {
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
                                stage: 0,
                                iter_val,
                                suppress,
                                saved_sp,
                                next_pc: pc,
                                caller: Caller { scope, ..self.save_caller() },
                            };
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(getter), recv, saved_sp, 0, saved_sp, INVOKE_APPLY, false) {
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
                                stage: 0,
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
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), saved_sp, 3, saved_sp, INVOKE_APPLY, false) {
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
                // 71: EntryIsDone
                71 => {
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
                        Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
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
                // 72: EntryGetValue
                72 => {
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
                        Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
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
                // 75: ObjectRest
                75 => {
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
                                && crate::limits::scanned(&o.props).iter().all(|(_, d)| matches!(d.kind, PropKind::Data { .. })),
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
                        if let Some(mut props) = self.heap.own_props(sr).cloned() {
                            // ES262 OrdinaryOwnPropertyKeys: ascending canonical array indices -> string keys -> symbol keys
                            let mut idx_props: Vec<(u32, PropKey, PropDesc)> = Vec::new();
                            let mut str_props: Vec<(PropKey, PropDesc)> = Vec::new();
                            let mut sym_props: Vec<(PropKey, PropDesc)> = Vec::new();
                            for (k, d) in props.drain(..) {
                                match k {
                                    PropKey::Str(ksr) => {
                                        let s = self.strings.get(ksr).to_rust_string();
                                        if let Ok(n) = s.parse::<u32>() {
                                            if n < u32::MAX && n.to_string() == s {
                                                idx_props.push((n, k, d));
                                                continue;
                                            }
                                        }
                                        str_props.push((k, d));
                                    }
                                    PropKey::Sym(_) => sym_props.push((k, d)),
                                }
                            }
                            idx_props.sort_by_key(|(n, _, _)| *n);
                            for (_, k, d) in idx_props { props.push((k, d)); }
                            props.extend(str_props);
                            props.extend(sym_props);
                            for (k, d) in props {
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
                // 76: ObjectSpread
                76 => {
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
                // 77: RegexpLiteral
                77 => {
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
                // 78: BIn
                78 => {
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
                            let has = crate::limits::scanned(&pb.entries).iter().any(|(k, _)| *k == rr);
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
                // 79: BPlus
                79 => {
                    ensure_primitive!(sp - 2, "default", op_pc);
                    ensure_primitive!(sp - 1, "default", op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    match self.js_add(a, b) {
                        Ok(v) => self.stack[sp - 1] = v,
                        Err(err) => handle_throw!(err),
                    }
                }
                // 80: BMinus
                80 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 80) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            match a.as_i32_unchecked().checked_sub(b.as_i32_unchecked()) {
                                Some(diff) => JsValue::from_i32(diff),
                                None => JsValue::from_f64(a.as_i32_unchecked() as f64 - b.as_i32_unchecked() as f64),
                            }
                        } else {
                            JsValue::from_f64(value_to_f64(a, &self.strings) - value_to_f64(b, &self.strings))
                        };
                    }
                }
                // 81: BCaret (^)
                81 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 81) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            JsValue::from_i32(a.as_i32_unchecked() ^ b.as_i32_unchecked())
                        } else {
                            JsValue::from_i32(to_int32_f64(value_to_f64(a, &self.strings)) ^ to_int32_f64(value_to_f64(b, &self.strings)))
                        };
                    }
                }
                // 82: BAmpersand (&)
                82 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 82) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            JsValue::from_i32(a.as_i32_unchecked() & b.as_i32_unchecked())
                        } else {
                            JsValue::from_i32(to_int32_f64(value_to_f64(a, &self.strings)) & to_int32_f64(value_to_f64(b, &self.strings)))
                        };
                    }
                }
                // 83: BBar (|)
                83 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 83) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            JsValue::from_i32(a.as_i32_unchecked() | b.as_i32_unchecked())
                        } else {
                            JsValue::from_i32(to_int32_f64(value_to_f64(a, &self.strings)) | to_int32_f64(value_to_f64(b, &self.strings)))
                        };
                    }
                }
                // 84: BGreaterThan (>)
                84 => {
                    ensure_primitive!(sp - 2, "number", op_pc);
                    ensure_primitive!(sp - 1, "number", op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    let res = if JsValue::both_int32(a, b) {
                        a.as_i32_unchecked() > b.as_i32_unchecked()
                    } else {
                        match self.relational_cmp(a, b) {
                            Ok(ord) => ord == Some(core::cmp::Ordering::Greater),
                            Err(err) => handle_throw!(err),
                        }
                    };
                    self.stack[sp - 1] = JsValue::from_bool(res);
                }
                // 85: BGreaterThanGreaterThan (>>)
                85 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 85) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        let ai = if a.is_int32() { a.as_i32_unchecked() } else { to_int32_f64(value_to_f64(a, &self.strings)) };
                        let bi = (if b.is_int32() { b.as_i32_unchecked() } else { to_int32_f64(value_to_f64(b, &self.strings)) } as u32) & 0x1F;
                        self.stack[sp - 1] = JsValue::from_i32(ai >> bi);
                    }
                }
                // 86: BGreaterThanGreaterThanGreaterThan (>>>)
                86 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 86) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        let au = (if a.is_int32() { a.as_i32_unchecked() } else { to_int32_f64(value_to_f64(a, &self.strings)) }) as u32;
                        let bi = (if b.is_int32() { b.as_i32_unchecked() } else { to_int32_f64(value_to_f64(b, &self.strings)) } as u32) & 0x1F;
                        self.stack[sp - 1] = JsValue::from_number((au >> bi) as f64);
                    }
                }
                // 87: BGreaterThanEquals (>=)
                87 => {
                    ensure_primitive!(sp - 2, "number", op_pc);
                    ensure_primitive!(sp - 1, "number", op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    let res = if JsValue::both_int32(a, b) {
                        a.as_i32_unchecked() >= b.as_i32_unchecked()
                    } else {
                        match self.relational_cmp(a, b) {
                            Ok(ord) => matches!(ord, Some(core::cmp::Ordering::Greater | core::cmp::Ordering::Equal)),
                            Err(err) => handle_throw!(err),
                        }
                    };
                    self.stack[sp - 1] = JsValue::from_bool(res);
                }
                // 88: BLessThan (<)
                88 => {
                    ensure_primitive!(sp - 2, "number", op_pc);
                    ensure_primitive!(sp - 1, "number", op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    let res = if JsValue::both_int32(a, b) {
                        a.as_i32_unchecked() < b.as_i32_unchecked()
                    } else {
                        match self.relational_cmp(a, b) {
                            Ok(ord) => ord == Some(core::cmp::Ordering::Less),
                            Err(err) => handle_throw!(err),
                        }
                    };
                    self.stack[sp - 1] = JsValue::from_bool(res);
                }
                // 89: BLessThanLessThan (<<)
                89 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 89) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        let ai = if a.is_int32() { a.as_i32_unchecked() } else { to_int32_f64(value_to_f64(a, &self.strings)) };
                        let bi = (if b.is_int32() { b.as_i32_unchecked() } else { to_int32_f64(value_to_f64(b, &self.strings)) } as u32) & 0x1F;
                        self.stack[sp - 1] = JsValue::from_i32(ai << bi);
                    }
                }
                // 90: BLessThanEquals (<=)
                90 => {
                    ensure_primitive!(sp - 2, "number", op_pc);
                    ensure_primitive!(sp - 1, "number", op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    let res = if JsValue::both_int32(a, b) {
                        a.as_i32_unchecked() <= b.as_i32_unchecked()
                    } else {
                        match self.relational_cmp(a, b) {
                            Ok(ord) => matches!(ord, Some(core::cmp::Ordering::Less | core::cmp::Ordering::Equal)),
                            Err(err) => handle_throw!(err),
                        }
                    };
                    self.stack[sp - 1] = JsValue::from_bool(res);
                }
                // 91: BEqualsEquals (==) | 93: BExclamationEquals (!=)
                91 | 93 => {
                    let a0 = self.stack[sp - 2];
                    let b0 = self.stack[sp - 1];
                    if a0.is_obj() && !b0.is_obj() && !b0.is_nullish() {
                        ensure_primitive!(sp - 2, "default", op_pc);
                    } else if b0.is_obj() && !a0.is_obj() && !a0.is_nullish() {
                        ensure_primitive!(sp - 1, "default", op_pc);
                    }
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    let eq = self.abstract_eq(a, b);
                    self.stack[sp - 1] = JsValue::from_bool(eq == (op == 91));
                }
                // 95: BAsterisk (*)
                95 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 95) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            let ai = a.as_i32_unchecked();
                            let bi = b.as_i32_unchecked();
                            if (ai == 0 && bi < 0) || (bi == 0 && ai < 0) {
                                JsValue::from_f64(-0.0)
                            } else {
                                match ai.checked_mul(bi) {
                                    Some(prod) => JsValue::from_i32(prod),
                                    None => JsValue::from_f64(ai as f64 * bi as f64),
                                }
                            }
                        } else {
                            JsValue::from_f64(value_to_f64(a, &self.strings) * value_to_f64(b, &self.strings))
                        };
                    }
                }
                // 96: BSlash (/)
                96 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 96) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = JsValue::from_f64(value_to_f64(a, &self.strings) / value_to_f64(b, &self.strings));
                    }
                }
                // 97: BPercent (%)
                97 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 97) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            let ai = a.as_i32_unchecked();
                            let bi = b.as_i32_unchecked();
                            if bi != 0 && !(ai == i32::MIN && bi == -1) && !(ai < 0 && ai % bi == 0) {
                                JsValue::from_i32(ai % bi)
                            } else {
                                JsValue::from_f64((ai as f64) % (bi as f64))
                            }
                        } else {
                            JsValue::from_f64(value_to_f64(a, &self.strings) % value_to_f64(b, &self.strings))
                        };
                    }
                }
                // 98: BAsteriskAsterisk (**)
                98 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 98) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        let af = value_to_f64(a, &self.strings);
                        let bf = value_to_f64(b, &self.strings);
                        let r = if bf == 0.0 {
                            1.0
                        } else if af.abs() == 1.0 && bf.is_infinite() {
                            f64::NAN
                        } else {
                            crate::value::js_pow(af, bf)
                        };
                        self.stack[sp - 1] = JsValue::from_number(r);
                    }
                }
                // 99, 102, 105, 108, 111: Dynamic compound assignments
                99 | 102 | 105 | 108 | 111 => {
                    if op == 99 {
                        ensure_primitive!(sp - 2, "default", op_pc);
                        ensure_primitive!(sp - 1, "default", op_pc);
                    } else {
                        ensure_numeric!(sp - 2, op_pc);
                        ensure_numeric!(sp - 1, op_pc);
                    }
                    sp -= 4;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let a = self.stack[sp + 2];
                    let b = self.stack[sp + 3];
                    let res = if op == 99 {
                        match self.js_add(a, b) {
                            Ok(v) => v,
                            Err(err) => handle_throw!(err),
                        }
                    } else if a.is_bigint() || b.is_bigint() {
                        let bi_op = match op {
                            102 => 80,
                            105 => 96,
                            108 => 95,
                            111 => {
                                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "BigInts have no unsigned right shift, use >> instead");
                                handle_throw!(err);
                            }
                            _ => unreachable!(),
                        };
                        match self.bigint_binop(a, b, bi_op) {
                            Ok(v) => v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        match op {
                            102 => JsValue::from_f64(value_to_f64(a, &self.strings) - value_to_f64(b, &self.strings)),
                            105 => JsValue::from_f64(value_to_f64(a, &self.strings) / value_to_f64(b, &self.strings)),
                            108 => JsValue::from_f64(value_to_f64(a, &self.strings) * value_to_f64(b, &self.strings)),
                            111 => {
                                let au = to_uint32_f64(value_to_f64(a, &self.strings));
                                let bu = to_uint32_f64(value_to_f64(b, &self.strings)) & 0x1F;
                                JsValue::from_number((au >> bu) as f64)
                            }
                            _ => unreachable!(),
                        }
                    };
                    match self.set_property_or_env(target, key, res, false) {
                        Ok(PropSet::Done) => {
                            self.stack[sp] = res;
                            sp += 1;
                        }
                        Ok(PropSet::Setter(setter, recv, sval)) => {
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 2);
                            self.stack[arg_start] = sval;
                            sp = arg_start + 1;
                            let saved_flen = self.frames.len();
                            sync_to_self!();
                            match self.invoke_callable(
                                JsValue::from_obj(setter),
                                recv,
                                arg_start,
                                1,
                                arg_start,
                                INVOKE_APPLY,
                                false,
                            ) {
                                CallOutcome::EnteredFrame => {
                                    if let Some(f) = self.frames.get_mut(saved_flen) {
                                        if f.kind == FrameType::Normal {
                                            f.kind = FrameType::OverrideReturn(res);
                                        }
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    self.stack[arg_start] = res;
                                    self.sp = arg_start + 1;
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropSet::ProxyTrap { trap, handler, target: pt, key: pk, val: pv, receiver }) => {
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 5);
                            self.stack[arg_start] = JsValue::from_obj(pt);
                            self.stack[arg_start + 1] = pk;
                            self.stack[arg_start + 2] = pv;
                            self.stack[arg_start + 3] = receiver;
                            sp = arg_start + 4;
                            let saved_flen = self.frames.len();
                            sync_to_self!();
                            match self.invoke_callable(
                                JsValue::from_obj(trap),
                                JsValue::from_obj(handler),
                                arg_start,
                                4,
                                arg_start,
                                INVOKE_APPLY,
                                false,
                            ) {
                                CallOutcome::EnteredFrame => {
                                    if let Some(f) = self.frames.get_mut(saved_flen) {
                                        if f.kind == FrameType::Normal {
                                            f.kind = FrameType::OverrideReturn(res);
                                        }
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    self.stack[arg_start] = res;
                                    self.sp = arg_start + 1;
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropSet::WithProxyHas { wo, name, has_hook, val }) => {
                            let ret_dst = sp;
                            let wu = WithUnscopablesCont {
                                wo,
                                name,
                                env_parent: None,
                                stage: 4,
                                resolve_mode: 3,
                                update_op: 0,
                                set_val: val,
                                set_result_val: res,
                                ret_dst,
                                next_pc: pc,
                                caller: Caller { scope, ..self.save_caller() },
                            };
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 3);
                            self.stack[arg_start] = JsValue::from_obj(wo);
                            self.stack[arg_start + 1] = JsValue::from_str(name);
                            sp = arg_start + 2;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(has_hook), JsValue::UNDEFINED, arg_start, 2, ret_dst, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let gv = self.stack[ret_dst];
                                    self.resume_with_unscopables_cont(wu, gv);
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Err(err) => handle_throw!(err),
                    }
                }
                // 100, 101, 103, 104, 106, 107, 109, 110, 112, 113: Static compound assignments
                100 | 101 | 103 | 104 | 106 | 107 | 109 | 110 | 112 | 113 => {
                    if matches!(op, 100 | 101) {
                        ensure_primitive!(sp - 2, "default", op_pc);
                        ensure_primitive!(sp - 1, "default", op_pc);
                    } else {
                        ensure_numeric!(sp - 2, op_pc);
                        ensure_numeric!(sp - 1, op_pc);
                    }
                    let b = self.stack[sp - 1];
                    let a = self.stack[sp - 2];
                    let idx = self.stack[sp - 3].to_i32_fast() as usize;
                    let depth = self.stack[sp - 4].to_i32_fast() as u32;
                    sp -= 4;

                    let res = if matches!(op, 100 | 101) {
                        match self.js_add(a, b) {
                            Ok(v) => v,
                            Err(err) => handle_throw!(err),
                        }
                    } else if a.is_bigint() || b.is_bigint() {
                        let bi_op = match op {
                            103 | 104 => 80,
                            106 | 107 => 96,
                            109 | 110 => 95,
                            112 | 113 => {
                                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "BigInts have no unsigned right shift, use >> instead");
                                handle_throw!(err);
                            }
                            _ => unreachable!(),
                        };
                        match self.bigint_binop(a, b, bi_op) {
                            Ok(v) => v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        match op {
                            103 | 104 => {
                                if JsValue::both_int32(a, b) {
                                    match a.as_i32_unchecked().checked_sub(b.as_i32_unchecked()) {
                                        Some(v) => JsValue::from_i32(v),
                                        None => JsValue::from_f64(a.as_i32_unchecked() as f64 - b.as_i32_unchecked() as f64),
                                    }
                                } else {
                                    JsValue::from_f64(value_to_f64(a, &self.strings) - value_to_f64(b, &self.strings))
                                }
                            }
                            106 | 107 => JsValue::from_f64(value_to_f64(a, &self.strings) / value_to_f64(b, &self.strings)),
                            109 | 110 => JsValue::from_f64(value_to_f64(a, &self.strings) * value_to_f64(b, &self.strings)),
                            112 | 113 => {
                                let au = to_uint32_f64(value_to_f64(a, &self.strings));
                                let bu = to_uint32_f64(value_to_f64(b, &self.strings)) & 0x1F;
                                JsValue::from_number((au >> bu) as f64)
                            }
                            _ => unreachable!(),
                        }
                    };

                    let env_ref = if depth == 0 { scope } else { self.heap.env_outer(scope, depth) };
                    let checked = matches!(op, 100 | 103 | 106 | 109 | 112);
                    let env = self.heap.get_env_mut(env_ref);
                    if checked && (env.get_flag(idx) & SLOT_FROZEN) != 0 {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Assignment to constant variable.",
                        );
                        handle_throw!(err);
                    }
                    env.set_slot(idx, res);
                    self.stack[sp] = res;
                    sp += 1;
                }
                // 114: Delete
                114 => {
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
                    sp -= 2;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let mut ok = true;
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
                                    let env_with = self.heap.get_env(er).with_obj;
                                    if let Some(wo) = env_with {
                                        if self.lookup_proto_prop(Some(wo), PropKey::Str(name)).is_some()
                                            && !self.is_unscopable(wo, name)
                                        {
                                            if let Some(props) = self.heap.own_props_mut(wo) {
                                                ok = prop_list_delete(props, PropKey::Str(name));
                                            }
                                            resolved = true;
                                            break;
                                        }
                                    }
                                    if let Some(ind) = &self.heap.get_env(er).indirect {
                                        if ind.iter().any(|(ln, _, _)| *ln == name) {
                                            ok = false;
                                            resolved = true;
                                            break;
                                        }
                                    }
                                    if let Some(slot) = self.heap.get_env(er).resolve_index(name) {
                                        let flags = self.heap.get_env(er).get_flag(slot);
                                        if (flags & SLOT_DELETABLE) != 0 {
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
                                    if let Some(props) = self.heap.own_props_mut(r) {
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
                // 115: ThrowReferenceError
                115 => {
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
                // 116, 119, 126, 129: Dynamic ++ / -- (postfix & prefix)
                116 | 119 | 126 | 129 => {
                    let target_peek = self.stack[sp - 2];
                    let is_env = target_peek.as_obj().map_or(false, |r| matches!(self.heap.get(r), HeapObj::Env(_)));
                    if !target_peek.is_nullish() && !is_env && self.is_coercible_key(self.stack[sp - 1]) {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 1, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 2;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let uc = UpdateOpCont {
                        is_static: false,
                        is_inc: op == 119 || op == 126,
                        is_post: op == 116 || op == 119,
                        checked: false,
                        stage: 0,
                        target,
                        key,
                        result_val: JsValue::UNDEFINED,
                        ret_dst: sp,
                        next_pc: pc,
                        caller: Caller { scope, ..self.save_caller() },
                    };
                    sync_to_self!();
                    match self.start_dynamic_update_op(uc) {
                        CoerceOutcome::Ready | CoerceOutcome::Called => {
                            sync_from_self!();
                            continue;
                        }
                        CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                        CoerceOutcome::Throw(err) => {
                            sync_from_self!();
                            handle_throw!(err);
                        }
                    }
                }
                // 117, 118, 120, 121, 127, 128, 130, 131: Static ++ / -- (postfix & prefix)
                117 | 118 | 120 | 121 | 127 | 128 | 130 | 131 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    sp -= 2;
                    let env_ref = if depth == 0 { scope } else { self.heap.env_outer(scope, depth) };
                    let checked = matches!(op, 117 | 120 | 127 | 130);
                    let is_inc = matches!(op, 120 | 121 | 127 | 128);
                    let is_post = matches!(op, 117 | 118 | 120 | 121);

                    let old = self.heap.get_env(env_ref).get_slot(idx);
                    if old.is_empty() {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.reference_error_proto,
                            "ReferenceError",
                            "Cannot access variable before initialization",
                        );
                        handle_throw!(err);
                    }
                    if old.is_int32() {
                        let env = self.heap.get_env_mut(env_ref);
                        if checked && (env.get_flag(idx) & SLOT_FROZEN) != 0 {
                            let err = make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.type_error_proto,
                                "TypeError",
                                "Assignment to constant variable.",
                            );
                            handle_throw!(err);
                        }
                        let oi = old.as_i32_unchecked();
                        let next = if is_inc {
                            oi.checked_add(1).map_or_else(|| JsValue::from_f64(oi as f64 + 1.0), JsValue::from_i32)
                        } else {
                            oi.checked_sub(1).map_or_else(|| JsValue::from_f64(oi as f64 - 1.0), JsValue::from_i32)
                        };
                        env.set_slot(idx, next);
                        self.stack[sp] = if is_post { old } else { next };
                        sp += 1;
                    } else {
                        let uc = UpdateOpCont {
                            is_static: true,
                            is_inc,
                            is_post,
                            checked,
                            stage: 0,
                            target: JsValue::from_obj(env_ref),
                            key: JsValue::from_i32(idx as i32),
                            result_val: JsValue::UNDEFINED,
                            ret_dst: sp,
                            next_pc: pc,
                            caller: Caller { scope, ..self.save_caller() },
                        };
                        sync_to_self!();
                        match self.drive_update_op_with_old(uc, old) {
                            CoerceOutcome::Ready | CoerceOutcome::Called => {
                                sync_from_self!();
                                continue;
                            }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => {
                                sync_from_self!();
                                handle_throw!(err);
                            }
                        }
                    }
                }
                // 122: PrefixUnaryPlus (+)
                122 => {
                    ensure_primitive!(sp - 1, "number", op_pc);
                    let v = self.stack[sp - 1];
                    if v.is_bigint() || v.is_sym() {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Cannot convert a BigInt or Symbol value to a number",
                        );
                        handle_throw!(err);
                    }
                    if !v.is_number() {
                        self.stack[sp - 1] = JsValue::from_number(value_to_f64(v, &self.strings));
                    }
                }
                // 123: PrefixUnaryMinus (-)
                123 => {
                    ensure_primitive!(sp - 1, "number", op_pc);
                    let v = self.stack[sp - 1];
                    if let Some(br) = v.as_bigint() {
                        let neg = match self.heap.get(br) {
                            HeapObj::BigInt(bi) => bi.neg(),
                            _ => JsBigInt::zero(),
                        };
                        self.stack[sp - 1] = JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(neg)));
                    } else if v.is_sym() {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Cannot convert a Symbol value to a number",
                        );
                        handle_throw!(err);
                    } else {
                        self.stack[sp - 1] = if v.is_int32() {
                            let i = v.as_i32_unchecked();
                            if i == 0 {
                                JsValue::from_f64(-0.0)
                            } else if i == i32::MIN {
                                JsValue::from_f64(-(i as f64))
                            } else {
                                JsValue::from_i32(-i)
                            }
                        } else {
                            JsValue::from_f64(-value_to_f64(v, &self.strings))
                        };
                    }
                }
                // 125: PrefixTilde (~)
                125 => {
                    ensure_primitive!(sp - 1, "number", op_pc);
                    let v = self.stack[sp - 1];
                    if let Some(br) = v.as_bigint() {
                        let not = match self.heap.get(br) {
                            HeapObj::BigInt(bi) => bi.bitnot(),
                            _ => JsBigInt::zero(),
                        };
                        self.stack[sp - 1] = JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(not)));
                    } else if v.is_sym() {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Cannot convert a Symbol value to a number",
                        );
                        handle_throw!(err);
                    } else {
                        let i = if v.is_int32() { v.as_i32_unchecked() } else { to_int32_f64(value_to_f64(v, &self.strings)) };
                        self.stack[sp - 1] = JsValue::from_i32(!i);
                    }
                }
                // 132: Debugger
                132 => {
                    if self.debug_enabled {
                        self.pc = pc;
                        self.sp = sp;
                        self.scope = scope;
                        return StepResult::DebuggerPause;
                    }
                }
                // 133: CreateClass
                133 => {
                    sp -= 3;
                    let ctor_val = self.stack[sp];
                    let super_val = self.stack[sp + 1];
                    let name_val = self.stack[sp + 2];

                    let has_heritage = !super_val.is_undefined();
                    let mut proto_parent = Some(self.realm.object_proto);
                    let mut ctor_parent = Some(self.realm.function_proto);

                    if has_heritage {
                        if super_val.is_null() {
                            proto_parent = None;
                        } else if self.is_constructor_val(super_val) {
                            let sr = super_val.as_obj().unwrap();
                            let make_cc = |this: &Self, scope: GcRef, pc: usize, ret_dst: usize| CreateClassProtoCont {
                                ctor_val,
                                super_ref: sr,
                                name_val,
                                op_pc,
                                next_pc: pc,
                                ret_dst,
                                caller: Caller { scope, ..this.save_caller() },
                            };
                            let proto_val = match self.get_property_or_env(super_val, JsValue::from_str(self.wk.prototype)) {
                                Ok(PropGet::Value(v)) => v,
                                Ok(PropGet::Getter(getter, recv)) => {
                                    let cc = make_cc(self, scope, pc, sp);
                                    let arg_start = sp;
                                    self.ensure_stack(arg_start + 2);
                                    sync_to_self!();
                                    let saved_flen = self.frames.len();
                                    let saved_glen = self.gen_callers.len();
                                    match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, 0, arg_start, INVOKE_APPLY, false) {
                                        CallOutcome::EnteredFrame => {
                                            let cidx = self.continuations.len();
                                            self.continuations.push(NativeContinuation::CreateClassProto(cc));
                                            self.attach_continuation(saved_flen, saved_glen, cidx);
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::Returned => {
                                            let pv = self.stack[arg_start];
                                            sync_from_self!();
                                            pv
                                        }
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => handle_throw!(err),
                                    }
                                }
                                Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
                                    let cc = make_cc(self, scope, pc, sp);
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
                                            self.continuations.push(NativeContinuation::CreateClassProto(cc));
                                            self.attach_continuation(saved_flen, saved_glen, cidx);
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::Returned => {
                                            let pv = self.stack[arg_start];
                                            self.sp = arg_start;
                                            sync_from_self!();
                                            pv
                                        }
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => handle_throw!(err),
                                    }
                                }
                                Err(err) => {
                                    handle_throw!(err);
                                }
                                _ => JsValue::UNDEFINED,
                            };
                            if proto_val.is_null() {
                                proto_parent = None;
                            } else if let Some(pr) = proto_val.as_obj() {
                                proto_parent = Some(pr);
                            } else {
                                let err = make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.type_error_proto,
                                    "TypeError",
                                    "Class extends value does not have valid prototype property",
                                );
                                handle_throw!(err);
                            }
                            ctor_parent = Some(sr);
                        } else {
                            let err = make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.type_error_proto,
                                "TypeError",
                                "Class extends value is not a constructor or null",
                            );
                            handle_throw!(err);
                        }
                    }

                    let class_ref = self.finish_create_class(ctor_val, ctor_parent, proto_parent, name_val, op_pc);
                    self.stack[sp] = JsValue::from_obj(class_ref);
                    sp += 1;
                }
                // 134: DefineMethod
                134 => {
                    if self.stack[sp - 3].is_obj() {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 3, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 4;
                    let obj = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let fn_val = self.stack[sp + 2];
                    let enumerable = self.is_truthy(self.stack[sp + 3]);
                    if let Some(or) = obj.as_obj() {
                        let k = self.to_property_key(key);
                        if let Some(props) = self.heap.own_props(or) {
                            if let Some(existing) = prop_list_get(props, k) {
                                if !existing.configurable {
                                    let err = make_error_obj(
                                        &mut self.heap,
                                        &mut self.strings,
                                        &self.wk,
                                        self.realm.type_error_proto,
                                        "TypeError",
                                        "Cannot redefine non-configurable property",
                                    );
                                    handle_throw!(err);
                                }
                            }
                        }
                        if let Some(fr) = fn_val.as_obj() {
                            if let HeapObj::Fn(f) = self.heap.get_mut(fr) {
                                f.home_object = Some(or);
                            }
                            self.set_function_name_for_key(fr, k, "");
                        }
                        self.heap.define_own_prop(or, k, PropDesc::method(fn_val, enumerable));
                    }
                    self.stack[sp] = obj;
                    sp += 1;
                }
                // 135: DefineGetter | 136: DefineSetter
                135 | 136 => {
                    if self.stack[sp - 3].is_obj() {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 3, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 4;
                    let obj = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let fn_val = self.stack[sp + 2];
                    let enumerable = self.is_truthy(self.stack[sp + 3]);
                    if let Some(or) = obj.as_obj() {
                        let k = self.to_property_key(key);
                        if let Some(fr) = fn_val.as_obj() {
                            if let HeapObj::Fn(f) = self.heap.get_mut(fr) {
                                f.home_object = Some(or);
                            }
                            self.set_function_name_for_key(fr, k, if op == 135 { "get " } else { "set " });
                        }
                        let (mut get_fn, mut set_fn) = (None, None);
                        if let Some(props) = self.heap.own_props(or) {
                            if let Some(existing) = prop_list_get(props, k) {
                                if !existing.configurable {
                                    let err = make_error_obj(
                                        &mut self.heap,
                                        &mut self.strings,
                                        &self.wk,
                                        self.realm.type_error_proto,
                                        "TypeError",
                                        "Cannot redefine non-configurable property",
                                    );
                                    handle_throw!(err);
                                }
                                if let PropKind::Accessor { get, set } = existing.kind {
                                    get_fn = get;
                                    set_fn = set;
                                }
                            }
                        }
                        if op == 135 {
                            get_fn = fn_val.as_obj();
                        } else {
                            set_fn = fn_val.as_obj();
                        }
                        self.heap.define_own_prop(
                            or,
                            k,
                            PropDesc {
                                kind: PropKind::Accessor { get: get_fn, set: set_fn },
                                enumerable,
                                configurable: true,
                            },
                        );
                    }
                    self.stack[sp] = obj;
                    sp += 1;
                }
                // 137: Yield
                137 => {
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
                            let w = g.awaiting_ys_kind == 4;
                            let rk = g.pending_resume_kind;
                            if w {
                                g.awaiting_ys_kind = 0;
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
                                g.awaiting_ys_kind = 4;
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
                // 138: YieldResume
                138 => {
                    if let Some(gc) = self.gen_callers.last().copied() {
                        let (kind, val, is_ag, saved_aw) = match self.heap.get_mut(gc.gen_ref) {
                            HeapObj::Generator(g) => {
                                let k = g.pending_resume_kind;
                                let v = g.pending_resume_val;
                                let aw = g.awaiting_ys_kind;
                                g.pending_resume_kind = GEN_RESUME_NEXT;
                                if aw == 5 { g.awaiting_ys_kind = 0; }
                                (k, v, g.is_async_gen, aw)
                            }
                            _ => (GEN_RESUME_NEXT, JsValue::UNDEFINED, false, 0),
                        };
                        if saved_aw == 5 {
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
                // 139: YieldStar (`yield* iterable`)
                139 => {
                    let gc = *self.gen_callers.last().expect("yield* outside generator");
                    let (existing_del, saved_ys_kind) = match self.heap.get_mut(gc.gen_ref) {
                        HeapObj::Generator(g) => {
                            let aw = g.awaiting_ys_kind;
                            g.awaiting_ys_kind = 0;
                            (g.delegate, aw)
                        }
                        _ => (None, 0),
                    };
                    if saved_ys_kind == 5 {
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
                    if saved_ys_kind == 6 {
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
                    if saved_ys_kind >= 1 && saved_ys_kind <= 3 {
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
                            resume_kind: saved_ys_kind - 1,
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
                        // Pop sent value pushed on resume (if any, and not already popped by saved_ys_kind == 6)
                        if saved_ys_kind != 6 && sp > gc.gen_sp_base {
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
                    if saved_ys_kind == 0 && existing_del.is_some() {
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
                            if let Some(final_val) = self.suspend_async_gen_await_return_kind(rv, op_pc, 6, false) {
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
                // 140: Await (supports both async functions/generators AND module top-level await!)
                140 => {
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
                                Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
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
                // 141: SuperCall
                141 => {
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
                    let ctor = self.effective_constructor(super_fn.as_obj().unwrap(), &mut inits);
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
                // 142: ArraySpread (supports String, Array, Set, TypedArray, and custom `[Symbol.iterator]`!)
                142 => {
                    sp -= 1;
                    let iterable = self.stack[sp];
                    let arr_val = self.stack[sp - 1];
                    if let Some(ar) = arr_val.as_obj() {
                        if !iterable.is_nullish() {
                            let fast_items: Option<Vec<JsValue>> = match iterable.as_obj().map(|ir| (ir, self.heap.get(ir))) {
                                Some((ir, HeapObj::Array(src))) if self.is_plain_iterable(ir) => Some(src.to_vec()),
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
                                    stage: 0,
                                    slot,
                                    next_pc: pc,
                                    saved_sp: sp,
                                    caller: Caller { scope, ..self.save_caller() },
                                };
                                sync_to_self!();
                                if let Some((sc, method)) = self.read_for_array_spread(sc, iterable, JsValue::from_sym(SYM_ITERATOR), 4) {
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
                // 143: TemplateObject (ES262 GetTemplateObject: per-realm cached, deeply frozen!)
                143 => {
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
                    let mut cooked_props = Vec::with_capacity(count + 2);
                    let mut raw_props = Vec::with_capacity(count + 1);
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
                // 144: MakeSuperReference
                144 => {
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
                // 145: DefineClassField | 153: DefineAutoAccessor
                145 | 153 => {
                    if !self.is_truthy(self.stack[sp - 3]) && self.stack[sp - 4].is_obj() {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 4, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 4;
                    let name = self.stack[sp];
                    let is_private = self.is_truthy(self.stack[sp + 1]);
                    let init_fn = self.stack[sp + 2];
                    let is_static = self.is_truthy(self.stack[sp + 3]);
                    let ctor_val = self.stack[sp - 1];
                    let (Some(ctor_ref), Some(init_ref)) = (ctor_val.as_obj(), init_fn.as_obj()) else {
                        continue;
                    };
                    let brand: Option<GcRef> = if is_private {
                        let nstr = self.to_str_key(name);
                        self.heap.env_resolve_opt(scope, nstr)
                            .and_then(|(er, slot)| self.heap.get_env(er).get_slot(slot).as_obj())
                    } else {
                        None
                    };
                    // Set homeObject on initializer
                    let home = if is_static {
                        Some(ctor_ref)
                    } else {
                        self.lookup_proto_prop(Some(ctor_ref), PropKey::Str(self.wk.prototype))
                            .and_then(|d| match d.kind {
                                PropKind::Data { value, .. } => value.as_obj(),
                                _ => None,
                            })
                    };
                    if is_static && !is_private && self.to_property_key(name) == PropKey::Str(self.wk.prototype) {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Classes may not have a static property named 'prototype'",
                        );
                        handle_throw!(err);
                    }
                    if let HeapObj::Fn(f) = self.heap.get_mut(init_ref) {
                        f.home_object = home;
                        f.in_class_init = true;
                    }
                    let storage = if op == 153 {
                        // DefineAutoAccessor: allocate private storage + getter/setter pair
                        let slots = self.heap.alloc(HeapObj::PrivateBrand(JsPrivateBrand {
                            entries: Vec::new(),
                            is_method_or_accessor: false,
                            method: None,
                            get: None,
                            set: None,
                        }));
                        let getter = self.heap.alloc(HeapObj::AutoAccessorFn(JsAutoAccessorFn {
                            storage: slots,
                            is_setter: false,
                            proto: Some(self.realm.function_proto),
                        }));
                        let setter = self.heap.alloc(HeapObj::AutoAccessorFn(JsAutoAccessorFn {
                            storage: slots,
                            is_setter: true,
                            proto: Some(self.realm.function_proto),
                        }));
                        if let Some(br) = brand {
                            if let HeapObj::PrivateBrand(pb) = self.heap.get_mut(br) {
                                pb.is_method_or_accessor = true;
                                pb.get = Some(getter);
                                pb.set = Some(setter);
                            }
                            if is_static {
                                if let HeapObj::PrivateBrand(pb) = self.heap.get_mut(br) {
                                    pb.entries.push((ctor_ref, JsValue::UNDEFINED));
                                }
                            } else {
                                self.register_class_init(ctor_ref, false, ClassInitItem::PrivateBrandInstall { brand: br }, true);
                            }
                        } else if let Some(target_obj) = home {
                            let pk = self.to_property_key(name);
                            self.heap.define_own_prop(
                                target_obj,
                                pk,
                                PropDesc {
                                    kind: PropKind::Accessor { get: Some(getter), set: Some(setter) },
                                    enumerable: false,
                                    configurable: true,
                                },
                            );
                        }
                        Some(slots)
                    } else {
                        brand
                    };
                    self.register_class_init(
                        ctor_ref,
                        is_static,
                        ClassInitItem::Field {
                            name,
                            storage,
                            initializer: init_ref,
                        },
                        false,
                    );
                }
                // 146: InitializeStaticElements
                146 => {
                    let ctor_val = self.stack[sp - 1];
                    if let Some(ctor_ref) = ctor_val.as_obj() {
                        let items = self.take_class_static_inits(ctor_ref);
                        if !items.is_empty() {
                            sync_to_self!();
                            let cif = ClassInitFrame {
                                receiver: ctor_ref,
                                items,
                                index: 0,
                                skip_finalize: false,
                                ret_dst: sp,
                                restore_sp: sp,
                                push_receiver: false,
                                caller_pc: self.pc,
                                caller: self.save_caller(),
                            };
                            match self.drive_class_init_frame(cif) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                    }
                }
                // 147: DefineStaticBlock
                147 => {
                    sp -= 1;
                    let block_val = self.stack[sp];
                    let ctor_val = self.stack[sp - 1];
                    if let (Some(ctor_ref), Some(block_ref)) = (ctor_val.as_obj(), block_val.as_obj()) {
                        if let HeapObj::Fn(f) = self.heap.get_mut(block_ref) {
                            f.home_object = Some(ctor_ref);
                            f.in_class_init = true;
                        }
                        self.register_class_init(
                            ctor_ref,
                            true,
                            ClassInitItem::StaticBlock { block_fn: block_ref },
                            false,
                        );
                    }
                }
                // 148: CreatePrivateName
                148 => {
                    sp -= 1;
                    let name = self.to_str_key(self.stack[sp]);
                    let brand = self.heap.alloc(HeapObj::PrivateBrand(JsPrivateBrand {
                        entries: Vec::new(),
                        is_method_or_accessor: false,
                        method: None,
                        get: None,
                        set: None,
                    }));
                    if let Some((er, slot)) = self.heap.env_resolve_opt(scope, name) {
                        let env = self.heap.get_env_mut(er);
                        env.set_flag(slot, env.get_flag(slot) & !SLOT_TDZ);
                        env.set_slot(slot, JsValue::from_obj(brand));
                    } else {
                        self.heap.get_env_mut(scope).push_binding(name, JsValue::from_obj(brand), 0);
                    }
                }
                // 149: DefinePrivateMethod
                149 => {
                    sp -= 3;
                    let name_val = self.stack[sp];
                    let fn_val = self.stack[sp + 1];
                    let is_static = self.is_truthy(self.stack[sp + 2]);
                    let ctor_val = self.stack[sp - 1];
                    if let (Some(ctor_ref), Some(fn_ref)) = (ctor_val.as_obj(), fn_val.as_obj()) {
                        let nstr = self.to_str_key(name_val);
                        let raw_name = self.strings.get(nstr).to_rust_string();
                        let bracket_name = self.strings.intern_str(&format!("[{raw_name}]"));
                        let brand_opt = self.heap.env_resolve_opt(scope, bracket_name)
                            .and_then(|(er, slot)| self.heap.get_env(er).get_slot(slot).as_obj());
                        let fn_type = match self.heap.get(fn_ref) {
                            HeapObj::Fn(f) => f.fn_type,
                            _ => 0,
                        };
                        let home = if is_static {
                            Some(ctor_ref)
                        } else {
                            self.lookup_proto_prop(Some(ctor_ref), PropKey::Str(self.wk.prototype))
                                .and_then(|d| match d.kind {
                                    PropKind::Data { value, .. } => value.as_obj(),
                                    _ => None,
                                })
                        };
                        if let HeapObj::Fn(f) = self.heap.get_mut(fn_ref) {
                            f.home_object = home;
                        }
                        if let Some(br) = brand_opt {
                            let already_installed = match self.heap.get_mut(br) {
                                HeapObj::PrivateBrand(pb) => {
                                    let was = pb.is_method_or_accessor;
                                    pb.is_method_or_accessor = true;
                                    if fn_type == FN_TYPE_GETTER {
                                        pb.get = Some(fn_ref);
                                    } else if fn_type == FN_TYPE_SETTER {
                                        pb.set = Some(fn_ref);
                                    } else {
                                        pb.method = Some(fn_ref);
                                    }
                                    was
                                }
                                _ => true,
                            };
                            if !already_installed {
                                if is_static {
                                    if let HeapObj::PrivateBrand(pb) = self.heap.get_mut(br) {
                                        pb.entries.push((ctor_ref, JsValue::UNDEFINED));
                                    }
                                } else {
                                    self.register_class_init(
                                        ctor_ref,
                                        false,
                                        ClassInitItem::PrivateBrandInstall { brand: br },
                                        true,
                                    );
                                }
                            }
                        }
                    }
                }
                // 150: AddDisposableResource (`using x = res` / `await using x = res`)
                150 => {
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
                        stage: if is_async { 0 } else { 1 },
                        disposables_id,
                        slot: sp,
                        next_pc: pc,
                        saved_sp: sp,
                        caller: Caller { scope, ..self.save_caller() },
                    };
                    sync_to_self!();
                    if is_async {
                        self.lookup_disposable_sym(dm, SYM_ASYNC_DISPOSE, 0);
                    } else {
                        self.lookup_disposable_sym(dm, SYM_DISPOSE, 1);
                    }
                    sync_from_self!();
                    if !self.last_error.is_undefined() {
                        let err = self.last_error;
                        self.last_error = JsValue::UNDEFINED;
                        handle_throw!(err);
                    }
                    continue;
                }
                // 151: DisposeResources
                151 => {
                    let disp_id = self.try_frames.last().map_or(0, |tf| tf.disposables_id);
                    let next_res = if disp_id != 0 {
                        self.disposables
                            .iter_mut()
                            .find(|(i, _)| *i == disp_id)
                            .and_then(|(_, list)| list.pop())
                    } else {
                        None
                    };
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
                                        if let Some(done_v) = self.suspend_for_disposal_await(await_val, op_pc) {
                                            return StepResult::Done(done_v);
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
                                        if let Some(done_v) = self.suspend_for_disposal_await(JsValue::from_obj(rej_p), op_pc) {
                                            return StepResult::Done(done_v);
                                        }
                                    } else {
                                        self.record_disposal_error(err);
                                    }
                                    sync_from_self!();
                                }
                            }
                        } else if is_async {
                            pc = op_pc;
                            sync_to_self!();
                            if let Some(done_v) = self.suspend_for_disposal_await(JsValue::UNDEFINED, op_pc) {
                                return StepResult::Done(done_v);
                            }
                            sync_from_self!();
                        } else {
                            pc = op_pc;
                        }
                    } else if disp_id != 0 {
                        self.disposables.retain(|(i, _)| *i != disp_id);
                        if let Some(tf) = self.try_frames.last_mut() {
                            tf.disposables_id = 0;
                        }
                    }
                }
                // 152: PendingCompletion
                152 => {
                    let completion = match self.try_frames.last().map(|tf| tf.resolve_kind) {
                        Some(ResolveKind::Throw) => 1,
                        Some(ResolveKind::Return) => 2,
                        _ => 0,
                    };
                    self.ensure_stack(sp + 1);
                    self.stack[sp] = JsValue::from_i32(completion);
                    sp += 1;
                }
                // 154: CollectDecorators
                154 => {
                    sp -= 2;
                    let count = self.stack[sp].to_i32_fast().max(0) as usize;
                    let is_class = self.is_truthy(self.stack[sp + 1]);
                    let mut decs = Vec::with_capacity(count);
                    for _ in 0..count {
                        sp -= 2;
                        let recv = self.stack[sp];
                        let fn_val = self.stack[sp + 1];
                        let Some(fn_ref) = fn_val.as_obj() else {
                            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Decorator is not a function");
                            handle_throw!(err);
                        };
                        decs.push((recv, fn_ref));
                    }
                    if is_class {
                        let dl = self.heap.alloc(HeapObj::DecoratorList(decs));
                        self.ensure_stack(sp + 1);
                        self.stack[sp] = JsValue::from_obj(dl);
                        sp += 1;
                    } else if let Some(ctor_ref) = self.stack[sp - 1].as_obj() {
                        if let Some((_, ds)) = self.decorations.iter_mut().find(|(c, _)| *c == ctor_ref) {
                            ds.pending = decs;
                        }
                    }
                }
                // 155: BeginDecorators
                155 => {
                    sp -= 2;
                    let ctor_val = self.stack[sp];
                    let named = self.is_truthy(self.stack[sp + 1]);
                    let key_val = if named { sp -= 1; Some(self.stack[sp]) } else { None };
                    sp -= 1;
                    let dl_val = self.stack[sp];
                    let class_decorators = dl_val.as_obj().and_then(|r| match self.heap.get(r) {
                        HeapObj::DecoratorList(v) => Some(v.clone()),
                        _ => None,
                    }).unwrap_or_default();
                    if let Some(ctor_ref) = ctor_val.as_obj() {
                        let super_meta = self.heap.proto_of(ctor_ref).and_then(|sp_ref| {
                            self.lookup_proto_prop(Some(sp_ref), PropKey::Sym(SYM_METADATA))
                                .and_then(|d| match d.kind { PropKind::Data { value, .. } => value.as_obj(), _ => None })
                        });
                        let metadata = self.heap.alloc(HeapObj::Object(JsObject::new(super_meta)));
                        self.decorations.push((ctor_ref, DecorationState {
                            class_decorators,
                            pending: Vec::new(),
                            elements: Vec::new(),
                            metadata,
                            result_ctor: ctor_ref,
                        }));
                    }
                    if let Some(kv) = key_val {
                        self.stack[sp] = kv;
                        sp += 1;
                    }
                    self.stack[sp] = ctor_val;
                    sp += 1;
                }
                // 156: DefineDecoratedMethod
                156 => {
                    sp -= 3;
                    let name_val = self.stack[sp];
                    let fn_val = self.stack[sp + 1];
                    let is_static = self.is_truthy(self.stack[sp + 2]);
                    let ctor_val = self.stack[sp - 1];
                    if let (Some(ctor_ref), Some(fn_ref)) = (ctor_val.as_obj(), fn_val.as_obj()) {
                        let fn_type = match self.heap.get(fn_ref) { HeapObj::Fn(f) => f.fn_type, _ => 0 };
                        let kind = if fn_type == FN_TYPE_GETTER { 1 } else if fn_type == FN_TYPE_SETTER { 2 } else { 0 };
                        let home = if is_static {
                            Some(ctor_ref)
                        } else {
                            self.lookup_proto_prop(Some(ctor_ref), PropKey::Str(self.wk.prototype))
                                .and_then(|d| match d.kind { PropKind::Data { value, .. } => value.as_obj(), _ => None })
                        };
                        if let HeapObj::Fn(f) = self.heap.get_mut(fn_ref) { f.home_object = home; }
                        let decs = if let Some((_, ds)) = self.decorations.iter_mut().find(|(c, _)| *c == ctor_ref) {
                            core::mem::take(&mut ds.pending)
                        } else { Vec::new() };
                        if decs.is_empty() {
                            if let Some(target_obj) = home {
                                let pk = self.to_property_key(name_val);
                                let desc = match kind {
                                    1 => PropDesc { kind: PropKind::Accessor { get: Some(fn_ref), set: None }, enumerable: false, configurable: true },
                                    2 => PropDesc { kind: PropKind::Accessor { get: None, set: Some(fn_ref) }, enumerable: false, configurable: true },
                                    _ => PropDesc::method(JsValue::from_obj(fn_ref), false),
                                };
                                self.heap.define_own_prop(target_obj, pk, desc);
                            }
                        } else if let Some((_, ds)) = self.decorations.iter_mut().find(|(c, _)| *c == ctor_ref) {
                            ds.elements.push(DecoratedElement { name: name_val, kind, is_static, fn_ref, decorators: decs });
                        }
                    }
                }
                // 157: ApplyDecorators
                157 => {
                    let ctor_val = self.stack[sp - 1];
                    let Some(ctor_ref) = ctor_val.as_obj() else {
                        self.stack[sp] = ctor_val;
                        sp += 1;
                        continue;
                    };
                    let ds_opt = self.decorations.iter().position(|(c, _)| *c == ctor_ref).map(|i| self.decorations[i].1.clone());
                    let Some(ds) = ds_opt else {
                        self.stack[sp] = ctor_val;
                        sp += 1;
                        continue;
                    };
                    let result_ctor = ctor_ref;
                    // 1. Apply element decorators
                    let cname = match self.heap.get(ctor_ref) {
                        HeapObj::Fn(f) => JsValue::from_str(f.name),
                        HeapObj::NativeFn(f) => JsValue::from_str(f.name),
                        _ => JsValue::UNDEFINED,
                    };
                    let cur_el_fn = ds.elements.first().map_or(ctor_ref, |e| e.fn_ref);
                    let dc = ApplyDecoratorsCont {
                        ctor_ref,
                        result_ctor,
                        metadata: ds.metadata,
                        elements: ds.elements,
                        el_idx: 0,
                        el_dec_idx: 0,
                        cur_el_fn,
                        class_decorators: ds.class_decorators,
                        cls_dec_idx: 0,
                        cname,
                        slot: sp,
                        next_pc: pc,
                        saved_sp: sp,
                        caller: Caller { scope, ..self.save_caller() },
                    };
                    sync_to_self!();
                    self.drive_apply_decorators(dc);
                    sync_from_self!();
                    continue;
                }
                // 158: FinishDecorators
                158 => {
                    sp -= 2;
                    let ctor_val = self.stack[sp];
                    let result_val = self.stack[sp + 1];
                    if let (Some(ctor_ref), Some(res_ref)) = (ctor_val.as_obj(), result_val.as_obj()) {
                        self.decorations.retain(|(c, _)| *c != ctor_ref);
                        let items = self.take_class_static_inits(ctor_ref);
                        if !items.is_empty() {
                            sync_to_self!();
                            let cif = ClassInitFrame {
                                receiver: res_ref,
                                items,
                                index: 0,
                                skip_finalize: false,
                                ret_dst: sp,
                                restore_sp: sp + 1,
                                push_receiver: true,
                                caller_pc: self.pc,
                                caller: self.save_caller(),
                            };
                            match self.drive_class_init_frame(cif) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => {
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                    }
                    self.ensure_stack(sp + 1);
                    self.stack[sp] = result_val;
                    sp += 1;
                }
                // 159: ToString (ES262 ToString for template literal substitutions: ToPrimitive(..., "string"))
                159 => {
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
                // 160: RequireObjectCoercible | 161: RequireIteratorResult
                160 | 161 => {
                    let v = self.stack[sp - 1];
                    let problem = if op == 160 {
                        v.is_nullish().then_some("Cannot convert undefined or null to object")
                    } else {
                        (!v.is_obj()).then_some("Iterator result is not an object")
                    };
                    if let Some(msg) = problem {
                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", msg);
                        handle_throw!(err);
                    }
                }
                // 163: ResolveFunctionVar
                163 => {
                    let name = self.stack[sp - 1].as_str_unchecked();
                    self.stack[sp - 1] = self.resolve_function_var(scope, name);
                }
                other => {
                    sync_to_self!();
                    let err = VmError::UnsupportedOpcode(other);
                    self.last_vm_error = Some(err);
                    return StepResult::Error(err);
                }
            }
        }
    }
}
