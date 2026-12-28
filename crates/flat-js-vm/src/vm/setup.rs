//! Creating a VM and its realms

use super::*;

/// Expand the trusted image from build.rs directly into its program allocation.
#[cfg(any(target_arch = "wasm32", test))]
fn unpack_builtins() -> Vec<i32> {
    let data = include_bytes!(concat!(env!("OUT_DIR"), "/builtins.pack"));
    let count = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
    let pool = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
    let first = pool as u32 | 1 << 31;
    let mut code = Vec::with_capacity(count);
    let mut at = 8;
    while at < data.len() {
        let tag = data[at];
        at += 1;
        let word = match tag {
            253 | 254 => {
                let n = u16::from_le_bytes([data[at], data[at + 1]]) as u32;
                at += 2;
                if tag == 253 { n } else { first + n }
            }
            255 => {
                let n = u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
                at += 4;
                n
            }
            n => n as u32,
        };
        code.push(word as i32);
    }
    assert_eq!(code.len(), count);
    for (i, word) in code[pool..].iter_mut().enumerate() {
        *word ^= crate::bytecode::literal_pool_word_mask(pool + i) as i32;
    }
    code
}

#[cfg(any(not(target_arch = "wasm32"), test))]
fn builtin_words() -> Vec<i32> {
    let (words, _) = include_bytes!("../precompiled_builtins.bin").as_chunks::<4>();
    words.iter().map(|w| i32::from_le_bytes(*w)).collect()
}

#[test]
fn wasm_image_matches_all_builtin_words() {
    assert!(unpack_builtins() == builtin_words());
}

#[test]
fn reset_discards_source_stops_even_on_retained_programs() {
    let mut vm = Vm::new();
    vm.main_stops.push(10);
    vm.extra_programs[0].stops.push(11);
    vm.reset_execution();
    assert!(vm.main_stops.is_empty());
    assert!(vm.extra_programs[0].stops.is_empty());
}

impl Vm {
    pub fn new() -> Self {
        let mut strings = StringPool::new();
        let symbols = SymbolTable::new(&mut strings);
        let wk = WellKnownStrings::new(&mut strings);
        // `wk` and the well-known symbol descriptions are held outside the traced roots.
        strings.pin_all();
        let mut heap = Heap::new();
        let root_env = heap.alloc(HeapObj::Env(JsEnv::new(None, &[])));
        heap.get_env_mut(root_env).env_kind = ENV_GLOBAL;
        let realm = init_realm(&mut heap, &mut strings, &wk, root_env);
        let global_this = JsValue::from_obj(realm.global_obj);
        let mut vm = Self {
            code: Vec::new(),
            negative_zero: Vec::new(),
            code_len: 0,
            pool: Vec::new(),
            pool_index: Default::default(),
            pool_refs: Vec::new(),
            hints: Vec::new(),
            main_stops: Vec::new(),
            main_source_utf16: Vec::new(),
            main_fn_spans: Vec::new(),
            templates: Vec::new(),
            modules: Vec::new(),
            stop_at_pc: usize::MAX,
            extra_programs: Vec::new(),
            free_programs: Vec::new(),
            staging_extra_code: Vec::new(),
            staging_extra_neg_zero: Vec::new(),
            stdlib_prog_count: 0,
            builtin_loops: Default::default(),
            regexp_methods: None,
            prog_id: 0,
            is_eval: false,
            next_eval_is_script: false,
            is_script_eval: false,
            global_lex_names: Vec::new(),
            global_var_names: Vec::new(),
            other_global_names: Vec::new(),
            pending_compile: None,
            compile_requests: 0,
            compile_failed: 0,
            last_vm_error: None,
            pending_new_target: None,
            pending_instance_proto: None,
            new_target: JsValue::UNDEFINED,
            strings,
            symbols,
            wk,
            heap,
            realm,
            realms: vec![realm],
            cur_realm_id: 0,
            stack: vec![JsValue::UNDEFINED; INITIAL_STACK_CAP],
            sp: 0,
            frames: Vec::with_capacity(64),
            try_frames: Vec::with_capacity(16),
            continuations: Vec::new(),
            gen_callers: Vec::new(),
            microtasks: VecDeque::new(),
            active_microtask_target: None,
            active_thenable_reject: None,
            active_microtask_running: false,
            job_script: 0,
            disposables: Vec::new(),
            next_disposables_id: 1,
            decorations: Vec::new(),
            root_env,
            scope: root_env,
            pc: 0,
            arg_base: 0,
            arg_count: 0,
            is_top_level: true,
            this_val: global_this,
            callee: JsValue::UNDEFINED,
            invoke_type: INVOKE_APPLY,
            strict: false,
            try_base: 0,
            eval_result: JsValue::UNDEFINED,
            temp_roots: Vec::new(),
            internals: root_env,
            dispatcher: JsValue::UNDEFINED,
            private_scope: None,
            track_errors: false,
            rejections: VecDeque::new(),
            max_depth: DEFAULT_MAX_DEPTH,
            native_depth: 0,
            fuel_left: 0,
            pending_host_call: None,
            last_result: JsValue::UNDEFINED,
            last_error: JsValue::UNDEFINED,
            uncaught: None,
            no_index_state: std::cell::Cell::new(None),
            debug_enabled: false,
            outer_calls: Vec::new(),
            name_scratch: Vec::with_capacity(16),

            flag_scratch: Vec::with_capacity(16),
            root_refs_scratch: Vec::with_capacity(128),
            #[cfg(feature = "gc-stress")]
            gc_stress_tick: 0,
            leaf_arg_count: 0,
            global_cache: [GlobalHint::default(); GLOBAL_CACHE_LEN],
            prop_cache: [0; PROP_CACHE_LEN],
            entries: Default::default(),
        };
        vm.boot_precompiled_builtins();
        vm
    }

