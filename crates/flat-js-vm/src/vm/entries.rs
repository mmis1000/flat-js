//! Repeated function and block prologues. Remember the layout produced by the regular
//! instructions, including the slot chosen for each parameter when names are repeated.

use super::*;
use super::program::Hint;

// Bounded even for a program which executes many different functions only once.
const CAPACITY: usize = 2048;
const MAX_BINDINGS: usize = 128;

// Use bits from the whole instruction address. Functions in different
// programs frequently start at the same offset.
#[inline(always)]
fn entry_index(program: usize, start: usize) -> usize {
    (start ^ (start >> 9) ^ program.wrapping_mul(197)) % CAPACITY
}

#[derive(Default)]
pub(super) struct Entries(Vec<Option<Box<Entry>>>);

impl Entries {
    #[inline(always)]
    fn get(&self, program: usize, start: usize) -> Option<&Entry> {
        let entry = self.0.get(entry_index(program, start))?.as_deref()?;
        (entry.program == program && entry.start == start).then_some(entry)
    }

    pub(super) fn clear(&mut self) {
        // A full collection can recycle names. Release the table and
        // allocate it again once another entry warms up.
        self.0 = Vec::new();
    }

    fn insert(&mut self, entry: Entry) {
        if self.0.is_empty() {
            self.0.resize_with(CAPACITY, || None);
        }
        let i = entry_index(entry.program, entry.start);
        self.0[i] = Some(Box::new(entry));
    }
}

struct Entry {
    program: usize,
    start: usize,
    end: usize,
    layout: JsEnv,
    function: Option<Parameters>,
}

struct Parameters {
    strict: bool,
    slots: Box<[u8]>,
    this: Option<u8>,
    home: Option<u8>,
    self_slot: Option<u8>,
    arguments: Option<Arguments>,
    new_target: Option<u8>,
    leaf: Option<leaf::Leaf>,
    fields: Option<Box<leaf::Fields>>,
}

struct Arguments {
    slot: u8,
    in_class_init: u8,
}

pub(super) struct Activation {
    pub(super) end: usize,
    pub(super) env: JsEnv,
    pub(super) strict: bool,
    pub(super) arguments: Option<u8>,
}

impl Vm {
    /// A stack-local iteration binding has no observers. When it has escaped, give
    /// the next iteration a separate binding so closures still see the previous one.
    #[inline]
    pub(super) fn next_iteration(&self, scope: &mut GcRef, local: &mut Option<JsEnv>, name: JsValue, unescaped: Option<GcRef>) -> bool {
        let Some(name) = name.as_str() else { return false };
        let env = local.as_ref().unwrap_or_else(|| self.heap.get_env(*scope));
        let Some(parent) = env.parent else { return false };
        if env.env_kind != crate::heap::ENV_BLOCK || env.with_obj.is_some() || env.indirect.is_some()
            || env.names() != [name] || env.get_flag(0) != SLOT_LEXICAL || env.get_slot(0).is_empty()
        {
            return false;
        }
        if local.is_none() && unescaped != Some(*scope) {
            *local = Some(env.clone());
            *scope = parent;
        }
        true
    }

    /// Carry the iterator into the next block, resetting the temporary and
    /// the lexical binding exactly as ENTER_SCOPE would.
    pub(super) fn next_iterator_binding(env: &mut JsEnv, name: JsValue, entry: JsValue, iter: JsValue) -> bool {
        let (Some(name), Some(entry), Some(iter)) = (name.as_str(), entry.as_str(), iter.as_str()) else { return false };
        if env.env_kind != crate::heap::ENV_BLOCK || env.with_obj.is_some() || env.indirect.is_some()
            || env.names() != [name, entry, iter] || env.get_flag(1) != SLOT_VAR || env.get_flag(2) != SLOT_VAR
        {
            return false;
        }
        env.set_flag(0, SLOT_LEXICAL | SLOT_TDZ);
        env.set_slot(0, JsValue::UNDEFINED);
        env.set_slot(1, JsValue::UNDEFINED);
        true
    }

