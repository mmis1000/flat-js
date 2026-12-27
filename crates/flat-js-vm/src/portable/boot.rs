//! *Boot objects* are the built-ins and everything they keep to themselves. A snapshot names each by a path that leads to it,
//! and changes of it are found by comparing the session with a new one.
//!
//! BigInts are not among them: they are compared and saved by their value.
//!
//! They come in groups: one for the start, one for each global that is made on first use (`lazyGlobal` in `fallbacks.js`),
//! and one for each other realm. Within a group they are numbered in the order in which a search from the same start finds
//! them, before a script can change them. So the number of an object is the same in every session of a build that made the
//! same groups, wherever it is in memory.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write as _;

use super::codec::{damaged, put_number, Reader, Res};
use crate::builtins::Realm;
use crate::heap::fields::{mix, Content, Reach, Step};
use crate::heap::{Heap, HeapObj, PropKey, StringPool, ENV_GLOBAL};
use crate::value::{GcRef, JsValue};
use crate::vm::Vm;

/// Between the steps of a path. No name in the built-ins has it.
const SEPARATOR: char = '\u{1f}';
/// The program of `builtins-js`. The next one is the kernel, which keeps callbacks of scripts.
const BUILTINS_PROGRAM: usize = 1;
/// The name of the group of a realm, after its number
pub const REALM: &str = "realm";

pub struct BootGroup {
    pub name: String,
    /// `None` once the object is gone. Scripts cannot reach those that are `Internal`.
    objects: Vec<Option<(GcRef, Reach)>>,
}

/// Names within another realm than the main one start with its number.
fn in_realm(realm: usize, name: &str) -> String {
    if realm == 0 { name.to_string() } else { format!("{realm}|{name}") }
}

fn realm_roots(number: usize, realm: &Realm) -> Vec<(String, GcRef)> {
    macro_rules! list {
        ($($name:ident)*) => {{
            let Realm { global_obj, root_env, typed_array_protos, $($name),* } = realm;
            let mut out = vec![("global".to_string(), *global_obj), ("root scope".to_string(), *root_env)];
            $(out.push((stringify!($name).to_string(), *$name));)*
            out.extend(typed_array_protos.iter().enumerate().map(|(i, r)| (format!("typed_array_proto{i}"), *r)));
            out.into_iter().map(|(name, r)| (in_realm(number, &name), r)).collect()
        }};
    }
    list!(object_proto function_proto array_proto string_proto number_proto boolean_proto symbol_proto bigint_proto
        error_proto type_error_proto reference_error_proto range_error_proto syntax_error_proto eval_error_proto
        uri_error_proto aggregate_error_proto suppressed_error_proto map_proto set_proto weakmap_proto weakset_proto
        array_buffer_proto sab_proto typed_array_proto data_view_proto weakref_proto iterator_proto array_iterator_proto
        map_iterator_proto set_iterator_proto string_iterator_proto fin_reg_proto disp_stack_proto async_disp_stack_proto
        async_iterator_proto generator_proto async_generator_proto generator_function_proto async_function_proto
        async_generator_function_proto regexp_proto promise_proto promise_ctor date_proto throw_type_error array_values internals)
}

/// An object that a search found
struct Found {
    r: GcRef,
    reach: Reach,
    /// The one before on the shortest path
    parent: Option<GcRef>,
    /// From there, or the name of the root
    step: String,
}

impl Heap {
    /// Those that are gone stay in the groups as `None`.
    fn forget_dead_boot_objects(&mut self) {
        for entry in self.boot_groups.iter_mut().flat_map(|g| &mut g.objects) {
            // The slot may belong to another object soon
            if entry.is_some_and(|(r, _)| !self.slots[r.0 as usize].boot) {
                *entry = None;
            }
        }
    }

    fn known_boot_objects(&mut self) -> HashMap<GcRef, Reach> {
        self.forget_dead_boot_objects();
        self.boot_groups.iter().flat_map(|g| g.objects.iter().flatten().copied()).collect()
    }

    fn push_boot_group(&mut self, name: String, objects: Vec<Option<(GcRef, Reach)>>) {
        for &(r, _) in objects.iter().flatten() {
            self.mark_boot(r);
        }
        self.boot_groups.push(BootGroup { name, objects });
    }

