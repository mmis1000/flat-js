//! Garbage collection and limits

use super::*;

impl Vm {
    #[inline(always)]
    pub(super) fn gc_due(&mut self) -> bool {
        self.needs_gc(crate::limits::collection_is_due(), 0)
    }

    #[inline(always)]
    pub(super) fn needs_gc(&mut self, memory_due: bool, pending_scopes: usize) -> bool {
        #[cfg(feature = "gc-stress")]
        {
            self.gc_stress_tick = self.gc_stress_tick.wrapping_add(1);
            if self.gc_stress_tick % 32 == 0 {
                return !self.heap.gc_suspended;
            }
        }
        // Publishing callers and the current local uses one slot per scope.
        // Count them before a batch can grow the heap past a collection point.
        (self.heap.should_collect_after(pending_scopes) || self.strings.should_collect() || memory_due)
            && !self.heap.gc_suspended
    }

    /// Trigger a precise mark-and-sweep GC from all explicit VM roots.
    pub fn collect_garbage(&mut self) {
        self.collect(false);
    }

    pub(super) fn collect_at_safepoint(&mut self) {
        let young = !cfg!(feature = "gc-stress") && self.heap.can_collect_young()
            && !self.strings.should_collect() && !crate::limits::collection_is_due();
        self.collect(young);
    }

    fn collect(&mut self, young_only: bool) {
        let mut refs = core::mem::take(&mut self.root_refs_scratch);
        refs.clear();
        let mut marks = ProgramMarks::new(self.extra_programs.len());
        let mut t = Tracer { refs: &mut refs, strings: &mut self.strings, programs: &mut marks };
        // Old functions can keep programs alive. Their pools and template sites may
        // have gained references since the previous collection.
        let keep = if young_only { self.extra_programs.len() } else { self.stdlib_prog_count };
        for prog_id in 1..=keep {
            t.program(prog_id);
        }
        t.program(self.prog_id);
        t.program(self.job_script);
        for job in &self.microtasks {
            t.program(job.script);
        }
        self.realm.push_roots(t.refs);
        for r in &self.realms {
            r.push_roots(t.refs);
            t.obj(r.root_env);
        }
        t.obj(self.root_env);
        t.obj(self.scope);
        if let Some(pc) = &self.pending_compile {
            t.opt(pc.override_proto);
        }
        trace_suspended_state(
            &mut t,
            &self.frames,
            &self.try_frames,
            &self.continuations,
            &self.gen_callers,
            &self.microtasks,
            self.pending_host_call.as_ref(),
        );
        for outer in &self.outer_calls {
            outer.trace_roots(&mut t);
        }
        for &desc in self.symbols.descriptions.iter().flatten() {
            t.str(desc);
        }
        for &name in self.global_lex_names.iter().chain(&self.global_var_names).chain(self.other_global_names.iter().flatten().flatten()) {
            t.str(name);
        }
        for m in &self.modules {
            t.program(m.prog_id);
            t.obj(m.module_env);
            t.opt(m.module_scope);
            t.opt(m.namespace);
            t.opt(m.deferred_namespace);
            t.val(m.eval_error);
            t.obj(m.meta);
        }
        t.opt(self.active_microtask_target);
        t.opt(self.active_thenable_reject);
        for (ctor, ds) in &self.decorations {
            t.obj(*ctor);
            t.obj(ds.metadata);
            t.obj(ds.result_ctor);
            for &(recv, f) in ds.class_decorators.iter().chain(ds.pending.iter()) {
                t.val(recv);
                t.obj(f);
            }
            for el in &ds.elements {
                t.val(el.name);
                t.obj(el.fn_ref);
                for &(recv, f) in &el.decorators {
                    t.val(recv);
                    t.obj(f);
                }
            }
        }
        for (_, list) in &self.disposables {
            for &(v, m, _, _) in list {
                t.val(v);
                t.opt(m);
            }
        }
        for v in [self.eval_result, self.this_val, self.callee, self.last_result, self.last_error, self.new_target, self.dispatcher] {
            t.val(v);
        }
        t.obj(self.internals);
        t.opt(self.private_scope);
        for &r in &self.rejections {
            t.obj(r);
        }
        if let Some(nt) = self.pending_new_target {
            t.val(nt);
        }
        t.opt(self.pending_instance_proto);
        for &(_, value) in &self.heap.kept_for_modules {
            t.val(value);
        }
        for &(_, resolve) in &self.heap.wait_resolvers {
            t.val(resolve);
        }
        for m in &self.heap.last_matches {
            t.str(m.input);
            t.str(m.subject);
        }
        for &(_, _, template) in &self.templates {
            t.obj(template);
        }
        for &v in &self.temp_roots {
            t.val(v);
        }
        t.vals(&self.pool_refs);
        t.vals(&self.stack[..self.sp]);
        self.heap.collect(&mut self.strings, &mut marks, &self.extra_programs, &refs, young_only);
        self.root_refs_scratch = refs;
        if young_only {
            return;
        }
        for (i, program) in self.extra_programs.iter_mut().enumerate() {
            if !marks.is_marked(i + 1) && !program.code.is_empty() {
                *program = CompiledProgram::new(Vec::new(), Vec::new());
                self.free_programs.push(i + 1);
            }
        }
        // A freed `StrRef` may come to mean another name.
        self.global_cache = [GlobalHint::default(); GLOBAL_CACHE_LEN];
        self.entries.clear();
        crate::limits::collection_done();
    }

    /// Collect garbage, and give back the memory that it needed.
    pub fn compact(&mut self) {
        self.collect_garbage();
        self.heap.trim();
        self.strings.trim();
        self.root_refs_scratch = Vec::new();
        // Values that were popped
        self.stack[self.sp..].fill(JsValue(0));
    }

    /// End the slice after a lot of native work, or the run after exceeding a limit.
    #[cold]
    pub(super) fn end_slice(&mut self) -> StepResult {
        match crate::limits::take_exceeded() {
            Some(what) => {
                let err = VmError::LimitExceeded(what);
                self.last_vm_error = Some(err);
                StepResult::Error(err)
            }
            None => StepResult::Yielded,
        }
    }

    /// Bytes and nested calls a script may use
    pub fn set_limits(&mut self, max_depth: usize, memory_bytes: usize, operation_units: u64) {
        self.max_depth = max_depth;
        crate::limits::set_memory_limit(memory_bytes);
        crate::limits::set_operation_limit(operation_units);
    }
}