    /// Called after building a plain activation. Names and flags belong to the layout.
    /// Values (including the parent, receiver and home object) belong to each invocation.
    pub(super) fn remember_function(
        &mut self, pc: usize, env: GcRef, params: usize, sp: usize,
        self_slot: Option<usize>, plain_arguments: bool,
    ) {
        let count = (self.sp - sp) * 2;
        let Some(start) = pc.checked_sub(count) else { return };
        if params > MAX_BINDINGS || self.heap.get_env(env).len() > MAX_BINDINGS || !self.warm_entry(start, pc) {
            return;
        }
        let env = self.heap.get_env(env);
        let slot = |name| env.resolve_index(name).map(|n| n as u8);
        let Some(slots) = (0..params).map(|i| slot(self.stack[sp + params - i - 1].as_str_unchecked())).collect::<Option<Box<[_]>>>() else {
            return;
        };
        let this = slot(self.wk.special_this);
        let arguments = if plain_arguments {
            let Some(idx) = slot(self.wk.arguments) else { return };
            let Some(in_class_init) = slot(self.wk.special_in_class_init) else { return };
            Some(Arguments { slot: idx, in_class_init })
        } else {
            None
        };
        let mut function = Parameters {
            arguments,
            leaf: if plain_arguments { None } else { leaf::Leaf::recognize(self, start, pc + 1, &slots, this.is_some()) },
            fields: None,
            slots,
            strict: self.strict,
            this,
            new_target: slot(self.wk.special_new_target),
            home: slot(self.wk.special_super_home),
            self_slot: self_slot.map(|i| i as u8),
        };
        let mut layout = JsEnv::new_with_flags(None, env.names(), env.flags());
        layout.env_kind = env.env_kind;
        if !plain_arguments && function.this.is_some() && function.new_target.is_some() {
            function.fields = leaf::Fields::recognize(self, start, pc + 1, &function.slots);
        }
        self.save_entry(start, pc, layout, Some(function));
    }

    pub(super) fn remember_scope(&mut self, pc: usize, env: &JsEnv) {
        let Some(start) = pc.checked_sub(2 + 4 * env.len()) else { return };
        if env.len() <= MAX_BINDINGS && self.warm_entry(start, pc) {
            let mut layout = env.clone();
            layout.parent = None;
            self.save_entry(start, pc, layout, None);
        }
    }

    fn warm_entry(&mut self, start: usize, pc: usize) -> bool {
        let (code, hints) = if self.prog_id == 0 {
            (&self.code, &mut self.hints)
        } else {
            let p = &mut self.extra_programs[self.prog_id - 1];
            (&p.code, &mut p.hints)
        };
        // Only a contiguous sequence of literals can be replayed this way. Leave the
        // first execution alone, since most sites at startup run only once.
        match hints[start] {
            Hint::Integer | Hint::Pool => {
                hints[start] = Hint::Warm;
                false
            }
            Hint::Entry if self.entries.get(self.prog_id, start).is_some() => false,
            Hint::Warm | Hint::Entry => code[start..pc].chunks_exact(2).all(|pair| pair[0] == op::LITERAL),
            _ => false,
        }
    }

    fn save_entry(&mut self, start: usize, pc: usize, mut layout: JsEnv, function: Option<Parameters>) {
        layout.share_layout();
        let entry = Entry { program: self.prog_id, start, end: pc + 1, layout, function };
        self.entries.insert(entry);
        let hints = if self.prog_id == 0 { &mut self.hints } else { &mut self.extra_programs[self.prog_id - 1].hints };
        hints[start] = Hint::Entry;
    }

    /// A property read can also call a short function. Only look for a
    /// getter on ordinary objects, retaining the original receiver.
    #[inline(never)]
    pub(super) fn try_short_getter(&mut self, receiver: JsValue, key: JsValue, fuel: u32) -> Option<(JsValue, u32)> {
        let name = key.as_str()?;
        let mut current = receiver.as_obj()?;
        for _ in 0..8 {
            let HeapObj::Object(o) = self.heap.get(current) else { return None };
            if o.mapped_args.is_some() || o.module_ns.is_some() || o.primitive.is_some() || o.props.len() >= crate::limits::LONG {
                return None;
            }
            match o.props.kind(name) {
                None => current = o.proto?,
                Some(PropKind::Accessor { get: Some(get), .. }) => {
                    return self.try_leaf(JsValue::from_obj(get), receiver, 0, 0, fuel, None);
                }
                _ => return None,
            }
        }
        None
    }

    /// An uninterrupted expression has no need for a new environment or caller frame.
    /// Read the current function's capture and receiver, never those of a previous invocation.
    #[inline(never)]
    pub(super) fn try_leaf(&mut self, callee: JsValue, receiver: JsValue, start: usize, count: usize, fuel: u32, return_pc: Option<usize>) -> Option<(JsValue, u32)> {
        let (leaf, capture) = self.inline_leaf(callee, return_pc)?;
        leaf.result(&mut self.heap, self.root_env, capture, receiver, &self.stack[start..start + count], fuel)
    }

