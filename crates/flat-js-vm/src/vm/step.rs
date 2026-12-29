//! The main loop and the instructions it runs itself

use super::*;
use super::program::{Hint, PoolIndex};

pub(super) mod folds;

/// Slices for the program that owns the current instruction pointer.
struct ActiveProgram<'a> {
    code: &'a [i32],
    hints: &'a [Hint],
    pool: &'a [JsValue],
    index: &'a PoolIndex,
    stops: &'a [u32],
}

#[derive(Default)]
struct SourceStep {
    location: u32,
    max_depth: u32,
    breakpoints: bool,
    used: u32,
}

/// Only a plain frame in the current dispatch can own a deferred scope.
/// A closure or a reference to the environment would already have caused
/// it to be allocated. The frame temporarily holds its parent instead.
/// Publish every deferred scope before GC, unwinding, a slow opcode, or
/// a return to the host, so all externally visible frames use heap handles.
#[derive(Default)]
struct CallerScopes(Vec<(usize, JsEnv)>);

impl CallerScopes {
    #[inline]
    fn save(&mut self, vm: &mut Vm, local: &mut Option<JsEnv>) {
        if let Some(env) = local.take() {
            // Publishing temporarily needs both the saved scopes and their
            // heap slots. Bound that overlap even during deep recursion.
            const BATCH: usize = 64;
            if self.0.len() == BATCH { self.publish(vm); }
            self.0.push((vm.frames.len() - 1, env));
        }
    }

    #[inline]
    fn restore(&mut self, depth: usize) -> Option<JsEnv> {
        self.0.pop_if(|(at, _)| *at == depth).map(|(_, env)| env)
    }

    #[cold]
    fn collect(&mut self, vm: &mut Vm) {
        // The scopes have already been published. Release their scratch
        // space before accounting for the bytes retained by this collection.
        debug_assert!(self.0.is_empty());
        self.0 = Vec::new();
        vm.collect_at_safepoint();
    }

    #[cold]
    fn publish(&mut self, vm: &mut Vm) {
        for (depth, env) in self.0.drain(..) {
            let caller = &mut vm.frames[depth];
            debug_assert_eq!(env.parent, Some(caller.scope));
            caller.scope = vm.heap.alloc(HeapObj::Env(env));
        }
    }
}

const BREAKPOINT: u32 = 1 << 31;

#[inline(always)]
fn read_static_slot(env: &JsEnv, slot: usize, unchecked: bool) -> Option<JsValue> {
    let value = env.get_slot(slot);
    (unchecked || (env.get_flag(slot) & SLOT_TDZ == 0 && !value.is_empty())).then_some(value)
}

impl ActiveProgram<'_> {
    #[inline(always)]
    fn slot(&self, pos: usize) -> usize {
        self.index.slot(pos - self.hints.len())
    }

    /// A literal that is already available, or the position and slot to decode.
    #[inline(always)]
    fn literal(&self, pc: usize) -> Result<JsValue, (usize, usize)> {
        let word = self.code[pc + 1];
        if word >= 0 {
            return Ok(if word == 0 && self.hints[pc] == Hint::NegativeZero {
                JsValue::from_f64(-0.0)
            } else {
                JsValue::from_i32(word)
            });
        }
        let pos = (word & i32::MAX) as usize;
        let slot = self.slot(pos);
        let value = self.pool[slot];
        if value.is_empty() { Err((pos, slot)) } else { Ok(value) }
    }

    /// The caller has already identified a pool operand. An empty slot means
    /// this instruction must take the normal path to decode it first.
    #[inline(always)]
    fn cached(&self, operand: usize) -> JsValue {
        self.pool[self.slot((self.code[operand] & i32::MAX) as usize)]
    }
}

// These borrows end whenever a call could have changed or reclaimed a program.
macro_rules! active_program {
    ($vm:ident) => {{
        if $vm.prog_id == 0 {
            ActiveProgram { code: &$vm.code, hints: &$vm.hints, pool: &$vm.pool, index: &$vm.pool_index, stops: &$vm.main_stops }
        } else {
            let p = &$vm.extra_programs[$vm.prog_id - 1];
            ActiveProgram { code: &p.code, hints: &p.hints, pool: &p.pool, index: &p.pool_index, stops: &p.stops }
        }
    }};
}

impl Vm {
    #[inline(never)]
    fn enter_block(&mut self, scope: GcRef, sp: &mut usize, op_pc: usize, op: i32) -> GcRef {
        self.pop_names_and_flags(sp);
        let mut env = JsEnv::new_with_flags(Some(scope), &self.name_scratch, &self.flag_scratch);
        if op == op::ENTER_BODY_SCOPE {
            env.env_kind = ENV_VAR;
        }
        self.remember_scope(op_pc, &env);
        self.heap.alloc(HeapObj::Env(env))
    }

    // No reads here may call JS. A rejected pair runs from the first literal,
    // so TDZ checks, conversions and errors happen in the ordinary order.
    #[inline(never)]
    fn local_pair(&self, code: &[i32], pc: usize, scope: GcRef, local: Option<&JsEnv>, update: bool) -> Option<JsValue> {
        let read = |at: usize, writable: bool| {
            let depth = code[at + 1] as u32;
            let slot = code[at + 3] as usize;
            let env = match (local, depth) {
                (Some(env), 0) => env,
                _ => self.heap.get_env(self.heap.env_outer(scope, depth - local.is_some() as u32)),
            };
            let flags = env.get_flag(slot);
            if flags & SLOT_TDZ != 0 || writable && flags & (SLOT_FROZEN | SLOT_FN_NAME) != 0 {
                return None;
            }
            Some(env.get_slot(slot))
        };
        let op = code[pc + 10];
        fast_number_binop(if update { compound_operator(op)? } else { op }, read(pc, update)?, read(pc + 5, false)?)
    }

