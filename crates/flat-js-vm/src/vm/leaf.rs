//! Short calls and initializers with no intermediate observable work.
//! The input arguments are already contiguous on the caller's stack. Keep them there
//! only when no instruction can expose (or suspend) the activation.

use super::*;
use crate::heap::FieldLayout;

fn function_code(vm: &Vm) -> (&[i32], &[program::Hint], impl Fn(i32) -> JsValue + Copy + '_) {
    let (code, hints, pool, index) = if vm.prog_id == 0 {
        (&vm.code, &vm.hints, &vm.pool, &vm.pool_index)
    } else {
        let p = &vm.extra_programs[vm.prog_id - 1];
        (&p.code, &p.hints, &p.pool, &p.pool_index)
    };
    let literal = move |word: i32| pool[index.slot((word & i32::MAX) as usize - hints.len())];
    (&code[..hints.len()], hints, literal)
}

enum Initializer {
    Parameter(u8),
    Literal(JsValue),
}

pub(super) struct Fields {
    pub(super) cost: u32,
    pub(super) layout: FieldLayout,
    sources: Box<[Initializer]>,
}

impl Fields {
    /// Only accept a sequence of simple this.name assignments followed by
    /// an implicit or explicit return of undefined. Record no receiver or
    /// argument values across calls.
    pub(super) fn recognize(vm: &mut Vm, entry: usize, body: usize, slots: &[u8]) -> Option<Box<Self>> {
        let (code, hints, literal) = function_code(vm);
        let mut names = Vec::new();
        let mut sources = Vec::new();
        let mut pc = body;
        let mut cost = ((body - entry) / 2) as u32 + 1;
        while let [op::GET_RECORD, op::LITERAL, this, op::GET, op::LITERAL, key, ..] = code[pc..] {
            if names.len() == FieldLayout::MAX || this >= 0 || key >= 0 || literal(this).as_str() != Some(vm.wk.special_this) { return None; }
            let name = literal(key).as_str()?;
            pc += 6;
            cost += 4;
            let source = match code[pc..] {
                [op::LITERAL, 0, op::LITERAL, slot, op::GET_STATIC | op::GET_STATIC_UNCHECKED, ..] => {
                    let argument = slots.iter().rposition(|&i| i as i32 == slot)?;
                    pc += 5;
                    cost += 3;
                    Initializer::Parameter(argument as u8)
                }
                [op::LITERAL, word, ..] => {
                    let v = if word < 0 { literal(word) }
                        else if hints[pc] == program::Hint::NegativeZero { JsValue::from_f64(-0.0) }
                        else { JsValue::from_i32(word) };
                    if !v.is_number() && !v.is_bool() && !v.is_str() { return None; }
                    pc += 2;
                    cost += 1;
                    Initializer::Literal(v)
                }
                [op::NULL_LITERAL | op::UNDEFINED_LITERAL, ..] => {
                    let value = if code[pc] == op::NULL_LITERAL { JsValue::NULL } else { JsValue::UNDEFINED };
                    pc += 1;
                    cost += 1;
                    Initializer::Literal(value)
                }
                _ => return None,
            };
            if !matches!(code[pc..], [op::SET, op::POP, ..]) { return None; }
            pc += 2;
            cost += 2;
            names.push(name);
            sources.push(source);
        }
        if names.is_empty() || !matches!(code[pc..], [op::UNDEFINED_LITERAL, op::RETURN, ..]) { return None; }
        let layout = vm.strings.shapes.layout(&names)?;
        Some(Box::new(Self { cost: cost + 2, layout, sources: sources.into_boxed_slice() }))
    }

    pub(super) fn create(&self, proto: GcRef, args: &[JsValue]) -> JsObject {
        let mut obj = JsObject::new(Some(proto));
        let values = self.sources.iter().map(|field| match field {
            Initializer::Parameter(i) => args.get(*i as usize).copied().unwrap_or(JsValue::UNDEFINED),
            Initializer::Literal(v) => *v,
        }).collect();
        obj.props = self.layout.bind(values);
        obj
    }
}