    #[inline(always)]
    pub(super) fn inline_leaf(&self, callee: JsValue, return_pc: Option<usize>) -> Option<(leaf::Leaf, GcRef)> {
        let HeapObj::Fn(f) = self.heap.get(callee.as_obj()?) else { return None };
        let e = self.entries.get(f.prog_id, f.entry)?;
        let params = e.function.as_ref()?;
        let leaf = params.leaf?;
        if f.realm_id != self.cur_realm_id
            || !matches!(f.fn_type, fn_type::FUNCTION_DECLARATION..=fn_type::SET_ACCESSOR)
            || self.frames.len() >= self.max_depth || self.pending_new_target.is_some() || self.debug_enabled
            || self.strict && return_pc.is_some_and(|pc| self.returns_next(pc))
        {
            return None;
        }
        if params.self_slot.is_some_and(|i| e.layout.names()[i as usize] != f.name) {
            return None;
        }
        Some((leaf, f.capture))
    }

    /// A plain constructor can initialize an unobservable receiver in one
    /// pass if all the inherited descriptors still allow ordinary additions.
    #[inline(never)]
    pub(super) fn init_fields(&mut self, callee: JsValue, proto: GcRef, start: usize, count: usize, fuel: u32) -> Option<(JsValue, u32)> {
        let HeapObj::Fn(f) = self.heap.get(callee.as_obj()?) else { return None };
        let e = self.entries.get(f.prog_id, f.entry)?;
        let params = e.function.as_ref()?;
        let fields = params.fields.as_deref()?;
        if params.new_target.is_none()
            || self.frames.len() >= self.max_depth || params.self_slot.is_some_and(|i| e.layout.names()[i as usize] != f.name)
        {
            return None;
        }
        let rest = fuel.checked_sub(fields.cost)?;
        if !fields.layout.keys().iter().all(|&name| self.can_add_data(Some(proto), name)) { return None; }
        let instance = fields.create(proto, &self.stack[start..start + count]);
        Some((JsValue::from_obj(self.heap.alloc(HeapObj::Object(instance))), rest))
    }

    /// Only run the entire prologue. A short slice still executes the original literal instructions.
    #[inline(never)]
    pub(super) fn cached_entry(&self, pc: usize, scope: GcRef, fuel: u32) -> Option<Activation> {
        let e = self.entries.get(self.prog_id, pc)?;
        if fuel < ((e.end - pc) / 2) as u32 {
            return None;
        }
        let activation = || {
            let mut layout = e.layout.clone();
            layout.parent = Some(scope);
            layout
        };
        let Some(f) = &e.function else {
            return Some(Activation { end: e.end, env: activation(), strict: self.strict, arguments: None });
        };
        if self.is_eval || self.is_top_level || self.debug_enabled
            || self.frames.len() + self.gen_callers.len() > self.max_depth
        {
            return None;
        }
        let HeapObj::Fn(callee) = self.heap.get(self.callee.as_obj()?) else { return None };
        if callee.entry != pc || callee.prog_id != self.prog_id {
            return None;
        }
        if self.invoke_type == INVOKE_CONSTRUCT && (!matches!(callee.fn_type, fn_type::FUNCTION_DECLARATION | fn_type::FUNCTION_EXPRESSION)
            || f.new_target.is_none() || self.new_target != self.callee)
        {
            return None;
        }
        let mut layout = activation();
        for (i, &slot) in f.slots.iter().enumerate() {
            let value = if i < self.arg_count { self.stack[self.arg_base + i] } else { JsValue::UNDEFINED };
            layout.set_slot(slot as usize, value);
        }
        if let Some(slot) = f.self_slot {
            if layout.names()[slot as usize] != callee.name {
                return None;
            }
            layout.set_slot(slot as usize, self.callee);
        }
        if let Some(slot) = f.this {
            if self.invoke_type == INVOKE_CONSTRUCT {
                layout.set_slot(f.new_target? as usize, self.new_target);
            }
            let this = if f.strict || self.this_val.is_obj() {
                self.this_val
            } else if self.this_val.is_nullish() {
                JsValue::from_obj(self.realm.global_obj)
            } else {
                // Sloppy calls on primitives have to box the receiver.
                return None;
            };
            layout.set_slot(slot as usize, this);
            match (f.home, callee.home_object) {
                (Some(index), Some(home)) => layout.set_slot(index as usize, JsValue::from_obj(home)),
                (None, None) => {}
                _ => return None,
            }
        }
        let arguments = if let Some(args) = &f.arguments {
            layout.set_slot(args.in_class_init as usize, JsValue::from_bool(callee.in_class_init));
            Some(args.slot)
        } else {
            None
        };
        Some(Activation { end: e.end, env: layout, strict: f.strict, arguments })
    }
}
