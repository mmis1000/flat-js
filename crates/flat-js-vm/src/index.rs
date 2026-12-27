//! Finds entries of ordered lists by key: the properties of objects, and the content of `Map` and `Set`.

use crate::bigint::JsBigInt;
use crate::heap::{PropDesc, PropKey};
use crate::portable::codec::{Portable, Reader, Res, Writer};
use crate::value::{JsValue, StrRef};

/// Shorter lists are searched one by one.
const TABLE_FROM: usize = 9;
/// Objects with fewer properties have no index at all.
const INDEX_FROM: usize = 17;

fn mix(bits: u64) -> u32 {
    ((bits ^ (bits >> 32)).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) as u32
}

/// Equal keys of a `Map` have the same hash. Objects and strings are equal if their references are, but the text of a
/// BigInt counts, so `big` has to look it up.
pub fn hash_value<'a>(key: JsValue, big: impl FnOnce() -> Option<&'a JsBigInt>) -> u32 {
    if key.is_number() {
        // An integer has the same hash as a double. -0 becomes +0.
        let n = key.to_f64() + 0.0;
        return if n.is_nan() { 0 } else { mix(n.to_bits()) };
    }
    if key.is_bigint() {
        if let Some(b) = big() {
            return b.limbs.iter().fold(b.neg as u32, |hash, &limb| mix(u64::from(hash) << 32 | u64::from(limb)));
        }
    }
    mix(key.0)
}

fn hash_key(key: PropKey) -> u32 {
    match key {
        PropKey::Str(s) => mix(u64::from(s.0)),
        PropKey::Sym(id) => mix(u64::from(id) | 1 << 40),
    }
}

/// The hashes of the entries of a list, and where to find them
#[derive(Clone, Default)]
pub struct Index {
    hashes: Vec<u32>,
    /// Open addressing with linear probing: positions plus one, or 0. At most three quarters are in use. Deleted entries
    /// stay until the list is compacted.
    table: Vec<u32>,
}

impl Index {
    /// The position of the entry that has this hash and passes `is_equal`
    #[inline]
    pub fn find(&self, hash: u32, is_equal: impl Fn(usize) -> bool) -> Option<usize> {
        if self.table.is_empty() {
            return (0..self.hashes.len()).find(|&i| self.hashes[i] == hash && is_equal(i));
        }
        let mask = self.table.len() - 1;
        let start = hash as usize & mask;
        let mut probes = 0;
        loop {
            let i = (self.table[(start + probes) & mask] as usize).wrapping_sub(1);
            if i == usize::MAX || self.hashes[i] == hash && is_equal(i) {
                // A script can choose keys that collide
                crate::limits::scan(probes);
                return (i != usize::MAX).then_some(i);
            }
            probes += 1;
        }
    }

    /// Add the hash of the entry at the end of the list.
    pub fn push(&mut self, hash: u32) {
        self.hashes.push(hash);
        let len = self.hashes.len();
        if len >= TABLE_FROM {
            if len * 4 > self.table.len() * 3 {
                self.rebuild();
            } else {
                self.insert(len - 1);
            }
        }
    }

    fn insert(&mut self, position: usize) {
        let mask = self.table.len() - 1;
        let mut cell = self.hashes[position] as usize & mask;
        let mut probes = 0;
        while self.table[cell] != 0 {
            cell = (cell + 1) & mask;
            probes += 1;
        }
        crate::limits::scan(probes);
        self.table[cell] = position as u32 + 1;
    }

    fn rebuild(&mut self) {
        self.table.clear();
        let len = self.hashes.len();
        if len < TABLE_FROM {
            return;
        }
        crate::limits::scan(len);
        self.table.resize((len * 2).next_power_of_two(), 0);
        (0..len).for_each(|i| self.insert(i));
    }

    /// Only keep some entries.
    pub fn retain(&mut self, keep: impl Fn(usize) -> bool) {
        let mut i = 0;
        self.hashes.retain(|_| {
            i += 1;
            keep(i - 1)
        });
        self.rebuild();
    }

    pub fn clear(&mut self) {
        self.hashes.clear();
        self.table.clear();
    }
}

/// A set of property names
#[derive(Default)]
pub struct Names {
    list: Vec<StrRef>,
    index: Index,
}