    #[inline(always)]
    pub(crate) fn ensure_stack(&mut self, needed: usize) {
        if needed >= self.stack.len() {
            self.stack.resize((needed + 1).next_power_of_two(), JsValue::UNDEFINED);
        }
    }

    #[cold]
    fn extend_stack(stack: &mut Vec<JsValue>, sp: usize, value: JsValue) {
        stack.resize((sp + 65).next_power_of_two(), JsValue::UNDEFINED);
        stack[sp] = value;
    }

    #[inline(always)]
    pub(super) fn must_watch_pc(&self) -> bool {
        self.pc == usize::MAX || self.stop_at_pc != usize::MAX || !self.gen_callers.is_empty()
    }

    #[inline(never)]
    fn materialize_scope(heap: &mut Heap, local: &mut Option<JsEnv>) -> GcRef {
        heap.alloc(HeapObj::Env(local.take().unwrap()))
    }

    /// Loops with a checked body or iterator. A failed guard leaves the
    /// original literal pending. Only completed iterations consume fuel.
    #[inline(never)]
    fn loop_hint(
        &mut self, hint: Hint, pc: usize, scope: GcRef, local: Option<&mut JsEnv>,
        reusable: bool, fuel: u32, counters: &crate::limits::Counters<'_>,
    ) -> Option<(usize, u32)> {
        match hint {
            Hint::ArrayLoop | Hint::MergeLoop if local.is_none() && !self.debug_enabled => {
                self.run_array_loop(scope, pc, hint, fuel, counters)
            }
            Hint::IteratorBinding if fuel >= 16 && local.is_none() && reusable => {
                let p = active_program!(self);
                let env = self.heap.get_env_mut(scope);
                Self::next_iterator_binding(env, p.cached(pc + 15), p.cached(pc + 11), p.cached(pc + 7))
                    .then_some((pc + 27, fuel - 16))
            }
            Hint::FoldConstant | Hint::FoldLocals | Hint::FoldArray
                if !self.debug_enabled && fuel >= 21 && !counters.slice_is_over() && !counters.collection_is_due()
                    && !self.heap.should_collect() && !self.strings.should_collect() =>
            {
                let mut env = folds::Scope { heap: &mut self.heap, root: self.root_env, scope, local, reusable };
                let remaining = active_program!(self).fold(&mut env, pc, hint, fuel)?;
                Some((pc, remaining))
            }
            _ => None,
        }
    }

    /// Ordinary functions append the receiver just before new.target and
    /// possibly a home object. Verify the binding in this activation. An
    /// arrow, eval, nested block or derived constructor can need full lookup.
    #[inline(always)]
    fn current_receiver(&self, scope: GcRef, local: Option<&JsEnv>) -> Option<JsValue> {
        let env = match local {
            Some(env) => env,
            None if scope != self.root_env => self.heap.get_env(scope),
            None => return None,
        };
        if env.with_obj.is_some() || env.indirect.is_some() || env.len() >= crate::limits::LONG { return None; }
        let i = match env.names() {
            [.., k, _] if *k == self.wk.special_this => env.len() - 2,
            [.., k, _, _] if *k == self.wk.special_this => env.len() - 3,
            _ => return None,
        };
        read_static_slot(env, i, false)
    }

    /// Execute up to `fuel` VM instructions in a flat non-reentrant dispatch loop.
    #[inline]
    pub fn step(&mut self, fuel: u32) -> StepResult {
        self.uncaught = None;
        if fuel == 1 && !self.must_watch_pc() && self.sp < self.stack.len() && self.step_stack().is_some() {
            return StepResult::Yielded;
        }
        crate::limits::with_counters(|c| self.dispatch::<false>(fuel, &mut SourceStep::default(), c))
    }

    /// A single stack operation can skip dispatch. Leave the stack and PC intact
    /// if we need to decode a literal, call user code or handle an exception.
    #[inline(always)]
    fn step_stack(&mut self) -> Option<()> {
        let program = active_program!(self);
        let op = program.code[self.pc];
        let mut sp = self.sp;
        let value = match op {
            op::LITERAL => program.literal(self.pc).ok()?,
            op::GET_STATIC..=op::GET_STATIC_UNCHECKED_KEEP_CTX => {
                let idx = self.stack[sp - 1].to_i32_fast() as usize;
                let depth = self.stack[sp - 2].to_i32_fast() as u32;
                let env = self.heap.get_env(self.heap.env_outer(self.scope, depth));
                if op == op::GET_STATIC || op == op::GET_STATIC_UNCHECKED { sp -= 2; }
                read_static_slot(env, idx, op >= op::GET_STATIC_UNCHECKED)?
            }
            op::B_PLUS..=op::B_LESS_THAN_EQUALS | op::B_ASTERISK..=op::B_PERCENT => {
                sp -= 2;
                fast_number_binop(op, self.stack[sp], self.stack[sp + 1])?
            }
            op::POP => {
                self.sp -= 1;
                self.pc += 1;
                return Some(());
            }
            op::UNDEFINED_LITERAL => JsValue::UNDEFINED,
            op::NULL_LITERAL => JsValue::NULL,
            op::DUPLICATE => self.stack[sp - 1],
            op::GET_RECORD => JsValue::from_obj(self.scope),
            _ => return None,
        };
        self.stack[sp] = value;
        self.sp = sp + 1;
        self.pc += if op == op::LITERAL { 2 } else { 1 };
        Some(())
    }

    /// As repeated single steps. The caller has checked the starting PC.
    /// Count the instruction that requests a host service, then let the host
    /// finish that step with the same policy as an ordinary step(1).
    pub(crate) fn step_until_stop(&mut self, fuel: u32, location: u32, max_depth: u32, breakpoints: bool) -> (StepResult, u32) {
        self.uncaught = None;
        let mut step = SourceStep { location, max_depth, breakpoints, used: 0 };
        let result = crate::limits::with_counters(|c| self.dispatch::<true>(fuel, &mut step, c));
        (result, step.used)
    }