    /// Add the objects that the built-ins just made for a global, starting from the function that made them. The search
    /// goes through internal objects from before, but not through those that scripts can change.
    pub fn add_boot_group(&mut self, name: &str, roots: &[JsValue]) {
        if self.boot_groups.is_empty() {
            // Only sessions have any
            return;
        }
        let realm = roots.first().and_then(|v| v.as_obj()).map_or(0, |r| match self.get(r) {
            HeapObj::Fn(f) => f.realm_id,
            _ => 0,
        });
        let known = self.known_boot_objects();
        let mut seen = HashSet::new();
        let mut objects = Vec::new();
        let mut queue: VecDeque<GcRef> = roots.iter().filter_map(|v| v.as_obj()).collect();
        seen.extend(queue.iter().copied());
        while let Some(r) = queue.pop_front() {
            match known.get(&r) {
                Some(Reach::Public) => continue,
                Some(Reach::Internal) => {}
                // Which of them scripts can reach does not matter: nothing is made after the last group that leads here
                None => objects.push(Some((r, Reach::Internal))),
            }
            match self.get(r) {
                HeapObj::Fn(f) if f.prog_id != BUILTINS_PROGRAM => continue,
                // Global variables of scripts
                HeapObj::Env(e) if e.env_kind == ENV_GLOBAL => continue,
                // Objects of scripts can be keys
                HeapObj::WeakMap(_) if known.contains_key(&r) => continue,
                _ => {}
            }
            self.each_field(r, &mut |_: Reach, _: Step, content: Content| {
                let Content::Value(v) = content else { return };
                if let Some(to) = v.as_obj().filter(|to| seen.insert(*to)) {
                    queue.push_back(to);
                }
            });
        }
        self.push_boot_group(in_realm(realm as usize, name), objects);
    }

    /// The number of each boot object plus one, by slot
    pub fn boot_numbers(&mut self) -> Vec<u32> {
        self.forget_dead_boot_objects();
        let mut out = vec![0; self.slots.len()];
        for (i, entry) in self.boot_groups.iter().flat_map(|g| &g.objects).enumerate() {
            if let Some((r, _)) = entry {
                out[r.0 as usize] = i as u32 + 1;
            }
        }
        out
    }
}

/// What an object consists of, as hashes that are the same in all sessions of a build
#[derive(Default)]
pub struct Summary {
    pub kind: u8,
    /// Everything. Two objects without a difference have the same.
    pub hash: u64,
    /// Everything but the lists
    pub rest: u64,
    /// For each property its name and its content
    pub props: Vec<(u64, u64)>,
    /// The same for the variables of a scope
    pub vars: Vec<(u64, u64)>,
    /// The same for the entries of a weak table, which have no order
    pub entries: Vec<(u64, u64)>,
}

pub fn hash_key(key: PropKey, strings: &StringPool) -> u64 {
    match key {
        PropKey::Str(s) => mix(1, strings.hash_of(s)),
        PropKey::Sym(id) => mix(2, id as u64),
    }
}

/// Things that are not from the start have the same hash. No new session has any, so they always count as a change.
fn hash_value(v: JsValue, heap: &Heap, strings: &StringPool, numbers: &[u32]) -> u64 {
    if let Some(r) = v.as_gc_ref() {
        match heap.get(r) {
            HeapObj::BigInt(n) => n.limbs.iter().fold(mix(10, n.neg as u64), |hash, &limb| mix(hash, limb as u64)),
            _ => mix(3, numbers[r.0 as usize] as u64),
        }
    } else if let Some(s) = v.as_str() {
        mix(4, strings.hash_of(s))
    } else {
        mix(5, v.0)
    }
}

/// How `Summary::entries` identifies a key
pub fn hash_entry_key(key: JsValue, numbers: &[u32]) -> u64 {
    match key.as_obj().map(|r| (r, numbers[r.0 as usize])) {
        Some((r, 0)) => mix(6, r.0 as u64),
        Some((_, n)) => mix(7, n as u64),
        None => mix(8, key.0),
    }
}