impl Names {
    /// False if the name was there already.
    pub fn insert(&mut self, name: StrRef) -> bool {
        let hash = mix(u64::from(name.0));
        let is_new = self.index.find(hash, |i| self.list[i] == name).is_none();
        if is_new {
            self.list.push(name);
            self.index.push(hash);
        }
        is_new
    }
}

/// What a `Map` or `Set` has in its list
pub trait Entry: Copy {
    const DELETED: Self;
    fn key(&self) -> JsValue;
}

impl Entry for JsValue {
    const DELETED: Self = JsValue::EMPTY;
    fn key(&self) -> JsValue {
        *self
    }
}

impl Entry for (JsValue, JsValue) {
    const DELETED: Self = (JsValue::EMPTY, JsValue::UNDEFINED);
    fn key(&self) -> JsValue {
        self.0
    }
}

/// The content of a `Map` or `Set` in the order in which it was added
#[derive(Default)]
pub struct Entries<E> {
    list: Vec<E>,
    index: Index,
    /// Number of deleted entries that are still in the list
    deleted: usize,
    /// All entries before this one are deleted. Without it, a queue would search for its first entry again and again.
    first: usize,
    /// Upper bound on the number of unfinished iterators. They remember positions, so the list stays as it is.
    pub iters: usize,
}

/// Deleted entries are kept, because iterators remember positions. `rebuild` has to follow once all objects are there.
impl<E: Entry + Portable> Portable for Entries<E> {
    fn save(&self, w: &mut Writer) {
        self.list.save(w);
        self.iters.save(w);
    }
    fn load(r: &mut Reader) -> Res<Self> {
        Ok(Entries { list: Portable::load(r)?, iters: Portable::load(r)?, ..Entries::new() })
    }
}

impl<E: Entry> Entries<E> {
    /// Build everything that follows from the list.
    pub fn rebuild(&mut self, hash: impl Fn(JsValue) -> u32) {
        self.index.clear();
        self.list.iter().for_each(|e| self.index.push(hash(e.key())));
        self.deleted = self.list.iter().filter(|e| e.key().is_empty()).count();
        self.first = self.list.iter().take_while(|e| e.key().is_empty()).count();
    }

    pub fn new() -> Self {
        Self { list: Vec::new(), index: Index::default(), deleted: 0, first: 0, iters: 0 }
    }

    pub fn len(&self) -> usize {
        self.list.len() - self.deleted
    }

    /// Positions are below this number.
    pub fn end(&self) -> usize {
        self.list.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = E> + '_ {
        self.list[self.first..].iter().copied().filter(|e| !e.key().is_empty())
    }

    /// Each live entry with the hash already computed for its key.
    pub fn hashed(&self) -> impl Iterator<Item = (E, u32)> + '_ {
        self.list[self.first..].iter().copied().zip(self.index.hashes[self.first..].iter().copied())
            .filter(|(entry, _)| !entry.key().is_empty())
    }

    /// The first entry that is there at this position or behind it
    pub fn next(&self, position: usize) -> Option<(usize, E)> {
        (position.max(self.first)..self.list.len()).map(|i| (i, self.list[i])).find(|(_, e)| !e.key().is_empty())
    }

    pub fn find(&self, hash: u32, is_key: impl Fn(JsValue) -> bool) -> Option<usize> {
        self.index.find(hash, |i| is_key(self.list[i].key()))
    }

    pub fn at(&self, position: usize) -> E {
        self.list[position]
    }

    pub fn replace(&mut self, position: usize, entry: E) {
        self.list[position] = entry;
    }

    /// Add an entry whose key is not there yet.
    pub fn push(&mut self, entry: E, hash: u32) {
        self.list.push(entry);
        self.index.push(hash);
    }

    pub fn delete(&mut self, position: usize) {
        self.list[position] = E::DELETED;
        self.deleted += 1;
        while self.list.get(self.first).is_some_and(|e| e.key().is_empty()) {
            self.first += 1;
        }
        self.tidy();
    }

    /// Drop deleted entries if there are many, and if nothing remembers positions.
    pub fn tidy(&mut self) {
        if self.iters == 0 && self.deleted * 2 >= self.list.len() {
            self.compact();
        }
    }

    pub fn compact(&mut self) {
        if self.deleted > 0 {
            self.index.retain(|i| !self.list[i].key().is_empty());
            self.list.retain(|e| !e.key().is_empty());
            self.deleted = 0;
            self.first = 0;
        }
    }

    /// Whether to compact in spite of iterators, which means to walk the whole heap with this many slots
    pub fn has_much_garbage(&self, slots: usize) -> bool {
        self.deleted > 64 && self.deleted * 2 > self.list.len() && self.deleted > slots / 16
    }

    pub fn clear(&mut self) {
        if self.iters == 0 {
            self.list.clear();
            self.index.clear();
            self.deleted = 0;
            self.first = 0;
        } else {
            self.list.fill(E::DELETED);
            self.deleted = self.list.len();
            self.first = self.deleted;
        }
    }
}

