//! Loading bytecode, and `eval`

use super::*;
use crate::bytecode::literal_pool_word_mask;

/// One byte per code word. The original instructions remain addressable, including in the
/// middle of a sequence, for jumps, small fuel budgets, debugging and snapshots.
#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum Hint {
    None,
    NegativeZero,
    Integer,
    Pool,
    Property,
    SetProperty,
    SetLiteral,
    ReadName,
    ReadThis,
    Static,
    ReadProperty,
    ReadElement,
    SetElement,
    NextIteration,
    StepBack,
    IteratorBinding,
    InitializeConst,
    NormalClose,
    CompareBranch,
    CompareLocals,
    FoldConstant,
    FoldLocals,
    FoldArray,
    ArrayLoop,
    MergeLoop,
    LocalPair,
    StorePair,
    LocalUpdate,
    ArrayNext,
    IteratorValue,
    Immediate,
    NoArguments,
    Warm,
    Entry,
}

/// Store one decoded value per distinct literal, even for a string with millions of
/// code units. Each group of 32 pool words records its first slot and which words
/// start literals. Counting the earlier starts gives a slot in constant time.
#[derive(Default)]
pub(super) struct PoolIndex(Vec<(u32, u32)>);

impl PoolIndex {
    fn build(words: &[Hint]) -> (Self, Vec<JsValue>) {
        let mut len = 0u32;
        let blocks = words.chunks(32).map(|block| {
            let first = len;
            let mut starts = 0u32;
            for (i, hint) in block.iter().enumerate() {
                if *hint == Hint::Pool {
                    starts |= 1 << i;
                }
            }
            len += starts.count_ones();
            (first, starts)
        }).collect();
        (Self(blocks), vec![JsValue::EMPTY; len as usize])
    }

    #[inline(always)]
    pub(super) fn slot(&self, word: usize) -> usize {
        let (first, starts) = self.0[word / 32];
        let bit = 1 << (word % 32);
        debug_assert!(starts & bit != 0);
        (first + (starts & (bit - 1)).count_ones()) as usize
    }
}

