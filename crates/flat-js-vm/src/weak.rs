//! What `WeakMap`, `WeakSet` and `FinalizationRegistry` store.

use std::collections::VecDeque;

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

/// An object that a `FinalizationRegistry` watches
pub struct Watched {
    /// Not kept alive. `None` for a symbol, because symbols are never collected.
    target: Option<GcRef>,
    held: JsValue,
    /// An object is not kept alive
    token: JsValue,
}

/// The state of a `FinalizationRegistry`, an object that programs never see
pub struct Registry {
    pub callback: JsValue,
    watched: Vec<Watched>,
    /// Those whose target is gone, and whose callback did not run yet
    gone: VecDeque<Watched>,
}

impl Registry {
    pub fn new(callback: JsValue) -> Self {
        Registry { callback, watched: Vec::new(), gone: VecDeque::new() }
    }

    pub fn register(&mut self, target: JsValue, held: JsValue, token: JsValue) {
        self.watched.push(Watched { target: target.as_obj(), held, token });
    }

    pub fn unregister(&mut self, token: JsValue) -> bool {
        let before = self.watched.len() + self.gone.len();
        crate::limits::scan(before);
        self.watched.retain(|w| w.token.0 != token.0);
        self.gone.retain(|w| w.token.0 != token.0);
        self.watched.len() + self.gone.len() != before
    }

    pub fn held(&self) -> impl Iterator<Item = JsValue> + '_ {
        self.watched.iter().chain(&self.gone).map(|w| w.held)
    }

    /// Forget the objects that the collector is about to free. Returns whether the callback has to run.
    pub fn sweep(&mut self, is_live: impl Fn(GcRef) -> bool) -> bool {
        for w in self.watched.iter_mut().chain(&mut self.gone) {
            if w.token.as_obj().is_some_and(|r| !is_live(r)) {
                w.token = JsValue::UNDEFINED;
            }
        }
        if self.watched.iter().any(|w| w.target.is_some_and(|r| !is_live(r))) {
            let (keep, gone): (Vec<_>, Vec<_>) = self.watched.drain(..).partition(|w| w.target.is_none_or(&is_live));
            self.watched = keep;
            self.gone.extend(gone);
        }
        !self.gone.is_empty()
    }

    pub fn next_gone(&mut self) -> Option<JsValue> {
        self.gone.pop_front().map(|w| w.held)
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
}
