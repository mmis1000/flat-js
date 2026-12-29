//! Saving a VM, and restoring it in one of another build.
//!
//! The format: a header, tables of all strings, symbols and objects that the rest refers to by number, the changes of boot
//! objects, the state of the VM, and the new objects and programs. Tables come first, so everything can refer to anything.

use super::boot::{hash_entry_key, hash_key, summarize, Reference, Walker};
use super::code::{hash_text, BuiltinCode, Numbers};
use super::codec::{damaged, Known, Portable, Reader, Res, Writer, FIRST_USER_PROGRAM};
use crate::heap::fields::mix;
use crate::heap::{HeapObj, JsString, PropDesc, PropKey, StringPool};
use crate::value::{GcRef, JsValue, StrRef};
use crate::vm::{CompiledProgram, Vm};

/// Increase this after changing what the snapshot means in a way that `list_layouts` does not see.
const FORMAT: u64 = 2;

const DESCRIPTIONS: [&str; 5] =
    [include_str!("codec.rs"), include_str!("../heap/schema.rs"), include_str!("../vm/schema.rs"), include_str!("../weak.rs"), include_str!("../regexp.rs")];

/// The parts of a source text that begin with one of these at the start of a line
fn blocks<'t>(text: &'t str, start: &'t str) -> impl Iterator<Item = &'t str> {
    text.split("\n").scan(0, |at, line| { *at += line.len() + 1; Some(*at - line.len() - 1) })
        .filter(move |&at| text[at..].starts_with(start))
        .map(move |at| text[at..].split("\n}").next().unwrap_or_default())
}

/// The lists of fields that the macros get, without those that are not saved
fn list_layouts(text: &str) -> String {
    let lists = blocks(text, "portable_").map(|block| block.split("not_saved {").next().unwrap_or_default());
    lists.flat_map(str::lines).filter(|line| !line.trim_start().starts_with("//")).flat_map(str::split_whitespace).collect()
}

/// Follows from the lists of fields, so nobody can forget to change it. Fields that are not saved make no difference.
fn format_version() -> u64 {
    DESCRIPTIONS.iter().fold(FORMAT, |hash, text| mix(hash, hash_text(&list_layouts(text))))
}

const TEXT_NARROW: u8 = 0;
const TEXT_WIDE: u8 = 1;
/// Two other strings, one behind the other
const TEXT_ROPE: u8 = 2;

const OBJECT_NEW: u8 = 0;
const OBJECT_ROOT: u8 = 1;
const OBJECT_STEP: u8 = 2;

const ITEM_END: u8 = 0;
const ITEM_OBJECT: u8 = 1;
const ITEM_PROGRAM: u8 = 2;

/// What another build has to have as well
pub struct Host<'a> {
    /// Describes the functions of the kernel; see `describeFunctions` in `src/compiler/function-table.ts`
    pub kernel_functions: &'a str,
}

impl Vm {
    /// The bytecode of the built-ins or of the kernel, for positions in it
    fn hash_code(&self, program: usize) -> u64 {
        self.extra_programs.get(program - 1).map_or(0, |p| p.code.iter().fold(p.code.len() as u64, |h, &word| mix(h, word as u64)))
    }