/// The key of a deleted property. There is no symbol with this number.
const DELETED: PropKey = PropKey::Sym(u32::MAX);

#[derive(Clone)]
struct PropIndex {
    index: Index,
    /// Number of deleted properties that are still in the list
    deleted: usize,
}

/// Properties in the order in which they were added
#[derive(Clone, Default)]
pub struct PropList {
    list: Vec<(PropKey, PropDesc)>,
    index: Option<Box<PropIndex>>,
}

impl PropList {
    pub const fn new() -> Self {
        Self { list: Vec::new(), index: None }
    }

    pub fn with_capacity(count: usize) -> Self {
        Self { list: Vec::with_capacity(count), index: None }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.list.len() - self.index.as_ref().map_or(0, |x| x.deleted)
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = &(PropKey, PropDesc)> + '_ {
        self.list.iter().filter(|(k, _)| *k != DELETED)
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&PropKey, &mut PropDesc)> + '_ {
        self.list.iter_mut().map(|(k, d)| (&*k, d)).filter(|(k, _)| **k != DELETED)
    }

    /// Where a property is. It moves when others are deleted.
    #[inline(always)]
    pub fn position(&self, key: PropKey) -> Option<usize> {
        match &self.index {
            None => self.list.iter().position(|(k, _)| *k == key),
            Some(x) => x.index.find(hash_key(key), |i| self.list[i].0 == key),
        }
    }

    #[inline]
    pub fn at(&self, position: usize) -> Option<&(PropKey, PropDesc)> {
        self.list.get(position)
    }

    #[inline]
    pub fn get(&self, key: PropKey) -> Option<&PropDesc> {
        self.position(key).map(|i| &self.list[i].1)
    }

    #[inline]
    pub fn get_mut(&mut self, key: PropKey) -> Option<&mut PropDesc> {
        self.position(key).map(|i| &mut self.list[i].1)
    }

    /// A position can be shared across objects with the same keys in the same order.
    /// Always check the current key and read the current descriptor, even after a hit.
    #[inline]
    fn hinted_position(&self, name: StrRef, hint: &mut u32) -> Option<usize> {
        let key = PropKey::Str(name);
        if self.list.get(*hint as usize).is_some_and(|p| p.0 == key) {
            return Some(*hint as usize);
        }
        let i = self.position(key)?;
        *hint = i as u32;
        Some(i)
    }

    #[inline]
    pub fn get_hinted(&self, name: StrRef, hint: &mut u32) -> Option<&PropDesc> {
        self.hinted_position(name, hint).map(|i| &self.list[i].1)
    }

    #[inline]
    pub fn get_hinted_mut(&mut self, name: StrRef, hint: &mut u32) -> Option<&mut PropDesc> {
        let i = self.hinted_position(name, hint)?;
        Some(&mut self.list[i].1)
    }

    pub fn first(&self) -> Option<&PropDesc> {
        self.list.first().map(|p| &p.1)
    }

    pub fn first_mut(&mut self) -> Option<&mut PropDesc> {
        self.list.first_mut().map(|p| &mut p.1)
    }

    /// Add a property that is not there yet.
    #[inline]
    pub fn push(&mut self, (key, desc): (PropKey, PropDesc)) {
        self.list.push((key, desc));
        if let Some(x) = &mut self.index {
            x.index.push(hash_key(key));
        } else if self.list.len() >= INDEX_FROM {
            self.build_index();
        }
    }

    #[cold]
    fn build_index(&mut self) {
        let mut index = Index { hashes: Vec::with_capacity(self.list.len()), table: Vec::new() };
        self.list.iter().for_each(|(k, _)| index.push(hash_key(*k)));
        self.index = Some(Box::new(PropIndex { index, deleted: 0 }));
    }

    pub fn remove(&mut self, position: usize) {
        let Some(x) = &mut self.index else {
            self.list.remove(position);
            return;
        };
        self.list[position] = (DELETED, PropDesc::data(JsValue::UNDEFINED));
        x.deleted += 1;
        if x.deleted * 2 > self.list.len() {
            self.retain(|_| true);
        }
    }

    pub fn retain(&mut self, keep: impl Fn(&PropKey) -> bool) {
        let keep = |k: &PropKey| *k != DELETED && keep(k);
        if let Some(x) = &mut self.index {
            x.index.retain(|i| keep(&self.list[i].0));
            x.deleted = 0;
        }
        self.list.retain(|(k, _)| keep(k));
        if self.list.len() * 2 < INDEX_FROM {
            self.index = None;
        }
    }
}

