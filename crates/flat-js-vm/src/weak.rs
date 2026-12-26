//! What `WeakMap`, `WeakSet` and `FinalizationRegistry` store.

use std::collections::{HashMap, VecDeque};

use crate::portable::codec::{load_field, portable_enum, portable_struct, save_field, Portable, Reader, Res, Writer};
use crate::value::{GcRef, JsValue};

/// Tables that are smaller are searched one by one.
const INDEX_FROM: usize = 16;

/// Values by the number of an object or a symbol. Their order cannot be observed, so it is not kept.
#[derive(Default)]
pub struct IdTable {
    entries: Vec<(u32, JsValue)>,
    /// Open addressing with linear probing: positions in `entries` plus one, or 0. At most half of it is in use.
    index: Vec<u32>,
}

impl IdTable {
    pub fn entries(&self) -> &[(u32, JsValue)] {
        &self.entries
    }

    fn home(&self, id: u32) -> usize {
        (id.wrapping_mul(0x9E37_79B9) >> (32 - self.index.len().trailing_zeros())) as usize
    }

    /// The place of `id` in `index`, or the free one where it belongs
    fn cell(&self, id: u32) -> usize {
        let mask = self.index.len() - 1;
        let mut i = self.home(id);
        while self.index[i] != 0 && self.entries[self.index[i] as usize - 1].0 != id {
            i = (i + 1) & mask;
        }
        i
    }

    fn position(&self, id: u32) -> Option<usize> {
        if self.index.is_empty() {
            return self.entries.iter().position(|e| e.0 == id);
        }
        (self.index[self.cell(id)] as usize).checked_sub(1)
    }

    fn rebuild(&mut self) {
        self.index.clear();
        if self.entries.len() < INDEX_FROM {
            return;
        }
        self.index.resize((self.entries.len() * 4).next_power_of_two(), 0);
        for i in 0..self.entries.len() {
            let cell = self.cell(self.entries[i].0);
            self.index[cell] = i as u32 + 1;
        }
    }

    pub fn get(&self, id: u32) -> Option<JsValue> {
        self.position(id).map(|i| self.entries[i].1)
    }

    pub fn set(&mut self, id: u32, value: JsValue) {
        if let Some(i) = self.position(id) {
            self.entries[i].1 = value;
            return;
        }
        self.entries.push((id, value));
        if self.entries.len() * 2 > self.index.len() {
            self.rebuild();
        } else {
            let cell = self.cell(id);
            self.index[cell] = self.entries.len() as u32;
        }
    }

    pub fn delete(&mut self, id: u32) -> bool {
        let Some(at) = self.position(id) else { return false };
        if !self.index.is_empty() {
            // Close the gap, so that no search stops early
            let mask = self.index.len() - 1;
            let mut gap = self.cell(id);
            let mut i = gap;
            loop {
                i = (i + 1) & mask;
                if self.index[i] == 0 {
                    break;
                }
                let home = self.home(self.entries[self.index[i] as usize - 1].0);
                if (i.wrapping_sub(home) & mask) >= (i.wrapping_sub(gap) & mask) {
                    self.index[gap] = self.index[i];
                    gap = i;
                }
            }
            self.index[gap] = 0;
            let last = self.entries.len() - 1;
            if at != last {
                let cell = self.cell(self.entries[last].0);
                self.index[cell] = at as u32 + 1;
            }
        }
        self.entries.swap_remove(at);
        true
    }

    pub fn retain(&mut self, keep: impl Fn(u32) -> bool) {
        let before = self.entries.len();
        self.entries.retain(|e| keep(e.0));
        if self.entries.len() != before {
            self.rebuild();
        }
    }
}

/// The end of a list of registrations with the same token
const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Watched,
    /// The target is gone, and the callback did not run yet
    Gone,
    /// Unregistered, or called back
    Done,
}