    /// `is_idle` means that no code is paused. `extra` is a text of the host.
    pub fn save_portable(&mut self, reference: &[u8], host: Host, is_idle: bool, extra: &str) -> Res<Vec<u8>> {
        if let Some(reason) = self.unsaveable() {
            return Err(reason.to_string());
        }
        if is_idle {
            self.forget_last_run();
        }
        self.compact();
        let code = BuiltinCode::new(host.kernel_functions);
        let mut pool = StringPool::new();
        let reference = Reference::decode(&mut Reader::new(reference, &code, &mut pool))?;
        let numbers = self.heap.boot_numbers();
        let groups: Vec<_> = self.heap.boot_groups.iter().map(|g| g.name.as_str()).collect();
        if !groups.iter().eq(reference.groups.iter().map(|(name, _)| name)) {
            return Err("The session has other parts than the new one".to_string());
        }

        let mut w = Writer::new(&self.strings, &code, &reference, &numbers);
        self.save_changes(&mut w)?;
        self.cur_realm_id.save(&mut w);
        self.global_lex_names.save(&mut w);
        self.global_var_names.save(&mut w);
        self.other_global_names.save(&mut w);
        self.stack[..self.sp].to_vec().save(&mut w);
        self.save_state(&mut w);
        self.heap.save_state(&mut w);
        let (mut objects, mut programs) = (0, 0);
        loop {
            if objects < w.objects.len() {
                if let Known::New(r) = w.objects[objects] {
                    w.byte(ITEM_OBJECT);
                    w.number(objects as u64);
                    self.heap.save_slot(r, &mut w);
                }
                objects += 1;
            } else if programs < w.programs.len() {
                w.byte(ITEM_PROGRAM);
                self.extra_programs[w.programs[programs] - 1].save(&mut w);
                programs += 1;
            } else {
                break;
            }
            if w.problem.is_some() {
                break;
            }
        }
        w.byte(ITEM_END);
        let body = core::mem::take(&mut w.out);

        w.number(format_version());
        Numbers::new().save(&mut w);
        for (i, is_used) in w.positions.into_iter().enumerate() {
            w.number(if is_used { self.hash_code(i + 1) } else { 0 });
        }
        w.text(extra);
        w.number(self.heap.boot_groups.len() as u64 - 1);
        self.boot_group_names().into_iter().for_each(|name| w.text(name));

        // The descriptions are the last strings, except for the parts of ropes
        let symbols: Vec<u32> = w.symbol_list.clone();
        let mut described = Writer::new(&self.strings, &code, &reference, &numbers);
        core::mem::swap(&mut described.out, &mut w.out);
        symbols.len().save(&mut w);
        for id in symbols {
            self.symbols.description(id).save(&mut w);
            self.symbols.key_for(id).is_some().save(&mut w);
        }
        core::mem::swap(&mut described.out, &mut w.out);
        let symbol_table = described.out;
        self.save_strings(&mut w);
        w.out.extend_from_slice(&symbol_table);
        w.objects.len().save(&mut w);
        for i in 0..w.objects.len() {
            match w.objects[i] {
                Known::New(_) => w.byte(OBJECT_NEW),
                Known::Boot(boot) => {
                    let object = &reference.objects[boot as usize];
                    match object.parent {
                        Some(parent) => {
                            w.byte(OBJECT_STEP);
                            w.number(w.boot_number(parent) as u64);
                        }
                        None => w.byte(OBJECT_ROOT),
                    }
                    w.text(&object.step);
                    w.byte(object.summary.kind);
                }
            }
        }
        w.programs.len().save(&mut w);
        if let Some(problem) = w.problem {
            return Err(problem);
        }
        w.out.extend_from_slice(&body);
        Ok(w.out)
    }

    /// The functions of the built-ins and of the kernel that `BuiltinCode` describes in a wrong way, for tests
    pub fn check_function_tables(&self, host: Host) -> String {
        let code = BuiltinCode::new(host.kernel_functions);
        let mut out = String::new();
        for i in 0..self.heap.slots.len() {
            let Some(HeapObj::Fn(f)) = &self.heap.slots[i].obj else { continue };
            if !(1..FIRST_USER_PROGRAM).contains(&f.prog_id) {
                continue;
            }
            let info = code.function_name(f.prog_id, f.entry).and_then(|path| Some((path, code.function(f.prog_id, path)?)));
            match info {
                Some((_, info)) if info.body == f.body_offset && self.heap.has_scopes(f.capture, info.scope, &self.strings, &code, f.prog_id, true) => {}
                Some((path, _)) => out += &format!("{path}\n"),
                None => out += &format!("{}:{} has no name\n", f.prog_id, f.entry),
            }
        }
        out
    }

    fn save_strings(&self, w: &mut Writer) {
        let mut count = 0;
        let start = w.out.len();
        while let Some(&s) = w.string_list.get(count) {
            count += 1;
            if let Some((a, b)) = self.strings.unread_halves(s) {
                w.byte(TEXT_ROPE);
                w.string(a);
                w.string(b);
                continue;
            }
            match self.strings.get(s) {
                JsString::Latin1(text) => {
                    w.byte(TEXT_NARROW);
                    w.bytes(text);
                }
                JsString::Utf16(text) => {
                    w.byte(TEXT_WIDE);
                    w.bytes(&text.iter().flat_map(|unit| unit.to_le_bytes()).collect::<Vec<_>>());
                }
            }
        }
        let texts = w.out.split_off(start);
        w.number(count as u64);
        w.out.extend_from_slice(&texts);
    }