pub fn summarize(heap: &Heap, r: GcRef, strings: &StringPool, numbers: &[u32]) -> Summary {
    fn add(list: &mut Vec<(u64, u64)>, key: u64, about: &str, content: u64) {
        let part = mix(about.len() as u64 + (about.as_bytes().first().copied().unwrap_or(0) as u64) * 256, content);
        match list.last_mut() {
            Some(last) if last.0 == key => last.1 = mix(last.1, part),
            _ => list.push((key, part)),
        }
    }
    let mut s = Summary { kind: heap.kind_of(r), ..Summary::default() };
    heap.each_field(r, &mut |_: Reach, step: Step, content: Content| {
        let content = match content {
            Content::Raw(n) => mix(9, n),
            Content::Value(v) => hash_value(v, heap, strings, numbers),
        };
        match step {
            Step::Prop(key, about) => add(&mut s.props, hash_key(key, strings), about, content),
            Step::Var(name, about) => add(&mut s.vars, strings.hash_of(name), about, content),
            Step::Entry(key) => s.entries.push((hash_entry_key(key, numbers), content)),
            Step::Name(name) | Step::At(name, ..) => s.rest = mix(mix(s.rest, name.len() as u64), content),
        }
    });
    let all = s.props.iter().chain(&s.vars).fold(s.rest, |h, &(key, content)| mix(mix(h, key), content));
    s.hash = s.entries.iter().fold(all, |h, &(key, content)| h.wrapping_add(mix(key, content)));
    s
}

/// A boot object in a new session
pub struct ReferenceObject {
    /// The number of the object before it on the path
    pub parent: Option<u32>,
    pub step: String,
    pub summary: Summary,
}

/// What a new session has, to compare others with
pub struct Reference {
    /// The names, and the numbers of objects
    pub groups: Vec<(String, u32)>,
    pub objects: Vec<ReferenceObject>,
}

impl Reference {
    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        fn text(out: &mut Vec<u8>, text: &str) {
            put_number(out, text.len() as u64);
            out.extend_from_slice(text.as_bytes());
        }
        put_number(&mut out, self.groups.len() as u64);
        for (name, count) in &self.groups {
            text(&mut out, name);
            put_number(&mut out, *count as u64);
        }
        put_number(&mut out, self.objects.len() as u64);
        for ReferenceObject { parent, step, summary } in &self.objects {
            put_number(&mut out, parent.map_or(0, |n| n as u64 + 1));
            text(&mut out, step);
            out.push(summary.kind);
            out.extend_from_slice(&summary.hash.to_le_bytes());
            out.extend_from_slice(&summary.rest.to_le_bytes());
            for list in [&summary.props, &summary.vars, &summary.entries] {
                put_number(&mut out, list.len() as u64);
                for (key, content) in list {
                    out.extend_from_slice(&key.to_le_bytes());
                    out.extend_from_slice(&content.to_le_bytes());
                }
            }
        }
        out
    }

    pub fn decode(r: &mut Reader) -> Res<Self> {
        fn word(r: &mut Reader) -> Res<u64> {
            let Some(bytes) = r.data.get(r.at..r.at + 8) else { return damaged() };
            r.at += 8;
            Ok(u64::from_le_bytes(bytes.try_into().unwrap_or_default()))
        }
        fn list(r: &mut Reader) -> Res<Vec<(u64, u64)>> {
            let n = r.length()?;
            (0..n).map(|_| Ok((word(r)?, word(r)?))).collect()
        }
        let n = r.length()?;
        let groups = (0..n).map(|_| Ok((r.text()?, r.number()? as u32))).collect::<Res<_>>()?;
        let n = r.length()?;
        let objects = (0..n).map(|_| {
            Ok(ReferenceObject {
                parent: (r.number()? as u32).checked_sub(1),
                step: r.text()?,
                summary: Summary { kind: r.byte()?, hash: word(r)?, rest: word(r)?, props: list(r)?, vars: list(r)?, entries: list(r)? },
            })
        }).collect::<Res<_>>()?;
        Ok(Reference { groups, objects })
    }

    /// The path to an object, for messages
    pub fn path(&self, number: u32) -> String {
        let mut steps = Vec::new();
        let mut at = Some(number);
        while let Some(object) = at.and_then(|n| self.objects.get(n as usize)) {
            steps.push(object.step.as_str());
            at = object.parent;
        }
        steps.reverse();
        steps.join("/")
    }
}

/// Walks paths. It keeps the steps of each object, because many paths go through the same ones.
#[derive(Default)]
pub struct Walker(HashMap<GcRef, HashMap<String, GcRef>>);