/// An object that a `FinalizationRegistry` watches
struct Registration {
    stage: Stage,
    /// Not kept alive. `None` for a symbol, because symbols are never collected.
    target: Option<GcRef>,
    held: JsValue,
    /// An object is not kept alive
    token: JsValue,
    /// The one before with the same token
    next: u32,
}

/// The state of a `FinalizationRegistry`, an object that programs never see
pub struct Registry {
    pub callback: JsValue,
    /// In the order in which they were added
    list: Vec<Registration>,
    /// How many of `list` are done
    done: usize,
    /// The last registration with each token
    by_token: HashMap<u64, u32>,
    /// Those that are gone, in the order of the calls. Some may be done since.
    gone: VecDeque<u32>,
}

portable_enum! {
    Stage { 0 Watched, 1 Gone, 2 Done }
}
portable_struct! {
    Registration { stage, target, held, token, next }
}

impl Portable for Registry {
    fn save(&self, w: &mut Writer) {
        let Registry { callback, list, done, by_token: _, gone } = self;
        callback.save(w);
        list.len().save(w);
        for r in list {
            // The number of an object that is gone can belong to another one now
            Registration { target: r.target.filter(|_| r.stage == Stage::Watched), next: NONE, ..*r }.save(w);
        }
        done.save(w);
        gone.save(w);
    }
    fn load(r: &mut Reader) -> Res<Self> {
        let callback = Portable::load(r)?;
        let count = usize::load(r)?;
        let list = (0..count).map(|_| Registration::load(r)).collect::<Res<_>>()?;
        let mut registry = Registry { callback, list, done: Portable::load(r)?, by_token: HashMap::new(), gone: Portable::load(r)? };
        (0..count).for_each(|at| registry.link(at));
        if registry.gone.iter().any(|&at| at as usize >= count) { crate::portable::codec::damaged() } else { Ok(registry) }
    }
}

impl Registry {
    pub fn new(callback: JsValue) -> Self {
        Registry { callback, list: Vec::new(), done: 0, by_token: HashMap::new(), gone: VecDeque::new() }
    }

    pub fn register(&mut self, target: JsValue, held: JsValue, token: JsValue) {
        self.list.push(Registration { stage: Stage::Watched, target: target.as_obj(), held, token, next: NONE });
        self.link(self.list.len() - 1);
    }

    /// Make a registration known under its token.
    fn link(&mut self, at: usize) {
        let token = self.list[at].token;
        if !token.is_undefined() {
            self.list[at].next = self.by_token.insert(token.0, at as u32).unwrap_or(NONE);
        }
    }

    pub fn unregister(&mut self, token: JsValue) -> bool {
        let Some(mut at) = self.by_token.remove(&token.0) else { return false };
        let (mut steps, done) = (0, self.done);
        while at != NONE {
            let next = self.list[at as usize].next;
            self.finish(at as usize);
            at = next;
            steps += 1;
        }
        crate::limits::scan(steps);
        let found = self.done != done;
        self.tidy();
        found
    }

    fn finish(&mut self, at: usize) {
        let r = &mut self.list[at];
        if r.stage != Stage::Done {
            r.stage = Stage::Done;
            r.held = JsValue::UNDEFINED;
            self.done += 1;
        }
    }

    /// Drop those that are done once they are more than half, so that each one costs the same on average.
    fn tidy(&mut self) {
        if self.done * 2 <= self.list.len() {
            return;
        }
        let mut places = Vec::with_capacity(self.list.len());
        let mut kept = 0;
        for r in &self.list {
            places.push(if r.stage == Stage::Done { NONE } else { kept });
            kept += u32::from(r.stage != Stage::Done);
        }
        self.gone = self.gone.iter().map(|&at| places[at as usize]).filter(|&at| at != NONE).collect();
        self.list.retain(|r| r.stage != Stage::Done);
        self.list.shrink_to(self.list.len() * 2);
        self.done = 0;
        self.by_token = HashMap::new();
        for at in 0..self.list.len() {
            self.list[at].next = NONE;
            self.link(at);
        }
    }