    /// What the script changed of the objects that every session has
    fn save_changes(&self, w: &mut Writer) -> Res<()> {
        let mut changed = Vec::new();
        for (slot, &number) in w.boot_numbers.iter().enumerate() {
            let Some(number) = number.checked_sub(1) else { continue };
            let r = GcRef(slot as u32);
            let now = summarize(&self.heap, r, w.strings, w.boot_numbers);
            let Some(object) = w.reference.objects.get(number as usize) else { return damaged() };
            let before = &object.summary;
            if now.hash == before.hash {
                continue;
            }
            if now.kind != before.kind {
                return Err(format!("The session cannot be compared with a new one: {} is something else", w.reference.path(number)));
            }
            changed.push((number, r, now));
        }
        changed.sort_unstable_by_key(|c| c.0);
        w.number(changed.len() as u64);
        for (number, r, now) in changed {
            let before = &w.reference.objects[number as usize].summary;
            r.save(w);
            let has_rest = now.rest != before.rest;
            has_rest.save(w);
            if has_rest {
                self.heap.save_changed_rest(r, w);
            }
            self.save_changed_props(r, &before.props, &now.props, w);
            self.save_changed_vars(r, &before.vars, &now.vars, w);
            self.save_changed_entries(r, &before.entries, w);
        }
        Ok(())
    }

    fn save_changed_props(&self, r: GcRef, before: &[(u64, u64)], now: &[(u64, u64)], w: &mut Writer) {
        let places: std::collections::HashMap<u64, usize> = before.iter().enumerate().map(|(i, p)| (p.0, i)).collect();
        let mut gone: Vec<bool> = vec![true; before.len()];
        let mut set = Vec::new();
        let mut last = None;
        for (i, &(key, content)) in now.iter().enumerate() {
            match places.get(&key) {
                // One that comes too late was deleted and added again
                Some(&at) if last.is_none_or(|last| at > last) => {
                    last = Some(at);
                    gone[at] = false;
                    if before[at].1 != content {
                        set.push(i);
                    }
                }
                _ => set.push(i),
            }
        }
        let gone: Vec<u64> = gone.iter().zip(before).filter(|(is_gone, _)| **is_gone).map(|(_, p)| p.0).collect();
        gone.save(w);
        w.number(set.len() as u64);
        let mut set = set.into_iter().peekable();
        for (i, (key, desc)) in self.heap.own_props(r).into_iter().flat_map(|list| list.iter()).enumerate() {
            if set.next_if_eq(&i).is_some() {
                key.save(w);
                desc.save(w);
            }
        }
        if set.peek().is_some() {
            w.refuse("The properties of a built-in cannot be read");
        }
    }

    fn save_changed_vars(&self, r: GcRef, before: &[(u64, u64)], now: &[(u64, u64)], w: &mut Writer) {
        let HeapObj::Env(env) = self.heap.get(r) else { return };
        let find = |list: &[(u64, u64)], key: u64| list.iter().find(|v| v.0 == key).map(|v| v.1);
        let gone: Vec<u64> = before.iter().map(|v| v.0).filter(|&key| find(now, key).is_none()).collect();
        gone.save(w);
        let names = env.names();
        let set: Vec<usize> = (0..env.len()).filter(|&i| names[i].0 != u32::MAX && {
            let key = self.strings.hash_of(names[i]);
            find(before, key) != find(now, key)
        }).collect();
        w.number(set.len() as u64);
        for i in set {
            names[i].save(w);
            env.slots()[i].save(w);
            env.flags()[i].save(w);
            // Another version may have renamed it
            find(before, self.strings.hash_of(names[i])).is_some().save(w);
        }
    }

