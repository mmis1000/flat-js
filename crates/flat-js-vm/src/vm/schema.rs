//! What snapshots save of the state of a VM. See `portable`: changing this file changes the version of the format.

use super::*;
use crate::portable::codec::{
    load_field, portable_enum, portable_fields, portable_struct, save_field, Native, Portable, Reader, Res, Running, Writer,
};

portable_enum! {
    MemberKind { 0 Method, 1 Getter, 2 Setter }
    FrameType {
        0 Normal, 1 TopLevel, 2 NativeContinuation(index), 3 CompileSetProto(proto), 4 DerivedClassInit { proto, ctor, bind_this },
        5 ModuleEval(module), 6 ProxyConstructCheck, 7 OverrideReturn(value), 8 TypeofResult, 9 WrapCustomIter,
        10 PromiseExecutor(promise, reject), 11 ProxyGet(target, key),
    }
    SpreadStage { 0 Iterator, 1 Next, 2 Done, 3 Value, 4 IteratorMethod, 5 NextMethod }
    DisposableStage { 0 Async, 1 Sync }
    WithStage { 0 HasBinding, 1 HasBeforeGet, 2 HasBeforeSet }
    WithUse { 0 Get, 1 ResolveScope, 2 ResolveScopeGetValue, 3 Set, 4 Typeof }
    ReflectSetStage { 0 GetOwnProperty, 1 DefineOwnProperty }
    IterCloseStage { 0 GetReturn, 1 CallReturn }
    Hint { 0 Default, 1 Number, 2 String }
    UpdateStage { 0 Get, 1 Set, 2 ProxySet }
    IterMethod { 0 Iterator, 1 Next, 2 OnlyNext }
    NativeContinuation {
        0 ArrayCallback(it), 1 ClassInit(it), 2 YieldStarNext(it), 3 ArraySpread(it), 4 ApplyDecorators(it), 5 InstanceOfCheck(it),
        6 WithUnscopables(it), 7 ReflectSet(it), 8 IterClose(it), 9 ToPrimitive(it), 10 ProxyCallTrap(it), 11 CreateClassProto(it),
        12 CallAfterGet(it), 13 SettleThenGetter(it), 14 PromiseResolveCtor(it), 15 DisposableMethod(it), 16 DisposeResource(it),
        17 UpdateOp(it),
    }
}