    pub(super) fn boot_precompiled_builtins(&mut self) {
        #[cfg(target_arch = "wasm32")]
        let code = unpack_builtins();
        #[cfg(not(target_arch = "wasm32"))]
        let code = builtin_words();
        let internals = crate::builtins::make_stdlib_internals(
            &mut self.heap,
            &mut self.strings,
            self.realm.function_proto,
            self.realm.object_proto,
        );
        self.internals = internals;
        self.realm.internals = internals;
        self.realms[0].internals = internals;
        let vm_key = self.strings.intern_str("__vm__");
        let mut boot_env_obj = JsEnv::new(Some(self.root_env), &[vm_key]);
        boot_env_obj.set_slot(0, JsValue::from_obj(internals));
        let boot_env = self.heap.alloc(HeapObj::Env(boot_env_obj));
        let prog_id = self.add_program(code, Vec::new());
        self.stdlib_prog_count = prog_id;
        self.builtin_loops = array_loops::install(&mut self.extra_programs[prog_id - 1]);
        self.prog_id = prog_id;
        self.pc = 0;
        self.scope = boot_env;
        self.is_top_level = true;
        self.run_boot();
        self.regexp_methods = fast_paths::RegExpMethods::from_builtins(self);
        self.reset_execution();
    }

    /// Run the precompiled built-ins. They do not depend on user input, so a failure is a build defect.
    pub(super) fn run_boot(&mut self) {
        let failure = match self.step(4_000_000) {
            StepResult::Done(_) => return,
            StepResult::Thrown(err) => {
                let k_message = self.strings.intern_str("message");
                let text = match self.get_property_or_env(err, JsValue::from_str(k_message)) {
                    Ok(PropGet::Value(v)) => v,
                    _ => err,
                };
                let s = value_to_string(text, &self.heap, &mut self.strings, &self.wk);
                self.strings.get(s).to_rust_string()
            }
            _ => "it did not finish".to_string(),
        };
        panic!("built-ins failed to start at word {}: {failure}", self.pc);
    }

    pub fn switch_realm(&mut self, target_realm_id: u16) -> u16 {
        let prev = self.cur_realm_id;
        if target_realm_id == prev || (target_realm_id as usize) >= self.realms.len() {
            return prev;
        }
        self.other_global_names.resize_with(self.realms.len(), Default::default);
        for target in [prev, target_realm_id] {
            let [lex, var] = &mut self.other_global_names[target as usize];
            core::mem::swap(lex, &mut self.global_lex_names);
            core::mem::swap(var, &mut self.global_var_names);
        }
        self.realms[prev as usize] = self.realm;
        let next = self.realms[target_realm_id as usize];
        self.realm = next;
        self.root_env = next.root_env;
        self.cur_realm_id = target_realm_id;
        self.heap.alloc_realm_id = target_realm_id;
        prev
    }