    fn save_changed_entries(&self, r: GcRef, before: &[(u64, u64)], w: &mut Writer) {
        let mut list: Vec<(JsValue, JsValue)> = match self.heap.get(r) {
            HeapObj::WeakMap(m) => {
                let symbols = m.symbols.entries().iter().map(|&(id, v)| (JsValue::from_sym(id), v));
                m.objects.entries().iter().map(|&(id, v)| (JsValue::from_obj(GcRef(id)), v)).chain(symbols).collect()
            }
            HeapObj::PrivateBrand(b) => b.entries.entries().iter().map(|&(id, v)| (JsValue::from_obj(GcRef(id)), v)).collect(),
            _ => return,
        };
        let summary = summarize(&self.heap, r, w.strings, w.boot_numbers);
        let now: std::collections::HashMap<u64, u64> = summary.entries.iter().copied().collect();
        let before: std::collections::HashMap<u64, u64> = before.iter().copied().collect();
        // Keys that are gone themselves need nothing
        let gone: Vec<JsValue> = w.boot_numbers.iter().enumerate().filter(|(_, n)| **n > 0).map(|(slot, _)| JsValue::from_obj(GcRef(slot as u32)))
            .filter(|&key| {
                let key = hash_entry_key(key, w.boot_numbers);
                before.contains_key(&key) && !now.contains_key(&key)
            }).collect();
        gone.save(w);
        list.retain(|&(key, _)| {
            let key = hash_entry_key(key, w.boot_numbers);
            before.get(&key) != now.get(&key)
        });
        list.save(w);
    }

