//! Repeated function and block prologues. Remember the layout produced by the regular
//! instructions, including the slot chosen for each parameter when names are repeated.

use super::*;
use super::program::Hint;

// Bounded even for a program which executes many different functions only once.
const CAPACITY: usize = 512;
const MAX_BINDINGS: usize = 128;

pub(super) struct Entries(Vec<Option<Box<Entry>>>);

impl Default for Entries {
    fn default() -> Self {
        Self((0..CAPACITY).map(|_| None).collect())
    }
}

impl Entries {
    pub(super) fn clear(&mut self) {
        self.0.fill_with(|| None);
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
}

impl Vm {
    /// A stack-local iteration binding has no observers. When it has escaped, give
    /// the next iteration a separate binding so closures still see the previous one.
    #[inline]
    pub(super) fn next_iteration(&self, scope: &mut GcRef, local: &mut Option<JsEnv>, name: JsValue) -> bool {
        let Some(name) = name.as_str() else { return false };
        let env = local.as_ref().unwrap_or_else(|| self.heap.get_env(*scope));
        let Some(parent) = env.parent else { return false };
        if env.env_kind != crate::heap::ENV_BLOCK || env.with_obj.is_some() || env.indirect.is_some()
            || env.names() != [name] || env.get_flag(0) != SLOT_LEXICAL || env.get_slot(0).is_empty()
        {
            return false;
        }
        if local.is_none() {
            *local = Some(env.clone());
            *scope = parent;
        }
        true
    }

    /// Called after building a plain activation. Names and flags belong to the layout.
    /// Values (including the parent, receiver and home object) belong to each invocation.
    pub(super) fn remember_function(&mut self, pc: usize, env: GcRef, params: usize, sp: usize, self_slot: Option<usize>) {
        let count = (self.sp - sp) * 2;
        let Some(start) = pc.checked_sub(count) else { return };
        if params > MAX_BINDINGS || self.heap.get_env(env).len() > MAX_BINDINGS || !self.warm_entry(start, pc) {
            return;
        }
        let env = self.heap.get_env(env);
        let slot = |name| env.resolve_index(name).map(|n| n as u8);
        let Some(slots) = (0..params).map(|i| slot(self.stack[sp + params - i - 1].as_str_unchecked())).collect::<Option<_>>() else {
            return;
        };
        let function = Parameters {
            slots,
            strict: self.strict,
            this: slot(self.wk.special_this),
            home: slot(self.wk.special_super_home),
            self_slot: self_slot.map(|i| i as u8),
        };
        let mut layout = JsEnv::new_with_flags(None, env.names(), env.flags());
        layout.env_kind = env.env_kind;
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
            Hint::Entry if self.entries.0[start % CAPACITY].as_ref().is_some_and(|e| e.start == start && e.program == self.prog_id) => false,
            Hint::Warm | Hint::Entry => code[start..pc].chunks_exact(2).all(|pair| pair[0] == op::LITERAL),
            _ => false,
        }
    }

    fn save_entry(&mut self, start: usize, pc: usize, layout: JsEnv, function: Option<Parameters>) {
        let entry = Entry { program: self.prog_id, start, end: pc + 1, layout, function };
        self.entries.0[start % CAPACITY] = Some(Box::new(entry));
        let hints = if self.prog_id == 0 { &mut self.hints } else { &mut self.extra_programs[self.prog_id - 1].hints };
        hints[start] = Hint::Entry;
    }

    /// Only run the entire prologue. A short slice still executes the original literal instructions.
    #[inline(never)]
    pub(super) fn cached_entry(&self, pc: usize, scope: GcRef, fuel: u32) -> Option<(usize, JsEnv, bool)> {
        let e = self.entries.0[pc % CAPACITY].as_ref()?;
        if e.start != pc || e.program != self.prog_id || fuel < ((e.end - pc) / 2) as u32 {
            return None;
        }
        let activation = || {
            let mut layout = e.layout.clone();
            layout.parent = Some(scope);
            layout
        };
        let Some(f) = &e.function else { return Some((e.end, activation(), self.strict)) };
        if self.is_eval || self.is_top_level || self.invoke_type != INVOKE_APPLY || self.debug_enabled
            || self.frames.len() + self.gen_callers.len() > self.max_depth
        {
            return None;
        }
        let HeapObj::Fn(callee) = self.heap.get(self.callee.as_obj()?) else { return None };
        if callee.entry != pc || callee.prog_id != self.prog_id {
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
        Some((e.end, layout, f.strict))
    }
}