    /// Create an isolated JS Realm (ES262 `InitializeHostDefinedRealm` / `$262.createRealm()`),
    /// boot precompiled JS builtins inside it (OUTSIDE `vm_step`), and return its `globalThis`.
    pub fn create_realm(&mut self) -> JsValue {
        let saved_realm = self.cur_realm_id;
        let saved_prog_id = self.prog_id;
        let saved_pc = self.pc;
        let saved_scope = self.scope;
        let saved_sp = self.sp;
        let saved_arg_base = self.arg_base;
        let saved_arg_count = self.arg_count;
        let saved_is_top_level = self.is_top_level;
        let saved_is_eval = self.is_eval;
        let saved_eval_result = self.eval_result;
        let saved_this_val = self.this_val;
        let saved_callee = self.callee;
        let saved_invoke_type = self.invoke_type;
        let saved_strict = self.strict;
        let saved_try_base = self.try_base;
        let saved_new_target = self.new_target;
        let saved_pending_nt = self.pending_new_target;
        let saved_frames = core::mem::take(&mut self.frames);
        let saved_try_frames = core::mem::take(&mut self.try_frames);
        let saved_conts = core::mem::take(&mut self.continuations);
        let saved_gen_callers = core::mem::take(&mut self.gen_callers);
        let saved_microtasks = core::mem::take(&mut self.microtasks);
        let saved_pending_host = self.pending_host_call.take();
        let saved_gc_suspended = core::mem::replace(&mut self.heap.gc_suspended, true);

        let new_realm_id = self.realms.len() as u16;
        self.realms[saved_realm as usize] = self.realm;
        self.heap.alloc_realm_id = new_realm_id;
        let mut new_root_env_obj = JsEnv::new(None, &[]);
        new_root_env_obj.env_kind = ENV_GLOBAL;
        let new_root_env = self.heap.alloc(HeapObj::Env(new_root_env_obj));
        let new_realm = init_realm(&mut self.heap, &mut self.strings, &self.wk, new_root_env);
        self.realms.push(new_realm);
        self.realm = new_realm;
        self.root_env = new_root_env;
        self.cur_realm_id = new_realm_id;

        if self.stdlib_prog_count > 0 {
            let internals = crate::builtins::make_stdlib_internals(
                &mut self.heap,
                &mut self.strings,
                self.realm.function_proto,
                self.realm.object_proto,
            );
            // Modules of this realm are loaded by the same host, which keeps them apart by the realm
            for shared in ["hostImport", "shadowRealms", "states"] {
                let key = self.strings.intern_str(shared);
                if let Some(d) = self.heap.own_props(self.internals).and_then(|p| prop_list_get(p, PropKey::Str(key)).copied()) {
                    self.heap.define_own_str_prop(internals, key, d);
                }
            }
            self.realm.internals = internals;
            let realm_id = self.strings.intern_str("realmId");
            self.heap.define_own_str_prop(internals, realm_id, PropDesc::data(JsValue::from_i32(new_realm_id as i32)));
            let vm_key = self.strings.intern_str("__vm__");
            let mut boot_env_obj = JsEnv::new(Some(self.root_env), &[vm_key]);
            boot_env_obj.set_slot(0, JsValue::from_obj(internals));
            let boot_env = self.heap.alloc(HeapObj::Env(boot_env_obj));
            self.prog_id = 1;
            self.pc = 0;
            self.scope = boot_env;
            self.is_top_level = true;
            self.is_eval = false;
            self.strict = false;
            self.try_base = 0;
            self.this_val = JsValue::from_obj(self.realm.global_obj);
            self.callee = JsValue::UNDEFINED;
            self.invoke_type = INVOKE_APPLY;
            self.ensure_stack(saved_sp + 64);
            self.sp = saved_sp + 4;
            self.run_boot();
        }

        let new_global = JsValue::from_obj(self.realm.global_obj);
        self.realms[new_realm_id as usize] = self.realm;

        // Restore caller VM state
        let orig_realm = self.realms[saved_realm as usize];
        self.realm = orig_realm;
        self.root_env = orig_realm.root_env;
        self.cur_realm_id = saved_realm;
        self.heap.alloc_realm_id = saved_realm;
        self.prog_id = saved_prog_id;
        self.pc = saved_pc;
        self.scope = saved_scope;
        self.sp = saved_sp;
        self.arg_base = saved_arg_base;
        self.arg_count = saved_arg_count;
        self.is_top_level = saved_is_top_level;
        self.is_eval = saved_is_eval;
        self.eval_result = saved_eval_result;
        self.this_val = saved_this_val;
        self.callee = saved_callee;
        self.invoke_type = saved_invoke_type;
        self.strict = saved_strict;
        self.try_base = saved_try_base;
        self.new_target = saved_new_target;
        self.pending_new_target = saved_pending_nt;
        self.frames = saved_frames;
        self.try_frames = saved_try_frames;
        self.continuations = saved_conts;
        self.gen_callers = saved_gen_callers;
        self.microtasks = saved_microtasks;
        self.pending_host_call = saved_pending_host;
        self.heap.gc_suspended = saved_gc_suspended;
        self.add_realm_group(new_realm_id as usize);

        new_global
    }