/// Recognize adjacent literal operands and find activations that can skip the implicit `arguments` binding.
///
/// `NoArguments` is set only when no code that could resolve `arguments` to
/// that binding exists: the function and all nested functions without an `arguments` binding of
/// their own (arrows) neither mention the name `"arguments"` nor contain a direct `eval`. All
/// non-static name accesses carry their name as a string literal, and the compiler never resolves
/// the implicit binding to a static slot, so the literal scan is exhaustive.
pub(super) fn analyze(code: &[i32], negative_zero: &[bool]) -> (Vec<Hint>, PoolIndex, Vec<JsValue>) {
    let mut hints = vec![Hint::None; code.len()];
    let mut unknown = false;
    let word = |i: usize| (code[i] as u32 ^ literal_pool_word_mask(i)) as i32;
    let pool_str_is = |pos: usize, want: &[u8]| {
        pos + 2 + want.len() <= code.len()
            && word(pos) == literal_kind::STRING
            && word(pos + 1) as usize == want.len()
            && want.iter().enumerate().all(|(j, &c)| word(pos + 2 + j) == c as i32)
    };

    let mut enters: Vec<usize> = Vec::new();
    let mut uses: Vec<usize> = Vec::new();
    let mut defs: Vec<(usize, usize, u8)> = Vec::new(); // (site pc, entry, fn_type)
    // Literal operands immediately preceding the current op (entry, body offset, fn type).
    let mut lits = [None::<i32>; 3];
    // The literal pool directly follows the code, so its lowest referenced position ends the scan.
    let mut end = code.len();
    let mut pc = 0;
    while pc < end {
        let op = code[pc];
        if op == op::LITERAL {
            let Some(&w) = code.get(pc + 1) else { break };
            if w < 0 {
                let pos = (w & 0x7fff_ffff) as usize;
                end = end.min(pos);
                hints[pc] = Hint::Pool;
                if let Some(mark) = hints.get_mut(pos) {
                    *mark = Hint::Pool;
                }
                if pool_str_is(pos, b"arguments") || pool_str_is(pos, b"eval") {
                    uses.push(pc);
                }
                lits = [lits[1], lits[2], None];
            } else {
                hints[pc] = if negative_zero.get(pc + 1) == Some(&true) { Hint::NegativeZero } else { Hint::Integer };
                lits = [lits[1], lits[2], Some(w)];
            }
            pc += 2;
            continue;
        }
        match op {
            op::GET_RECORD if matches!(code[pc..], [_, op::LITERAL, name, op::GET, ..] if name < 0) => {
                hints[pc] = if pool_str_is((code[pc + 2] & i32::MAX) as usize, b"[this]") {
                    Hint::ReadThis
                } else {
                    Hint::ReadName
                };
            }
            op::ITERATOR_NEXT => {
                // The built-in iterator result is first stored in a temporary, then
                // replaced with its own value if the iterator is not done.
                if let [op::ITERATOR_NEXT, op::SET, op::ENTRY_IS_DONE, op::JUMP_IF,
                    op::GET_RECORD, op::LITERAL, dst, op::GET_RECORD, op::LITERAL, src, op::GET,
                    op::LITERAL, key, op::GET, op::SET, op::POP, ..] = code[pc..]
                {
                    if dst == src && dst < 0 && key < 0 && pool_str_is((dst & i32::MAX) as usize, b"[entry]")
                        && pool_str_is((key & i32::MAX) as usize, b"value")
                    {
                        hints[pc] = Hint::IteratorValue;
                        // The temporary and the iterator are both in the current
                        // block in a for-of loop with a lexical loop variable.
                        if pc >= 9 && hints[pc - 9] == Hint::Integer {
                            if let [op::LITERAL, _, op::GET_RECORD, op::LITERAL, entry,
                                op::GET_RECORD, op::LITERAL, iter, op::GET] = code[pc - 9..pc]
                            {
                                if entry == dst && iter < 0 && pool_str_is((iter & i32::MAX) as usize, b"[iter]") {
                                    hints[pc - 9] = Hint::ArrayNext;
                                }
                            }
                        }
                    }
                }
            }
            op::ENTER_FUNCTION => enters.push(pc),
            op::CALL_AS_EVAL | op::CALL_AS_EVAL_RESOLVED => uses.push(pc),
            op::DEFINE_FUNCTION => match lits {
                [Some(entry), Some(_), Some(ty)] => defs.push((pc, entry as usize, ty as u8)),
                // Unknown producer: keep every `arguments` binding.
                _ => unknown = true,
            },
            _ => {}
        }
        if matches!(lits, [_, Some(_), Some(_)]) && hints[pc - 4] == Hint::Integer && hints[pc - 2] == Hint::Integer
            && matches!(op, op::GET_STATIC..=op::GET_STATIC_UNCHECKED_KEEP_CTX
                | op::SET_INITIALIZED_STATIC | op::SET_STATIC | op::SET_STATIC_UNCHECKED
                | op::DE_TDZ_STATIC | op::FREEZE_VARIABLE_STATIC
                | op::TYPEOF_STATIC_REFERENCE | op::TYPEOF_STATIC_REFERENCE_UNCHECKED
                | op::POST_FIX_MINUS_MINUS_STATIC | op::POST_FIX_MINUS_MINUS_STATIC_UNCHECKED
                | op::POST_FIX_PLUS_PLUS_STATIC | op::POST_FIX_PLUS_PLUS_STATIC_UNCHECKED
                | op::PREFIX_PLUS_PLUS_STATIC | op::PREFIX_PLUS_PLUS_STATIC_UNCHECKED
                | op::PREFIX_MINUS_MINUS_STATIC | op::PREFIX_MINUS_MINUS_STATIC_UNCHECKED)
        {
            hints[pc - 4] = Hint::Static;
            // A bitwise compound assignment such as x ^= y is emitted as
            // two reads, a binary operation and a separate store.
            if pc >= 15 && matches!(op, op::SET_STATIC | op::SET_STATIC_UNCHECKED) && hints[pc - 15] == Hint::LocalPair {
                hints[pc - 15] = Hint::StorePair;
            }
            // A single let binding carried across iterations. The sequence reads the
            // old slot, replaces the scope and initializes the new slot to that value.
            if op == op::GET_STATIC && matches!(code[pc - 4..],
                [op::LITERAL, 0, op::LITERAL, 0, op::GET_STATIC, op::LEAVE_SCOPE,
                 op::LITERAL, name, op::LITERAL, var_type::LET, op::LITERAL, 1, op::ENTER_SCOPE,
                 op::LITERAL, 0, op::LITERAL, 0, op::SET_INITIALIZED_STATIC, op::POP, ..] if name < 0)
            {
                hints[pc - 4] = Hint::NextIteration;
            } else if op == op::GET_STATIC_UNCHECKED && matches!(code[pc - 4..],
                [op::LITERAL, 0, op::LITERAL, 2, op::GET_STATIC_UNCHECKED, op::LEAVE_SCOPE,
                 op::LITERAL, iter, op::LITERAL, var_type::VAR, op::LITERAL, entry, op::LITERAL, var_type::VAR,
                 op::LITERAL, name, op::LITERAL, var_type::LET | var_type::CONST, op::LITERAL, 3, op::ENTER_SCOPE,
                 op::LITERAL, 0, op::LITERAL, 2, op::SET_INITIALIZED_STATIC, op::POP, ..]
                 if iter < 0 && entry < 0 && name < 0)
            {
                hints[pc - 4] = Hint::IteratorBinding;
            } else if op == op::SET_INITIALIZED_STATIC && matches!(code[pc + 1..],
                [op::POP, op::LITERAL, depth, op::LITERAL, slot, op::FREEZE_VARIABLE_STATIC, ..]
                 if depth == code[pc - 3] && slot == code[pc - 1])
            {
                hints[pc - 4] = Hint::InitializeConst;
            }
        } else if lits[2].is_some() && hints[pc - 2] == Hint::Integer && matches!(op, op::JUMP | op::CALL_VALUE | op::CALL_RESOLVED
            | op::B_PLUS..=op::B_LESS_THAN_EQUALS | op::B_ASTERISK..=op::B_PERCENT | op::B_EQUALS_EQUALS_EQUALS | op::B_EXCLAMATION_EQUALS_EQUALS)
        {
            hints[pc - 2] = Hint::Immediate;
        }
        // A common loop test puts the destination and the two operands on the
        // stack, then consumes all three in the comparison and conditional jump.
        let branch = matches!(op, op::B_LESS_THAN | op::B_LESS_THAN_EQUALS | op::B_GREATER_THAN | op::B_GREATER_THAN_EQUALS)
            && matches!(code.get(pc + 1).copied(), Some(op::JUMP_IF_NOT | op::JUMP_IF));
        if branch && pc >= 9
            && hints[pc - 9] == Hint::Integer && hints[pc - 7] == Hint::Static
            && matches!(code[pc - 3], op::GET_STATIC | op::GET_STATIC_UNCHECKED)
            && hints[pc - 2] == Hint::Immediate
        {
            hints[pc - 9] = Hint::CompareBranch;
        }
        if pc >= 10 && hints[pc - 10] == Hint::Static && hints[pc - 5] == Hint::Static
            && matches!(code[pc - 1], op::GET_STATIC | op::GET_STATIC_UNCHECKED)
        {
            match code[pc - 6] {
                op::GET_STATIC | op::GET_STATIC_UNCHECKED if matches!(op,
                    op::B_PLUS..=op::B_LESS_THAN_EQUALS | op::B_ASTERISK..=op::B_PERCENT) =>
                {
                    if branch && pc >= 12 && hints[pc - 12] == Hint::Integer {
                        hints[pc - 12] = Hint::CompareLocals;
                    }
                    hints[pc - 10] = Hint::LocalPair;
                }
                op::GET_STATIC | op::GET_STATIC_UNCHECKED if matches!(op, op::GET | op::GET_KEEP_CTX) => {
                    hints[pc - 10] = Hint::ReadElement;
                }
                op::GET_STATIC_KEEP_CTX | op::GET_STATIC_UNCHECKED_KEEP_CTX if super::compound_operator(op).is_some() => {
                    hints[pc - 10] = Hint::LocalUpdate;
                }
                _ => {}
            }
        }
        if matches!(op, op::GET | op::GET_KEEP_CTX) && pc >= 2 && hints[pc - 2] == Hint::Pool {
            hints[pc - 2] = Hint::Property;
            if pc >= 7 && hints[pc - 7] == Hint::Static && matches!(code[pc - 3], op::GET_STATIC | op::GET_STATIC_UNCHECKED) {
                hints[pc - 7] = Hint::ReadProperty;
            }
        }
        // Iterator cleanup starts by jumping to the final EXIT on normal completion.
        if op == op::JUMP_IF_NOT && pc >= 3 && hints[pc - 3] == Hint::Integer && code[pc - 1] == op::PENDING_COMPLETION
            && code[pc - 2] > pc as i32 && code.get(code[pc - 2] as usize) == Some(&op::EXIT_TRY_CATCH_FINALLY)
        {
            hints[pc - 3] = Hint::NormalClose;
        }
        if matches!(op, op::SET | op::SET_KEEP_CTX | op::DEFINE_KEEP_CTX) {
            // A property reference is evaluated before its RHS. Only a
            // literal or a plain binding read can be consumed here.
            if pc >= 7 && hints[pc - 7] == Hint::Pool && hints[pc - 5] == Hint::Static
                && matches!(code[pc - 1], op::GET_STATIC | op::GET_STATIC_UNCHECKED)
            {
                hints[pc - 7] = Hint::SetProperty;
            } else if pc >= 15 && op != op::DEFINE_KEEP_CTX && [5, 10, 15].iter().all(|&n| {
                hints[pc - n] == Hint::Static && matches!(code[pc - n + 4], op::GET_STATIC | op::GET_STATIC_UNCHECKED)
            }) {
                hints[pc - 15] = Hint::SetElement;
            } else if pc >= 4 && hints[pc - 4] == Hint::Pool
                && matches!(hints[pc - 2], Hint::Integer | Hint::NegativeZero | Hint::Pool)
            {
                hints[pc - 4] = Hint::SetLiteral;
            }
        }
        if op == op::JUMP && pc >= 8 && hints[pc - 2] == Hint::Immediate && code[pc - 1] < pc as i32
            && code[pc - 3] == op::POP && hints[pc - 8] == Hint::Static
            && matches!(code[pc - 4],
                op::POST_FIX_PLUS_PLUS_STATIC | op::POST_FIX_PLUS_PLUS_STATIC_UNCHECKED
                | op::POST_FIX_MINUS_MINUS_STATIC | op::POST_FIX_MINUS_MINUS_STATIC_UNCHECKED
                | op::PREFIX_PLUS_PLUS_STATIC | op::PREFIX_PLUS_PLUS_STATIC_UNCHECKED
                | op::PREFIX_MINUS_MINUS_STATIC | op::PREFIX_MINUS_MINUS_STATIC_UNCHECKED)
        {
            hints[pc - 8] = Hint::StepBack;
        }
        if op == op::JUMP && pc >= 2 && hints[pc - 2] == Hint::Immediate && code[pc - 1] < pc as i32 {
            super::step::folds::mark(code, &mut hints, code[pc - 1] as usize, pc);
        }
        lits = [None; 3];
        pc += 1;
    }

    let (pool_index, pool) = PoolIndex::build(&hints[end..]);
    hints.truncate(end);
    hints.shrink_to_fit();
    if unknown {
        return (hints, pool_index, pool);
    }

    // Each function is one contiguous segment starting at its entry.
    let mut entries: Vec<usize> = defs.iter().map(|d| d.1).collect();
    entries.push(0);
    entries.sort_unstable();
    entries.dedup();
    let owner = |pc: usize| entries.partition_point(|&e| e <= pc) - 1;
    let mut needs = vec![false; entries.len()];
    for &u in &uses {
        needs[owner(u)] = true;
    }
    loop {
        let mut changed = false;
        for &(site, entry, ty) in &defs {
            let binds_own = ty >= fn_type::FUNCTION_DECLARATION && ty != fn_type::ARROW_FUNCTION && ty != fn_type::ASYNC_ARROW_FUNCTION;
            let parent = owner(site);
            if !binds_own && needs[owner(entry)] && !needs[parent] {
                needs[parent] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for e in enters {
        if !needs[owner(e)] && e < end {
            hints[e] = Hint::NoArguments;
        }
    }
    (hints, pool_index, pool)
}

impl Vm {
    /// Take the words of a program. See `vm_put_words`.
    pub fn put_words(&mut self, target: u32, words: impl ExactSizeIterator<Item = f64>) -> bool {
        let (code, neg) = match (target, &mut self.pending_compile) {
            (PROGRAM_MAIN, _) => (&mut self.code, &mut self.negative_zero),
            (PROGRAM_EXTRA, _) => (&mut self.staging_extra_code, &mut self.staging_extra_neg_zero),
            (PROGRAM_EVAL, Some(pending)) => (&mut pending.staging_code, &mut pending.staging_neg_zero),
            _ => return false,
        };
        code.clear();
        neg.clear();
        code.reserve_exact(words.len());
        for word in words {
            // Most programs have no negative-zero words at all.
            if word.to_bits() == (-0.0f64).to_bits() {
                neg.resize(code.len(), false);
                neg.push(true);
            }
            code.push(word as i32);
        }
        true
    }

    pub fn load_words(&mut self, words: &[f64]) -> Result<(), VmError> {
        self.put_words(PROGRAM_MAIN, words.iter().copied());
        self.prepare(words.len())
    }

    #[cold]
    pub(super) fn decode_pool_literal(&mut self, prog_id: usize, pos: usize, slot: usize) -> JsValue {
        let (code, pool, refs) = if prog_id == 0 {
            (&self.code, &mut self.pool, &mut self.pool_refs)
        } else {
            let ep = &mut self.extra_programs[prog_id - 1];
            (&ep.code, &mut ep.pool, &mut ep.pool_refs)
        };
        let word = |i: usize| (code[i] as u32 ^ literal_pool_word_mask(i)) as i32;
        let len = word(pos + 1) as usize;
        let val = match word(pos) {
            literal_kind::BOOLEAN => JsValue::from_bool(word(pos + 2) != 0),
            literal_kind::NUMBER => {
                let lo = word(pos + 2) as u32 as u64;
                let hi = word(pos + 3) as u32 as u64;
                JsValue::from_number(f64::from_bits((hi << 32) | lo))
            }
            literal_kind::STRING => {
                let units: Vec<u16> = (0..len).map(|j| word(pos + 2 + j) as u16).collect();
                JsValue::from_str(self.strings.intern_utf16(&units))
            }
            literal_kind::BIG_INT => {
                let text: String = (0..len).map(|j| word(pos + 2 + j) as u8 as char).collect();
                let bi = JsBigInt::parse_str(&text).unwrap_or_else(JsBigInt::zero);
                JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(bi)))
            }
            _ => JsValue::UNDEFINED,
        };
        pool[slot] = val;
        if val.is_str() || val.as_gc_ref().is_some() {
            refs.push(val);
        }
        val
    }

    /// Whether the `EnterFunction` at `pc` of the current program must create `arguments`.
    #[inline]
    pub(super) fn needs_arguments(&self, pc: usize) -> bool {
        // A debugger can evaluate any name in any frame of a script. Built-ins stay the same for portable snapshots.
        if self.debug_enabled && !(1..=self.stdlib_prog_count).contains(&self.prog_id) {
            return true;
        }
        let hints = if self.prog_id == 0 { &self.hints } else { &self.extra_programs[self.prog_id - 1].hints };
        hints.get(pc) != Some(&Hint::NoArguments)
    }

    pub fn prepare(&mut self, end: usize) -> Result<(), VmError> {
        if end < 8 || end > self.code.len() {
            return Err(VmError::InvalidProgram);
        }
        self.code_len = end;
        (self.hints, self.pool_index, self.pool) = analyze(&self.code[..end], &self.negative_zero);
        self.pool_refs.clear();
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