impl Walker {
    pub fn step(&mut self, vm: &Vm, from: GcRef, step: &str) -> Option<GcRef> {
        self.0.entry(from).or_insert_with(|| {
            let mut steps = HashMap::new();
            vm.each_step(from, |_, step, to| { steps.insert(step.text(&vm.strings, &vm.symbols), to); });
            steps
        }).get(step).copied()
    }
}

impl Vm {
    fn each_step(&self, r: GcRef, mut f: impl FnMut(Reach, Step, GcRef)) {
        self.heap.each_field(r, &mut |reach: Reach, step: Step, content: Content| {
            let Content::Value(v) = content else { return };
            if let Some(to) = v.as_obj() {
                f(reach, step, to);
            }
        });
    }

    /// Where paths start. The global object of each realm comes first.
    pub fn path_roots(&self) -> Vec<(String, GcRef)> {
        let mut roots = realm_roots(0, &self.realms[0]);
        roots.extend(self.dispatcher.as_obj().map(|r| ("dispatcher".to_string(), r)));
        for (i, realm) in self.realms.iter().enumerate().skip(1) {
            roots.extend(realm_roots(i, realm));
        }
        roots.sort_by_key(|(name, _)| !(name == "global" || name.ends_with("|global")));
        roots
    }

    /// The shortest path to each object, over properties and prototypes where possible
    fn search(&self, roots: &[(String, GcRef)]) -> Vec<Found> {
        let mut seen = vec![false; self.heap.slots.len()];
        let mut order: Vec<Found> = Vec::new();
        let globals = roots.iter().take_while(|(name, _)| name.ends_with("global")).count();
        for (widest, starts) in [(Reach::Public, &roots[..globals]), (Reach::Internal, roots)] {
            let mut queue: VecDeque<GcRef> = order.iter().map(|o| o.r).collect();
            for (name, r) in starts {
                if !std::mem::replace(&mut seen[r.0 as usize], true) {
                    order.push(Found { r: *r, reach: widest, parent: None, step: name.clone() });
                    queue.push_back(*r);
                }
            }
            while let Some(r) = queue.pop_front() {
                self.each_step(r, |reach, step, to| {
                    if (widest == Reach::Internal || reach == Reach::Public) && !std::mem::replace(&mut seen[to.0 as usize], true) {
                        order.push(Found { r: to, reach: widest, parent: Some(r), step: step.text(&self.strings, &self.symbols) });
                        queue.push_back(to);
                    }
                });
            }
        }
        order
    }

    pub fn resolve_path(&self, path: &str) -> Option<GcRef> {
        let mut steps = path.split(SEPARATOR);
        let first = steps.next()?;
        let mut at = self.path_roots().into_iter().find(|(name, _)| name == first)?.1;
        let mut walker = Walker::default();
        for step in steps {
            at = walker.step(self, at, step)?;
        }
        Some(at)
    }

    /// Everything that exists now is the first group. Call this once, after booting.
    pub fn mark_boot(&mut self) {
        let objects = self.search(&self.path_roots()).into_iter().map(|o| Some((o.r, o.reach))).collect();
        self.heap.boot_groups.clear();
        self.heap.push_boot_group("start".to_string(), objects);
    }

    /// Add what a realm consists of that was just made.
    pub(crate) fn add_realm_group(&mut self, realm: usize) {
        if self.heap.boot_groups.is_empty() {
            return;
        }
        let known = self.heap.known_boot_objects();
        let found = self.search(&realm_roots(realm, &self.realms[realm]));
        // It shares some functions with the main realm, which lead to everything there. The scripts have no object in it yet.
        let own = |r: GcRef| !known.contains_key(&r);
        let mut reached: HashSet<GcRef> = HashSet::new();
        let mut objects = Vec::new();
        for o in &found {
            if own(o.r) && o.parent.is_none_or(|p| reached.contains(&p)) {
                reached.insert(o.r);
                objects.push(Some((o.r, o.reach)));
            }
        }
        self.heap.push_boot_group(in_realm(realm, REALM), objects);
    }

    /// The groups after the first one, in the order in which they were made
    pub fn boot_group_names(&self) -> Vec<&str> {
        self.heap.boot_groups.iter().skip(1).map(|g| g.name.as_str()).collect()
    }