#[derive(Clone, Copy)]
enum Member {
    Value,
    Field(StrRef),
    Length,
    Element(u8),
}

#[derive(Clone, Copy)]
enum Operand {
    Parameter(u8),
    Property(Option<u8>, StrRef, Member),
    Outer(u32, u32),
    Number(JsValue),
}

#[derive(Clone, Copy)]
enum Expression {
    Value,
    Binary(Operand, i32),
    EarlyReturn { parameter: u8, comparison: i32, limit: i32 },
}

#[derive(Clone, Copy)]
pub(super) struct Leaf {
    left: Operand,
    expression: Expression,
    assignment: bool,
    discard: bool,
    fuel: u32,
}

impl Leaf {
    pub(super) fn read_only(self) -> bool { !self.assignment }

    /// The layout was recorded by EnterFunction, after checking for eval, arguments,
    /// rest and parameter expressions. Every accepted instruction is accounted for.
    pub(super) fn recognize(vm: &Vm, entry: usize, body: usize, slots: &[u8], binds_this: bool) -> Option<Self> {
        let (code, hints, literal) = function_code(vm);
        // A field of the receiver or an argument may lead to one more
        // data read, as in this.items.length or object.items[index].
        let member = |arg: Option<u8>, name: StrRef, pc: usize| {
            let (member, end, cost) = match code[pc..] {
                [op::LITERAL, key, op::GET, ..] if key < 0 => {
                    let key = literal(key).as_str()?;
                    let field = if key == vm.wk.length { Member::Length } else { Member::Field(key) };
                    (field, pc + 3, 7)
                }
                [op::LITERAL, 0, op::LITERAL, index, op::GET_STATIC | op::GET_STATIC_UNCHECKED, op::GET, ..] => {
                    let i = slots.iter().rposition(|&s| s as i32 == index)?;
                    (Member::Element(i as u8), pc + 6, 9)
                }
                _ => (Member::Value, pc, 5),
            };
            Some((Operand::Property(arg, name, member), end, cost))
        };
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
                if let (Operand::Parameter(i), [op::LITERAL, key, op::GET, ..]) = (input, &code[pc + 5..]) {
                    if *key < 0 {
                        return member(Some(i), literal(*key).as_str()?, pc + 8);
                    }
                }
                Some((input, pc + 5, 3))
            }
            [op::GET_RECORD, op::LITERAL, name, op::GET, op::LITERAL, key, op::GET, ..]
                if binds_this && name < 0 && key < 0 && literal(name).as_str() == Some(vm.wk.special_this) =>
            {
                member(None, literal(key).as_str()?, pc + 7)
            }
            [op::LITERAL, w, ..] => {
                let value = if w < 0 { literal(w) }
                    else if hints[pc] == program::Hint::NegativeZero { JsValue::from_f64(-0.0) }
                    else { JsValue::from_i32(w) };
                value.is_number().then_some((Operand::Number(value), pc + 2, 1))
            }
            _ => None,
        };
        let prologue = ((body - entry) / 2) as u32 + 1;
        if hints.get(body) == Some(&program::Hint::CompareBranch) && code[body + 3] == 0 && code[body + 10] == op::JUMP_IF_NOT {
            // A guard can lead directly to a return, or jump to the shared
            // return at the end of a conditional expression. Only the first
            // arm is known. A false comparison leaves the whole call intact.
            let parameter = slots.iter().rposition(|&slot| slot as i32 == code[body + 5])? as u8;
            let (left, pc, read) = operand(body + 11)?;
            let jump = match code[pc..] {
                [op::RETURN, ..] => 0,
                [op::LITERAL, end, op::JUMP, ..] if end > pc as i32 && code.get(end as usize) == Some(&op::RETURN) => 2,
                _ => return None,
            };
            let expression = Expression::EarlyReturn { parameter, comparison: code[body + 9], limit: code[body + 8] };
            return Some(Self { left, expression, assignment: false, discard: false, fuel: prologue + 7 + read + jump + 1 });
        }
        let assignment = matches!(code.get(body + 4), Some(&op::GET_STATIC_KEEP_CTX | &op::GET_STATIC_UNCHECKED_KEEP_CTX))
            && matches!(code[body..], [op::LITERAL, d, op::LITERAL, i, ..] if d > 0 && i >= 0);
        let (left, pc, count) = if assignment {
            (Operand::Outer(code[body + 1] as u32 - 1, code[body + 3] as u32), body + 5, 3)
        } else {
            operand(body)?
        };
        let mut fuel = prologue + count;
        let mut discard = false;
        let expression = if !assignment && code.get(pc) == Some(&op::RETURN) {
            Expression::Value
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
            Expression::Binary(rhs, op)
        };
        Some(Self { left, expression, assignment, discard, fuel: fuel + 1 })
    }

    #[inline(always)]
    pub(super) fn result(self, heap: &mut Heap, root: GcRef, capture: GcRef, receiver: JsValue, args: &[JsValue], fuel: u32) -> Option<(JsValue, u32)> {
        let remaining = fuel.checked_sub(self.fuel)?;
        let property = |v: JsValue, name| {
            let HeapObj::Object(o) = heap.get(v.as_obj()?) else { return None };
            if o.mapped_args.is_some() || o.module_ns.is_some() || o.primitive.is_some() { return None; }
            match o.props.kind(name)? {
                PropKind::Data { value, .. } => Some(value),
                _ => None,
            }
        };
        let read = |operand| match operand {
            Operand::Parameter(i) => Some(args.get(i as usize).copied().unwrap_or(JsValue::UNDEFINED)),
            Operand::Property(arg, name, member) => {
                let base = match arg { Some(i) => *args.get(i as usize)?, None => receiver };
                let value = property(base, name)?;
                match member {
                    Member::Value => Some(value),
                    Member::Field(key) => property(value, key),
                    Member::Length | Member::Element(_) => {
                        let HeapObj::Array(a) = heap.get(value.as_obj()?) else { return None };
                        let Member::Element(i) = member else { return Some(JsValue::from_number(a.len() as f64)) };
                        let key = args.get(i as usize)?;
                        if !key.is_int32() { return None; }
                        a.get_present(usize::try_from(key.as_i32_unchecked()).ok()?)
                    }
                }
            }
            Operand::Number(value) => Some(value),
            Operand::Outer(depth, slot) => {
                let env = heap.get_env(heap.env_outer(capture, depth));
                let value = env.get_slot(slot as usize);
                (env.get_flag(slot as usize) & SLOT_TDZ == 0 && !value.is_empty()).then_some(value)
            }
        };
        let value = match self.expression {
            Expression::Value => read(self.left)?,
            Expression::Binary(rhs, op) => fast_number_binop(op, read(self.left)?, read(rhs)?)?,
            Expression::EarlyReturn { parameter, comparison, limit } => {
                let arg = *args.get(parameter as usize)?;
                if !fast_number_binop(comparison, arg, JsValue::from_i32(limit))?.as_bool_unchecked() { return None; }
                read(self.left)?
            }
        };
        if self.assignment {
            let Operand::Outer(depth, slot) = self.left else { return None };
            let r = heap.env_outer(capture, depth);
            let env = heap.get_env(r);
            if r == root || env.indirect.is_some() || env.with_obj.is_some()
                || env.get_flag(slot as usize) & (SLOT_TDZ | SLOT_FROZEN | SLOT_FN_NAME) != 0
            {
                return None;
            }
            heap.get_env_mut(r).set_slot(slot as usize, value);
        }
        Some((if self.discard { JsValue::UNDEFINED } else { value }, remaining))
    }
}
