//! Loading bytecode, and `eval`

use super::*;

impl Vm {
    #[inline]
    fn put_word(&mut self, idx: usize, word: f64) {
        if idx >= self.code.len() {
            let next = (idx + 1).next_power_of_two();
            self.code.resize(next, 0);
            self.negative_zero.resize(next, false);
        }
        self.code[idx] = word as i32;
        self.negative_zero[idx] = word.to_bits() == 0x8000_0000_0000_0000;
    }

    /// Take the words of a program. See `vm_put_words`.
    pub fn put_words(&mut self, target: u32, words: impl ExactSizeIterator<Item = f64>) -> bool {
        if target == PROGRAM_MAIN {
            words.enumerate().for_each(|(i, word)| self.put_word(i, word));
            return true;
        }
        let (code, negative_zero) = words.map(|word| (word as i32, word.to_bits() == (-0.0f64).to_bits())).unzip();
        match (target, &mut self.pending_compile) {
            (PROGRAM_EXTRA, _) => (self.staging_extra_code, self.staging_extra_neg_zero) = (code, negative_zero),
            (PROGRAM_EVAL, Some(pending)) => (pending.staging_code, pending.staging_neg_zero) = (code, negative_zero),
            _ => return false,
        }
        true
    }

    pub fn load_words(&mut self, words: &[f64]) -> Result<(), VmError> {
        self.put_words(PROGRAM_MAIN, words.iter().copied());
        self.prepare(words.len())
    }

    #[inline(always)]
    pub(super) fn literal_pool_word_mask(i: usize) -> u32 {
        // Matches JS `(i * 0x9e3779b9 | 0) ^ (i >>> 1) ^ (i << 3)` including f64 rounding when `i * 0x9e3779b9 >= 2^53`.
        let prod_f64 = (i as f64) * (0x9e37_79b9_u32 as f64);
        let prod_u32 = (prod_f64 as i64) as u32;
        let iu = i as u32;
        let x = prod_u32 ^ (iu >> 1) ^ (iu << 3);
        x ^ (x >> 15) ^ (x << 15)
    }