/// The keys must differ.
impl FromIterator<(PropKey, PropDesc)> for PropList {
    fn from_iter<I: IntoIterator<Item = (PropKey, PropDesc)>>(props: I) -> Self {
        let mut list = PropList { list: props.into_iter().collect(), index: None };
        if list.list.len() >= INDEX_FROM {
            list.build_index();
        }
        list
    }
}

impl IntoIterator for PropList {
    type Item = (PropKey, PropDesc);
    type IntoIter = core::iter::Filter<std::vec::IntoIter<(PropKey, PropDesc)>, fn(&(PropKey, PropDesc)) -> bool>;

    fn into_iter(self) -> Self::IntoIter {
        self.list.into_iter().filter(|(k, _)| *k != DELETED)
    }
}

impl<'a> IntoIterator for &'a PropList {
    type Item = &'a (PropKey, PropDesc);
    type IntoIter = core::iter::Filter<core::slice::Iter<'a, (PropKey, PropDesc)>, fn(&&'a (PropKey, PropDesc)) -> bool>;

    fn into_iter(self) -> Self::IntoIter {
        self.list.iter().filter(|(k, _)| *k != DELETED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::PropKind;

    /// Compare with a plain list, for lists that grow and shrink again.
    #[test]
    fn a_prop_list_agrees_with_a_plain_list() {
        let mut random = 7u32;
        let mut next = |n: u32| {
            random = random.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (random >> 8) % n
        };
        let (mut props, mut plain) = (PropList::new(), Vec::<(PropKey, i32)>::new());
        for step in 0..60_000 {
            // Mostly adds, then mostly deletes
            let adds = if step / 2000 % 2 == 0 { 7 } else { 2 };
            let id = next(300);
            let key = if id % 5 == 0 { PropKey::Sym(id) } else { PropKey::Str(StrRef(id)) };
            let at = plain.iter().position(|(k, _)| *k == key);
            assert_eq!(props.get(key).is_some(), at.is_some());
            if next(10) < adds {
                let desc = PropDesc::data(JsValue::from_i32(step));
                match at {
                    Some(i) => {
                        plain[i].1 = step;
                        *props.get_mut(key).unwrap() = desc;
                    }
                    None => {
                        plain.push((key, step));
                        props.push((key, desc));
                    }
                }
            } else if let Some(i) = at {
                plain.remove(i);
                props.remove(props.position(key).unwrap());
            }
            if step % 1999 == 0 {
                plain.retain(|(k, _)| !matches!(k, PropKey::Str(s) if s.0 % 7 == 0));
                props.retain(|k| !matches!(k, PropKey::Str(s) if s.0 % 7 == 0));
            }
            assert_eq!(props.len(), plain.len());
            if step % 16 == 0 {
                let list: Vec<_> = props.iter().map(|(k, d)| match d.kind {
                    PropKind::Data { value, .. } => (*k, value.to_f64() as i32),
                    _ => unreachable!(),
                }).collect();
                assert_eq!(list, plain);
            }
        }
    }
}
