//! A plain activation whose entire body reads operands, computes or assigns one result and returns.
//! The input arguments are already contiguous on the caller's stack. Keep them there
//! only when no instruction can expose (or suspend) the activation.

use super::*;

#[derive(Clone, Copy)]
enum Operand {
    Parameter(u8),
    Outer(u32, u32),
    Number(JsValue),
    ThisProperty(StrRef),
}

#[derive(Clone, Copy)]
pub(super) struct Leaf {
    left: Operand,
    right: Option<(Operand, i32)>,
    assignment: bool,
    discard: bool,
    fuel: u32,
}

impl Leaf {
    /// The layout was recorded by EnterFunction, after checking for eval, arguments,
    /// rest and parameter expressions. Every accepted instruction is accounted for.
    pub(super) fn recognize(vm: &Vm, entry: usize, body: usize, slots: &[u8], binds_this: bool) -> Option<Self> {
        let (code, hints, pool, index) = if vm.prog_id == 0 {
            (&vm.code, &vm.hints, &vm.pool, &vm.pool_index)
        } else {
            let p = &vm.extra_programs[vm.prog_id - 1];
            (&p.code, &p.hints, &p.pool, &p.pool_index)
        };
        let code = &code[..hints.len()];
        let literal = |word: i32| pool[index.slot((word & i32::MAX) as usize - hints.len())];
        let operand = |pc| match code[pc..] {
            [op::LITERAL, depth, op::LITERAL, slot, op::GET_STATIC | op::GET_STATIC_UNCHECKED, ..]
                if depth >= 0 && slot >= 0 =>
            {
                let input = if depth == 0 {
                    // A repeated formal name has the value of its last parameter.
                    let i = slots.iter().rposition(|&s| s as i32 == slot)?;
                    Operand::Parameter(i as u8)
                } else {
                    Operand::Outer(depth as u32 - 1, slot as u32)
                };
                Some((input, pc + 5, 3))
            }
            [op::GET_RECORD, op::LITERAL, name, op::GET, op::LITERAL, key, op::GET, ..]
                if binds_this && name < 0 && key < 0 && literal(name).as_str() == Some(vm.wk.special_this) =>
            {
                Some((Operand::ThisProperty(literal(key).as_str()?), pc + 7, 5))
            }
            [op::LITERAL, w, ..] => {
                let value = if w < 0 { literal(w) }
                    else if hints[pc] == program::Hint::NegativeZero { JsValue::from_f64(-0.0) }
                    else { JsValue::from_i32(w) };
                value.is_number().then_some((Operand::Number(value), pc + 2, 1))
            }
            _ => None,
        };
        let assignment = matches!(code.get(body + 4), Some(&op::GET_STATIC_KEEP_CTX | &op::GET_STATIC_UNCHECKED_KEEP_CTX))
            && matches!(code[body..], [op::LITERAL, d, op::LITERAL, i, ..] if d > 0 && i >= 0);
        let (left, pc, count) = if assignment {
            (Operand::Outer(code[body + 1] as u32 - 1, code[body + 3] as u32), body + 5, 3)
        } else {
            operand(body)?
        };
        let mut fuel = ((body - entry) / 2) as u32 + 1 + count;
        let mut discard = false;
        let right = if !assignment && code.get(pc) == Some(&op::RETURN) {
            None
        } else {
            let (rhs, pc, count) = operand(pc)?;
            let op = match code[pc..] {
                [op, op::POP, op::UNDEFINED_LITERAL, op::RETURN, ..] if assignment => {
                    discard = true;
                    fuel += 2;
                    compound_operator(op)?
                }
                [op, op::RETURN, ..] if assignment => compound_operator(op)?,
                [op @ (op::B_PLUS..=op::B_LESS_THAN_EQUALS | op::B_ASTERISK..=op::B_PERCENT), op::RETURN, ..] => op,
                _ => return None,
            };
            fuel += count + 1;
            Some((rhs, op))
        };
        Some(Self { left, right, assignment, discard, fuel: fuel + 1 })
    }

    #[inline]
    pub(super) fn result(self, vm: &mut Vm, capture: GcRef, receiver: JsValue, start: usize, count: usize, fuel: u32) -> Option<(JsValue, u32)> {
        let remaining = fuel.checked_sub(self.fuel)?;
        let args = &vm.stack[start..start + count];
        let read = |operand| match operand {
            Operand::Parameter(i) => Some(args.get(i as usize).copied().unwrap_or(JsValue::UNDEFINED)),
            Operand::Number(value) => Some(value),
            Operand::Outer(depth, slot) => {
                let env = vm.heap.get_env(vm.heap.env_outer(capture, depth));
                let value = env.get_slot(slot as usize);
                (env.get_flag(slot as usize) & SLOT_TDZ == 0 && !value.is_empty()).then_some(value)
            }
            Operand::ThisProperty(name) => {
                let HeapObj::Object(o) = vm.heap.get(receiver.as_obj()?) else { return None };
                if o.mapped_args.is_some() || o.module_ns.is_some() || o.primitive.is_some() { return None; }
                match o.props.get(PropKey::Str(name))?.kind {
                    PropKind::Data { value, .. } => Some(value),
                    _ => None,
                }
            }
        };
        let left = read(self.left)?;
        let value = match self.right {
            Some((rhs, op)) => fast_number_binop(op, left, read(rhs)?)?,
            None => left,
        };
        if self.assignment {
            let Operand::Outer(depth, slot) = self.left else { return None };
            let r = vm.heap.env_outer(capture, depth);
            let env = vm.heap.get_env(r);
            if r == vm.root_env || env.indirect.is_some() || env.with_obj.is_some()
                || env.get_flag(slot as usize) & (SLOT_TDZ | SLOT_FROZEN | SLOT_FN_NAME) != 0
            {
                return None;
            }
            vm.heap.get_env_mut(r).set_slot(slot as usize, value);
        }
        Some((if self.discard { JsValue::UNDEFINED } else { value }, remaining))
    }
}