    /// Restore a snapshot in a new VM. If that fails, the VM must not be used. Returns the text of the host.
    pub fn load_portable(&mut self, data: &[u8], host: Host) -> Res<String> {
        let code = BuiltinCode::new(host.kernel_functions);
        let mut pool = core::mem::take(&mut self.strings);
        let mut r = Reader::new(data, &code, &mut pool);
        if r.number()? != format_version() {
            return Err("The snapshot has the format of another version".to_string());
        }
        let last_symbol = Numbers::new().load(&mut r)?;
        for (program, name) in [(1, "built-in functions"), (2, "functions of the embedding API")] {
            let hash = r.number()?;
            if hash != 0 && hash != self.hash_code(program) {
                return Err(format!("The snapshot was made while {name} ran, and they changed since then"));
            }
        }
        let extra = r.text()?;
        let groups = r.length()?;
        let groups = (0..groups).map(|_| r.text()).collect::<Res<Vec<_>>>()?;
        let at = r.at;
        core::mem::swap(r.pool, &mut self.strings);
        for (i, group) in groups.iter().enumerate() {
            // One can load another
            if self.boot_group_names().get(i) != Some(&group.as_str()) && !self.load_boot_group(group) {
                return Err(format!("The snapshot needs {group}, which this version does not have"));
            }
        }
        if !self.boot_group_names().iter().eq(&groups) {
            return Err("The globals of this version depend on each other in another way".to_string());
        }

        let mut pool = core::mem::take(&mut self.strings);
        let mut r = Reader::new(data, &code, &mut pool);
        r.at = at;
        r.last_well_known = last_symbol;
        load_strings(&mut r)?;
        let count = usize::load(&mut r)?;
        for _ in 0..count {
            let description = Option::load(&mut r)?;
            let is_registered = bool::load(&mut r)?;
            r.symbols.push(match description {
                Some(key) if is_registered => self.symbols.sym_for(key),
                _ => self.symbols.create(description),
            });
        }
        // Paths look names up
        core::mem::swap(r.pool, &mut self.strings);
        let count = usize::load(&mut r)?;
        let roots: std::collections::HashMap<String, GcRef> = self.path_roots().into_iter().collect();
        let mut walker = Walker::default();
        for _ in 0..count {
            let tag = r.byte()?;
            if tag == OBJECT_NEW {
                r.objects.push(GcRef(u32::MAX));
                continue;
            }
            let parent = if tag == OBJECT_STEP { Some(r.number()? as usize) } else { None };
            let step = r.text()?;
            let kind = r.byte()?;
            let found = match parent {
                Some(parent) => {
                    let Some(&parent) = r.objects.get(parent) else { return damaged() };
                    walker.step(self, parent, &step)
                }
                None => roots.get(&step).copied(),
            };
            match found {
                Some(object) if self.heap.kind_of(object) == kind => r.objects.push(object),
                _ => return Err(format!("The snapshot needs {}, which this version does not have", step.replace('\u{1e}', " "))),
            }
        }
        // Only now, because these would be in the way of `kind_of`
        let is_new: Vec<bool> = r.objects.iter().map(|o| o.0 == u32::MAX).collect();
        for object in r.objects.iter_mut().filter(|o| o.0 == u32::MAX) {
            *object = self.heap.reserve();
        }
        let count = usize::load(&mut r)?;
        for _ in 0..count {
            let id = self.add_loaded_program(CompiledProgram::empty());
            r.programs.push(id);
        }
        core::mem::swap(r.pool, &mut self.strings);

        self.load_changes(&mut r)?;
        let realm = u16::load(&mut r)?;
        self.switch_realm(realm);
        add_names(&mut self.global_lex_names, Portable::load(&mut r)?);
        add_names(&mut self.global_var_names, Portable::load(&mut r)?);
        let others: Vec<[Vec<StrRef>; 2]> = Portable::load(&mut r)?;
        self.other_global_names.resize_with(others.len().max(self.other_global_names.len()), Default::default);
        for (list, saved) in self.other_global_names.iter_mut().zip(others) {
            let [lex, var] = saved;
            add_names(&mut list[0], lex);
            add_names(&mut list[1], var);
        }
        let stack: Vec<JsValue> = Portable::load(&mut r)?;
        self.ensure_stack(stack.len() + 64);
        self.stack[..stack.len()].copy_from_slice(&stack);
        self.sp = stack.len();
        self.load_state(&mut r)?;
        self.heap.load_state(&mut r)?;
        let (mut objects, mut programs) = (0, 0);
        loop {
            match r.byte()? {
                ITEM_END => break,
                ITEM_OBJECT => {
                    let i = r.number()? as usize;
                    if !is_new.get(i).copied().unwrap_or(false) {
                        return damaged();
                    }
                    self.heap.load_slot(r.objects[i], &mut r)?;
                    objects += 1;
                }
                ITEM_PROGRAM => {
                    let Some(&id) = r.programs.get(programs) else { return damaged() };
                    self.extra_programs[id - 1] = Portable::load(&mut r)?;
                    programs += 1;
                }
                _ => return damaged(),
            }
        }
        if r.at != data.len() || objects != is_new.iter().filter(|n| **n).count() || programs != r.programs.len() {
            return damaged();
        }
        let captured = core::mem::take(&mut r.captured);
        core::mem::swap(r.pool, &mut self.strings);
        self.heap.finish_loading();
        for (scope, program, expected, function) in captured {
            if !self.heap.has_scopes(scope, Some(expected), &self.strings, &code, program, false) {
                return Err(format!("The snapshot needs the function {function}, which uses other variables now"));
            }
        }
        self.heap.set_gc_threshold((self.heap.live_count() * 2).max(8192));
        Ok(extra)
    }