    /// Only the common cases of common opcodes live here; everything else goes through
    /// `step_slow`. Keep this function small: engines give up on optimizing very large functions,
    /// and when every opcode body was inlined here all bytecode ran at baseline-compiler speed.
    #[inline(never)]
    fn dispatch<const OBSERVE: bool>(&mut self, mut fuel: u32, step: &mut SourceStep, counters: crate::limits::Counters<'_>) -> StepResult {
        let mut pc = self.pc;
        let mut sp = self.sp;
        let mut scope = self.scope;
        // Whether reaching a pc ends or suspends execution. This only changes in callees.
        let mut watch_pc = OBSERVE || self.must_watch_pc();

        // Keep the innermost scope on the Rust stack until a reference to it can escape.
        // While it is here, `scope` is its parent. At every observable boundary the heap
        // and the VM registers have the same representation as for single stepping.
        let mut local: Option<JsEnv> = None;
        let mut callers = CallerScopes::default();
        // A nested block or a try frame needs a parent handle. The parent can
        // still be reused until a call, slow operation or VM boundary exposes it.
        let mut unescaped = None;
        macro_rules! keep_parent {
            () => {
                if local.is_some() {
                    scope = Self::materialize_scope(&mut self.heap, &mut local);
                    unescaped = (!self.debug_enabled && !watch_pc).then_some(scope);
                }
            };
        }
        macro_rules! materialize {
            () => {
                unescaped.take();
                if local.is_some() {
                    scope = Self::materialize_scope(&mut self.heap, &mut local);
                }
            };
        }
        macro_rules! read_env {
            ($depth:expr) => {
                match (&local, $depth) {
                    (Some(env), 0) => env,
                    (_, depth) => self.heap.get_env(self.heap.env_outer(scope, depth - local.is_some() as u32)),
                }
            };
        }
        macro_rules! static_value {
            ($code:expr, $at:expr) => {{
                let at = $at;
                let env = read_env!($code[at + 1] as u32);
                let slot = $code[at + 3] as usize;
                read_static_slot(env, slot, $code[at + 4] == op::GET_STATIC_UNCHECKED)
            }};
        }
        macro_rules! binding_env {
            ($depth:expr) => {{
                match (&mut local, $depth) {
                    (Some(env), 0) => (env, false),
                    (current, depth) => {
                        let r = self.heap.env_outer(scope, depth - current.is_some() as u32);
                        (self.heap.get_env_mut(r), r == self.root_env)
                    }
                }
            }};
        }

        // Use the bounds check on a push to grow the stack. Slow instructions reserve
        // their own headroom before dispatch and can still push several values at once.
        macro_rules! push {
            ($value:expr) => {{
                let value = $value;
                match self.stack.get_mut(sp) {
                    Some(slot) => *slot = value,
                    None => Self::extend_stack(&mut self.stack, sp, value),
                }
                sp += 1;
            }};
        }

        let mut program = active_program!(self);

        macro_rules! sync_to_self {
            () => { sync_to_self!(pc) };
            ($at:expr) => {{
                if !callers.0.is_empty() { callers.publish(self); }
                materialize!();
                self.pc = $at;
                self.sp = sp;
                self.scope = scope;
            }};
        }
        macro_rules! sync_from_self {
            () => {{
                unescaped.take();
                pc = self.pc;
                sp = self.sp;
                scope = self.scope;
                watch_pc = OBSERVE || self.must_watch_pc();
                program = active_program!(self);
            }};
        }

        macro_rules! push_literal {
            ($at:expr) => {{
                let value = match program.literal($at) {
                    Ok(value) => value,
                    Err((pos, slot)) => {
                        let value = self.decode_pool_literal(self.prog_id, pos, slot);
                        program = active_program!(self);
                        value
                    }
                };
                push!(value);
            }};
        }

        // GC safepoint. Only use it where every live value is reachable from `self` (as the
        // first thing in an opcode, or once its operands are consumed): a `StrRef` or `GcRef`
        // held in a Rust local is not a root.
        macro_rules! maybe_gc {
            () => {
                if self.needs_gc(counters.collection_is_due(), callers.0.len() + usize::from(local.is_some())) {
                    sync_to_self!();
                    callers.collect(self);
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
                    program = active_program!(self);
                }
            }};
        }