portable_struct! {
    Caller { prog_id: Running, scope, arg_base, arg_count, is_top_level, is_eval, this_val, callee, invoke_type, strict, try_base, realm_id }
    ClassInitFrame { receiver, items, index, skip_finalize, ret_dst, restore_sp, push_receiver, caller_pc, caller }
    DecoratedElement { name, kind, is_static, fn_ref, decorators }
    DecorationState { class_decorators, pending, elements, metadata, result_ctor }
    Microtask { reaction, is_rejected, value, script: Running, realm_id }
    GenCallerFrame { gen_ref, gen_sp_base, gen_frame_base, gen_try_base, ret_dst, caller_pc, caller, stop_at_pc, cont_idx }
    VmModuleRecord {
        module_env, module_scope, namespace, deferred_namespace, meta, prog_id: Running, body_offset, status, eval_error, has_tla, eager_deps,
        async_deps,
    }
    PendingCompile { source, direct, compile_flags, body_start, ret_dst, override_proto, caller_realm_id, target_realm_id, staging_code, staging_neg_zero }
    YieldStarCont { gen_ref, stage, target, resume_kind, resume_val, has_arg, done_flag, op_pc, next_pc, slot, caller }
    ArraySpreadCont { dst_arr, iterable, iter_obj, next_fn, step_res, stage, slot, next_pc, saved_sp, caller }
    DisposableMethodCont { val, is_async, stage, disposables_id, slot, next_pc, saved_sp, caller }
    DisposeResourceCont { is_async, is_fallback, op_pc, saved_sp, caller }
    InstanceOfCont { left, right, calling_method, ret_slot, next_pc, caller }
    ApplyDecoratorsCont {
        ctor_ref, result_ctor, metadata, elements, el_idx, el_dec_idx, cur_el_fn, class_decorators, cls_dec_idx, cname, slot, next_pc, saved_sp,
        caller,
    }
    WithUnscopablesCont { wo, name, env_parent, stage, lookup_for, update_op, set_val, set_result_val, ret_dst, next_pc, caller }
    ReflectSetCont { stage, receiver_proxy, key, val, ret_dst, caller_pc, caller }
    IterCloseCont { stage, iter_val, suppress, saved_sp, next_pc, caller }
    ToPrimitiveCont { orig, hint, stage, slot, op_pc, saved_sp, caller, then_update }
    UpdateOpCont { is_static, is_inc, is_post, checked, stage, target, key, result_val, ret_dst, next_pc, caller }
    ProxyCallTrapCont { p_target, handler, invoke_type, this_val, args, new_target, ret_dst, caller_pc, caller }
    CreateClassProtoCont { ctor_val, super_ref, name_val, op_pc, next_pc, ret_dst, caller }
    CallAfterGetCont { receiver, ret_dst, method, cache_wrapper, next_pc, caller }
    SettleThenGetterCont { promise_ref, thenable, saved_sp, caller_pc, caller }
    PromiseResolveCtorCont { awaited, saved_sp, next_pc, awaiting, caller }
    CallFrame {
        kind, prog_id: Running, pc, scope, arg_base, arg_count, ret_dst, restore_sp, is_top_level, is_eval, saved_eval_result, this_val, callee,
        invoke_type, strict, try_base, realm_id,
    }
    ArrayCallbackFrame { builtin_id: Native, array_ref, callback, this_arg, index, len, result_arr, acc, ret_dst, caller_pc, caller }
    PendingHostCall { host_id, this_val, args, ret_dst }
}

portable_fields! {
    Vm: save_state, load_state;
    saved {
        compile_requests, compile_failed, modules, stop_at_pc, prog_id: Running, is_eval, next_eval_is_script, is_script_eval,
        pending_compile, pending_new_target, pending_instance_proto, new_target, frames, try_frames, continuations, gen_callers, microtasks,
        active_microtask_target, active_thenable_reject, active_microtask_running, job_script: Running, disposables, next_disposables_id, decorations, scope,
        pc, arg_base, arg_count, is_top_level, this_val, callee, invoke_type, strict, try_base, eval_result, temp_roots, private_scope,
        track_errors, rejections, native_depth, pending_host_call, last_result, last_error, uncaught,
        debug_enabled,
    }
    not_saved {
        // `portable::snapshot` saves these itself
        extra_programs, strings, symbols, heap, stack, sp, cur_realm_id, global_lex_names, global_var_names, other_global_names,
        // The new VM has its own
        wk, realm, realms, root_env, internals, dispatcher, stdlib_prog_count, builtin_loops, regexp_methods, free_programs,
        // Only other hosts use the main program
        code, negative_zero, code_len, pool, pool_index, pool_refs, hints, main_stops, main_source_utf16, main_fn_spans, templates,
        // Caches, limits, and what is only used within a step
        no_index_state, staging_extra_code, staging_extra_neg_zero, last_vm_error, max_depth, fuel_left, name_scratch, flag_scratch,
        root_refs_scratch, #[cfg(feature = "gc-stress")] gc_stress_tick, leaf_arg_count, global_cache, prop_cache, entries,
        // Snapshots are refused if these are in use
        outer_calls,
    }
}

impl Portable for CompiledProgram {
    fn save(&self, w: &mut Writer) {
        let CompiledProgram {
            code, negative_zero, source_utf16, fn_spans, name, referrer, lines, templates,
            pool: _, pool_index: _, pool_refs: _, hints: _, stops: _,
        } = self;
        code.save(w);
        negative_zero.iter().enumerate().filter(|(_, is_set)| **is_set).map(|(i, _)| i as u32).collect::<Vec<_>>().save(w);
        source_utf16.save(w);
        fn_spans.save(w);
        name.save(w);
        referrer.save(w);
        lines.save(w);
        templates.save(w);
    }