    /// Define a global variable (including host capabilities via `JsValue::from_host(id)`).
    pub fn define_global(&mut self, name: &str, value: JsValue) {
        let k = self.strings.intern_str(name);
        self.heap
            .define_own_str_prop(self.realm.global_obj, k, PropDesc::data(value));
    }

    /// Define a function that marks the object it gets; see `Heap::mark_htmldda`. Only for code of the host.
    pub fn define_htmldda_marker(&mut self, name: &str) {
        let proto = self.realm.function_proto;
        let id = crate::builtins::B_MARK_HTMLDDA;
        let marker = crate::builtins::make_native_fn(&mut self.heap, &mut self.strings, proto, id, "markHTMLDDA", 1);
        self.define_global(name, JsValue::from_obj(marker));
    }

    /// Define a function that makes proxies whose traps are not compared with the target; see `JsProxy::unchecked`.
    /// Only for code of the host.
    pub fn define_unchecked_proxy(&mut self, name: &str) {
        let proto = self.realm.function_proto;
        let id = crate::builtins::B_CREATE_UNCHECKED_PROXY;
        let create = crate::builtins::make_native_fn(&mut self.heap, &mut self.strings, proto, id, "createUncheckedProxy", 2);
        self.define_global(name, JsValue::from_obj(create));
    }

    /// Define the functions for text encoding, only for code of the host.
    pub fn define_text_tools(&mut self, name: &str) {
        let tools = crate::builtins::make_text_tools(&mut self.heap, &mut self.strings, &self.realm);
        self.define_global(name, JsValue::from_obj(tools));
    }

    pub fn set_program_source(&mut self, prog_id: usize, source_utf16: Vec<u16>, fn_spans: Vec<(usize, u32, u32)>) {
        if prog_id == 0 {
            self.main_source_utf16 = source_utf16;
            self.main_fn_spans = fn_spans;
        } else if let Some(ep) = self.extra_programs.get_mut(prog_id - 1) {
            ep.source_utf16 = source_utf16;
            ep.fn_spans = fn_spans;
        }
    }

    pub fn reset_execution(&mut self) {
        self.entries.clear();
        self.sp = 0;
        self.frames.clear();
        self.try_frames.clear();
        self.continuations.clear();
        self.gen_callers.clear();
        self.microtasks.clear();
        self.extra_programs.truncate(self.stdlib_prog_count);
        self.main_stops.clear();
        for program in &mut self.extra_programs {
            program.stops.clear();
        }
        self.free_programs.clear();
        self.templates.clear();
        self.prog_id = 0;
        self.pc = 0;
        self.scope = self.root_env;
        self.arg_base = 0;
        self.arg_count = 0;
        self.is_top_level = true;
        self.is_eval = false;
        self.next_eval_is_script = false;
        self.is_script_eval = false;
        self.this_val = JsValue::from_obj(self.realm.global_obj);
        self.callee = JsValue::UNDEFINED;
        self.invoke_type = INVOKE_APPLY;
        self.strict = false;
        self.try_base = 0;
        self.eval_result = JsValue::UNDEFINED;
        self.temp_roots.clear();
        self.pending_host_call = None;
        self.pending_compile = None;
        self.last_vm_error = None;
        self.pending_new_target = None;
        self.pending_instance_proto = None;
        self.new_target = JsValue::UNDEFINED;
    }
}
