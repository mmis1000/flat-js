//! Account for a complete iteration of a numeric compound assignment.
//! All component hints stay usable at their original PCs. Even on success
//! the next condition and any eventual exit run in the main interpreter.

use super::*;

pub(in crate::vm) fn mark(code: &[i32], hints: &mut [Hint], pc: usize, jump: usize) {
    let constant = match hints[pc] {
        Hint::CompareBranch => true,
        Hint::CompareLocals => false,
        Hint::ArrayNext => {
            if array_body(code, hints, pc, jump) { hints[pc] = Hint::FoldArray; }
            return;
        }
        _ => return,
    };
    let body = pc + if constant { 11 } else { 14 };
    if jump < body + 20 || code[pc + 1] as usize != jump + 1 || code[body - 1] != op::JUMP_IF_NOT
        || hints[body] != Hint::LocalUpdate || code[body + 11] != op::POP
        || hints[jump - 8] != Hint::StepBack
    {
        return;
    }
    // The comparison and increment must refer to the same local. A
    // per-iteration let also has a verified scope replacement before ++.
    let step = jump - 8;
    if code[pc + 3] != 0 || code[step + 1] != 0 || code[pc + 5] != code[step + 3]
        || !(step == body + 12 || step == body + 31 && hints[body + 12] == Hint::NextIteration && code[pc + 5] == 0)
    {
        return;
    }
    hints[pc] = if constant { Hint::FoldConstant } else { Hint::FoldLocals };
}

fn array_body(code: &[i32], hints: &[Hint], pc: usize, jump: usize) -> bool {
    // One dense next, a lexical binding inside the iterator's try, the
    // assignment, normal completion, and a fresh binding for the next trip.
    if jump < pc + 48 + 15 + 29 || code[pc + 1] as usize != jump + 1 { return false; }
    let [op::LITERAL, end, op::LITERAL, _, op::LITERAL, finally, op::UNDEFINED_LITERAL,
        op::INIT_TRY_CATCH, op::GET_RECORD, op::LITERAL, entry, op::GET,
        op::LITERAL, 0, op::LITERAL, 0, op::SET_INITIALIZED_STATIC, op::POP, ..] = code[pc + 25..jump]
    else { return false };
    let frozen = hints[pc + 37] == Hint::InitializeConst;
    let body = pc + if frozen { 48 } else { 43 };
    let next = jump - 29;
    entry == code[pc + 4] && hints[body] == Hint::LocalUpdate
        && code[body + 1] > 0 && code[body + 6] == 0 && code[body + 8] == 0
        && code[body + 11] == op::POP && code[body + 12] == op::EXIT_TRY_CATCH_FINALLY
        && finally as usize == body + 13 && hints[body + 13] == Hint::NormalClose
        && code[body + 14] as usize + 1 == next && end as usize == next
        && hints[next] == Hint::IteratorBinding && code[next + 11] == entry && code[next + 7] == code[pc + 7]
        && code[next + 17] == if frozen { var_type::CONST } else { var_type::LET }
}

pub(super) struct Scope<'a> {
    pub heap: &'a mut Heap,
    pub root: GcRef,
    pub scope: GcRef,
    pub local: Option<&'a mut JsEnv>,
    pub reusable: bool,
}

impl Scope<'_> {
    fn env(&self, depth: u32) -> &JsEnv {
        if let (Some(local), 0) = (&self.local, depth) { return local; }
        self.heap.get_env(self.heap.env_outer(self.scope, depth - self.local.is_some() as u32))
    }

    fn number(&self, depth: u32, slot: usize, write: bool) -> Option<JsValue> {
        if write && !(depth == 0 && self.local.is_some())
            && self.heap.env_outer(self.scope, depth - self.local.is_some() as u32) == self.root
        {
            return None;
        }
        let env = self.env(depth);
        let flags = env.get_flag(slot);
        let v = env.get_slot(slot);
        (v.is_number() && flags & SLOT_TDZ == 0 && (!write || flags & (SLOT_FROZEN | SLOT_FN_NAME) == 0)).then_some(v)
    }

    fn write(&mut self, depth: u32, slot: usize, v: JsValue) {
        if let (Some(local), 0) = (&mut self.local, depth) {
            local.set_slot(slot, v);
        } else {
            let r = self.heap.env_outer(self.scope, depth - self.local.is_some() as u32);
            self.heap.get_env_mut(r).set_slot(slot, v);
        }
    }
}

#[inline(always)]
fn update(op: i32, left: f64, right: f64) -> f64 {
    match op {
        op::B_PLUS => left + right,
        op::B_MINUS => left - right,
        op::B_ASTERISK => left * right,
        op::B_SLASH => left / right,
        _ => unreachable!(),
    }
}