        // The increment, POP and back edge may also follow NextIteration.
        macro_rules! step_back {
            ($at:expr, $cost:expr) => {{
                let at = $at;
                let idx = program.code[at + 3] as usize;
                let (env, _) = binding_env!(program.code[at + 1] as u32);
                let old = env.get_slot(idx);
                if old.is_int32() && env.get_flag(idx) & (SLOT_TDZ | SLOT_FN_NAME | SLOT_FROZEN) == 0 {
                    let delta = if op::is_increment(program.code[at + 4]) { 1 } else { -1 };
                    if let Some(n) = old.as_i32_unchecked().checked_add(delta) {
                        env.set_slot(idx, JsValue::from_i32(n));
                        fuel -= $cost;
                        jump_to!(program.code[at + 7] as usize, at + 8);
                        continue;
                    }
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
            if fuel == 0 {
                sync_to_self!();
                return StepResult::Yielded;
            }
            if OBSERVE {
                if step.used != 0 {
                    let word = program.stops.get(pc).copied().unwrap_or(0);
                    let location = word & !BREAKPOINT;
                    if step.breakpoints && word & BREAKPOINT != 0
                        || location != 0 && location != step.location && self.frame_count() <= step.max_depth as usize
                    {
                        sync_to_self!();
                        return StepResult::Yielded;
                    }
                    // Every vm_step(1) starts a fresh native work budget.
                    crate::limits::start_slice();
                }
                step.used += 1;
            }
            fuel -= 1;

            let code = program.code;
            let mut op_pc = pc;
            let mut op = code[pc];
            pc += 1;

            // Fuse literal operands with their consumer. Every word keeps its original address,
            // and the slow path sees exactly the operands and pc it would see after single steps.
            if op == op::LITERAL {
                let word = code[pc];
                // Handle common literals before the longer loop and prologue
                // checks. A rejected hint executes just the original literal.
                let mut hint = if watch_pc || fuel == 0 { Hint::None } else { program.hints[op_pc] };
                pc += 1;
                match hint {
                    Hint::Static | Hint::NextIteration | Hint::ReadProperty | Hint::ReadElement | Hint::SetElement if fuel >= 2 => {
                        if hint == Hint::NextIteration && fuel >= 11 {
                            if self.next_iteration(&mut scope, &mut local, program.cached(op_pc + 7), unescaped) {
                                pc = op_pc + 19;
                                fuel -= 11;
                                maybe_gc!();
                                program = active_program!(self);
                                if fuel >= 6 && program.hints.get(pc) == Some(&Hint::StepBack) {
                                    step_back!(pc, 6);
                                }
                                continue;
                            }
                        }
                        let read = matches!(code[pc + 2], op::GET_STATIC | op::GET_STATIC_UNCHECKED);
                        if let Some(value) = read.then(|| static_value!(code, op_pc)).flatten() {
                            push!(value);
                            pc += 3;
                            fuel -= 2;
                            match hint {
                                Hint::ReadProperty if fuel >= 2 => {
                                    let Ok(key) = program.literal(pc) else { continue };
                                    push!(key);
                                    pc += 2;
                                    fuel -= 1;
                                }
                                Hint::ReadElement | Hint::SetElement if fuel >= 4 => {
                                    let Some(key) = static_value!(code, pc) else { continue };
                                    push!(key);
                                    pc += 5;
                                    fuel -= 3;
                                    if hint == Hint::SetElement {
                                        if fuel < 4 { continue; }
                                        let Some(rhs) = static_value!(code, pc) else { continue };
                                        push!(rhs);
                                        pc += 5;
                                        fuel -= 3;
                                    }
                                }
                                _ => continue,
                            }
                            op_pc = pc;
                            op = code[pc];
                            pc += 1;
                            fuel -= 1;
                        } else {
                            push!(JsValue::from_i32(word));
                            push!(JsValue::from_i32(code[pc + 1]));
                            fuel -= 2;
                            op_pc = pc + 2;
                            op = code[op_pc];
                            pc = op_pc + 1;
                        }
                    }
                    Hint::Immediate => {
                        fuel -= 1;
                        op_pc = pc;
                        op = code[pc];
                        pc += 1;
                        if op == op::JUMP {
                            jump_to!(word as usize, op_pc);
                            continue;
                        }
                        push!(JsValue::from_i32(word));
                    }
                    Hint::Integer => {
                        push!(JsValue::from_i32(word));
                        continue;
                    }
                    Hint::Property | Hint::SetProperty | Hint::SetLiteral | Hint::Pool => {
                        push_literal!(op_pc);
                        match hint {
                            Hint::Property => {}
                            Hint::SetProperty if fuel >= 4 => {
                                let Some(rhs) = static_value!(program.code, pc) else { continue };
                                push!(rhs);
                                pc += 5;
                                fuel -= 3;
                            }
                            Hint::SetLiteral if fuel >= 2 => {
                                let Ok(rhs) = program.literal(pc) else { continue };
                                push!(rhs);
                                pc += 2;
                                fuel -= 1;
                            }
                            _ => continue,
                        }
                        fuel -= 1;
                        op_pc = pc;
                        op = program.code[pc];
                        pc += 1;
                    }
                    _ => {
                        if matches!(hint, Hint::FoldConstant | Hint::FoldLocals | Hint::FoldArray
                            | Hint::ArrayLoop | Hint::MergeLoop | Hint::IteratorBinding)
                        {
                            let result = self.loop_hint(hint, op_pc, scope, local.as_mut(), unescaped == Some(scope), fuel + 1, &counters);
                            program = active_program!(self);
                            if let Some((next, rest)) = result {
                                pc = next;
                                fuel = rest;
                                maybe_gc!();
                                program = active_program!(self);
                                continue;
                            }
                            // A full iteration can fail to fit while its first
                            // comparison or iterator step still fits.
                            hint = match hint {
                                Hint::FoldArray => Hint::ArrayNext,
                                Hint::FoldConstant => Hint::CompareBranch,
                                Hint::FoldLocals | Hint::ArrayLoop => Hint::CompareLocals,
                                _ => Hint::None,
                            };
                        }
                        let code = program.code;
                        match hint {
                            Hint::Entry => {
                                keep_parent!();
                                if let Some(mut entry) = self.cached_entry(op_pc, scope, fuel) {
                                    // The current program roots the names, the callee roots its home and
                                    // all arguments and the receiver are still in the current frame.
                                    maybe_gc!();
                                    self.strict = entry.strict;
                                    if let Some(slot) = entry.arguments {
                                        // Allocate after the safepoint. No parameter is mapped,
                                        // and every invocation gets its own arguments object.
                                        let args = self.create_arguments_object(entry.strict, true, scope, &[], &[]);
                                        entry.env.set_slot(slot as usize, JsValue::from_obj(args));
                                    }
                                    program = active_program!(self);
                                    local = Some(entry.env);
                                    fuel -= ((entry.end - op_pc) / 2) as u32;
                                    pc = entry.end;
                                    continue;
                                }
                            }
                            Hint::StepBack if fuel >= 5 => {
                                step_back!(op_pc, 5);
                            }
                            Hint::InitializeConst if fuel >= 6 => {
                                let (env, global) = binding_env!(word as u32);
                                if !global {
                                    let i = code[op_pc + 3] as usize;
                                    env.set_flag(i, env.get_flag(i) & !SLOT_TDZ | SLOT_FROZEN);
                                    sp -= 1;
                                    env.set_slot(i, self.stack[sp]);
                                    pc = op_pc + 11;
                                    fuel -= 6;
                                    continue;
                                }
                            }
                            Hint::LocalPair | Hint::StorePair | Hint::LocalUpdate if fuel >= 6 => {
                                let update = hint == Hint::LocalUpdate;
                                if let Some(result) = self.local_pair(code, op_pc, scope, local.as_ref(), update) {
                                    if update {
                                        let (env, _) = binding_env!(word as u32);
                                        env.set_slot(code[op_pc + 3] as usize, result);
                                    }
                                    fuel -= 6;
                                    pc = op_pc + 11;
                                    if hint == Hint::StorePair && fuel >= 3 {
                                        let (env, global) = binding_env!(code[pc + 1] as u32);
                                        let idx = code[pc + 3] as usize;
                                        if !global && env.get_flag(idx) & (SLOT_TDZ | SLOT_FN_NAME | SLOT_FROZEN) == 0 {
                                            env.set_slot(idx, result);
                                            pc += 5;
                                            fuel -= 3;
                                        }
                                    }
                                    if fuel != 0 && code.get(pc) == Some(&op::POP) {
                                        fuel -= 1;
                                        pc += 1;
                                    } else {
                                        push!(result);
                                    }
                                    continue;
                                }
                            }
                            Hint::CompareBranch if fuel >= 6 => {
                                let env = read_env!(code[op_pc + 3] as u32);
                                let slot = code[op_pc + 5] as usize;
                                let lhs = env.get_slot(slot);
                                if lhs.is_number() && (code[op_pc + 6] == op::GET_STATIC_UNCHECKED || env.get_flag(slot) & SLOT_TDZ == 0) {
                                    let result = compare_numbers(code[op_pc + 9], lhs.to_f64(), code[op_pc + 8] as f64);
                                    fuel -= 6;
                                    if result == (code[op_pc + 10] == op::JUMP_IF) {
                                        jump_to!(word as usize, op_pc + 10);
                                    } else {
                                        pc = op_pc + 11;
                                    }
                                    continue;
                                }
                            }
                            Hint::ArrayNext if fuel >= 18 && !self.debug_enabled && !counters.slice_is_over() => {
                                let entry = program.cached(op_pc + 4);
                                let iter = program.cached(op_pc + 7);
                                if Self::next_array_element(&mut self.heap, scope, local.as_mut(), entry, iter).is_some() {
                                    pc = op_pc + 25;
                                    fuel -= 18;
                                    continue;
                                }
                            }
                            Hint::CompareLocals if fuel >= 8 => {
                                if let Some(result) = self.local_pair(code, op_pc + 2, scope, local.as_ref(), false) {
                                    fuel -= 8;
                                    if result.as_bool_unchecked() == (code[op_pc + 13] == op::JUMP_IF) {
                                        jump_to!(word as usize, op_pc + 13);
                                    } else {
                                        pc = op_pc + 14;
                                    }
                                    continue;
                                }
                            }
                            _ => {}
                        }
                        push_literal!(op_pc);
                        continue;
                    }
                }
            } else if op == op::GET_RECORD && !watch_pc && fuel >= 2 {
                // A plain read consumes the reference immediately. A following
                // property access still runs at its own PC with its own receiver.
                let value = match program.hints[op_pc] {
                    Hint::ReadThis => self.current_receiver(scope, local.as_ref())
                        .or_else(|| self.fast_get_name(scope, self.wk.special_this, local.as_ref())),
                    Hint::ReadName => program.cached(op_pc + 2).as_str()
                        .and_then(|name| self.fast_get_name(scope, name, local.as_ref())),
                    _ => None,
                };
                program = active_program!(self);
                if let Some(value) = value {
                    push!(value);
                    pc = op_pc + 4;
                    fuel -= 2;
                    if fuel < 2 || program.hints.get(pc) != Some(&Hint::Property) { continue; }
                    let Ok(key) = program.literal(pc) else { continue };
                    push!(key);
                    op_pc = pc + 2;
                    op = program.code[op_pc];
                    pc = op_pc + 1;
                    fuel -= 2;
                }
            }

            // Arms finish with `continue`. Falling out of the match, before changing any state,
            // hands the instruction to `step_slow`.
            match op {
                op::NOP | op::AFTER_DEBUGGER => continue,
                op::SET_STRICT => {
                    sp -= 1;
                    self.strict = self.is_truthy(self.stack[sp]);
                    continue;
                }
                op::NULL_LITERAL | op::UNDEFINED_LITERAL => {
                    push!(if op == op::NULL_LITERAL { JsValue::NULL } else { JsValue::UNDEFINED });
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
                    sync_to_self!(op_pc);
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
                    materialize!();
                    maybe_gc!();
                    scope = self.enter_block(scope, &mut sp, op_pc, op);
                    program = active_program!(self);
                    continue;
                }
                op::LEAVE_SCOPE => {
                    if local.take().is_none() {
                        scope = self.heap.get_env(scope).parent.expect("no parent scope");
                    }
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
                    push!(self.stack[sp - 1]);
                    continue;
                }
                op::DUPLICATE_SECOND => {
                    push!(self.stack[sp - 2]);
                    continue;
                }
                op::SWAP => {
                    self.stack.swap(sp - 1, sp - 2);
                    continue;
                }
                op::GET_RECORD => {
                    materialize!();
                    push!(JsValue::from_obj(scope));
                    continue;
                }
                op::RESOLVE_SCOPE => {
                    if let Some(base) = self.fast_resolve(self.stack[sp - 2], self.stack[sp - 1]) {
                        program = active_program!(self);
                        self.stack[sp - 2] = base;
                        continue;
                    }
                }
                op::GET_STATIC..=op::GET_STATIC_UNCHECKED_KEEP_CTX => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    let env = read_env!(depth);
                    if let Some(val) = read_static_slot(env, idx, op >= op::GET_STATIC_UNCHECKED) {
                        if op == op::GET_STATIC || op == op::GET_STATIC_UNCHECKED {
                            sp -= 2;
                        }
                        push!(val);
                        continue;
                    }
                }
                op::SET_INITIALIZED_STATIC | op::SET_STATIC | op::SET_STATIC_UNCHECKED => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    let val = self.stack[sp - 3];
                    let (env, global) = binding_env!(depth);
                    let flag = env.get_flag(idx);
                    // Global `var`s are mirrored on `globalThis`.
                    if !global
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
                op::DE_TDZ_STATIC | op::FREEZE_VARIABLE_STATIC => {
                    sp -= 2;
                    let depth = self.stack[sp].to_i32_fast() as u32;
                    let idx = self.stack[sp + 1].to_i32_fast() as usize;
                    let (env, _) = binding_env!(depth);
                    let flags = env.get_flag(idx);
                    env.set_flag(idx, if op == op::DE_TDZ_STATIC { flags & !SLOT_TDZ } else { flags | SLOT_FROZEN });
                    continue;
                }
                op::SET | op::SET_KEEP_CTX => {
                    let val = self.stack[sp - 1];
                    let target = self.stack[sp - 3];
                    let key = self.stack[sp - 2];
                    if self.fast_set(target, key, val, op_pc) {
                        program = active_program!(self);
                        sp -= 2;
                        if op == op::SET {
                            self.stack[sp - 1] = val;
                        }
                        continue;
                    }
                }
                op::DEFINE_KEEP_CTX => {
                    let key = self.stack[sp - 2];
                    let val = self.stack[sp - 1];
                    if let Some(r) = self.stack[sp - 3].as_obj() {
                        match self.heap.get_mut(r) {
                            HeapObj::Object(o) if key.is_str() => {
                                o.props.define(key.as_str_unchecked(), val, &mut self.strings.shapes);
                                sp -= 2;
                                continue;
                            }
                            HeapObj::Array(a) if key.is_int32() && key.as_i32_unchecked() >= 0 => {
                                a.set(key.as_i32_unchecked() as usize, val);
                                sp -= 2;
                                continue;
                            }
                            _ => {}
                        }
                    }
                }
                op::INSTANCE_OF if !self.must_watch_pc() => {
                    if let Some(result) = self.ordinary_instanceof(self.stack[sp - 2], self.stack[sp - 1]) {
                        sp -= 1;
                        self.stack[sp - 1] = JsValue::from_bool(result);
                        continue;
                    }
                }
                op::B_IN => {
                    let key = self.stack[sp - 2];
                    if key.is_int32() && key.as_i32_unchecked() >= 0 {
                        if let Some(HeapObj::Array(a)) = self.stack[sp - 1].as_obj().map(|r| self.heap.get(r)) {
                            if a.get_present(key.as_i32_unchecked() as usize).is_some() {
                                sp -= 1;
                                self.stack[sp - 1] = JsValue::TRUE;
                                continue;
                            }
                        }
                    }
                }
                op::INIT_TRY_CATCH => {
                    keep_parent!();
                    sp -= 4;
                    self.enter_try(scope, sp);
                    program = active_program!(self);
                    continue;
                }
                op::EXIT_TRY_CATCH_FINALLY => {
                    if !watch_pc && fuel >= 4 && self.try_frames.last().is_some_and(|frame| {
                        frame.state == TryState::Try && frame.resolve_kind == ResolveKind::Normal
                            && program.hints.get(frame.finally_addr as usize) == Some(&Hint::NormalClose)
                    }) {
                        let frame = self.try_frames.pop().unwrap();
                        (pc, sp, scope) = (frame.exit_addr, frame.saved_sp, frame.saved_scope);
                        local = None;
                        fuel -= 4;
                        continue;
                    }
                    if let Some(registers) = self.leave_try() {
                        (pc, sp, scope) = registers;
                        local = None;
                        program = active_program!(self);
                        continue;
                    }
                }
                op::PENDING_COMPLETION => {
                    let completion = match self.try_frames.last().map(|tf| tf.resolve_kind) {
                        Some(ResolveKind::Throw) => resolve_type::THROW,
                        Some(ResolveKind::Return) => resolve_type::RETURN,
                        _ => resolve_type::NORMAL,
                    };
                    push!(JsValue::from_i32(completion));
                    continue;
                }
                op::ITERATOR_NEXT if !watch_pc && !self.debug_enabled && local.is_none()
                    && fuel >= 12 && program.hints[op_pc] == Hint::IteratorValue =>
                {
                    if let Some(consumed) = self.next_loop_value(scope, sp) {
                        program = active_program!(self);
                        if consumed {
                            sp -= 4;
                            pc = op_pc + 16;
                            fuel -= 12;
                        } else if counters.slice_is_over() {
                            sync_to_self!();
                            return self.end_slice();
                        }
                        continue;
                    }
                }
                op::ENTRY_IS_DONE | op::ENTRY_GET_VALUE => {
                    let key = if op == op::ENTRY_IS_DONE { self.wk.done } else { self.wk.value };
                    if let Some(r) = self.stack[sp - 1].as_obj() {
                        if let Some(v) = self.fast_get_chain(r, key, op_pc) {
                            program = active_program!(self);
                            self.stack[sp - 1] = if op == op::ENTRY_IS_DONE { JsValue::from_bool(self.is_truthy(v)) } else { v };
                            continue;
                        }
                    }
                }
                op::GET | op::GET_KEEP_CTX => {
                    let target = self.stack[sp - 2];
                    let key = self.stack[sp - 1];
                    if let Some(val) = self.get_at_site(target, key, op_pc) {
                        program = active_program!(self);
                        if op == op::GET {
                            sp -= 2;
                        }
                        push!(val);
                        continue;
                    }
                    if !watch_pc && !self.debug_enabled && fuel != 0 {
                        if let Some((value, rest)) = self.try_short_getter(target, key, fuel) {
                            if op == op::GET { sp -= 2; }
                            push!(value);
                            fuel = rest;
                            self.new_target = JsValue::UNDEFINED;
                            maybe_gc!();
                            program = active_program!(self);
                            continue;
                        }
                    }
                }
                op::RETURN => {
                    if self.try_return_to_plain_frame(self.stack[sp - 1]) {
                        local = callers.restore(self.frames.len());
                        sync_from_self!();
                        continue;
                    }
                }
                op::NEW => {
                    let count = self.stack[sp - 1].to_i32_fast() as usize;
                    let arg_start = sp - 1 - count;
                    let callee = self.stack[arg_start - 1];
                    if let Some(proto) = self.plain_constructor_proto(callee) {
                        if !watch_pc {
                            if let Some((value, left)) = self.init_fields(callee, proto, arg_start, count, fuel) {
                                self.stack[arg_start - 1] = value;
                                sp = arg_start;
                                fuel = left;
                                self.new_target = callee;
                                maybe_gc!();
                                program = active_program!(self);
                                continue;
                            }
                        }
                        if watch_pc { materialize!(); }
                        self.pc = pc;
                        self.sp = sp - 1;
                        self.scope = scope;
                        self.enter_constructor(callee, proto, arg_start, count);
                        callers.save(self, &mut local);
                        sync_from_self!();
                        continue;
                    }
                }
                op::CALL_VALUE | op::CALL_RESOLVED => {
                    let mut count = self.stack[sp - 1].to_i32_fast() as usize;
                    let mut arg_start = sp - 1 - count;
                    let (mut this_val, ret_dst) = if op == op::CALL_RESOLVED {
                        let target = self.stack[arg_start - 3];
                        let receiver = match target.as_obj().map(|r| self.heap.get(r)) {
                            Some(HeapObj::Env(_) | HeapObj::SuperRef(_)) => self.call_receiver(target),
                            _ => target,
                        };
                        (receiver, arg_start - 3)
                    } else {
                        (JsValue::UNDEFINED, arg_start - 1)
                    };
                    let mut callee = self.stack[arg_start - 1];
                    // Locally bound and computed calls can be in tail position
                    // just like calls through a property reference.
                    let mut allow_tail = true;
                    let target = callee.as_obj().map(|r| self.heap.get(r));
                    if let Some(HeapObj::NativeFn(f)) = target {
                        if f.realm_id == self.cur_realm_id && self.pending_new_target.is_none() && self.native_depth < MAX_NATIVE_DEPTH {
                            if f.id == B_VM_CALL && count >= 2 {
                                // The built-ins pass the function and receiver before the arguments.
                                // Keep the stack intact in case the original CALL needs the slow path.
                                callee = self.stack[arg_start];
                                this_val = self.stack[arg_start + 1];
                                arg_start += 2;
                                count -= 2;
                                allow_tail = false;
                            } else if let Some(result) = self.fast_leaf_call(callee, this_val, arg_start, count) {
                                program = active_program!(self);
                                sp = ret_dst + 1;
                                self.stack[ret_dst] = result;
                                if counters.slice_is_over() {
                                    sync_to_self!();
                                    return self.end_slice();
                                }
                                continue;
                            }
                        }
                    } else if count != 0 && matches!(target, Some(HeapObj::Fn(f)) if f.is_builtin)
                        && (this_val.is_str() && self.stack[arg_start].is_obj()
                            || matches!(this_val.as_obj().map(|r| self.heap.get(r)), Some(HeapObj::RegExp(_))))
                    {
                        let second = if count > 1 { self.stack[arg_start + 1] } else { JsValue::UNDEFINED };
                        if let Some(value) = self.regexp_call(callee, this_val, self.stack[arg_start], second) {
                            self.new_target = JsValue::UNDEFINED;
                            self.stack[ret_dst] = value;
                            sp = ret_dst + 1;
                            if counters.slice_is_over() {
                                sync_to_self!();
                                return self.end_slice();
                            }
                            maybe_gc!();
                            program = active_program!(self);
                            continue;
                        }
                    }
                    if !watch_pc {
                        if let Some((v, rest)) = self.try_leaf(callee, this_val, arg_start, count, fuel, allow_tail.then_some(pc)) {
                            fuel = rest;
                            sp = ret_dst + 1;
                            self.stack[ret_dst] = v;
                            self.new_target = JsValue::UNDEFINED;
                            maybe_gc!();
                            program = active_program!(self);
                            continue;
                        }
                    }
                    if watch_pc || self.debug_enabled { materialize!(); }
                    self.pc = pc;
                    self.sp = sp - 1;
                    self.scope = scope;
                    if allow_tail && self.try_replace_function(callee, this_val, arg_start, count) {
                        local = None;
                        sync_from_self!();
                        continue;
                    }
                    if self.try_enter_plain_function(callee, this_val, arg_start, count, ret_dst)
                        || !watch_pc && allow_tail && self.forward_plain(callee, this_val, arg_start, count, ret_dst).is_some()
                    {
                        callers.save(self, &mut local);
                        sync_from_self!();
                        continue;
                    }
                }
                op::ARRAY_LITERAL | op::OBJECT_LITERAL => {
                    maybe_gc!();
                    program = active_program!(self);
                    let obj = if op == op::ARRAY_LITERAL {
                        HeapObj::Array(JsArray::new(Some(self.realm.array_proto)))
                    } else {
                        HeapObj::Object(JsObject::new(Some(self.realm.object_proto)))
                    };
                    push!(JsValue::from_obj(self.heap.alloc(obj)));
                    continue;
                }
                // Binary operators on numbers
                op::B_PLUS..=op::B_LESS_THAN_EQUALS | op::B_ASTERISK..=op::B_PERCENT => {
                    let b = self.stack[sp - 1];
                    let a = self.stack[sp - 2];
                    if let Some(v) = fast_number_binop(op, a, b).or_else(|| {
                        if op == op::B_PLUS { Self::fast_concat(&mut self.strings, a, b) } else { None }
                    }) {
                        sp -= 1;
                        self.stack[sp - 1] = v;
                        continue;
                    }
                }
                op::TYPEOF => {
                    self.stack[sp - 1] = JsValue::from_str(self.typeof_val(self.stack[sp - 1]));
                    continue;
                }
                op::TYPEOF_STATIC_REFERENCE | op::TYPEOF_STATIC_REFERENCE_UNCHECKED => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let env = read_env!(self.stack[sp - 2].to_i32_fast() as u32);
                    if op == op::TYPEOF_STATIC_REFERENCE_UNCHECKED || env.get_flag(idx) & SLOT_TDZ == 0 {
                        self.stack[sp - 2] = JsValue::from_str(self.typeof_val(env.get_slot(idx)));
                        sp -= 1;
                        continue;
                    }
                }
                op::B_EQUALS_EQUALS | op::B_EXCLAMATION_EQUALS => {
                    let (a, b) = (self.stack[sp - 2], self.stack[sp - 1]);
                    if a.is_obj() == b.is_obj() || a.is_nullish() || b.is_nullish() {
                        sp -= 1;
                        self.stack[sp - 1] = JsValue::from_bool(self.abstract_eq(a, b) == (op == op::B_EQUALS_EQUALS));
                        if counters.slice_is_over() {
                            sync_to_self!();
                            return self.end_slice();
                        }
                        continue;
                    }
                }
                op::B_EQUALS_EQUALS_EQUALS | op::B_EXCLAMATION_EQUALS_EQUALS => {
                    sp -= 1;
                    let same = self.strict_eq_val(self.stack[sp - 1], self.stack[sp]);
                    self.stack[sp - 1] = JsValue::from_bool(same == (op == op::B_EQUALS_EQUALS_EQUALS));
                    continue;
                }
                op::B_PLUS_EQUAL | op::B_MINUS_EQUAL | op::B_SLASH_EQUAL | op::B_ASTERISK_EQUAL
                | op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL => {
                    if let Some(result) = self.update_data(op, sp, op_pc) {
                        sp -= 3;
                        self.stack[sp - 1] = result;
                        program = active_program!(self);
                        continue;
                    }
                }
                // Static compound assignments
                op::B_PLUS_EQUAL_STATIC | op::B_PLUS_EQUAL_STATIC_UNCHECKED | op::B_MINUS_EQUAL_STATIC
                | op::B_MINUS_EQUAL_STATIC_UNCHECKED | op::B_SLASH_EQUAL_STATIC
                | op::B_SLASH_EQUAL_STATIC_UNCHECKED | op::B_ASTERISK_EQUAL_STATIC
                | op::B_ASTERISK_EQUAL_STATIC_UNCHECKED | op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL_STATIC
                | op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL_STATIC_UNCHECKED => {
                    let b = self.stack[sp - 1];
                    let a = self.stack[sp - 2];
                    let idx = self.stack[sp - 3].to_i32_fast() as usize;
                    let depth = self.stack[sp - 4].to_i32_fast() as u32;
                    let bin_op = compound_operator(op).unwrap();
                    let (env, _) = binding_env!(depth);
                    if (env.get_flag(idx) & (SLOT_FROZEN | SLOT_FN_NAME)) == 0 {
                        if let Some(res) = fast_number_binop(bin_op, a, b).or_else(|| {
                            if bin_op == op::B_PLUS { Self::fast_concat(&mut self.strings, a, b) } else { None }
                        }) {
                            env.set_slot(idx, res);
                            sp -= 3;
                            self.stack[sp - 1] = res;
                            continue;
                        }
                    }
                }
                op::POST_FIX_MINUS_MINUS | op::POST_FIX_PLUS_PLUS | op::PREFIX_PLUS_PLUS | op::PREFIX_MINUS_MINUS => {
                    if let Some(result) = self.fast_update(self.stack[sp - 2], self.stack[sp - 1], op, op_pc) {
                        program = active_program!(self);
                        sp -= 1;
                        self.stack[sp - 1] = result;
                        continue;
                    }
                }
                // Static ++ / -- (postfix & prefix)
                op::POST_FIX_MINUS_MINUS_STATIC | op::POST_FIX_MINUS_MINUS_STATIC_UNCHECKED
                | op::POST_FIX_PLUS_PLUS_STATIC | op::POST_FIX_PLUS_PLUS_STATIC_UNCHECKED
                | op::PREFIX_PLUS_PLUS_STATIC | op::PREFIX_PLUS_PLUS_STATIC_UNCHECKED
                | op::PREFIX_MINUS_MINUS_STATIC | op::PREFIX_MINUS_MINUS_STATIC_UNCHECKED => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    let (env, _) = binding_env!(depth);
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
                op::PREFIX_UNARY_PLUS if self.stack[sp - 1].is_number() => continue,
                op::PREFIX_UNARY_MINUS if self.stack[sp - 1].is_number() => {
                    self.stack[sp - 1] = JsValue::from_number(-self.stack[sp - 1].to_f64());
                    continue;
                }
                op::PREFIX_TILDE if self.stack[sp - 1].is_number() => {
                    self.stack[sp - 1] = JsValue::from_i32(!self.stack[sp - 1].to_i32_fast());
                    continue;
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

            sync_to_self!(op_pc);
            self.ensure_stack(sp + 8);
            let result = self.step_slow();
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
            if counters.slice_is_over() {
                return self.end_slice();
            }
            sync_from_self!();
        }
    }
}