    pub(super) fn decode_pool_literal(&mut self, prog_id: usize, pos: usize) -> JsValue {
        let decode_word = |code: &[i32], i: usize| -> i32 {
            (code[i] as u32 ^ Self::literal_pool_word_mask(i)) as i32
        };
        let (tag, len) = if prog_id == 0 {
            (decode_word(&self.code, pos), decode_word(&self.code, pos + 1) as usize)
        } else {
            let ep = &self.extra_programs[prog_id - 1];
            (decode_word(&ep.code, pos), decode_word(&ep.code, pos + 1) as usize)
        };
        let val = match tag {
            literal_kind::BOOLEAN => {
                let w = if prog_id == 0 {
                    decode_word(&self.code, pos + 2)
                } else {
                    decode_word(&self.extra_programs[prog_id - 1].code, pos + 2)
                };
                JsValue::from_bool(w != 0)
            }
            literal_kind::NUMBER => {
                let (lo, hi) = if prog_id == 0 {
                    (decode_word(&self.code, pos + 2) as u32 as u64, decode_word(&self.code, pos + 3) as u32 as u64)
                } else {
                    let ep = &self.extra_programs[prog_id - 1];
                    (decode_word(&ep.code, pos + 2) as u32 as u64, decode_word(&ep.code, pos + 3) as u32 as u64)
                };
                JsValue::from_number(f64::from_bits((hi << 32) | lo))
            }
            literal_kind::STRING => {
                let mut utf16_buf: Vec<u16> = Vec::with_capacity(len);
                if prog_id == 0 {
                    for j in 0..len {
                        utf16_buf.push(decode_word(&self.code, pos + 2 + j) as u16);
                    }
                } else {
                    let ep = &self.extra_programs[prog_id - 1];
                    for j in 0..len {
                        utf16_buf.push(decode_word(&ep.code, pos + 2 + j) as u16);
                    }
                }
                JsValue::from_str(self.strings.intern_utf16(&utf16_buf))
            }
            literal_kind::BIG_INT => {
                let mut text = String::with_capacity(len);
                if prog_id == 0 {
                    for j in 0..len {
                        text.push((decode_word(&self.code, pos + 2 + j) as u8) as char);
                    }
                } else {
                    let ep = &self.extra_programs[prog_id - 1];
                    for j in 0..len {
                        text.push((decode_word(&ep.code, pos + 2 + j) as u8) as char);
                    }
                }
                let bi = JsBigInt::parse_str(&text).unwrap_or_else(JsBigInt::zero);
                JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(bi)))
            }
            _ => JsValue::UNDEFINED,
        };
        let (pool, refs) = if prog_id == 0 {
            (&mut self.pool, &mut self.pool_refs)
        } else {
            let ep = &mut self.extra_programs[prog_id - 1];
            (&mut ep.pool, &mut ep.pool_refs)
        };
        pool[pos] = val;
        if val.is_str() || val.as_gc_ref().is_some() {
            refs.push(val);
        }
        val
    }

    /// Whether the `EnterFunction` at `pc` of the current program must create `arguments`.
    #[inline]
    pub(super) fn needs_arguments(&mut self, pc: usize) -> bool {
        // A paused debugger can evaluate any name in any frame of a script. The built-ins stay the same with one,
        // because portable snapshots compare them.
        if self.debug_enabled && !(1..=self.stdlib_prog_count).contains(&self.prog_id) {
            return true;
        }
        let (code, unused) = if self.prog_id == 0 {
            (&self.code[..self.code_len], &mut self.args_unused)
        } else {
            let ep = &mut self.extra_programs[self.prog_id - 1];
            (&ep.code[..], &mut ep.args_unused)
        };
        if unused.is_empty() {
            *unused = analyze_arguments_use(code);
        }
        !unused.get(pc).copied().unwrap_or(false)
    }

    pub fn prepare(&mut self, end: usize) -> Result<(), VmError> {
        if end < 8 || end > self.code.len() {
            return Err(VmError::InvalidProgram);
        }
        self.code_len = end;
        self.pool.clear();
        self.pool.resize(end, JsValue::EMPTY);
        self.pool_refs.clear();
        self.args_unused.clear();
        self.reset_execution();
        Ok(())
    }

    pub(super) fn add_program(&mut self, code: Vec<i32>, negative_zero: Vec<bool>) -> usize {
        let program = CompiledProgram::new(code, negative_zero);
        if let Some(prog_id) = self.free_programs.pop() {
            self.extra_programs[prog_id - 1] = program;
            return prog_id;
        }
        self.extra_programs.push(program);
        self.extra_programs.len()
    }

    pub(crate) fn compile_staged_extra_program(&mut self, end: usize) -> Result<usize, VmError> {
        if end < 8 || end > self.staging_extra_code.len() {
            return Err(VmError::InvalidProgram);
        }
        let code = core::mem::take(&mut self.staging_extra_code);
        let negative_zero = core::mem::take(&mut self.staging_extra_neg_zero);
        let new_prog_id = self.add_program(code, negative_zero);
        self.prog_id = new_prog_id;
        self.pc = 0;
        self.sp = 0;
        Ok(new_prog_id)
    }

    pub fn prepare_extra(&mut self, end: usize) -> Result<(), VmError> {
        let new_prog_id = self.compile_staged_extra_program(end)?;
        self.enter_idle_state();
        self.prog_id = new_prog_id;
        Ok(())
    }

    /// Forget whatever ran, so that something new can start.
    pub(crate) fn enter_idle_state(&mut self) {
        if self.outer_calls.is_empty() {
            self.heap.release_kept();
        }
        self.private_scope = None;
        self.active_microtask_running = false;
        self.active_microtask_target = None;
        self.active_thenable_reject = None;
        self.native_depth = 0;
        self.sp = 0;
        self.frames.clear();
        self.try_frames.clear();
        self.continuations.clear();
        self.gen_callers.clear();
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
        self.last_error = JsValue::UNDEFINED;
        self.pending_new_target = None;
        self.pending_instance_proto = None;
        self.new_target = JsValue::UNDEFINED;
    }

    pub fn pending_compile_source(&self) -> Option<&[u8]> {
        self.pending_compile.as_ref().map(|p| &p.source[..])
    }

    pub fn pending_compile_flags(&self) -> u32 {
        self.pending_compile.as_ref().map_or(0, |p| p.compile_flags)
    }

    pub fn pending_body_start(&self) -> u32 {
        self.pending_compile.as_ref().map_or(0, |p| p.body_start)
    }

    /// What code that is evaluated in `scope` may use besides ordinary syntax, as `eval_flag`
    pub(crate) fn eval_syntax_flags(&self, scope: GcRef) -> u32 {
        let resolve = |name| self.heap.env_resolve_opt(scope, name);
        let mut flags = 0;
        if resolve(self.wk.special_new_target).is_some_and(|(env, _)| env != self.root_env) {
            flags |= eval_flag::NEW_TARGET;
        }
        // An ordinary function in a method has its own `this`, an arrow function does not
        if let (Some((this_env, _)), Some((home_env, _))) = (resolve(self.wk.special_this), resolve(self.wk.special_super_home)) {
            if this_env == home_env {
                flags |= eval_flag::SUPER_PROPERTY;
            }
        }
        if let (Some((this_env, _)), Some((ctor_env, _))) = (resolve(self.wk.special_this), resolve(self.wk.special_derived_ctor)) {
            if this_env == ctor_env {
                flags |= eval_flag::SUPER_CALL;
            }
        }
        if resolve(self.wk.special_in_class_init)
            .is_some_and(|(env, slot)| self.heap.get_env(env).get_slot(slot) == JsValue::TRUE)
        {
            flags |= eval_flag::IN_CLASS_INITIALIZER;
        }
        flags
    }

    pub(crate) fn has_private_name(&mut self, scope: GcRef, name: &str) -> bool {
        let key = self.strings.intern_str(&format!("[{name}]"));
        // Indirect eval and the `Function` constructor compile code for the global scope
        if self.pending_compile.as_ref().is_some_and(|p| !p.direct) {
            return false;
        }
        let mut found = self.heap.env_resolve_opt(scope, key);
        // The heritage of a class does not see the private names of the class
        while let Some((env, _)) = found.filter(|&(env, slot)| self.heap.get_env(env).get_flag(slot) & SLOT_TDZ != 0) {
            found = self.heap.get_env(env).parent.and_then(|parent| self.heap.env_resolve_opt(parent, key));
        }
        found.is_some()
    }

    pub fn compile_finish(&mut self, end: usize) -> Result<(), VmError> {
        let pending = self.pending_compile.take().ok_or(VmError::TypeError)?;
        if end < 8 || end > pending.staging_code.len() {
            return Err(VmError::InvalidProgram);
        }
        let referrer = self.active_referrer().to_string();
        let code = pending.staging_code;
        let negative_zero = pending.staging_neg_zero;
        let new_prog_id = self.add_program(code, negative_zero);
        self.extra_programs[new_prog_id - 1].referrer = referrer;

        // Push caller frame and enter the newly compiled eval/Function program
        self.frames.push(CallFrame {
            kind: match pending.override_proto {
                Some(p) => FrameType::CompileSetProto(p),
                None => FrameType::Normal,
            },
            prog_id: self.prog_id,
            pc: self.pc,
            scope: self.scope,
            arg_base: self.arg_base,
            arg_count: self.arg_count,
            ret_dst: pending.ret_dst,
            restore_sp: 0,
            is_top_level: self.is_top_level,
            is_eval: self.is_eval,
            saved_eval_result: self.eval_result,
            this_val: self.this_val,
            callee: self.callee,
            invoke_type: self.invoke_type,
            strict: self.strict,
            try_base: self.try_base,
            realm_id: pending.caller_realm_id,
        });
        self.switch_realm(pending.target_realm_id);
        self.prog_id = new_prog_id;
        self.pc = 0;
        if !pending.direct {
            self.scope = self.root_env;
            self.this_val = JsValue::from_obj(self.realm.global_obj);
        }
        self.arg_base = pending.ret_dst;
        self.arg_count = 0;
        self.is_top_level = false;
        self.is_eval = true;
        self.is_script_eval = self.next_eval_is_script;
        self.next_eval_is_script = false;
        self.eval_result = JsValue::UNDEFINED;
        self.try_base = self.try_frames.len();
        Ok(())
    }

    pub fn compile_fail(&mut self, msg: &str) -> StepResult {
        self.compile_failed = self.compile_requests;
        let caller_realm = self.pending_compile.take().map_or(self.cur_realm_id, |p| p.caller_realm_id);
        let err = make_error_obj(
            &mut self.heap,
            &mut self.strings,
            &self.wk,
            self.realm.syntax_error_proto,
            "SyntaxError",
            msg,
        );
        self.switch_realm(caller_realm);
        if self.throw_value(err) {
            StepResult::Yielded
        } else {
            self.last_error = err;
            StepResult::Thrown(err)
        }
    }

    pub fn last_vm_error(&self) -> Option<VmError> {
        self.last_vm_error
    }
}