    pub fn held(&self) -> impl Iterator<Item = JsValue> + '_ {
        self.list.iter().map(|r| r.held)
    }

    /// Forget the objects that the collector is about to free. Returns whether the callback has to run.
    pub fn sweep(&mut self, is_live: impl Fn(GcRef) -> bool) -> bool {
        for (at, r) in self.list.iter_mut().enumerate() {
            if r.token.as_obj().is_some_and(|token| !is_live(token)) {
                // Another object can get the same number
                self.by_token.remove(&r.token.0);
                r.token = JsValue::UNDEFINED;
            }
            if r.stage == Stage::Watched && r.target.is_some_and(|target| !is_live(target)) {
                r.stage = Stage::Gone;
                self.gone.push_back(at as u32);
            }
        }
        !self.gone.is_empty()
    }

    pub fn next_gone(&mut self) -> Option<JsValue> {
        while let Some(at) = self.gone.pop_front() {
            let r = &self.list[at as usize];
            if r.stage == Stage::Gone {
                let held = r.held;
                self.finish(at as usize);
                self.tidy();
                return Some(held);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_table_agrees_with_a_map() {
        let (mut table, mut map) = (IdTable::default(), std::collections::HashMap::new());
        let mut x = 1u32;
        for step in 0..60_000u32 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            // Grows and shrinks in turn
            let id = (x >> 8) % 700;
            if (x >> 28) < if step / 5000 % 2 == 0 { 11 } else { 4 } {
                table.set(id, JsValue::from_i32(step as i32));
                map.insert(id, step as i32);
            } else {
                assert_eq!(table.delete(id), map.remove(&id).is_some());
            }
            if step % 997 == 0 {
                table.retain(|id| id % 5 != 0);
                map.retain(|id, _| id % 5 != 0);
            }
            let probe = (x >> 12) % 700;
            assert_eq!(table.get(probe).map(|v| v.0), map.get(&probe).map(|&v| JsValue::from_i32(v).0));
            assert_eq!(table.entries().len(), map.len());
        }
    }

    #[test]
    fn a_registry_agrees_with_a_plain_list() {
        let object = |id: u32| JsValue::from_obj(GcRef(id));
        let mut registry = Registry::new(JsValue::UNDEFINED);
        // Target, held value and token of those that are watched, and of those that are gone
        let (mut watched, mut gone): (Vec<(u32, i32, Option<u32>)>, Vec<(u32, i32, Option<u32>)>) = Default::default();
        let mut x = 1u32;
        for step in 0..60_000 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let (target, token) = ((x >> 8) % 300, (x >> 17) % 200);
            match (x >> 28) + if step / 5000 % 2 == 0 { 0 } else { 4 } {
                0..=7 => {
                    let token = (token % 7 != 0).then_some(1000 + token);
                    registry.register(object(target), JsValue::from_i32(step), token.map_or(JsValue::UNDEFINED, object));
                    watched.push((target, step, token));
                }
                8..=15 => {
                    let before = watched.len() + gone.len();
                    watched.retain(|w| w.2 != Some(1000 + token));
                    gone.retain(|w| w.2 != Some(1000 + token));
                    assert_eq!(registry.unregister(object(1000 + token)), watched.len() + gone.len() != before);
                }
                _ => {
                    let next = (!gone.is_empty()).then(|| JsValue::from_i32(gone.remove(0).1).0);
                    assert_eq!(registry.next_gone().map(|v| v.0), next);
                }
            }
            if step % 97 == 0 {
                let is_live = |id: u32| id % 23 != x % 23;
                for w in watched.iter_mut().chain(&mut gone) {
                    w.2 = w.2.filter(|&token| is_live(token));
                }
                gone.extend(watched.iter().filter(|w| !is_live(w.0)));
                watched.retain(|w| is_live(w.0));
                registry.sweep(|r| is_live(r.0));
            }
            assert_eq!(registry.list.len() - registry.done, watched.len() + gone.len());
        }
    }
}