    fn load_changes(&mut self, r: &mut Reader) -> Res<()> {
        for _ in 0..r.length()? {
            let at = r.object()?;
            if bool::load(r)? {
                self.heap.load_changed_rest(at, r)?;
            }
            let gone: Vec<u64> = Portable::load(r)?;
            let set: Vec<(PropKey, PropDesc)> = Portable::load(r)?;
            if !gone.is_empty() || !set.is_empty() {
                let strings = &*r.pool;
                let Some(props) = self.heap.own_props_mut(at) else { return damaged() };
                props.retain(|&key| !gone.contains(&hash_key(key, strings)));
                for (key, desc) in set {
                    crate::heap::prop_list_define(props, key, desc);
                }
            }
            match self.heap.get(at) {
                HeapObj::Env(_) => self.load_changed_vars(at, r)?,
                HeapObj::WeakMap(_) | HeapObj::PrivateBrand(_) => {
                    for key in Vec::<JsValue>::load(r)? {
                        if let Some((table, id)) = self.heap.table_mut(at, key) {
                            table.delete(id);
                        }
                    }
                    for (key, value) in Vec::<(JsValue, JsValue)>::load(r)? {
                        let Some((table, id)) = self.heap.table_mut(at, key) else { return damaged() };
                        table.set(id, value);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn load_changed_vars(&mut self, at: GcRef, r: &mut Reader) -> Res<()> {
        let gone: Vec<u64> = Portable::load(r)?;
        let HeapObj::Env(env) = self.heap.get_mut(at) else { return damaged() };
        for i in 0..env.len() {
            let name = env.names()[i];
            if name.0 != u32::MAX && gone.contains(&r.pool.hash_of(name)) {
                env.delete_slot(i);
            }
        }
        for _ in 0..r.length()? {
            let name = r.string()?;
            let value = JsValue::load(r)?;
            let flags = r.byte()?;
            let was_there = bool::load(r)?;
            if was_there && env.resolve_index(name).is_none() {
                return Err(format!("The snapshot changes the internal variable {}, which this version does not have", r.pool.get(name).to_rust_string()));
            }
            env.push_binding(name, value, flags);
        }
        Ok(())
    }
}

fn add_names(list: &mut Vec<StrRef>, saved: Vec<StrRef>) {
    let known: std::collections::HashSet<StrRef> = list.iter().copied().collect();
    list.extend(saved.into_iter().filter(|name| !known.contains(name)));
}

fn load_strings(r: &mut Reader) -> Res<()> {
    let count = r.length()?;
    let mut ropes = Vec::new();
    const MISSING: StrRef = StrRef(u32::MAX);
    for i in 0..count {
        let tag = r.byte()?;
        let text = match tag {
            TEXT_NARROW => JsString::Latin1(r.bytes()?.to_vec()),
            TEXT_WIDE => JsString::Utf16(r.bytes()?.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect()),
            TEXT_ROPE => {
                let (a, b) = (r.number()? as usize, r.number()? as usize);
                if a.min(b) == 0 || a.max(b) > count {
                    return damaged();
                }
                ropes.push((i, a - 1, b - 1));
                r.strings.push(MISSING);
                continue;
            }
            _ => return damaged(),
        };
        let s = r.pool.intern_js(text);
        r.strings.push(s);
    }
    // The halves of a rope come after it, unless something else mentioned them before
    let halves: std::collections::HashMap<usize, (usize, usize)> = ropes.iter().map(|&(i, a, b)| (i, (a, b))).collect();
    let mut waiting: Vec<(usize, bool)> = Vec::new();
    let mut open = std::collections::HashSet::new();
    for (i, ..) in ropes {
        waiting.push((i, false));
        while let Some((i, is_ready)) = waiting.pop() {
            if r.strings[i] != MISSING {
                continue;
            }
            let (a, b) = halves[&i];
            if is_ready {
                let (a, b) = (r.strings[a], r.strings[b]);
                r.strings[i] = r.pool.concat(a, b);
                continue;
            }
            if !open.insert(i) {
                return damaged();
            }
            waiting.extend([(i, true), (a, false), (b, false)]);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_are_found() {
        let all: String = DESCRIPTIONS.into_iter().map(list_layouts).collect();
        for part in ["0Env(it)", "JsMap{entries,proto,props}", "prog_id:Running", "PropDesc{kind", "Registration{stage", "LastSpans{whole", "received,kept"] {
            assert!(all.contains(part), "{part}");
        }
        assert!(!all.contains("not_saved") && !all.contains("live_count") && !all.contains("//"));
    }

    /// What `list_layouts` does not see. If this fails, increase `FORMAT` unless both versions still read the same bytes in the
    /// same way, and then change the number here.
    #[test]
    fn hand_written_parts_did_not_change() {
        let texts = DESCRIPTIONS.into_iter().chain([include_str!("../index.rs"), include_str!("../heap/shapes.rs"), include_str!("snapshot.rs")]);
        let parts = texts.flat_map(|text| ["impl Portable for", "impl Adapter<", "impl<", "impl Vm {"].into_iter().flat_map(move |start| blocks(text, start)));
        let relevant = parts.filter(|part| part.contains("Portable for") || part.contains("Adapter<") || part.contains("save_portable"));
        let hash = relevant.flat_map(str::split_whitespace).fold(0, |hash, word| mix(hash, hash_text(word)));
        // Rejected shared buffers stop before reading the payload. Supported images have the same bytes.
        assert_eq!(hash, 12329700294383093886);
    }
}