    fn load(r: &mut Reader) -> Res<Self> {
        let code: Vec<i32> = Portable::load(r)?;
        let mut negative_zero = Vec::new();
        for i in Vec::<u32>::load(r)? {
            let i = i as usize;
            if i >= code.len() {
                return crate::portable::codec::damaged();
            }
            if i >= negative_zero.len() {
                negative_zero.resize(i + 1, false);
            }
            negative_zero[i] = true;
        }
        let mut program = CompiledProgram::new(code, negative_zero);
        program.source_utf16 = Portable::load(r)?;
        program.fn_spans = Portable::load(r)?;
        program.name = Portable::load(r)?;
        program.referrer = Portable::load(r)?;
        program.lines = Portable::load(r)?;
        program.templates = Portable::load(r)?;
        Ok(program)
    }
}

impl CompiledProgram {
    pub(crate) fn empty() -> Self {
        CompiledProgram::new(Vec::new(), Vec::new())
    }
}

impl Vm {
    pub(crate) fn add_loaded_program(&mut self, program: CompiledProgram) -> usize {
        let id = self.add_program(Vec::new(), Vec::new());
        self.extra_programs[id - 1] = program;
        id
    }

    /// Nothing runs. Forget what the last run left behind, which only its own code could still use.
    pub(crate) fn forget_last_run(&mut self) {
        self.enter_idle_state();
        self.prog_id = 0;
        self.last_result = JsValue::UNDEFINED;
        self.stack.fill(JsValue::UNDEFINED);
    }

    /// Give up whatever runs, and the promise jobs that wait. Everything else stays as it is.
    pub(crate) fn stop(&mut self) {
        self.switch_realm(0);
        self.microtasks.clear();
        self.forget_last_run();
    }

    /// Why this state can't be saved
    pub(crate) fn unsaveable(&self) -> Option<&'static str> {
        if !self.outer_calls.is_empty() {
            Some("The session runs code while other code waits")
        } else if self.code_len > 0 {
            Some("The VM has a main program")
        } else if crate::agents::has_ended(self.heap.agent) {
            Some("The session waits for a change of shared memory")
        } else {
            None
        }
    }

    /// Run the function that makes a global on first use, or make another realm. Returns false if there is no such group.
    pub(crate) fn load_boot_group(&mut self, group: &str) -> bool {
        let (realm, name) = match group.split_once('|') {
            Some((realm, name)) => (realm.parse().unwrap_or(usize::MAX), name),
            None => (0, group),
        };
        if name == crate::portable::boot::REALM {
            if realm != self.realms.len() {
                return false;
            }
            self.create_realm();
            return true;
        }
        let Some(internals) = self.realms.get(realm).map(|r| r.internals) else { return false };
        let mut at = Some(internals);
        for key in ["lib", "loaders", name] {
            let key = PropKey::Str(self.strings.intern_str(key));
            at = at.and_then(|r| self.heap.own_props(r)).and_then(|p| p.get(key)).and_then(|d| match d.kind {
                PropKind::Data { value, .. } => value.as_obj(),
                _ => None,
            });
        }
        let Some(load) = at else { return false };
        self.enter_idle_state();
        self.pc = usize::MAX;
        self.ensure_stack(4);
        if !matches!(self.invoke_callable(JsValue::from_obj(load), JsValue::UNDEFINED, 0, 0, 0, INVOKE_APPLY, false), CallOutcome::EnteredFrame) {
            return false;
        }
        if let Some(f) = self.frames.last_mut() {
            f.is_top_level = true;
        }
        let suspended = core::mem::replace(&mut self.heap.gc_suspended, true);
        let status = loop {
            match self.step(1_000_000) {
                StepResult::Yielded => {}
                status => break status,
            }
        };
        self.heap.gc_suspended = suspended;
        self.forget_last_run();
        matches!(status, StepResult::Done(_))
    }
}
