//! The main loop and the instructions it runs itself

use super::*;

impl Vm {
    #[inline(always)]
    pub(crate) fn ensure_stack(&mut self, needed: usize) {
        if needed >= self.stack.len() {
            self.stack.resize((needed + 1).next_power_of_two(), JsValue::UNDEFINED);
        }
    }

    #[inline(always)]
    pub(super) fn must_watch_pc(&self) -> bool {
        self.pc == usize::MAX || self.stop_at_pc != usize::MAX || !self.gen_callers.is_empty()
    }

    /// Execute up to `fuel` VM instructions in a flat non-reentrant dispatch loop.
    ///
    /// Only the common cases of common opcodes live here; everything else goes through
    /// `step_slow`. Keep this function small: engines give up on optimizing very large functions,
    /// and when every opcode body was inlined here all bytecode ran at baseline-compiler speed.
    pub fn step(&mut self, mut fuel: u32) -> StepResult {
        let mut pc = self.pc;
        let mut sp = self.sp;
        let mut scope = self.scope;
        // An opaque function pointer keeps LLVM and wasm-opt from inlining the only call.
        self.uncaught = None;
        let step_slow: fn(&mut Self) -> StepResult = core::hint::black_box(Self::step_slow);

        // Whether reaching some `pc` ends or suspends execution. This only changes in callees.
        let mut watch_pc = self.must_watch_pc();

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
                watch_pc = self.must_watch_pc();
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

        // Loops need a safepoint too: a body such as `s += x` never enters a scope.
        macro_rules! jump_to {
            ($addr:expr, $op_pc:expr) => {{
                pc = $addr;
                if pc < $op_pc {
                    maybe_gc!();
                }
            }};
        }

        loop {
            if watch_pc {
                if pc == usize::MAX {
                    sync_to_self!();
                    self.fuel_left = fuel;
                    return StepResult::Done(if sp > 0 { self.stack[0] } else { JsValue::UNDEFINED });
                }
                if pc == self.stop_at_pc && self.frames.is_empty() {
                    sync_to_self!();
                    return StepResult::Done(JsValue::UNDEFINED);
                }
                if let Some(gc) = self.gen_callers.last() {
                    if gc.stop_at_pc != usize::MAX && gc.stop_at_pc == pc && self.frames.len() == gc.gen_frame_base {
                        sync_to_self!();
                        self.suspend_after_generator_prologue();
                        sync_from_self!();
                        continue;
                    }
                }
            }
            if sp + 8 >= self.stack.len() {
                self.ensure_stack(sp + 64);
            }
            if fuel == 0 {
                sync_to_self!();
                return StepResult::Yielded;
            }
            fuel -= 1;

            let op_pc = pc;
            let code: &[i32] = if self.prog_id == 0 {
                &self.code
            } else {
                &self.extra_programs[self.prog_id - 1].code
            };
            let op = code[pc];
            pc += 1;

            // Arms finish with `continue`. Falling out of the match, before changing any state,
            // hands the instruction to `step_slow`.
            match op {
                op::NOP | op::AFTER_DEBUGGER => continue,
                op::SET_STRICT => {
                    sp -= 1;
                    self.strict = self.is_truthy(self.stack[sp]);
                    continue;
                }
                op::LITERAL => {
                    let word = code[pc];
                    let v = if word > 0 {
                        JsValue::from_i32(word)
                    } else {
                        let (neg, pool) = if self.prog_id == 0 {
                            (&self.negative_zero, &self.pool)
                        } else {
                            let ep = &self.extra_programs[self.prog_id - 1];
                            (&ep.negative_zero, &ep.pool)
                        };
                        if word == 0 {
                            if neg[pc] { JsValue::from_f64(-0.0) } else { JsValue::from_i32(0) }
                        } else {
                            let pos = (word & 0x7fff_ffff) as usize;
                            let cached = pool[pos];
                            if cached.is_empty() { self.decode_pool_literal(self.prog_id, pos) } else { cached }
                        }
                    };
                    pc += 1;
                    self.stack[sp] = v;
                    sp += 1;
                    continue;
                }
                op::NULL_LITERAL | op::UNDEFINED_LITERAL => {
                    self.stack[sp] = if op == op::NULL_LITERAL { JsValue::NULL } else { JsValue::UNDEFINED };
                    sp += 1;
                    continue;
                }
                op::JUMP_IF_NOT | op::JUMP_IF => {
                    sp -= 2;
                    if self.is_truthy(self.stack[sp + 1]) == (op == op::JUMP_IF) {
                        jump_to!(self.stack[sp].to_i32_fast() as usize, op_pc);
                    }
                    continue;
                }
                op::JUMP => {
                    sp -= 1;
                    jump_to!(self.stack[sp].to_i32_fast() as usize, op_pc);
                    continue;
                }
                op::JUMP_IF_AND_KEEP | op::JUMP_IF_NOT_AND_KEEP => {
                    let cond = self.stack[sp - 1];
                    let addr = self.stack[sp - 2].to_i32_fast() as usize;
                    sp -= 1;
                    self.stack[sp - 1] = cond;
                    if self.is_truthy(cond) == (op == op::JUMP_IF_AND_KEEP) {
                        pc = addr;
                    }
                    continue;
                }
                op::ENTER_FUNCTION => {
                    self.pc = op_pc;
                    self.sp = sp;
                    self.scope = scope;
                    if let Err(err) = self.enter_function() {
                        if !self.throw_value(err) {
                            self.last_error = err;
                            self.fuel_left = fuel;
                            return StepResult::Thrown(err);
                        }
                    } else {
                        self.pc = pc;
                    }
                    sync_from_self!();
                    continue;
                }
                op::ENTER_SCOPE | op::ENTER_BODY_SCOPE => {
                    maybe_gc!();
                    self.pop_names_and_flags(&mut sp);
                    let mut env = JsEnv::new_with_flags(Some(scope), &self.name_scratch, &self.flag_scratch);
                    if op == op::ENTER_BODY_SCOPE {
                        env.env_kind = ENV_VAR;
                    }
                    scope = self.heap.alloc(HeapObj::Env(env));
                    continue;
                }
                op::LEAVE_SCOPE => {
                    scope = self.heap.get_env(scope).parent.expect("no parent scope");
                    continue;
                }
                op::POP => {
                    sp -= 1;
                    continue;
                }
                op::SET_EVAL_RESULT => {
                    self.eval_result = self.stack[sp - 1];
                    continue;
                }
                op::DUPLICATE => {
                    self.stack[sp] = self.stack[sp - 1];
                    sp += 1;
                    continue;
                }
                op::DUPLICATE_SECOND => {
                    self.stack[sp] = self.stack[sp - 2];
                    sp += 1;
                    continue;
                }
                op::SWAP => {
                    self.stack.swap(sp - 1, sp - 2);
                    continue;
                }
                op::GET_RECORD => {
                    self.stack[sp] = JsValue::from_obj(scope);
                    sp += 1;
                    continue;
                }
                op::GET_STATIC..=op::GET_STATIC_UNCHECKED_KEEP_CTX => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    let env = self.heap.get_env(self.heap.env_outer(scope, depth));
                    let val = env.get_slot(idx);
                    if op >= op::GET_STATIC_UNCHECKED || ((env.get_flag(idx) & SLOT_TDZ) == 0 && !val.is_empty()) {
                        if op == op::GET_STATIC || op == op::GET_STATIC_UNCHECKED {
                            sp -= 2;
                        }
                        self.stack[sp] = val;
                        sp += 1;
                        continue;
                    }
                }
                op::SET_INITIALIZED_STATIC | op::SET_STATIC | op::SET_STATIC_UNCHECKED => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    let val = self.stack[sp - 3];
                    let env_ref = self.heap.env_outer(scope, depth);
                    let env = self.heap.get_env_mut(env_ref);
                    let flag = env.get_flag(idx);
                    // Global `var`s are mirrored on `globalThis`.
                    if env_ref != self.root_env
                        && (op != op::SET_STATIC || (flag & (SLOT_TDZ | SLOT_FROZEN | SLOT_FN_NAME)) == 0)
                    {
                        if op == op::SET_INITIALIZED_STATIC {
                            env.set_flag(idx, flag & !SLOT_TDZ);
                        }
                        env.set_slot(idx, val);
                        sp -= 2;
                        continue;
                    }
                }
                op::SET => {
                    let val = self.stack[sp - 1];
                    if self.fast_set(self.stack[sp - 3], self.stack[sp - 2], val) {
                        sp -= 2;
                        self.stack[sp - 1] = val;
                        continue;
                    }
                }
                op::GET | op::GET_KEEP_CTX => {
                    if let Some(val) = self.fast_get(self.stack[sp - 2], self.stack[sp - 1]) {
                        if op == op::GET {
                            sp -= 2;
                        }
                        self.stack[sp] = val;
                        sp += 1;
                        continue;
                    }
                }
                op::RETURN => {
                    if self.try_return_to_plain_frame(self.stack[sp - 1]) {
                        sync_from_self!();
                        continue;
                    }
                }
                op::CALL_RESOLVED => {
                    let count = self.stack[sp - 1].to_i32_fast() as usize;
                    let arg_start = sp - 1 - count;
                    let target = self.stack[arg_start - 3];
                    let this_val = match target.as_obj().map(|r| self.heap.get(r)) {
                        Some(HeapObj::Env(_) | HeapObj::SuperRef(_)) => self.call_receiver(target),
                        _ => target,
                    };
                    self.pc = pc;
                    self.sp = sp - 1;
                    self.scope = scope;
                    let callee = self.stack[arg_start - 1];
                    if self.try_replace_function(callee, this_val, arg_start, count)
                        || self.try_enter_plain_function(callee, this_val, arg_start, count, arg_start - 3)
                    {
                        sync_from_self!();
                        continue;
                    }
                }
                op::ARRAY_LITERAL | op::OBJECT_LITERAL => {
                    maybe_gc!();
                    let obj = if op == op::ARRAY_LITERAL {
                        HeapObj::Array(JsArray::new(Some(self.realm.array_proto)))
                    } else {
                        HeapObj::Object(JsObject::new(Some(self.realm.object_proto)))
                    };
                    self.stack[sp] = JsValue::from_obj(self.heap.alloc(obj));
                    sp += 1;
                    continue;
                }
                // Binary operators on numbers
                op::B_PLUS..=op::B_LESS_THAN_EQUALS | op::B_ASTERISK..=op::B_PERCENT => {
                    let b = self.stack[sp - 1];
                    let a = self.stack[sp - 2];
                    if let Some(v) = fast_number_binop(op, a, b) {
                        sp -= 1;
                        self.stack[sp - 1] = v;
                        continue;
                    }
                }
                op::B_EQUALS_EQUALS_EQUALS | op::B_EXCLAMATION_EQUALS_EQUALS => {
                    sp -= 1;
                    let same = self.strict_eq_val(self.stack[sp - 1], self.stack[sp]);
                    self.stack[sp - 1] = JsValue::from_bool(same == (op == op::B_EQUALS_EQUALS_EQUALS));
                    continue;
                }
                // Static compound assignments
                op::B_PLUS_EQUAL_STATIC | op::B_PLUS_EQUAL_STATIC_UNCHECKED | op::B_MINUS_EQUAL_STATIC
                | op::B_MINUS_EQUAL_STATIC_UNCHECKED | op::B_SLASH_EQUAL_STATIC
                | op::B_SLASH_EQUAL_STATIC_UNCHECKED | op::B_ASTERISK_EQUAL_STATIC
                | op::B_ASTERISK_EQUAL_STATIC_UNCHECKED => {
                    let b = self.stack[sp - 1];
                    let a = self.stack[sp - 2];
                    let idx = self.stack[sp - 3].to_i32_fast() as usize;
                    let depth = self.stack[sp - 4].to_i32_fast() as u32;
                    let bin_op = match op {
                        op::B_PLUS_EQUAL_STATIC | op::B_PLUS_EQUAL_STATIC_UNCHECKED => op::B_PLUS,
                        op::B_MINUS_EQUAL_STATIC | op::B_MINUS_EQUAL_STATIC_UNCHECKED => op::B_MINUS,
                        op::B_SLASH_EQUAL_STATIC | op::B_SLASH_EQUAL_STATIC_UNCHECKED => op::B_SLASH,
                        _ => op::B_ASTERISK,
                    };
                    let env = self.heap.get_env_mut(self.heap.env_outer(scope, depth));
                    if (env.get_flag(idx) & SLOT_FROZEN) == 0 {
                        if let Some(res) = fast_number_binop(bin_op, a, b) {
                            env.set_slot(idx, res);
                            sp -= 3;
                            self.stack[sp - 1] = res;
                            continue;
                        }
                    }
                }
                // Static ++ / -- (postfix & prefix)
                op::POST_FIX_MINUS_MINUS_STATIC | op::POST_FIX_MINUS_MINUS_STATIC_UNCHECKED
                | op::POST_FIX_PLUS_PLUS_STATIC | op::POST_FIX_PLUS_PLUS_STATIC_UNCHECKED
                | op::PREFIX_PLUS_PLUS_STATIC | op::PREFIX_PLUS_PLUS_STATIC_UNCHECKED
                | op::PREFIX_MINUS_MINUS_STATIC | op::PREFIX_MINUS_MINUS_STATIC_UNCHECKED => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    let env = self.heap.get_env_mut(self.heap.env_outer(scope, depth));
                    let old = env.get_slot(idx);
                    if old.is_int32() && (env.get_flag(idx) & SLOT_FROZEN) == 0 {
                        let delta = if matches!(op, op::POST_FIX_PLUS_PLUS_STATIC | op::POST_FIX_PLUS_PLUS_STATIC_UNCHECKED | op::PREFIX_PLUS_PLUS_STATIC | op::PREFIX_PLUS_PLUS_STATIC_UNCHECKED) { 1 } else { -1 };
                        if let Some(n) = old.as_i32_unchecked().checked_add(delta) {
                            let next = JsValue::from_i32(n);
                            env.set_slot(idx, next);
                            sp -= 1;
                            self.stack[sp - 1] = if op <= op::POST_FIX_PLUS_PLUS_STATIC_UNCHECKED { old } else { next };
                            continue;
                        }
                    }
                }
                op::PREFIX_EXCLAMATION => {
                    self.stack[sp - 1] = JsValue::from_bool(!self.is_truthy(self.stack[sp - 1]));
                    continue;
                }
                op::IS_NULLISH => {
                    self.stack[sp - 1] = JsValue::from_bool(self.stack[sp - 1].is_nullish());
                    continue;
                }
                _ => {}
            }

            self.pc = op_pc;
            self.sp = sp;
            self.scope = scope;
            let result = step_slow(self);
            if let Some(err) = self.uncaught.take() {
                self.last_error = err;
                self.fuel_left = fuel;
                return StepResult::Thrown(err);
            }
            match result {
                StepResult::Yielded => {}
                r => {
                    self.fuel_left = fuel;
                    return r;
                }
            }
            if crate::limits::slice_is_over() {
                return self.end_slice();
            }
            sync_from_self!();
        }
    }
}
