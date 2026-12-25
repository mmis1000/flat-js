//! Class fields, decorators and `instanceof`

use super::*;

impl Vm {
    pub(super) fn restore_apply_decorators_caller(&mut self, dc: &ApplyDecoratorsCont) {
        self.restore_caller(dc.caller);
        self.pc = dc.next_pc;
        self.sp = dc.saved_sp;
    }

    pub(super) fn advance_apply_decorators(&mut self, mut dc: ApplyDecoratorsCont, ret: JsValue) {
        if dc.el_idx < dc.elements.len() {
            if !ret.is_undefined() {
                if let Some(nr) = ret.as_obj() { dc.cur_el_fn = nr; }
            }
            dc.el_dec_idx += 1;
            if dc.el_dec_idx >= dc.elements[dc.el_idx].decorators.len() {
                let el = &dc.elements[dc.el_idx];
                let target_obj = if el.is_static {
                    Some(dc.ctor_ref)
                } else {
                    self.lookup_proto_prop(Some(dc.ctor_ref), PropKey::Str(self.wk.prototype))
                        .and_then(|d| match d.kind { PropKind::Data { value, .. } => value.as_obj(), _ => None })
                };
                if let Some(to) = target_obj {
                    let pk = self.to_property_key(el.name);
                    let cur_fn = dc.cur_el_fn;
                    let desc = match el.kind {
                        MemberKind::Getter => PropDesc { kind: PropKind::Accessor { get: Some(cur_fn), set: None }, enumerable: false, configurable: true },
                        MemberKind::Setter => PropDesc { kind: PropKind::Accessor { get: None, set: Some(cur_fn) }, enumerable: false, configurable: true },
                        MemberKind::Method => PropDesc::method(JsValue::from_obj(cur_fn), false),
                    };
                    self.heap.define_own_prop(to, pk, desc);
                }
                dc.el_idx += 1;
                dc.el_dec_idx = 0;
                if dc.el_idx < dc.elements.len() {
                    dc.cur_el_fn = dc.elements[dc.el_idx].fn_ref;
                }
            }
        } else {
            if !ret.is_undefined() {
                if let Some(nr) = ret.as_obj() { dc.result_ctor = nr; }
            }
            dc.cls_dec_idx += 1;
        }
        self.drive_apply_decorators(dc);
    }