    /// Make groups in a new VM, and describe it.
    pub fn describe_new(&mut self, groups: &str) -> Res<Vec<u8>> {
        for (i, group) in groups.lines().enumerate() {
            // One can load another
            if self.boot_group_names().get(i) != Some(&group) && !self.load_boot_group(group) {
                return Err(format!("There is no {group}"));
            }
        }
        self.reference()
    }

    fn reference(&mut self) -> Res<Vec<u8>> {
        let numbers = self.heap.boot_numbers();
        let count = self.heap.boot_groups.iter().map(|g| g.objects.len()).sum();
        let mut objects: Vec<Option<ReferenceObject>> = (0..count).map(|_| None).collect();
        for Found { r, parent, step, reach: _ } in self.search(&self.path_roots()) {
            let Some(number) = numbers[r.0 as usize].checked_sub(1) else { continue };
            let parent = match parent.map(|p| numbers[p.0 as usize]) {
                Some(0) => return Err(format!("A built-in is only reachable over an unknown object: {step}")),
                parent => parent.map(|n| n - 1),
            };
            let summary = summarize(&self.heap, r, &self.strings, &numbers);
            objects[number as usize] = Some(ReferenceObject { parent, step, summary });
        }
        let groups = self.heap.boot_groups.iter().map(|g| (g.name.clone(), g.objects.len() as u32)).collect();
        // Some are only used while a group is made
        let gone = || ReferenceObject { parent: None, step: String::new(), summary: Summary { kind: u8::MAX, ..Summary::default() } };
        Ok(Reference { groups, objects: objects.into_iter().map(|o| o.unwrap_or_else(gone)).collect() }.encode())
    }

    /// `group:number` of each boot object
    fn boot_names(&self) -> Vec<(GcRef, String)> {
        let mut out = Vec::new();
        for group in &self.heap.boot_groups {
            for (i, entry) in group.objects.iter().enumerate() {
                if let Some((r, _)) = entry.filter(|(r, _)| self.heap.is_boot(*r)) {
                    out.push((r, format!("{}:{i}", group.name)));
                }
            }
        }
        out
    }

    /// The names of the groups, then a line for each boot object: its name and a hash of what it consists of
    pub fn boot_table(&mut self) -> String {
        let numbers = self.heap.boot_numbers();
        let groups: Vec<_> = self.heap.boot_groups.iter().map(|g| g.name.as_str()).collect();
        let mut out = groups.join(" ") + "\n";
        for (r, name) in self.boot_names() {
            let _ = writeln!(out, "{name} {:016x}", summarize(&self.heap, r, &self.strings, &numbers).hash);
        }
        out
    }

    /// A line for each boot object: its name and its path
    pub fn path_table(&self) -> String {
        let names: HashMap<GcRef, String> = self.boot_names().into_iter().collect();
        let mut paths: HashMap<GcRef, String> = HashMap::new();
        let mut out = String::new();
        for Found { r, parent, step, .. } in self.search(&self.path_roots()) {
            let path = parent.map_or(step.clone(), |p| format!("{}{SEPARATOR}{step}", paths[&p]));
            if let Some(name) = names.get(&r) {
                let _ = writeln!(out, "{name} {path}");
            }
            paths.insert(r, path);
        }
        out
    }

    /// The fields of a boot object, with a description of the content of each
    pub fn field_table(&mut self, name: &str) -> String {
        let numbers = self.heap.boot_numbers();
        let Some((r, _)) = self.boot_names().into_iter().find(|n| n.1 == name) else { return String::new() };
        let mut out = String::new();
        self.heap.each_field(r, &mut |_: Reach, step: Step, content: Content| {
            let content = match content {
                Content::Raw(n) => n,
                Content::Value(v) => hash_value(v, &self.heap, &self.strings, &numbers),
            };
            let _ = writeln!(out, "{}\t{content:x}", step.text(&self.strings, &self.symbols));
        });
        out
    }

    /// The name of the boot object at a path
    pub fn boot_name_at(&self, path: &str) -> String {
        let found = self.resolve_path(path);
        self.boot_names().into_iter().find(|(r, _)| Some(*r) == found).map_or(String::new(), |(_, name)| name)
    }
}
