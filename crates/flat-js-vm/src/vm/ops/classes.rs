//! Classes and decorators

use super::*;

impl Vm {
    /// Classes and their members
    pub(super) fn op_class(&mut self, op: i32) -> StepResult {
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
                op::CREATE_CLASS => {
                    sp -= 3;
                    let ctor_val = self.stack[sp];
                    let super_val = self.stack[sp + 1];
                    // A class without a name gets the one below the operands
                    let name_val = match self.stack[sp + 2] {
                        v if v.is_undefined() && sp > 0 => self.stack[sp - 1],
                        v => v,
                    };

                    // `undefined` also stands for a class without `extends`. One with it has a derived constructor,
                    // or `null` in place of a constructor.
                    let is_derived = ctor_val.is_null()
                        || ctor_val.as_obj().is_some_and(|r| matches!(self.heap.get(r), HeapObj::Fn(f) if f.fn_type == fn_type::DERIVED_CONSTRUCTOR));
                    let has_heritage = is_derived || !super_val.is_undefined();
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
                                Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver, .. }) => {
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
                op::DEFINE_METHOD => {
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
                op::DEFINE_GETTER | op::DEFINE_SETTER => {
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
                            self.set_function_name_for_key(fr, k, if op == op::DEFINE_GETTER { "get " } else { "set " });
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
                        if op == op::DEFINE_GETTER {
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
                op::DEFINE_CLASS_FIELD | op::DEFINE_AUTO_ACCESSOR => {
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
                    let mut name = self.stack[sp];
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
                    if is_private {
                        // The variable of a private name is called `[#name]`, but a function gets the name `#name`
                        let variable = self.to_str_key(name);
                        let text = self.strings.get(variable).to_rust_string();
                        name = JsValue::from_str(self.strings.intern_str(text.trim_start_matches('[').trim_end_matches(']')));
                    }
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
                    let storage = if op == op::DEFINE_AUTO_ACCESSOR {
                        // DefineAutoAccessor: allocate private storage + getter/setter pair
                        let slots = self.heap.alloc(HeapObj::PrivateBrand(JsPrivateBrand {
                            entries: Default::default(),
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
                                    pb.entries.set(ctor_ref.0, JsValue::UNDEFINED);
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
                op::INITIALIZE_STATIC_ELEMENTS => {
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
                op::DEFINE_STATIC_BLOCK => {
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
                op::CREATE_PRIVATE_NAME => {
                    sp -= 1;
                    let name = self.to_str_key(self.stack[sp]);
                    let brand = self.heap.alloc(HeapObj::PrivateBrand(JsPrivateBrand {
                        entries: Default::default(),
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
                op::DEFINE_PRIVATE_METHOD => {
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
                                    if fn_type == fn_type::GET_ACCESSOR {
                                        pb.get = Some(fn_ref);
                                    } else if fn_type == fn_type::SET_ACCESSOR {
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
                                        pb.entries.set(ctor_ref.0, JsValue::UNDEFINED);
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
                _ => unreachable!(),
            }
        }
    }

    /// Decorators
    pub(super) fn op_decorator(&mut self, op: i32) -> StepResult {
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
                op::COLLECT_DECORATORS => {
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
                op::BEGIN_DECORATORS => {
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
                op::DEFINE_DECORATED_METHOD => {
                    sp -= 3;
                    let name_val = self.stack[sp];
                    let fn_val = self.stack[sp + 1];
                    let is_static = self.is_truthy(self.stack[sp + 2]);
                    let ctor_val = self.stack[sp - 1];
                    if let (Some(ctor_ref), Some(fn_ref)) = (ctor_val.as_obj(), fn_val.as_obj()) {
                        let fn_type = match self.heap.get(fn_ref) { HeapObj::Fn(f) => f.fn_type, _ => 0 };
                        let kind = match fn_type {
                            fn_type::GET_ACCESSOR => MemberKind::Getter,
                            fn_type::SET_ACCESSOR => MemberKind::Setter,
                            _ => MemberKind::Method,
                        };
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
                                    MemberKind::Getter => PropDesc { kind: PropKind::Accessor { get: Some(fn_ref), set: None }, enumerable: false, configurable: true },
                                    MemberKind::Setter => PropDesc { kind: PropKind::Accessor { get: None, set: Some(fn_ref) }, enumerable: false, configurable: true },
                                    MemberKind::Method => PropDesc::method(JsValue::from_obj(fn_ref), false),
                                };
                                self.heap.define_own_prop(target_obj, pk, desc);
                            }
                        } else if let Some((_, ds)) = self.decorations.iter_mut().find(|(c, _)| *c == ctor_ref) {
                            ds.elements.push(DecoratedElement { name: name_val, kind, is_static, fn_ref, decorators: decs });
                        }
                    }
                }
                op::APPLY_DECORATORS => {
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
                op::FINISH_DECORATORS => {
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
                _ => unreachable!(),
            }
        }
    }
}