    pub(super) fn drive_apply_decorators(&mut self, mut dc: ApplyDecoratorsCont) {
        loop {
            while dc.el_idx < dc.elements.len() {
                if dc.el_dec_idx >= dc.elements[dc.el_idx].decorators.len() {
                    dc.el_idx += 1;
                    dc.el_dec_idx = 0;
                    if dc.el_idx < dc.elements.len() {
                        dc.cur_el_fn = dc.elements[dc.el_idx].fn_ref;
                    }
                    continue;
                }
                let (recv, dec_fn) = dc.elements[dc.el_idx].decorators[dc.el_dec_idx];
                let el_kind = dc.elements[dc.el_idx].kind;
                let el_name = dc.elements[dc.el_idx].name;
                let el_is_static = dc.elements[dc.el_idx].is_static;
                let kind_str = match el_kind {
                    MemberKind::Getter => "getter",
                    MemberKind::Setter => "setter",
                    MemberKind::Method => "method",
                };
                let mut ctx = JsObject::new(Some(self.realm.object_proto));
                let kk = PropKey::Str(self.strings.intern_str("kind"));
                let ks = PropKey::Str(self.strings.intern_str("static"));
                let kp = PropKey::Str(self.strings.intern_str("private"));
                let km = PropKey::Str(self.strings.intern_str("metadata"));
                let kv = JsValue::from_str(self.strings.intern_str(kind_str));
                prop_list_define(&mut ctx.props, kk, PropDesc::data(kv));
                prop_list_define(&mut ctx.props, PropKey::Str(self.wk.name), PropDesc::data(el_name));
                prop_list_define(&mut ctx.props, ks, PropDesc::data(JsValue::from_bool(el_is_static)));
                prop_list_define(&mut ctx.props, kp, PropDesc::data(JsValue::FALSE));
                prop_list_define(&mut ctx.props, km, PropDesc::data(JsValue::from_obj(dc.metadata)));
                let ctx_ref = self.heap.alloc(HeapObj::Object(ctx));
                let slot = dc.slot;
                self.ensure_stack(slot + 3);
                self.stack[slot] = JsValue::from_obj(dc.cur_el_fn);
                self.stack[slot + 1] = JsValue::from_obj(ctx_ref);
                self.sp = slot + 2;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(dec_fn), recv, slot, 2, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::ApplyDecorators(dc));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        return;
                    }
                    CallOutcome::Returned => {
                        let ret = self.stack[slot];
                        self.advance_apply_decorators(dc, ret);
                        return;
                    }
                    CallOutcome::Throw(err) => {
                        self.restore_apply_decorators_caller(&dc);
                        if !self.throw_value(err) { self.last_error = err; }
                        return;
                    }
                    _ => return,
                }
            }
            if dc.cls_dec_idx < dc.class_decorators.len() {
                let (recv, dec_fn) = dc.class_decorators[dc.cls_dec_idx];
                let mut ctx = JsObject::new(Some(self.realm.object_proto));
                let kk = PropKey::Str(self.strings.intern_str("kind"));
                let km = PropKey::Str(self.strings.intern_str("metadata"));
                let kv = JsValue::from_str(self.strings.intern_str("class"));
                prop_list_define(&mut ctx.props, kk, PropDesc::data(kv));
                prop_list_define(&mut ctx.props, PropKey::Str(self.wk.name), PropDesc::data(dc.cname));
                prop_list_define(&mut ctx.props, km, PropDesc::data(JsValue::from_obj(dc.metadata)));
                let ctx_ref = self.heap.alloc(HeapObj::Object(ctx));
                let slot = dc.slot;
                self.ensure_stack(slot + 3);
                self.stack[slot] = JsValue::from_obj(dc.result_ctor);
                self.stack[slot + 1] = JsValue::from_obj(ctx_ref);
                self.sp = slot + 2;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(dec_fn), recv, slot, 2, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::ApplyDecorators(dc));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        return;
                    }
                    CallOutcome::Returned => {
                        let ret = self.stack[slot];
                        self.advance_apply_decorators(dc, ret);
                        return;
                    }
                    CallOutcome::Throw(err) => {
                        self.restore_apply_decorators_caller(&dc);
                        if !self.throw_value(err) { self.last_error = err; }
                        return;
                    }
                    _ => return,
                }
            }
            // All decorators finished!
            self.heap.define_own_prop(dc.result_ctor, PropKey::Sym(SYM_METADATA), PropDesc::data(JsValue::from_obj(dc.metadata)));
            if let Some((_, st)) = self.decorations.iter_mut().find(|(c, _)| *c == dc.ctor_ref) {
                st.result_ctor = dc.result_ctor;
            }
            self.restore_apply_decorators_caller(&dc);
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = JsValue::from_obj(dc.result_ctor);
            self.sp += 1;
            return;
        }
    }

    pub(super) fn register_class_init(&mut self, ctor: GcRef, is_static: bool, item: ClassInitItem, prepend: bool) {
        let class = self.heap.class_ext_mut(ctor);
        let list = if is_static { &mut class.static_inits } else { &mut class.instance_inits };
        list.insert(if prepend { 0 } else { list.len() }, item);
    }

    pub(super) fn take_class_static_inits(&mut self, ctor: GcRef) -> Vec<ClassInitItem> {
        core::mem::take(&mut self.heap.class_ext_mut(ctor).static_inits)
    }

    /// `ctor` is a class, or an array of classes as made by `with_field_inits`.
    pub(super) fn clone_class_instance_inits(&self, ctor: GcRef) -> Vec<ClassInitItem> {
        if let HeapObj::Array(list) = self.heap.get(ctor) {
            return list.elements.iter().filter_map(|v| v.as_obj()).flat_map(|c| self.clone_class_instance_inits(c)).collect();
        }
        self.heap.class_ext(ctor).map_or_else(Vec::new, |c| c.instance_inits.clone())
    }

    /// The classes of `ctors` that have fields, for `clone_class_instance_inits`
    pub(super) fn with_field_inits(&mut self, mut ctors: Vec<GcRef>) -> Option<GcRef> {
        ctors.retain(|&c| self.heap.class_ext(c).is_some_and(|x| !x.instance_inits.is_empty()));
        if ctors.len() < 2 {
            return ctors.first().copied();
        }
        let list = ctors.into_iter().map(JsValue::from_obj).collect();
        Some(self.heap.alloc(HeapObj::Array(JsArray::from_vec(list, None))))
    }

    /// Classes without a constructor only pass their arguments on. Follows them from `ctor` upwards, puts them into
    /// `passed`, the topmost first, and returns the constructor that makes the object, if there is one.
    pub(super) fn effective_constructor(&self, ctor: GcRef, passed: &mut Vec<GcRef>) -> Option<GcRef> {
        let mut cur = Some(ctor);
        while let Some(c) = cur {
            if !matches!(self.heap.get(c), HeapObj::NativeFn(nf) if nf.id == B_DEFAULT_CLASS_CTOR) {
                break;
            }
            passed.insert(0, c);
            cur = self.heap.proto_of(c).filter(|&p| !self.realms.iter().any(|r| r.function_proto == p));
        }
        cur
    }

    /// The object that `new` makes for a class without a superclass
    pub(super) fn alloc_class_instance(&mut self, new_target: GcRef) -> GcRef {
        let proto = self.class_instance_proto(new_target);
        self.heap.alloc(HeapObj::Object(JsObject::new(Some(proto))))
    }

    pub(super) fn class_instance_proto(&mut self, new_target: GcRef) -> GcRef {
        let proto_src = self.forwarded_target(new_target);
        let own = self.lookup_proto_prop(Some(proto_src), PropKey::Str(self.wk.prototype)).and_then(|d| match d.kind {
            PropKind::Data { value, .. } => value.as_obj(),
            _ => None,
        });
        if let Some(proto) = own {
            return proto;
        }
        let mut cur = new_target;
        for _ in 0..16 {
            let realm_id = match self.heap.get(cur) {
                HeapObj::Fn(f) => f.realm_id,
                HeapObj::NativeFn(nf) => nf.realm_id,
                HeapObj::BoundFn(bf) => { cur = bf.target; continue }
                HeapObj::Proxy(px) => { cur = px.target; continue }
                _ => break,
            };
            return self.realms.get(realm_id as usize).map_or(self.realm.object_proto, |r| r.object_proto);
        }
        self.realm.object_proto
    }

    /// Whether `super(...)` has to go through `stage_super_hook`: the call may continue in a way of its own
    pub(super) fn needs_super_hook(&self, ctor: GcRef) -> bool {
        match self.heap.get(ctor) {
            HeapObj::Proxy(_) | HeapObj::BoundFn(_) => true,
            HeapObj::NativeFn(nf) => nf.id == B_PROMISE_CTOR,
            _ => false,
        }
    }

    pub(super) fn finalize_class_init_item(&mut self, receiver: GcRef, item: &ClassInitItem, val: JsValue) -> Result<(), JsValue> {
        if let ClassInitItem::Field { name, storage, .. } = item {
            if let Some(brand_ref) = *storage {
                if let Some(fn_ref) = val.as_obj() {
                    let stripped = match self.heap.get(fn_ref) {
                        HeapObj::Fn(f) => {
                            let s = self.strings.get(f.name).to_rust_string();
                            if s.starts_with("[#") && s.ends_with(']') {
                                Some(s[1..s.len() - 1].to_string())
                            } else {
                                None
                            }
                        }
                        HeapObj::NativeFn(nf) if nf.id == B_DEFAULT_CLASS_CTOR => {
                            let s = self.strings.get(nf.name).to_rust_string();
                            if s.starts_with("[#") && s.ends_with(']') {
                                Some(s[1..s.len() - 1].to_string())
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    if let Some(clean_name) = stripped {
                        let name_sr = self.strings.intern_str(&clean_name);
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
                }
                if !self.takes_private_members(receiver) {
                    return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot add private member to a non-extensible object"));
                }
                if let HeapObj::PrivateBrand(pb) = self.heap.get_mut(brand_ref) {
                    if crate::limits::scanned(&pb.entries).iter().any(|(k, _)| *k == receiver) {
                        return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot initialize private field twice on the same object"));
                    }
                    pb.entries.push((receiver, val));
                }
            } else {
                let k = self.to_property_key(*name);
                // ES262 CreateDataPropertyOrThrow: reject non-extensible objects when property does not exist
                let non_ext_new = match self.heap.get(receiver) {
                    HeapObj::Object(o) => !o.extensible && prop_list_get(&o.props, k).is_none(),
                    HeapObj::Array(a) => !a.extensible && a.props.as_deref().map_or(true, |p| prop_list_get(p, k).is_none()),
                    _ => false,
                };
                if non_ext_new {
                    return Err(make_error_obj(
                        &mut self.heap, &mut self.strings, &self.wk,
                        self.realm.type_error_proto, "TypeError",
                        "Cannot define property on non-extensible object",
                    ));
                }
                self.heap.define_own_prop(receiver, k, PropDesc::data(val));
            }
        }
        Ok(())
    }

    pub(super) fn define_proxy_class_field(&mut self, mut cif: ClassInitFrame, name: JsValue, val: JsValue) -> CallOutcome {
        let k_obj = self.strings.intern_str("Object");
        let k_def = self.strings.intern_str("defineProperty");
        let obj_ctor_ref = self
            .lookup_proto_prop(Some(self.realm.global_obj), PropKey::Str(k_obj))
            .and_then(|d| match d.kind { PropKind::Data { value, .. } => value.as_obj(), _ => None });
        let def_fn = obj_ctor_ref.and_then(|oc| {
            self.lookup_proto_prop(Some(oc), PropKey::Str(k_def))
                .and_then(|d| match d.kind { PropKind::Data { value, .. } => Some((oc, value)), _ => None })
        });
        let Some((oc, hook_fn)) = def_fn else {
            cif.index += 1;
            return self.drive_class_init_frame(cif);
        };
        let mut desc_obj = JsObject::new(Some(self.realm.object_proto));
        let kw = self.strings.intern_str("writable");
        let ke = self.strings.intern_str("enumerable");
        let kc = self.strings.intern_str("configurable");
        prop_list_define(&mut desc_obj.props, PropKey::Str(self.wk.value), PropDesc::data(val));
        prop_list_define(&mut desc_obj.props, PropKey::Str(kw), PropDesc::data(JsValue::TRUE));
        prop_list_define(&mut desc_obj.props, PropKey::Str(ke), PropDesc::data(JsValue::TRUE));
        prop_list_define(&mut desc_obj.props, PropKey::Str(kc), PropDesc::data(JsValue::TRUE));
        let desc_ref = self.heap.alloc(HeapObj::Object(desc_obj));
        let receiver = cif.receiver;
        let arg_start = self.sp;
        self.ensure_stack(arg_start + 4);
        self.stack[arg_start] = JsValue::from_obj(receiver);
        self.stack[arg_start + 1] = name;
        self.stack[arg_start + 2] = JsValue::from_obj(desc_ref);
        self.sp = arg_start + 3;
        cif.skip_finalize = true;
        let cont_idx = self.continuations.len();
        self.continuations.push(NativeContinuation::ClassInit(cif));
        let saved_frames_len = self.frames.len();
        self.is_top_level = false;
        match self.invoke_callable(hook_fn, JsValue::from_obj(oc), arg_start, 3, arg_start, INVOKE_APPLY, false) {
            CallOutcome::EnteredFrame => {
                if let Some(f) = self.frames.get_mut(saved_frames_len) {
                    f.kind = FrameType::NativeContinuation(cont_idx);
                }
                CallOutcome::EnteredFrame
            }
            CallOutcome::Returned => {
                let mut cif2 = match self.continuations.pop() {
                    Some(NativeContinuation::ClassInit(c)) => c,
                    _ => unreachable!(),
                };
                cif2.skip_finalize = false;
                cif2.index += 1;
                self.drive_class_init_frame(cif2)
            }
            CallOutcome::Throw(err) => {
                self.continuations.pop();
                CallOutcome::Throw(err)
            }
            other => other,
        }
    }

    pub(super) fn restore_class_init_caller(&mut self, cif: &ClassInitFrame) {
        self.restore_caller(cif.caller);
        self.pc = cif.caller_pc;
    }

    /// Throw an error of a field or method in the code that created the instance.
    pub(super) fn throw_from_class_init(&mut self, caller: &ClassInitFrame, err: JsValue) {
        self.restore_class_init_caller(caller);
        if !self.throw_value(err) {
            self.last_error = err;
        }
    }

    pub(super) fn advance_class_init_frame(&mut self, mut cif: ClassInitFrame, init_ret: JsValue) {
        let caller = cif.without_items();
        if cif.skip_finalize {
            cif.skip_finalize = false;
        } else {
            let item = cif.items[cif.index].clone();
            if let ClassInitItem::Field { name, storage: None, .. } = item {
                if matches!(self.heap.get(cif.receiver), HeapObj::Proxy(_)) {
                    match self.define_proxy_class_field(cif, name, init_ret) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => {}
                        CallOutcome::Throw(err) => {
                            self.throw_from_class_init(&caller, err);
                        }
                        _ => {}
                    }
                    return;
                }
            }
            if let Err(err) = self.finalize_class_init_item(cif.receiver, &item, init_ret) {
                self.throw_from_class_init(&caller, err);
                return;
            }
        }
        cif.index += 1;
        match self.drive_class_init_frame(cif) {
            CallOutcome::EnteredFrame | CallOutcome::Returned => {}
            CallOutcome::Throw(err) => self.throw_from_class_init(&caller, err),
            _ => {}
        }
    }

    /// Run the field initializers of a new object, then put it at `ret_dst`.
    pub(super) fn init_class_fields(&mut self, receiver: GcRef, ctor: GcRef, ret_dst: usize) -> CallOutcome {
        let cif = ClassInitFrame {
            receiver,
            items: self.clone_class_instance_inits(ctor),
            index: 0,
            skip_finalize: false,
            ret_dst,
            restore_sp: ret_dst + 1,
            push_receiver: true,
            caller_pc: self.pc,
            caller: self.save_caller(),
        };
        self.drive_class_init_frame(cif)
    }

    pub(super) fn drive_class_init_frame(&mut self, mut cif: ClassInitFrame) -> CallOutcome {
        while cif.index < cif.items.len() {
            let item = cif.items[cif.index].clone();
            match item {
                ClassInitItem::PrivateBrandInstall { brand } => {
                    if !self.takes_private_members(cif.receiver) {
                        return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot add private member to a non-extensible object"));
                    }
                    let dup = match self.heap.get_mut(brand) {
                        HeapObj::PrivateBrand(pb) => {
                            if crate::limits::scanned(&pb.entries).iter().any(|(k, _)| *k == cif.receiver) {
                                true
                            } else {
                                pb.entries.push((cif.receiver, JsValue::UNDEFINED));
                                false
                            }
                        }
                        _ => false,
                    };
                    if dup {
                        return CallOutcome::Throw(make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Cannot initialize private methods of class twice on the same object",
                        ));
                    }
                    cif.index += 1;
                }
                ClassInitItem::Field { name, initializer, .. } => {
                    let receiver = cif.receiver;
                    let arg_start = self.sp;
                    self.ensure_stack(arg_start + 3);
                    self.stack[arg_start] = name;
                    self.sp = arg_start + 1;
                    let cont_idx = self.continuations.len();
                    self.continuations.push(NativeContinuation::ClassInit(cif));
                    let saved_frames_len = self.frames.len();
                    self.is_top_level = false;
                    match self.invoke_callable(
                        JsValue::from_obj(initializer),
                        JsValue::from_obj(receiver),
                        arg_start,
                        1,
                        arg_start,
                        INVOKE_APPLY,
                        false,
                    ) {
                        CallOutcome::EnteredFrame => {
                            if let Some(f) = self.frames.get_mut(saved_frames_len) {
                                f.kind = FrameType::NativeContinuation(cont_idx);
                            }
                            return CallOutcome::EnteredFrame;
                        }
                        CallOutcome::Returned => {
                            let val = self.stack[arg_start];
                            cif = match self.continuations.pop() {
                                Some(NativeContinuation::ClassInit(c)) => c,
                                _ => unreachable!(),
                            };
                            if let ClassInitItem::Field { name, storage: None, .. } = item {
                                if matches!(self.heap.get(cif.receiver), HeapObj::Proxy(_)) {
                                    return self.define_proxy_class_field(cif, name, val);
                                }
                            }
                            if let Err(err) = self.finalize_class_init_item(cif.receiver, &item, val) {
                                return CallOutcome::Throw(err);
                            }
                            cif.index += 1;
                        }
                        CallOutcome::Throw(err) => {
                            self.continuations.pop();
                            return CallOutcome::Throw(err);
                        }
                        other => return other,
                    }
                }
                ClassInitItem::StaticBlock { block_fn } => {
                    let receiver = cif.receiver;
                    let arg_start = self.sp;
                    self.ensure_stack(arg_start + 2);
                    let cont_idx = self.continuations.len();
                    self.continuations.push(NativeContinuation::ClassInit(cif));
                    let saved_frames_len = self.frames.len();
                    self.is_top_level = false;
                    match self.invoke_callable(
                        JsValue::from_obj(block_fn),
                        JsValue::from_obj(receiver),
                        arg_start,
                        0,
                        arg_start,
                        INVOKE_APPLY,
                        false,
                    ) {
                        CallOutcome::EnteredFrame => {
                            if let Some(f) = self.frames.get_mut(saved_frames_len) {
                                f.kind = FrameType::NativeContinuation(cont_idx);
                            }
                            return CallOutcome::EnteredFrame;
                        }
                        CallOutcome::Returned => {
                            cif = match self.continuations.pop() {
                                Some(NativeContinuation::ClassInit(c)) => c,
                                _ => unreachable!(),
                            };
                            cif.index += 1;
                        }
                        CallOutcome::Throw(err) => {
                            self.continuations.pop();
                            return CallOutcome::Throw(err);
                        }
                        other => return other,
                    }
                }
            }
        }
        // All items finished
        self.restore_class_init_caller(&cif);
        if cif.push_receiver {
            self.sp = cif.ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = JsValue::from_obj(cif.receiver);
            self.sp += 1;
        } else {
            self.sp = cif.restore_sp;
        }
        CallOutcome::Returned
    }

    pub(super) fn finish_create_class(
        &mut self,
        ctor_val: JsValue,
        ctor_parent: Option<GcRef>,
        proto_parent: Option<GcRef>,
        name_val: JsValue,
        op_pc: usize,
    ) -> GcRef {
        let resolved_cname = if let Some(sr) = name_val.as_str() {
            sr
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
        let class_ref = if let Some(cr) = ctor_val.as_obj() {
            if resolved_cname != self.wk.empty {
                let should_set = match self.heap.get(cr) {
                    HeapObj::Fn(f) => f.name == self.wk.empty,
                    _ => false,
                };
                if should_set {
                    if let HeapObj::Fn(f) = self.heap.get_mut(cr) {
                        f.name = resolved_cname;
                    }
                    self.heap.define_own_str_prop(
                        cr,
                        self.wk.name,
                        PropDesc::readonly(JsValue::from_str(resolved_cname), false, true),
                    );
                }
            }
            cr
        } else {
            let cname = resolved_cname;
            let mut props = Vec::with_capacity(3);
            prop_list_define(
                &mut props,
                PropKey::Str(self.wk.length),
                PropDesc::readonly(JsValue::from_i32(0), false, true),
            );
            prop_list_define(
                &mut props,
                PropKey::Str(self.wk.name),
                PropDesc::readonly(JsValue::from_str(cname), false, true),
            );
            let cr = self.heap.alloc(HeapObj::NativeFn(crate::heap::JsNativeFn {
                id: B_DEFAULT_CLASS_CTOR,
                realm_id: self.cur_realm_id,
                name: cname,
                length: 0,
                proto: ctor_parent,
                props: Some(Box::new(props)),
                fallback: None,
                fb_mode: 0,
            }));
            self.heap.class_ext_mut(cr).site = Some((self.prog_id, op_pc));
            cr
        };
        self.heap.set_proto(class_ref, ctor_parent);

        let class_proto = self.heap.alloc(HeapObj::Object(JsObject::new(proto_parent)));
        self.heap.define_own_str_prop(
            class_proto,
            self.wk.constructor,
            PropDesc::method(JsValue::from_obj(class_ref), false),
        );
        self.heap.define_own_str_prop(
            class_ref,
            self.wk.prototype,
            PropDesc::readonly(JsValue::from_obj(class_proto), false, false),
        );
        if let HeapObj::Fn(f) = self.heap.get_mut(class_ref) {
            f.home_object = Some(class_proto);
        }
        class_ref
    }
}