impl ActiveProgram<'_> {
    #[inline(never)]
    pub(super) fn fold(&self, s: &mut Scope, pc: usize, hint: Hint, fuel: u32) -> Option<u32> {
        if hint == Hint::FoldArray { return self.fold_array(s, pc, fuel); }
        let code = self.code;
        let constant = hint == Hint::FoldConstant;
        let body = pc + if constant { 11 } else { 14 };
        let renew = self.hints[body + 12] == Hint::NextIteration;
        let step = body + if renew { 31 } else { 12 };
        // CompareBranch / CompareLocals, update and POP, optional
        // NextIteration, then StepBack.
        let cost = (if constant { 7 } else { 9 }) + 8 + (if renew { 12 } else { 0 }) + 6;
        if fuel < cost { return None; }
        let index = code[pc + 5] as usize;
        let value = s.number(0, index, true)?;
        if !value.is_int32() { return None; }
        if renew {
            let env = s.env(0);
            if s.local.is_none() && !s.reusable || env.env_kind != crate::heap::ENV_BLOCK
                || env.with_obj.is_some() || env.indirect.is_some() || env.get_flag(0) != SLOT_LEXICAL
                || env.names() != [self.cached(body + 19).as_str()?]
            {
                return None;
            }
        }
        let slot = |at: usize| (code[at + 1] as u32, code[at + 3] as usize);
        let (depth, dst) = slot(body);
        if (depth, dst) == (0, index) { return None; }
        let mut total = s.number(depth, dst, true)?.to_f64();
        let limit = if constant {
            code[pc + 8] as f64
        } else {
            let (d, i) = slot(pc + 7);
            if (d, i) == (depth, dst) || (d, i) == (0, index) { return None; }
            s.number(d, i, false)?.to_f64()
        };
        let rhs = slot(body + 5);
        let fixed = s.number(rhs.0, rhs.1, false)?.to_f64();
        let op = compound_operator(code[body + 10])?;
        let delta = if op::is_increment(code[step + 4]) { 1 } else { -1 };
        let mut i = value.as_i32_unchecked();
        let mut left = fuel;
        while left >= cost {
            let take = match code[body - 2] {
                op::B_LESS_THAN => (i as f64) < limit,
                op::B_LESS_THAN_EQUALS => (i as f64) <= limit,
                op::B_GREATER_THAN => (i as f64) > limit,
                op::B_GREATER_THAN_EQUALS => (i as f64) >= limit,
                _ => unreachable!(),
            };
            if !take { break; }
            let Some(next) = i.checked_add(delta) else { break };
            let x = if rhs == (0, index) { i as f64 } else if rhs == (depth, dst) { total } else { fixed };
            total = update(op, total, x);
            i = next;
            left -= cost;
            if cfg!(feature = "gc-stress") { break; }
        }
        if left == fuel { return None; }
        s.write(depth, dst, JsValue::from_number(total));
        s.write(0, index, JsValue::from_i32(i));
        Some(left)
    }

    fn fold_array(&self, s: &mut Scope, pc: usize, fuel: u32) -> Option<u32> {
        let frozen = self.hints[pc + 37] == Hint::InitializeConst;
        // ArrayNext, enter try, read entry, initialize, update, leave
        // normally, IteratorBinding and jump.
        let cost = 19 + 5 + 3 + (if frozen { 7 } else { 4 }) + 8 + 5 + 16 + 2;
        if fuel < cost || s.local.is_none() && !s.reusable { return None; }
        let code = self.code;
        let next = code[pc + 26] as usize;
        let env = s.env(0);
        if env.env_kind != crate::heap::ENV_BLOCK || env.with_obj.is_some() || env.indirect.is_some()
            || env.names() != [self.cached(next + 15).as_str()?, self.cached(pc + 4).as_str()?, self.cached(pc + 7).as_str()?]
            || env.flags() != [SLOT_LEXICAL | SLOT_TDZ, SLOT_VAR, SLOT_VAR]
            || !env.get_slot(0).is_undefined() || !env.get_slot(1).is_undefined()
        {
            return None;
        }
        let iter = env.get_slot(2).as_obj()?;
        let HeapObj::Iterator(it) = s.heap.get(iter) else { return None };
        let JsIterKind::Array(r) = it.kind else { return None };
        let HeapObj::Array(a) = s.heap.get(r) else { return None };
        if it.done { return None; }
        let body = pc + if frozen { 48 } else { 43 };
        let depth = code[body + 1] as u32;
        let dst = code[body + 3] as usize;
        let op = compound_operator(code[body + 10])?;
        let mut total = s.number(depth, dst, true)?.to_f64();
        let mut i = it.index;
        let mut left = fuel;
        while left >= cost {
            // As in next_array_element, a present dense element is an own
            // data property. A hole or the sparse tail needs normal lookup.
            let Some(v) = a.elements.get(i).filter(|v| v.is_number()) else { break };
            total = update(op, total, v.to_f64());
            i += 1;
            left -= cost;
            if cfg!(feature = "gc-stress") { break; }
        }
        if left == fuel { return None; }
        let HeapObj::Iterator(it) = s.heap.get_mut(iter) else { unreachable!() };
        it.index = i;
        s.write(depth, dst, JsValue::from_number(total));
        Some(left)
    }
}
