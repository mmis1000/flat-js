//! Managed linear-memory heap with custom arena mark-and-sweep GC,
//! ephemeron (`WeakMap`) fixpoint tracing, full JS objects/prototypes/accessors,
//! and WTF-16 / Latin-1 interned strings.

use std::cell::{Cell, OnceCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;

use crate::builtins::same_value_zero_heap;
use crate::index::{hash_value, Entries, Entry};
use crate::weak::{IdTable, Registry};

pub(crate) mod fields;
mod schema;
mod shapes;

pub use crate::index::PropList;
pub use shapes::ObjectProps;
pub(crate) use shapes::FieldLayout;

use crate::bigint::JsBigInt;
use crate::value::{GcRef, JsValue, StrRef};
use crate::vm::{ClassInitItem, CompiledProgram};

/// Property key: either an interned string (`StrRef`) or a `Symbol` ID (`u32`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PropKey {
    Str(StrRef),
    Sym(u32),
}

// Well-known Symbol IDs (pre-populated in every `SymbolTable`)
pub const SYM_ITERATOR: u32 = 0;
pub const SYM_TO_PRIMITIVE: u32 = 1;
pub const SYM_TO_STRING_TAG: u32 = 2;
pub const SYM_HAS_INSTANCE: u32 = 3;
pub const SYM_UNSCOPABLES: u32 = 4;
pub const SYM_ASYNC_ITERATOR: u32 = 5;
pub const SYM_SPECIES: u32 = 6;
pub const SYM_IS_CONCAT_SPREADABLE: u32 = 7;
pub const SYM_MATCH: u32 = 8;
pub const SYM_REPLACE: u32 = 9;
pub const SYM_SEARCH: u32 = 10;
pub const SYM_SPLIT: u32 = 11;
pub const SYM_DISPOSE: u32 = 12;
pub const SYM_ASYNC_DISPOSE: u32 = 13;
pub const SYM_METADATA: u32 = 14;
pub const SYM_MATCH_ALL: u32 = 15;
pub const LAST_WELL_KNOWN_SYMBOL: u32 = SYM_MATCH_ALL;

pub struct SymbolTable {
    pub(crate) descriptions: Vec<Option<StrRef>>,
    pub(crate) global_registry: HashMap<StrRef, u32>,
}

impl SymbolTable {
    pub fn new(strings: &mut StringPool) -> Self {
        let mut t = Self {
            descriptions: Vec::with_capacity(16),
            global_registry: HashMap::new(),
        };
        let well_known = [
            "Symbol.iterator",
            "Symbol.toPrimitive",
            "Symbol.toStringTag",
            "Symbol.hasInstance",
            "Symbol.unscopables",
            "Symbol.asyncIterator",
            "Symbol.species",
            "Symbol.isConcatSpreadable",
            "Symbol.match",
            "Symbol.replace",
            "Symbol.search",
            "Symbol.split",
            "Symbol.dispose",
            "Symbol.asyncDispose",
            "Symbol.metadata",
            "Symbol.matchAll",
        ];
        for name in well_known {
            let sr = strings.intern_str(name);
            t.descriptions.push(Some(sr));
        }
        t
    }

    pub fn create(&mut self, desc: Option<StrRef>) -> u32 {
        let id = self.descriptions.len() as u32;
        self.descriptions.push(desc);
        id
    }

    pub fn sym_for(&mut self, key: StrRef) -> u32 {
        if let Some(&id) = self.global_registry.get(&key) {
            return id;
        }
        let id = self.create(Some(key));
        self.global_registry.insert(key, id);
        id
    }

    pub fn key_for(&self, id: u32) -> Option<StrRef> {
        // The key is also the description
        self.description(id).filter(|key| self.global_registry.get(key) == Some(&id))
    }

    pub fn description(&self, id: u32) -> Option<StrRef> {
        self.descriptions.get(id as usize).copied().flatten()
    }
}

/// WTF-16 string with a Latin-1 / ASCII compact fast path.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum JsString {
    Latin1(Vec<u8>),
    Utf16(Vec<u16>),
}

impl JsString {
    pub fn from_utf16(units: &[u16]) -> Self {
        if units.iter().all(|&u| u <= 0xFF) {
            JsString::Latin1(units.iter().map(|&u| u as u8).collect())
        } else {
            JsString::Utf16(units.to_vec())
        }
    }

    pub fn from_str_slice(s: &str) -> Self {
        if s.is_ascii() {
            JsString::Latin1(s.as_bytes().to_vec())
        } else {
            let units: Vec<u16> = s.encode_utf16().collect();
            Self::from_utf16(&units)
        }
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        match self {
            JsString::Latin1(b) => b.is_empty(),
            JsString::Utf16(u) => u.is_empty(),
        }
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        match self {
            JsString::Latin1(b) => b.len(),
            JsString::Utf16(u) => u.len(),
        }
    }

    pub(crate) fn push_latin1(&mut self, bytes: &[u8]) {
        match self {
            Self::Latin1(out) => out.extend_from_slice(bytes),
            Self::Utf16(out) => out.extend(bytes.iter().copied().map(u16::from)),
        }
    }

    pub(crate) fn push_string(&mut self, piece: &Self) {
        match piece {
            Self::Latin1(bytes) => self.push_latin1(bytes),
            Self::Utf16(units) => {
                if let Self::Latin1(bytes) = self {
                    *self = Self::Utf16(bytes.iter().copied().map(u16::from).collect());
                }
                if let Self::Utf16(out) = self {
                    out.extend_from_slice(units);
                }
            }
        }
    }

    pub fn code_unit_at(&self, idx: usize) -> Option<u16> {
        match self {
            JsString::Latin1(b) => b.get(idx).map(|&c| c as u16),
            JsString::Utf16(u) => u.get(idx).copied(),
        }
    }

    /// The array index this string is the canonical form of.
    pub fn array_index(&self) -> Option<usize> {
        let JsString::Latin1(b) = self else { return None };
        if b.is_empty() || b.len() > 10 || (b[0] == b'0' && b.len() > 1) || !b.iter().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let n = b.iter().fold(0u64, |n, &c| n * 10 + (c - b'0') as u64);
        (n < u32::MAX as u64).then_some(n as usize)
    }

    pub fn to_utf16(&self) -> Vec<u16> {
        match self {
            JsString::Latin1(b) => b.iter().map(|&c| c as u16).collect(),
            JsString::Utf16(u) => u.clone(),
        }
    }

    /// UTF-8, with lone surrogates encoded like other characters of three bytes (WTF-8)
    pub fn to_wtf8(&self) -> Vec<u8> {
        let JsString::Utf16(units) = self else { return self.to_rust_string().into_bytes() };
        let mut out = Vec::with_capacity(units.len() * 3);
        for c in char::decode_utf16(units.iter().copied()) {
            match c {
                Ok(c) => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
                Err(e) => {
                    let u = e.unpaired_surrogate();
                    out.extend([0xED, 0x80 | (u >> 6 & 0x3F) as u8, 0x80 | (u & 0x3F) as u8]);
                }
            }
        }
        out
    }

    pub fn to_rust_string(&self) -> String {
        match self {
            JsString::Latin1(b) => {
                if b.iter().all(|&c| c < 0x80) {
                    String::from_utf8(b.clone()).unwrap()
                } else {
                    b.iter().map(|&c| c as char).collect()
                }
            }
            JsString::Utf16(u) => String::from_utf16_lossy(u),
        }
    }

    /// Whether `part` occurs at code unit `at`, which must leave room for it.
    pub(crate) fn has_at(&self, at: usize, part: &Self) -> bool {
        match (self, part) {
            (JsString::Latin1(w), JsString::Latin1(p)) => w[at..at + p.len()] == p[..],
            (JsString::Utf16(w), JsString::Utf16(p)) => w[at..at + p.len()] == p[..],
            (JsString::Utf16(w), JsString::Latin1(p)) => w[at..].iter().zip(p).all(|(&x, &y)| x == y as u16),
            // A canonical `Utf16` part has a unit that no `Latin1` string contains.
            (JsString::Latin1(_), JsString::Utf16(_)) => false,
        }
    }

    pub fn cmp_utf16(&self, other: &Self) -> core::cmp::Ordering {
        if let (Self::Latin1(a), Self::Latin1(b)) = (self, other) {
            return a.cmp(b);
        }
        let len = self.len().min(other.len());
        for i in 0..len {
            let a = self.code_unit_at(i).unwrap();
            let b = other.code_unit_at(i).unwrap();
            if a != b {
                return a.cmp(&b);
            }
        }
        self.len().cmp(&other.len())
    }
}

const HASH_MUL: u64 = 0x9e37_79b9_7f4a_7c15;
const NIL: u32 = u32::MAX;
/// Bookkeeping bytes charged per string so many tiny strings also build GC pressure.
const STRING_OVERHEAD: usize = 48;
const MIN_STRING_GC_BYTES: usize = 8 * 1024 * 1024;
/// Longest string a program may build, in UTF-16 code units (the same limit as V8).
pub const MAX_STRING_LEN: usize = 0x1fff_ffe8;
/// Shorter concatenation results are copied right away.
const MIN_ROPE_LEN: usize = 64;
/// Ropes at least this deep may be flattened early; see `StringPool::concat`.
const MAX_ROPE_DEPTH: u32 = 1024;

/// Polynomial hash over UTF-16 code units, wrapping mod 2^64. It composes under
/// concatenation (`hash(a + b) == hash(a) * MUL^len(b) + hash(b)`), so `a + b` is
/// hashed without rescanning either operand.
#[inline]
fn hash_units<T: Copy + Into<u64>>(units: &[T]) -> u64 {
    // Expand four terms of the same polynomial so the products are independent.
    const M2: u64 = HASH_MUL.wrapping_mul(HASH_MUL);
    const M3: u64 = M2.wrapping_mul(HASH_MUL);
    const M4: u64 = M3.wrapping_mul(HASH_MUL);
    const OFFSET: u64 = M3.wrapping_add(M2).wrapping_add(HASH_MUL).wrapping_add(1);
    let (blocks, tail) = units.as_chunks::<4>();
    let mut h = 0u64;
    for &[a, b, c, d] in blocks {
        h = h.wrapping_mul(M4)
            .wrapping_add(a.into().wrapping_mul(M3))
            .wrapping_add(b.into().wrapping_mul(M2))
            .wrapping_add(c.into().wrapping_mul(HASH_MUL))
            .wrapping_add(d.into())
            .wrapping_add(OFFSET);
    }
    for &unit in tail {
        h = h.wrapping_mul(HASH_MUL).wrapping_add(unit.into() + 1);
    }
    h
}

#[inline]
fn hash_concat(a: u64, b: u64, b_len: usize) -> u64 {
    a.wrapping_mul(HASH_MUL.wrapping_pow(b_len as u32)).wrapping_add(b)
}

struct StringEntry {
    /// The text; unset for a rope that nobody has read yet.
    text: OnceCell<JsString>,
    /// The two strings this one was concatenated from. Always set while `text` is unset, and
    /// dropped by the first GC after that, so the halves are live whenever this is `Some`.
    halves: Option<(StrRef, StrRef)>,
    hash: u64,
    /// Length in UTF-16 code units.
    len: u32,
    /// Next entry in the same hash bucket.
    next: u32,
    /// Longest path to a string with text; 0 for one that never was a rope.
    depth: u32,
    /// Whether the text is `JsString::Utf16`.
    wide: bool,
    live: bool,
}

impl StringEntry {
    fn flat(s: JsString, hash: u64) -> Self {
        Self {
            halves: None,
            hash,
            len: s.len() as u32,
            next: NIL,
            depth: 0,
            wide: matches!(s, JsString::Utf16(_)),
            live: true,
            text: OnceCell::from(s),
        }
    }

    /// The halves of a rope whose text is still unset.
    #[inline(always)]
    fn unread_halves(&self) -> Option<(StrRef, StrRef)> {
        if self.text.get().is_some() { None } else { self.halves }
    }

    /// Bytes charged to GC pressure.
    fn cost(&self) -> usize {
        STRING_OVERHEAD + self.text.get().map_or(0, |_| self.text_bytes())
    }

    fn text_bytes(&self) -> usize {
        (self.len as usize) << self.wide as u32
    }
}

/// Interned string pool. Identical strings map to the same `StrRef(u32)` so `===` is O(1).
///
/// A long concatenation is stored as a rope: its hash and length follow from its halves, so it
/// is interned without copying anything, and `get` builds the text on first use. Nothing
/// outside the pool can tell a rope from any other string.
///
/// Strings are garbage collected together with the object heap: `Heap::collect` marks every
/// reachable `StrRef` and then calls `sweep`. A `StrRef` held only in a Rust local is not a
/// root, so it must not be kept across a GC safepoint.
/// How many hash buckets the string pool has at least
const MIN_BUCKETS: usize = 1024;

pub struct StringPool {
    pub(crate) patterns: crate::regexp::PatternCache,
    pub(crate) shapes: shapes::Shapes,
    entries: Vec<StringEntry>,
    marks: Vec<bool>,
    /// Hash bucket heads (indices into `entries`); the length is a power of two.
    buckets: Vec<u32>,
    free_list: Vec<u32>,
    live_count: usize,
    /// A `Cell` because reading a rope allocates its text.
    live_bytes: Cell<usize>,
    gc_threshold: usize,
    /// Scratch space for `mark`.
    mark_stack: Vec<StrRef>,
    /// Entries below this index are permanent (well-known names and symbol descriptions).
    pinned: usize,
}

impl Default for StringPool {
    fn default() -> Self {
        Self {
            patterns: Default::default(),
            shapes: Default::default(),
            entries: Vec::new(),
            marks: Vec::new(),
            buckets: vec![NIL; MIN_BUCKETS],
            free_list: Vec::new(),
            live_count: 0,
            live_bytes: Cell::new(0),
            gc_threshold: MIN_STRING_GC_BYTES,
            mark_stack: Vec::new(),
            pinned: 0,
        }
    }
}

impl StringPool {
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop every string. The pinned watermark is kept: a snapshot restore reloads the
    /// same permanent strings at the same indices.
    pub fn clear(&mut self) {
        *self = Self { pinned: self.pinned, ..Self::default() };
    }

    /// Make every string interned so far permanent.
    pub fn pin_all(&mut self) {
        self.pinned = self.entries.len();
    }

    #[inline(always)]
    fn bucket_of(&self, hash: u64) -> usize {
        // The low bits of a mod 2^64 polynomial are weak, so fold the high bits in.
        let h = (hash ^ (hash >> 32)).wrapping_mul(HASH_MUL);
        (h >> 32) as usize & (self.buckets.len() - 1)
    }

    /// Find a string by hash and length; `eq` confirms the text.
    #[inline]
    fn find(&self, hash: u64, len: usize, eq: impl Fn(&StringEntry, StrRef) -> bool) -> Option<StrRef> {
        let mut i = self.buckets[self.bucket_of(hash)];
        while i != NIL {
            let e = &self.entries[i as usize];
            if e.hash == hash && e.len as usize == len && eq(e, StrRef(i)) {
                return Some(StrRef(i));
            }
            i = e.next;
        }
        None
    }

    fn link(&mut self, i: u32) {
        let b = self.bucket_of(self.entries[i as usize].hash);
        self.entries[i as usize].next = self.buckets[b];
        self.buckets[b] = i;
    }

    /// Give back the entries after the last string. Nothing refers to them.
    pub fn trim(&mut self) {
        let used = self.entries.iter().rposition(|entry| entry.live).map_or(0, |i| i + 1).max(self.pinned);
        self.entries.truncate(used);
        self.entries.shrink_to_fit();
        self.marks.truncate(used);
        self.marks.shrink_to_fit();
        self.free_list.retain(|&i| (i as usize) < used);
        self.free_list.shrink_to_fit();
        self.mark_stack = Vec::new();
        let buckets = self.live_count.next_power_of_two().max(MIN_BUCKETS);
        if buckets < self.buckets.len() {
            self.buckets = vec![NIL; buckets];
            self.relink_all();
        }
    }

    fn relink_all(&mut self) {
        self.buckets.fill(NIL);
        for i in 0..self.entries.len() {
            if self.entries[i].live {
                self.link(i as u32);
            }
        }
    }

    fn insert(&mut self, entry: StringEntry) -> StrRef {
        self.live_count += 1;
        *self.live_bytes.get_mut() += entry.cost();
        let i = if let Some(i) = self.free_list.pop() {
            self.entries[i as usize] = entry;
            i
        } else {
            self.entries.push(entry);
            self.marks.push(false);
            (self.entries.len() - 1) as u32
        };
        if self.live_count > self.buckets.len() {
            self.buckets = vec![NIL; self.buckets.len() * 2];
            self.relink_all();
        } else {
            self.link(i);
        }
        StrRef(i)
    }

    fn find_utf16(&self, units: &[u16], hash: u64) -> Option<StrRef> {
        self.find(hash, units.len(), |_, r| match self.get(r) {
            JsString::Latin1(b) => b.iter().zip(units).all(|(&x, &y)| x as u16 == y),
            JsString::Utf16(u) => u == units,
        })
    }

    pub fn intern_utf16(&mut self, units: &[u16]) -> StrRef {
        let hash = hash_units(units);
        self.find_utf16(units, hash).unwrap_or_else(|| self.insert(StringEntry::flat(JsString::from_utf16(units), hash)))
    }

    pub fn intern_str(&mut self, s: &str) -> StrRef {
        if !s.is_ascii() {
            let units: Vec<u16> = s.encode_utf16().collect();
            return self.intern_utf16(&units);
        }
        self.intern_latin1(s.as_bytes())
    }

    pub(crate) fn intern_latin1(&mut self, bytes: &[u8]) -> StrRef {
        let hash = hash_units(bytes);
        let found = self.find(hash, bytes.len(), |_, r| matches!(self.get(r), JsString::Latin1(b) if b == bytes));
        found.unwrap_or_else(|| self.insert(StringEntry::flat(JsString::Latin1(bytes.to_vec()), hash)))
    }

    /// The decimal form of `n`.
    pub fn intern_int(&mut self, n: i32) -> StrRef {
        self.intern_latin1(crate::value::decimal_i32(n, &mut [0; 11]))
    }

    /// The property name for an element. Most indices fit the allocation-free integer formatter.
    #[inline]
    pub fn intern_index(&mut self, i: usize) -> StrRef {
        if let Ok(n) = i32::try_from(i) {
            self.intern_int(n)
        } else {
            self.intern_str(&i.to_string())
        }
    }

    /// The one-unit string `unit`, if it is in the pool.
    pub fn find_unit(&self, unit: u16) -> Option<StrRef> {
        self.find_utf16(&[unit], hash_units(&[unit]))
    }

    pub fn intern_js(&mut self, s: JsString) -> StrRef {
        match s {
            JsString::Latin1(b) => {
                let hash = hash_units(&b);
                let found = self.find(hash, b.len(), |_, r| matches!(self.get(r), JsString::Latin1(x) if *x == b));
                found.unwrap_or_else(|| self.insert(StringEntry::flat(JsString::Latin1(b), hash)))
            }
            JsString::Utf16(u) => {
                let hash = hash_units(&u);
                self.find_utf16(&u, hash).unwrap_or_else(|| {
                    let text = if u.iter().all(|&c| c <= 255) {
                        JsString::Latin1(u.into_iter().map(|c| c as u8).collect())
                    } else {
                        JsString::Utf16(u)
                    };
                    self.insert(StringEntry::flat(text, hash))
                })
            }
        }
    }

    /// Puts something before and after `text`, and keeps a surrogate without its other half.
    pub fn enclose(&mut self, before: &str, text: StrRef, after: &str) -> StrRef {
        let mut units: Vec<u16> = before.encode_utf16().collect();
        units.extend(self.get(text).to_utf16());
        units.extend(after.encode_utf16());
        self.intern_utf16(&units)
    }

    /// Code units `start..end` of `s`.
    pub fn slice(&mut self, s: StrRef, start: usize, end: usize) -> StrRef {
        if start == 0 && end == self.len_of(s) {
            return s;
        }
        // A split or repeated substring search often finds a string already in the pool.
        let (text, hash) = match self.get(s) {
            JsString::Latin1(bytes) => {
                let part = &bytes[start..end];
                let hash = hash_units(part);
                if let Some(r) = self.find(hash, part.len(), |_, r| matches!(self.get(r), JsString::Latin1(b) if b == part)) {
                    return r;
                }
                (JsString::Latin1(part.to_vec()), hash)
            }
            JsString::Utf16(units) => {
                let part = &units[start..end];
                let hash = hash_units(part);
                if let Some(r) = self.find_utf16(part, hash) {
                    return r;
                }
                (JsString::from_utf16(part), hash)
            }
        };
        self.insert(StringEntry::flat(text, hash))
    }

    /// Intern `a + b`, which must not be longer than `MAX_STRING_LEN`.
    pub fn concat(&mut self, a: StrRef, b: StrRef) -> StrRef {
        let (ea, eb) = (self.entry(a), self.entry(b));
        if ea.len == 0 {
            return b;
        }
        if eb.len == 0 {
            return a;
        }
        let len = ea.len as usize + eb.len as usize;
        assert!(len <= MAX_STRING_LEN, "string too long");
        let hash = hash_concat(ea.hash, eb.hash, eb.len as usize);
        // The same concatenation is recognized without reading a possibly unread text.
        let found = self.find(hash, len, |e, r| e.halves == Some((a, b)) || self.is_concat(r, a, b));
        if let Some(r) = found {
            return r;
        }
        if len < MIN_ROPE_LEN {
            let mut text = if ea.wide || eb.wide {
                JsString::Utf16(Vec::with_capacity(len))
            } else {
                JsString::Latin1(Vec::with_capacity(len))
            };
            text.push_string(self.get(a));
            text.push_string(self.get(b));
            return self.insert(StringEntry::flat(text, hash));
        }
        let path = |e: &StringEntry| if e.text.get().is_some() { 0 } else { e.depth };
        let depth = 1 + path(ea).max(path(eb));
        let entry = StringEntry {
            text: OnceCell::new(),
            halves: Some((a, b)),
            hash,
            len: len as u32,
            next: NIL,
            depth,
            wide: ea.wide || eb.wide,
            live: true,
        };
        let r = self.insert(entry);
        // Flatten a rope of many tiny pieces, so that GC can free them and walks stay short.
        // Waiting for depth to reach a share of the length keeps the total copying linear.
        if depth >= MAX_ROPE_DEPTH.max(len as u32 / 8) {
            self.get(r);
        }
        r
    }

    /// Whether `whole`, which has the right length, reads `a + b`.
    ///
    /// Text built here is kept: a loop that grows the same string in another way comes back
    /// with the next longer one, which is then one copy away instead of a walk over all pieces.
    fn is_concat(&self, whole: StrRef, a: StrRef, b: StrRef) -> bool {
        let (w, a, b) = (self.get(whole), self.get(a), self.get(b));
        w.has_at(0, a) && w.has_at(a.len(), b)
    }

    /// Join the pieces of a rope into its text.
    fn build(&self, rope: &StringEntry) -> JsString {
        fn fill<T: Copy + Default>(
            pool: &StringPool,
            rope: &StringEntry,
            write: impl Fn(&JsString, &mut [T]),
        ) -> Vec<T> {
            let mut out = vec![T::default(); rope.len as usize];
            let mut end = out.len();
            // Back to front: the usual left-deep rope then needs no more than two pending pieces.
            let (a, b) = rope.halves.expect("string without text");
            let mut pending = vec![a, b];
            while let Some(r) = pending.pop() {
                let e = pool.entry(r);
                if let Some(s) = e.text.get() {
                    let start = end - s.len();
                    write(s, &mut out[start..end]);
                    end = start;
                } else {
                    let (a, b) = e.halves.expect("string without text");
                    pending.extend([a, b]);
                }
            }
            out
        }
        if rope.wide {
            JsString::Utf16(fill(self, rope, |s, out| match s {
                JsString::Latin1(b) => out.iter_mut().zip(b).for_each(|(o, &c)| *o = c as u16),
                JsString::Utf16(u) => out.copy_from_slice(u),
            }))
        } else {
            JsString::Latin1(fill(self, rope, |s, out| match s {
                JsString::Latin1(b) => out.copy_from_slice(b),
                JsString::Utf16(_) => unreachable!("wide piece in a narrow rope"),
            }))
        }
    }

    #[inline(always)]
    fn entry(&self, r: StrRef) -> &StringEntry {
        let e = &self.entries[r.0 as usize];
        #[cfg(any(test, debug_assertions, feature = "gc-stress"))]
        assert!(e.live, "dangling StrRef");
        e
    }

    /// The text of a string. Use `len_of` or `is_empty` if only the length matters: this
    /// has to build the text of a rope.
    #[inline(always)]
    pub fn get(&self, r: StrRef) -> &JsString {
        let e = self.entry(r);
        match e.text.get() {
            Some(s) => s,
            None => self.flatten(e),
        }
    }

    #[cold]
    #[inline(never)]
    fn flatten<'a>(&'a self, e: &'a StringEntry) -> &'a JsString {
        self.live_bytes.set(self.live_bytes.get() + e.text_bytes());
        e.text.get_or_init(|| self.build(e))
    }

    /// Length in UTF-16 code units.
    #[inline(always)]
    pub fn len_of(&self, r: StrRef) -> usize {
        self.entry(r).len as usize
    }

    #[inline(always)]
    /// Equal strings have the same hash in every VM.
    pub fn hash_of(&self, r: StrRef) -> u64 {
        self.entry(r).hash
    }

    /// The two strings of which this one consists, if nobody has read it yet
    pub fn unread_halves(&self, r: StrRef) -> Option<(StrRef, StrRef)> {
        self.entry(r).unread_halves()
    }

    pub fn is_empty(&self, r: StrRef) -> bool {
        self.len_of(r) == 0
    }

    /// Number of live strings.
    pub fn len(&self) -> usize {
        self.live_count
    }

    pub fn live_bytes(&self) -> usize {
        self.live_bytes.get()
    }

    #[inline(always)]
    pub fn should_collect(&self) -> bool {
        self.live_bytes.get() >= self.gc_threshold
    }

    #[inline(always)]
    pub(crate) fn mark(&mut self, r: StrRef) {
        // Deleted `Env` bindings use the out-of-range `StrRef(u32::MAX)`.
        if let Some(m) = self.marks.get_mut(r.0 as usize) {
            if !*m {
                *m = true;
                if let Some(halves) = self.entry(r).unread_halves() {
                    self.mark_halves(halves);
                }
            }
        }
    }

    /// Mark everything an unread rope is made of. Ropes can be deep, so this must not recurse.
    #[inline(never)]
    fn mark_halves(&mut self, (a, b): (StrRef, StrRef)) {
        let mut stack = core::mem::take(&mut self.mark_stack);
        stack.extend([a, b]);
        while let Some(r) = stack.pop() {
            if !core::mem::replace(&mut self.marks[r.0 as usize], true) {
                if let Some((a, b)) = self.entry(r).unread_halves() {
                    stack.extend([a, b]);
                }
            }
        }
        self.mark_stack = stack;
    }

    /// Free every unmarked string and clear the marks.
    fn sweep(&mut self) {
        // Pattern keys and their escaped source strings are borrowed from this pool.
        self.patterns = Default::default();
        self.shapes.sweep();
        let mut freed = false;
        // Backwards, so that the first free entries are used first
        for (i, mark) in self.marks.iter_mut().enumerate().rev() {
            let e = &mut self.entries[i];
            if e.live && !*mark && i >= self.pinned {
                self.live_count -= 1;
                *self.live_bytes.get_mut() -= e.cost();
                *e = StringEntry { live: false, ..StringEntry::flat(JsString::Latin1(Vec::new()), 0) };
                // The stress build never reuses a slot, so a stale `StrRef` always asserts.
                #[cfg(not(feature = "gc-stress"))]
                self.free_list.push(i as u32);
                freed = true;
            } else if e.text.get().is_some() {
                // The halves were not marked, so they may be gone.
                e.halves = None;
            }
            *mark = false;
        }
        if freed {
            self.relink_all();
        }
        self.gc_threshold = (self.live_bytes.get() * 2).max(MIN_STRING_GC_BYTES);
    }
}

// --- Lexical Environments ---

pub const SLOT_TDZ: u8 = 1 << 0;
pub const SLOT_FROZEN: u8 = 1 << 1;
pub const SLOT_FN_NAME: u8 = 1 << 2;
pub const SLOT_LEXICAL: u8 = 1 << 3;
pub const SLOT_VAR: u8 = 1 << 4;
pub const SLOT_FUNC_DECL: u8 = 1 << 5;
pub const SLOT_DELETABLE: u8 = 1 << 6;
/// A function in a block of a sloppy script or eval: becomes a `var` unless that would conflict.
pub const SLOT_BLOCK_FUNC: u8 = 1 << 7;

pub const ENV_BLOCK: u8 = 0;
pub const ENV_VAR: u8 = 1;
pub const ENV_PARAM: u8 = 2;
pub const ENV_GLOBAL: u8 = 3;
/// Holds a catch parameter that is a plain name, which a `var` in an eval may repeat.
pub const ENV_CATCH: u8 = 4;

const INLINE_ENV_CAP: usize = 6;

#[derive(Clone)]
pub struct JsEnv {
    pub parent: Option<GcRef>,
    pub with_obj: Option<GcRef>,
    pub env_kind: u8,
    /// Live ES module indirect bindings: `(local_name, target_env, target_name)`.
    pub indirect: Option<Box<Vec<(StrRef, GcRef, StrRef)>>>,
    bindings: Bindings,
}

/// Fresh activations can grow their own lists. Only reusable layouts pay
/// for reference counts. An activation detaches the first time it edits a list.
#[derive(Clone)]
enum BindingList<T> {
    Private(Vec<T>),
    Shared(Rc<[T]>),
}

impl<T> std::ops::Deref for BindingList<T> {
    type Target = [T];
    #[inline(always)]
    fn deref(&self) -> &[T] {
        match self {
            Self::Private(data) => data,
            Self::Shared(data) => data,
        }
    }
}

impl<T: Copy> BindingList<T> {
    fn share(&mut self) {
        if let Self::Private(data) = self {
            *self = Self::Shared(Rc::from(data.as_slice()));
        }
    }

    fn private(&mut self) -> &mut Vec<T> {
        if let Self::Shared(data) = self {
            *self = Self::Private(data.to_vec());
        }
        let Self::Private(data) = self else { unreachable!() };
        data
    }
}

/// Small scopes keep their bindings inline. Only larger scopes need the three growable lists.
#[derive(Clone)]
enum Bindings {
    Inline {
        len: u8,
        names: [StrRef; INLINE_ENV_CAP],
        slots: [JsValue; INLINE_ENV_CAP],
        flags: [u8; INLINE_ENV_CAP],
    },
    // Clones of a cached layout share names and unchanged flags. Values
    // belong to the activation, even when all names and flags match.
    Large { names: BindingList<StrRef>, slots: Vec<JsValue>, flags: BindingList<u8> },
}

impl JsEnv {
    pub(crate) fn share_layout(&mut self) {
        if let Bindings::Large { names, flags, .. } = &mut self.bindings {
            names.share();
            flags.share();
        }
    }

    #[inline]
    pub fn new(parent: Option<GcRef>, names: &[StrRef]) -> Self {
        let len = names.len();
        let bindings = if len <= INLINE_ENV_CAP {
            let mut keys = [StrRef(0); INLINE_ENV_CAP];
            keys[..len].copy_from_slice(names);
            Bindings::Inline {
                len: len as u8,
                names: keys,
                slots: [JsValue::UNDEFINED; INLINE_ENV_CAP],
                flags: [0; INLINE_ENV_CAP],
            }
        } else {
            Bindings::Large {
                names: BindingList::Private(names.to_vec()),
                slots: vec![JsValue::UNDEFINED; len],
                flags: BindingList::Private(vec![0; len]),
            }
        };
        Self { parent, with_obj: None, env_kind: ENV_BLOCK, indirect: None, bindings }
    }

    pub fn new_with_obj(parent: Option<GcRef>, with_obj: GcRef) -> Self {
        let mut e = Self::new(parent, &[]);
        e.with_obj = Some(with_obj);
        e
    }

    pub fn new_with_flags(parent: Option<GcRef>, names: &[StrRef], flags: &[u8]) -> Self {
        let mut env = Self::new(parent, names);
        match &mut env.bindings {
            Bindings::Inline { flags: dst, .. } => dst[..names.len()].copy_from_slice(flags),
            Bindings::Large { flags: dst, .. } => dst.private().copy_from_slice(flags),
        }
        env
    }

    pub fn push_binding(&mut self, name: StrRef, value: JsValue, flag: u8) -> usize {
        if let Some(idx) = self.resolve_index(name) {
            self.set_slot(idx, value);
            self.set_flag(idx, flag);
            return idx;
        }
        if let Bindings::Inline { len, names, slots, flags } = &mut self.bindings {
            let idx = *len as usize;
            if idx < INLINE_ENV_CAP {
                names[idx] = name;
                slots[idx] = value;
                flags[idx] = flag;
                *len += 1;
                return idx;
            }
            // Reserve for the new binding before copying the inline ones.
            fn grow<T: Copy>(a: &[T]) -> Vec<T> {
                let mut v = Vec::with_capacity(a.len() * 2);
                v.extend_from_slice(a);
                v
            }
            self.bindings = Bindings::Large {
                names: BindingList::Private(grow(names)),
                slots: grow(slots),
                flags: BindingList::Private(grow(flags)),
            };
        }
        let Bindings::Large { names, slots, flags } = &mut self.bindings else { unreachable!() };
        let idx = names.len();
        names.private().push(name);
        slots.push(value);
        flags.private().push(flag);
        idx
    }

    /// Whether `delete` removed a variable of an eval
    pub fn has_deleted(&self) -> bool {
        self.names().contains(&StrRef(u32::MAX))
    }

    pub fn delete_slot(&mut self, idx: usize) {
        if idx < self.len() {
            match &mut self.bindings {
                Bindings::Inline { names, .. } => names[idx] = StrRef(u32::MAX),
                Bindings::Large { names, .. } => names.private()[idx] = StrRef(u32::MAX),
            }
            self.set_slot(idx, JsValue::UNDEFINED);
            self.set_flag(idx, 0);
        }
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        match &self.bindings {
            Bindings::Inline { len, .. } => *len as usize,
            Bindings::Large { names, .. } => names.len(),
        }
    }

    #[inline(always)]
    pub fn slots(&self) -> &[JsValue] {
        match &self.bindings {
            Bindings::Inline { len, slots, .. } => &slots[..*len as usize],
            Bindings::Large { slots, .. } => slots,
        }
    }

    #[inline(always)]
    pub fn names(&self) -> &[StrRef] {
        match &self.bindings {
            Bindings::Inline { len, names, .. } => &names[..*len as usize],
            Bindings::Large { names, .. } => names,
        }
    }

    #[inline(always)]
    pub fn flags(&self) -> &[u8] {
        match &self.bindings {
            Bindings::Inline { len, flags, .. } => &flags[..*len as usize],
            Bindings::Large { flags, .. } => flags,
        }
    }

    #[inline(always)]
    pub fn get_slot(&self, idx: usize) -> JsValue {
        match &self.bindings {
            Bindings::Inline { slots, .. } => slots[idx],
            Bindings::Large { slots, .. } => slots[idx],
        }
    }

    #[inline(always)]
    pub fn set_slot(&mut self, idx: usize, value: JsValue) {
        match &mut self.bindings {
            Bindings::Inline { slots, .. } => slots[idx] = value,
            Bindings::Large { slots, .. } => slots[idx] = value,
        }
    }

    #[inline(always)]
    pub fn get_flag(&self, idx: usize) -> u8 {
        match &self.bindings {
            Bindings::Inline { flags, .. } => flags[idx],
            Bindings::Large { flags, .. } => flags[idx],
        }
    }

    #[inline(always)]
    pub fn set_flag(&mut self, idx: usize, value: u8) {
        match &mut self.bindings {
            Bindings::Inline { flags, .. } => flags[idx] = value,
            Bindings::Large { flags, .. } => {
                if flags[idx] != value { flags.private()[idx] = value; }
            }
        }
    }

    #[inline]
    pub fn resolve_index(&self, name: StrRef) -> Option<usize> {
        let names = self.names();
        crate::limits::scan(names.len());
        for (i, &n) in names.iter().enumerate() {
            if n == name {
                return Some(i);
            }
        }
        None
    }
}

// --- Property Descriptors & Ordinary JS Objects ---

#[derive(Copy, Clone, Debug)]
pub enum PropKind {
    Data { value: JsValue, writable: bool },
    Accessor { get: Option<GcRef>, set: Option<GcRef> },
}

#[derive(Copy, Clone, Debug)]
pub struct PropDesc {
    pub kind: PropKind,
    pub enumerable: bool,
    pub configurable: bool,
}

impl PropDesc {
    #[inline]
    pub fn data(value: JsValue) -> Self {
        Self {
            kind: PropKind::Data { value, writable: true },
            enumerable: true,
            configurable: true,
        }
    }

    #[inline]
    pub fn method(value: JsValue, enumerable: bool) -> Self {
        Self {
            kind: PropKind::Data { value, writable: true },
            enumerable,
            configurable: true,
        }
    }

    #[inline]
    pub fn readonly(value: JsValue, enumerable: bool, configurable: bool) -> Self {
        Self {
            kind: PropKind::Data { value, writable: false },
            enumerable,
            configurable,
        }
    }
}

/// Whether every element is there and is an ordinary data property.
pub fn is_plain_array(a: &JsArray) -> bool {
    a.props.is_none() && a.sparse.is_none() && a.elements.iter().all(|e| !e.is_empty())
}

#[inline]
pub fn prop_list_get(props: &PropList, key: PropKey) -> Option<&PropDesc> {
    props.get(key)
}

#[inline]
pub fn prop_list_get_mut(props: &mut PropList, key: PropKey) -> Option<&mut PropDesc> {
    props.get_mut(key)
}

pub fn prop_list_set_data(props: &mut PropList, key: PropKey, value: JsValue) {
    match props.get_mut(key) {
        Some(d) => d.kind = PropKind::Data { value, writable: true },
        None => props.push((key, PropDesc::data(value))),
    }
}

pub fn prop_list_define(props: &mut PropList, key: PropKey, desc: PropDesc) {
    match props.get_mut(key) {
        Some(d) => *d = desc,
        None => props.push((key, desc)),
    }
}

/// How many properties were removed so far. Together with the length of a list, which otherwise only grows,
/// this tells whether a list may have got a new key.
pub static REMOVED_PROPS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn prop_list_delete(props: &mut PropList, key: PropKey) -> bool {
    if let Some(pos) = props.position(key) {
        if !props.at(pos).is_some_and(|p| p.1.configurable) {
            return false;
        }
        props.remove(pos);
        REMOVED_PROPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    true
}

pub struct JsObject {
    pub proto: Option<GcRef>,
    pub props: ObjectProps,
    pub extensible: bool,
    pub is_error: bool,
    /// Which internal slots this ordinary object carries (`CLS_*`).
    pub cls: u8,
    pub primitive: Option<JsValue>,
    /// ES262 10.4.4 Mapped Arguments exotic object: `(param_env, [(PropKey, env_slot)])`.
    pub mapped_args: Option<Box<(GcRef, Vec<(PropKey, usize)>)>>,
    /// ES262 10.4.6 Module Namespace exotic object: `(export_name, target_env, target_name)`.
    pub module_ns: Option<Box<Vec<(StrRef, GcRef, StrRef)>>>,
}

pub const CLS_NONE: u8 = 0;
pub const CLS_DATE: u8 = 1;
pub const CLS_WEAKREF: u8 = 2;
pub const CLS_FIN_REG: u8 = 3;
pub const CLS_ARGUMENTS: u8 = 4;
/// The `primitive` is an object with the internal slots that a built-in written in JS gave this object
pub const CLS_RECORD: u8 = 5;
/// The `Object.prototype` of a realm, whose prototype never changes
pub const CLS_OBJECT_PROTO: u8 = 6;

impl JsObject {
    pub fn new(proto: Option<GcRef>) -> Self {
        Self {
            proto,
            props: PropList::new().into(),
            extensible: true,
            is_error: false,
            cls: CLS_NONE,
            primitive: None,
            mapped_args: None,
            module_ns: None,
        }
    }

    pub fn new_boxed(proto: Option<GcRef>, primitive: JsValue) -> Self {
        Self {
            proto,
            props: PropList::new().into(),
            extensible: true,
            is_error: false,
            cls: CLS_NONE,
            primitive: Some(primitive),
            mapped_args: None,
            module_ns: None,
        }
    }
}

/// Indexes and lengths up to this are always stored without gaps.
const DENSE_LEN: usize = 1_000_000;
/// A longer array still grows without gaps when a write skips at most this many indexes.
const DENSE_GAP: usize = 1024;

/// The part of an array that lies too far behind `JsArray::elements` to store without gaps.
pub struct SparseTail {
    /// The `length` of the array, which is more than `elements.len()`.
    len: usize,
    /// Plain data elements, all at or behind `elements.len()`.
    elements: BTreeMap<u32, JsValue>,
}

/// JS array: a contiguous `Vec<JsValue>`, in which `EMPTY` marks a hole, and rarely a sparse tail.
/// Elements that are not plain data are in `props`.
pub struct JsArray {
    /// Not the whole array if there is a `sparse` tail; see `len`, `get_present` and `present`.
    pub elements: Vec<JsValue>,
    pub sparse: Option<Box<SparseTail>>,
    pub proto: Option<GcRef>,
    pub props: Option<Box<PropList>>,
    pub extensible: bool,
}

impl JsArray {
    #[inline]
    pub fn new(proto: Option<GcRef>) -> Self {
        Self {
            elements: Vec::with_capacity(8),
            sparse: None,
            proto,
            props: None,
            extensible: true,
        }
    }

    #[inline]
    pub fn from_vec(elements: Vec<JsValue>, proto: Option<GcRef>) -> Self {
        Self {
            elements,
            sparse: None,
            proto,
            props: None,
            extensible: true,
        }
    }

    #[inline(always)]
    pub fn get(&self, idx: usize) -> JsValue {
        self.get_present(idx).unwrap_or(JsValue::UNDEFINED)
    }

    #[inline(always)]
    pub fn get_present(&self, idx: usize) -> Option<JsValue> {
        match self.elements.get(idx) {
            Some(v) => Some(*v).filter(|v| !v.is_empty()),
            None if self.sparse.is_none() => None,
            None => self.get_sparse(idx),
        }
    }

    #[cold]
    fn get_sparse(&self, idx: usize) -> Option<JsValue> {
        self.sparse.as_ref()?.elements.get(&(idx as u32)).copied()
    }

    /// The `length` property
    #[inline(always)]
    pub fn len(&self) -> usize {
        match &self.sparse {
            None => self.elements.len(),
            Some(tail) => tail.len,
        }
    }

    /// Store the plain data element `idx`, which is below 2**32 - 1.
    #[inline(always)]
    pub fn set(&mut self, idx: usize, v: JsValue) {
        if idx < self.elements.len() {
            self.elements[idx] = v;
        } else {
            self.set_beyond(idx, v);
        }
    }

    fn set_beyond(&mut self, idx: usize, v: JsValue) {
        if idx < DENSE_LEN || idx - self.elements.len() <= DENSE_GAP {
            if self.sparse.is_none() && idx == self.elements.len() {
                self.elements.push(v);
                return;
            }
            self.grow_elements(idx + 1);
            self.elements[idx] = v;
        } else {
            let len = self.len();
            let tail = self.sparse.get_or_insert_with(|| Box::new(SparseTail { len, elements: BTreeMap::new() }));
            tail.len = len.max(idx + 1);
            tail.elements.insert(idx as u32, v);
        }
    }

    /// Lengthen `elements`, which takes over what the sparse tail has there.
    fn grow_elements(&mut self, len: usize) {
        self.elements.resize(len, JsValue::EMPTY);
        let Some(tail) = &mut self.sparse else { return };
        while let Some(first) = tail.elements.first_entry() {
            let i = *first.key() as usize;
            if i >= len {
                break;
            }
            self.elements[i] = first.remove();
        }
        if tail.len <= len {
            self.sparse = None;
        }
    }

    /// Set the length, dropping every element from there on.
    pub fn resize(&mut self, len: usize) {
        if len <= self.elements.len() {
            self.elements.truncate(len);
            self.sparse = None;
        } else if len <= DENSE_LEN && crate::limits::fits(len * size_of::<JsValue>()) {
            self.grow_elements(len);
            self.sparse = None;
        } else {
            let tail = self.sparse.get_or_insert_with(|| Box::new(SparseTail { len, elements: BTreeMap::new() }));
            tail.len = len;
            drop(tail.elements.split_off(&(len.min(u32::MAX as usize) as u32)));
        }
    }

    /// Turn a plain data element into a hole.
    pub fn clear(&mut self, idx: usize) {
        if let Some(v) = self.elements.get_mut(idx) {
            *v = JsValue::EMPTY;
        } else if let Some(tail) = &mut self.sparse {
            tail.elements.remove(&(idx as u32));
        }
    }

    /// The indexes and values of the plain data elements in ascending order
    pub fn present(&self) -> impl Iterator<Item = (usize, JsValue)> + '_ {
        let tail = self.sparse.iter().flat_map(|t| t.elements.iter()).map(|(&i, &v)| (i as usize, v));
        self.elements.iter().copied().enumerate().filter(|(_, v)| !v.is_empty()).chain(tail)
    }

    /// The first plain data element in `from..to`
    pub fn next_present(&self, from: usize, to: usize) -> Option<usize> {
        let dense = from..to.min(self.elements.len());
        if let Some(i) = dense.into_iter().find(|&i| !self.elements[i].is_empty()) {
            return Some(i);
        }
        if from >= to {
            return None;
        }
        self.sparse.as_ref()?.elements.range(from as u32..to as u32).next().map(|(&i, _)| i as usize)
    }

    /// The last plain data element at or before `from`
    pub fn prev_present(&self, from: usize) -> Option<usize> {
        if let Some((&i, _)) = self.sparse.as_ref().and_then(|t| t.elements.range(..=from as u32).next_back()) {
            return Some(i as usize);
        }
        let end = from.saturating_add(1).min(self.elements.len());
        (0..end).rev().find(|&i| !self.elements[i].is_empty())
    }

    /// Every slot with `EMPTY` for holes, or none if that takes too much memory, which ends the run.
    pub fn to_vec(&self) -> Vec<JsValue> {
        let mut out = self.elements.clone();
        if let Some(tail) = &self.sparse {
            if !crate::limits::spend(tail.len as u64) {
                return out;
            }
            if tail.len >= MAX_COPY || !crate::limits::fits(tail.len * size_of::<JsValue>()) {
                crate::limits::exceed(crate::limits::Exceeded::Memory);
                return out;
            }
            out.resize(tail.len, JsValue::EMPTY);
            for (&i, &v) in &tail.elements {
                out[i as usize] = v;
            }
        }
        out
    }
}

/// The most slots that `JsArray::to_vec` fills in
const MAX_COPY: usize = 1 << 26;

/// JS function closure capturing a bytecode entry point and lexical `Env`.
#[derive(Clone)]
pub struct JsFn {
    pub prog_id: usize,
    pub entry: usize,
    pub body_offset: usize,
    pub capture: GcRef,
    pub fn_type: u8,
    pub is_builtin: bool,
    pub in_class_init: bool,
    pub realm_id: u16,
    pub name: StrRef,
    pub length: u32,
    pub proto: Option<GcRef>,
    pub home_object: Option<GcRef>,
    pub props: Option<PropList>,
}

/// Leaf native Rust builtin function.
/// An argument is an object, a symbol or a BigInt.
pub const FB_ARG_OBJ: u32 = 1;
/// `this` is anything but a string, a number or a boolean.
pub const FB_THIS_OBJ: u32 = 2;
/// `this` is not an extensible array whose only own properties are its elements.
pub const FB_THIS_NOT_ARRAY: u32 = 4;
/// Constructor argument 0 is not a plain array that untouched builtins would read as is.
pub const FB_CTOR_ITERABLE: u32 = 8;
/// An element of the `this` array is an object or a symbol.
pub const FB_ELEM_OBJ: u32 = 16;
/// Argument 1 (respectively 2) is an object other than an array.
pub const FB_LIST_1: u32 = 32;
pub const FB_LIST_2: u32 = 64;
/// The `this` array has a hole, which reads through to the prototype.
pub const FB_HOLES: u32 = 128;
/// `this` is not an object.
pub const FB_THIS_PRIM: u32 = 256;
/// A BigInt argument needs no conversion.
pub const FB_BIGINT_OK: u32 = 512;
/// The result depends on the current time: `new Date()`, or `Date` called as a function.
pub const FB_NOW: u32 = 1024;
/// `this` is a promise whose species constructor may not be the intrinsic one.
pub const FB_SPECIES: u32 = 2048;
/// `this` is not a function whose `name` and `length` are plain data
pub const FB_BIND: u32 = 4096;
/// The first argument is not an object.
pub const FB_ARG0_PRIM: u32 = 8192;
/// The first argument is an object
pub const FB_ARG0_OBJ: u32 = 16384;
/// The first argument is the global object, and some of its properties are not made yet (see `lazyGlobal` in fallbacks.js)
pub const FB_LAZY_GLOBALS: u32 = 32768;
/// Not a call that `Vm::is_plain_call` allows: code of the script could notice or change what the method does.
pub const FB_NOT_PLAIN: u32 = 65536;

#[derive(Clone)]
pub struct JsNativeFn {
    pub id: u16,
    pub realm_id: u16,
    pub name: StrRef,
    pub length: u32,
    pub proto: Option<GcRef>,
    pub props: Option<Box<PropList>>,
    /// JS version to run instead when a call matches `fb_mode` (`FB_*`). The native code cannot
    /// run user code, so it only handles operands that convert without any.
    pub fallback: Option<GcRef>,
    pub fb_mode: u32,
}

/// ES262 `Map` (insertion-ordered SameValueZero key-value store).
pub struct JsMap {
    pub entries: Entries<(JsValue, JsValue)>,
    pub proto: Option<GcRef>,
    pub props: Option<Box<PropList>>,
}

/// ES262 `Set` (insertion-ordered SameValueZero value store).
pub struct JsSet {
    pub entries: Entries<JsValue>,
    pub proto: Option<GcRef>,
    pub props: Option<Box<PropList>>,
}

impl JsMap {
    pub fn new(proto: Option<GcRef>) -> Self {
        Self { entries: Entries::new(), proto, props: None }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn live(&self) -> impl Iterator<Item = (JsValue, JsValue)> + '_ {
        self.entries.iter()
    }

    pub fn position(&self, key: JsValue, heap: &Heap) -> Option<usize> {
        self.entries.find(heap.hash_value(key), |k| same_value_zero_heap(k, key, heap))
    }

    /// `heap` is only for BigInts.
    pub fn set(&mut self, key: JsValue, value: JsValue, heap: &Heap) {
        let hash = heap.hash_value(key);
        match self.entries.find(hash, |k| same_value_zero_heap(k, key, heap)) {
            Some(i) => self.entries.replace(i, (key, value)),
            None => self.entries.push((key, value), hash),
        }
    }
}

impl JsSet {
    pub fn new(proto: Option<GcRef>) -> Self {
        Self { entries: Entries::new(), proto, props: None }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn live(&self) -> impl Iterator<Item = JsValue> + '_ {
        self.entries.iter()
    }

    pub fn position(&self, value: JsValue, heap: &Heap) -> Option<usize> {
        self.entries.find(heap.hash_value(value), |v| same_value_zero_heap(v, value, heap))
    }

    /// `heap` is only for BigInts.
    pub fn add(&mut self, value: JsValue, heap: &Heap) {
        let hash = heap.hash_value(value);
        if self.entries.find(hash, |k| same_value_zero_heap(k, value, heap)).is_none() {
            self.entries.push(value, hash);
        }
    }
}

/// Ephemeron `WeakMap` or `WeakSet`: entries are retained only while their key `GcRef` is reachable.
#[derive(Default)]
pub struct JsWeakMap {
    pub objects: IdTable,
    /// These stay, because symbols are never collected.
    pub symbols: IdTable,
    /// `WeakSet`
    pub is_set: bool,
    pub proto: Option<GcRef>,
    pub props: Option<Box<PropList>>,
}

impl JsWeakMap {
    pub fn new(proto: Option<GcRef>) -> Self {
        Self {
            objects: IdTable::default(),
            symbols: IdTable::default(),
            is_set: false,
            proto,
            props: None,
        }
    }

    /// The table and the number for a key that can be held weakly
    pub fn place(&self, key: JsValue) -> Option<(&IdTable, u32)> {
        match (key.as_obj(), key.as_sym()) {
            (Some(r), _) => Some((&self.objects, r.0)),
            (_, Some(id)) => Some((&self.symbols, id)),
            _ => None,
        }
    }

    pub fn place_mut(&mut self, key: JsValue) -> Option<(&mut IdTable, u32)> {
        match (key.as_obj(), key.as_sym()) {
            (Some(r), _) => Some((&mut self.objects, r.0)),
            (_, Some(id)) => Some((&mut self.symbols, id)),
            _ => None,
        }
    }

    pub fn set(&mut self, key: GcRef, val: JsValue) {
        self.objects.set(key.0, val);
    }
}

/// Raw linear-memory `ArrayBuffer`.
pub struct JsArrayBuffer {
    pub data: crate::agents::Bytes,
    pub max_byte_length: Option<usize>,
    /// `SharedArrayBuffer`
    pub shared: bool,
    pub detached: bool,
    pub immutable: bool,
    pub proto: Option<GcRef>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum TypedArrayKind {
    Int8 = 0,
    Uint8 = 1,
    Uint8Clamped = 2,
    Int16 = 3,
    Uint16 = 4,
    Int32 = 5,
    Uint32 = 6,
    Float32 = 7,
    Float64 = 8,
    BigInt64 = 9,
    BigUint64 = 10,
    Float16 = 11,
}

impl TypedArrayKind {
    pub fn elem_size(self) -> usize {
        match self {
            Self::Int8 | Self::Uint8 | Self::Uint8Clamped => 1,
            Self::Int16 | Self::Uint16 | Self::Float16 => 2,
            Self::Int32 | Self::Uint32 | Self::Float32 => 4,
            Self::Float64 | Self::BigInt64 | Self::BigUint64 => 8,
        }
    }
}

pub struct JsTypedArray {
    pub buffer: GcRef,
    pub kind: TypedArrayKind,
    pub byte_offset: usize,
    pub length: usize,
    pub length_tracking: bool,
    pub proto: Option<GcRef>,
    pub props: Option<Box<PropList>>,
}

impl JsTypedArray {
    #[inline]
    pub fn is_immutable(&self, heap: &Heap) -> bool {
        matches!(heap.get(self.buffer), HeapObj::ArrayBuffer(ab) if ab.immutable)
    }

    /// Returns `Some(effective_len)` if in-bounds and buffer not detached, or `None` if detached/out-of-bounds.
    #[inline]
    pub fn effective_length(&self, heap: &Heap) -> Option<usize> {
        self.view(heap).map(|(_, length)| length)
    }

    /// Check the view against the live buffer once, including after a resize.
    #[inline]
    pub(crate) fn view<'a>(&self, heap: &'a Heap) -> Option<(&'a JsArrayBuffer, usize)> {
        let HeapObj::ArrayBuffer(ab) = heap.get(self.buffer) else { return None };
        if ab.detached { return None; }
        let available = ab.data.len().checked_sub(self.byte_offset)?;
        let size = self.kind.elem_size();
        let length = if self.length_tracking {
            available / size
        } else {
            if self.length.checked_mul(size)? > available { return None; }
            self.length
        };
        Some((ab, length))
    }
}

pub struct JsDataView {
    pub buffer: GcRef,
    pub byte_offset: usize,
    pub byte_length: usize,
    pub length_tracking: bool,
    pub proto: Option<GcRef>,
    pub props: Option<Box<PropList>>,
}

impl JsDataView {
    /// Returns `Some(effective_byte_len)` if in-bounds and buffer not detached, or `None` if detached/out-of-bounds.
    pub fn effective_byte_length(&self, heap: &Heap) -> Option<usize> {
        let HeapObj::ArrayBuffer(ab) = heap.get(self.buffer) else { return None; };
        if ab.detached { return None; }
        let bl = ab.data.len();
        if self.length_tracking {
            if self.byte_offset > bl { return None; }
            Some(bl - self.byte_offset)
        } else {
            let end = self.byte_offset.checked_add(self.byte_length)?;
            if end > bl { return None; }
            Some(self.byte_length)
        }
    }
}

/// Built-in iterator state for `for..in`, `for..of`, arrays, strings, maps, sets.
pub enum JsIterKind {
    Keys(Option<GcRef>, Vec<StrRef>),
    Array(GcRef),
    ArrayKeys(GcRef),
    ArrayEntries(GcRef),
    String(StrRef),
    Map(GcRef),
    MapKeys(GcRef),
    MapValues(GcRef),
    Set(GcRef),
    SetEntries(GcRef),
    Custom(GcRef, JsValue),
}

pub struct JsIterator {
    pub kind: JsIterKind,
    pub index: usize,
    pub done: bool,
    pub proto: Option<GcRef>,
}

impl JsIterator {
    /// The `Map` or `Set` this iterator walks, if it is still on it.
    pub fn collection(&self) -> Option<GcRef> {
        if self.done {
            return None;
        }
        match self.kind {
            JsIterKind::Map(r)
            | JsIterKind::MapKeys(r)
            | JsIterKind::MapValues(r)
            | JsIterKind::Set(r)
            | JsIterKind::SetEntries(r) => Some(r),
            _ => None,
        }
    }
}

pub const GEN_SUSPENDED_START: u8 = 0;
pub const GEN_SUSPENDED_YIELD: u8 = 1;
pub const GEN_EXECUTING: u8 = 2;
pub const GEN_COMPLETED: u8 = 3;

pub const GEN_RESUME_NEXT: u8 = 0;
pub const GEN_RESUME_THROW: u8 = 1;
pub const GEN_RESUME_RETURN: u8 = 2;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum TryState {
    Try = 0,
    Catch = 1,
    Finally = 2,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ResolveKind {
    Normal = 0,
    Throw = 1,
    Return = 2,
    Break = 3,
}

#[derive(Copy, Clone, Debug)]
pub struct TryFrame {
    pub saved_scope: GcRef,
    pub saved_sp: usize,
    pub state: TryState,
    pub resolve_kind: ResolveKind,
    pub value: JsValue,
    pub exit_addr: usize,
    pub catch_addr: i32,
    pub finally_addr: i32,
    pub catch_var: Option<StrRef>,
    pub break_addr: usize,
    pub break_depth: i32,
    pub saved_eval_result: JsValue,
    pub disposables_id: u32,
    pub awaiting_disposal: bool,
    /// Whether there was an `await using` without a method, so that the disposal has to await something
    pub needs_await: bool,
    pub has_awaited: bool,
}

pub const PROMISE_PENDING: u8 = 0;
pub const PROMISE_FULFILLED: u8 = 1;
pub const PROMISE_REJECTED: u8 = 2;

#[derive(Copy, Clone, Debug)]
pub enum PromiseReaction {
    Then {
        target_promise: GcRef,
        on_fulfilled: Option<GcRef>,
        on_rejected: Option<GcRef>,
    },
    ResumeAsync {
        gen_ref: GcRef,
    },
    ResolveThenable {
        target_promise: GcRef,
        thenable: GcRef,
        then_fn: GcRef,
    },
    AsyncGenDrain {
        gen_ref: GcRef,
    },
}

pub struct JsPromise {
    pub state: u8,
    pub result: JsValue,
    pub reactions: Vec<PromiseReaction>,
    pub proto: Option<GcRef>,
    pub props: Option<Box<PropList>>,
    /// Whether anything waits or waited for the result
    pub handled: bool,
}

/// Internal resolve/reject callable passed to `new Promise((resolve, reject) => ...)`.
pub struct JsPromiseResolver {
    pub promise: GcRef,
    pub is_reject: bool,
    /// The other function of the pair; the first call to either of them counts
    pub partner: Option<GcRef>,
    pub called: bool,
    pub proto: Option<GcRef>,
}

/// ECMAScript `Proxy` exotic object (`handler == None` means revoked).
#[derive(Copy, Clone, Debug)]
pub struct JsProxy {
    pub target: GcRef,
    pub handler: Option<GcRef>,
    /// The results of the traps are not compared with the target. Only the host's own code can make such a proxy.
    pub unchecked: bool,
}

/// Private field / method / accessor brand storage (`#name`).
pub struct JsPrivateBrand {
    /// The values by object. Objects are not kept alive by being here.
    pub entries: IdTable,
    pub is_method_or_accessor: bool,
    pub method: Option<GcRef>,
    pub get: Option<GcRef>,
    pub set: Option<GcRef>,
}

/// Getter/setter native closure for ES class `accessor x = init`.
#[derive(Copy, Clone, Debug)]
pub struct JsAutoAccessorFn {
    pub storage: GcRef, // GcRef to a HeapObj::PrivateBrand
    pub is_setter: bool,
    pub proto: Option<GcRef>,
}

pub struct JsGenerator {
    pub state: u8,
    pub prog_id: usize,
    pub pc: usize,
    pub scope: GcRef,
    pub this_val: JsValue,
    pub callee: JsValue,
    pub strict: bool,
    pub saved_args: Vec<JsValue>,
    pub saved_stack: Vec<JsValue>,
    pub saved_try_frames: Vec<TryFrame>,
    pub pending_resume_kind: u8,
    pub pending_resume_val: JsValue,
    pub async_promise: Option<GcRef>,
    pub async_queue: Vec<(u8, JsValue, GcRef)>,
    pub delegate: Option<GcRef>,
    pub delegate_next: Option<JsValue>,
    pub is_async_gen: bool,
    /// `AWAIT_*` in `vm`
    pub awaiting: u8,
    pub proto: Option<GcRef>,
}

/// `super` property reference carrier.
#[derive(Copy, Clone, Debug)]
pub struct JsSuperRef {
    pub receiver: JsValue,
    pub proto: Option<GcRef>,
}

/// Hookable native resource wrapper demonstrating immediate Rust `Drop` finalization on GC sweep.
pub struct NativeFinalizer {
    pub on_drop: Option<Box<dyn FnOnce()>>,
}

impl Drop for NativeFinalizer {
    fn drop(&mut self) {
        if let Some(f) = self.on_drop.take() {
            f();
        }
    }
}

/// Bound function created by `Function.prototype.bind`.
#[derive(Clone)]
pub struct JsBoundFn {
    pub target: GcRef,
    pub bound_this: JsValue,
    pub bound_args: Vec<JsValue>,
    pub proto: Option<GcRef>,
    pub props: Option<Box<PropList>>,
}

pub use crate::regexp::JsRegExp;

pub enum HeapObj {
    Env(JsEnv),
    Object(JsObject),
    Array(JsArray),
    Fn(JsFn),
    NativeFn(JsNativeFn),
    BoundFn(JsBoundFn),
    BigInt(JsBigInt),
    RegExp(Box<JsRegExp>),
    Map(JsMap),
    Set(JsSet),
    WeakMap(Box<JsWeakMap>),
    ArrayBuffer(JsArrayBuffer),
    TypedArray(JsTypedArray),
    DataView(JsDataView),
    Iterator(JsIterator),
    Generator(Box<JsGenerator>),
    Promise(JsPromise),
    PromiseResolver(JsPromiseResolver),
    Proxy(JsProxy),
    ProxyRevoker(GcRef),
    PrivateBrand(JsPrivateBrand),
    AutoAccessorFn(JsAutoAccessorFn),
    DecoratorList(Vec<(JsValue, GcRef)>),
    SuperRef(JsSuperRef),
    Native(NativeFinalizer),
    /// Belongs to a `FinalizationRegistry`, which has it as its `primitive`
    Registry(Box<Registry>),
}

/// Receives everything directly reachable from a GC root or a heap object.
pub(crate) struct Tracer<'a> {
    pub refs: &'a mut Vec<GcRef>,
    pub strings: &'a mut StringPool,
    pub programs: &'a mut ProgramMarks,
}

/// The programs that something in use can run or show. The others can be freed.
pub(crate) struct ProgramMarks {
    marked: Vec<bool>,
    /// Those whose constants were not traced yet
    pending: Vec<usize>,
}

impl ProgramMarks {
    pub fn new(count: usize) -> Self {
        ProgramMarks { marked: vec![false; count], pending: Vec::new() }
    }

    pub fn is_marked(&self, prog_id: usize) -> bool {
        self.marked[prog_id - 1]
    }
}

impl Tracer<'_> {
    #[inline(always)]
    pub fn obj(&mut self, r: GcRef) {
        self.refs.push(r);
    }

    #[inline(always)]
    pub fn opt(&mut self, r: Option<GcRef>) {
        if let Some(r) = r {
            self.refs.push(r);
        }
    }

    #[inline(always)]
    pub fn program(&mut self, prog_id: usize) {
        // Program 0 is always there
        if let Some(is_marked @ false) = self.programs.marked.get_mut(prog_id.wrapping_sub(1)) {
            *is_marked = true;
            self.programs.pending.push(prog_id - 1);
        }
    }

    pub fn class_init(&mut self, item: &ClassInitItem) {
        match *item {
            ClassInitItem::Field { name, storage, initializer } => {
                self.val(name);
                self.opt(storage);
                self.obj(initializer);
            }
            ClassInitItem::PrivateBrandInstall { brand } => self.obj(brand),
            ClassInitItem::StaticBlock { block_fn } => self.obj(block_fn),
        }
    }

    #[inline(always)]
    pub fn str(&mut self, s: StrRef) {
        self.strings.mark(s);
    }

    #[inline(always)]
    pub fn key(&mut self, k: PropKey) {
        if let PropKey::Str(s) = k {
            self.strings.mark(s);
        }
    }

    #[inline(always)]
    pub fn val(&mut self, v: JsValue) {
        if let Some(r) = v.as_gc_ref() {
            self.refs.push(r);
        } else if let Some(s) = v.as_str() {
            self.strings.mark(s);
        }
    }

    pub fn vals(&mut self, vs: &[JsValue]) {
        for &v in vs {
            self.val(v);
        }
    }

    pub fn props(&mut self, props: &PropList) {
        for (k, d) in props {
            self.key(*k);
            match d.kind {
                PropKind::Data { value, .. } => self.val(value),
                PropKind::Accessor { get, set } => {
                    self.opt(get);
                    self.opt(set);
                }
            }
        }
    }

    pub fn opt_props(&mut self, props: &Option<Box<PropList>>) {
        if let Some(p) = props {
            self.props(p);
        }
    }

    pub fn try_frame(&mut self, tf: &TryFrame) {
        self.obj(tf.saved_scope);
        self.val(tf.value);
        self.val(tf.saved_eval_result);
        if let Some(name) = tf.catch_var {
            self.str(name);
        }
    }

    pub fn reaction(&mut self, rx: &PromiseReaction) {
        match *rx {
            PromiseReaction::Then { target_promise, on_fulfilled, on_rejected } => {
                self.obj(target_promise);
                self.opt(on_fulfilled);
                self.opt(on_rejected);
            }
            PromiseReaction::ResumeAsync { gen_ref } | PromiseReaction::AsyncGenDrain { gen_ref } => {
                self.obj(gen_ref);
            }
            PromiseReaction::ResolveThenable { target_promise, thenable, then_fn } => {
                self.obj(target_promise);
                self.obj(thenable);
                self.obj(then_fn);
            }
        }
    }

    /// Trace the direct children of `obj`, except those that a weak collection or a `WeakRef` holds weakly.
    fn children(&mut self, obj: &HeapObj) {
        match obj {
            HeapObj::Env(env) => {
                self.opt(env.parent);
                self.opt(env.with_obj);
                if let Some(ind) = &env.indirect {
                    for &(local, target_env, target) in ind.iter() {
                        self.str(local);
                        self.obj(target_env);
                        self.str(target);
                    }
                }
                for &n in env.names() {
                    self.str(n);
                }
                self.vals(env.slots());
            }
            HeapObj::Object(o) => {
                self.opt(o.proto);
                if let Some(pv) = o.primitive.filter(|_| o.cls != CLS_WEAKREF) {
                    self.val(pv);
                }
                if let Some(ma) = &o.mapped_args {
                    self.obj(ma.0);
                    for &(k, _) in &ma.1 {
                        self.key(k);
                    }
                }
                if let Some(mns) = &o.module_ns {
                    for &(export, target_env, target) in mns.iter() {
                        self.str(export);
                        self.obj(target_env);
                        self.str(target);
                    }
                }
                o.props.trace(self);
            }
            HeapObj::Array(a) => {
                self.opt(a.proto);
                self.vals(&a.elements);
                if let Some(tail) = &a.sparse {
                    for &v in tail.elements.values() {
                        self.val(v);
                    }
                }
                self.opt_props(&a.props);
            }
            HeapObj::Fn(f) => {
                self.program(f.prog_id);
                self.obj(f.capture);
                self.str(f.name);
                self.opt(f.proto);
                self.opt(f.home_object);
                if let Some(props) = &f.props {
                    self.props(props);
                }
            }
            HeapObj::NativeFn(f) => {
                self.str(f.name);
                self.opt(f.proto);
                self.opt(f.fallback);
                self.opt_props(&f.props);
            }
            HeapObj::BoundFn(bf) => {
                self.obj(bf.target);
                self.opt(bf.proto);
                self.val(bf.bound_this);
                self.vals(&bf.bound_args);
                self.opt_props(&bf.props);
            }
            HeapObj::RegExp(re) => {
                self.str(re.source);
                self.str(re.pattern);
                self.str(re.flags);
                self.opt(re.proto);
                self.opt_props(&re.props);
            }
            HeapObj::Map(m) => {
                self.opt(m.proto);
                for (k, v) in m.live() {
                    self.val(k);
                    self.val(v);
                }
                self.opt_props(&m.props);
            }
            HeapObj::Set(s) => {
                self.opt(s.proto);
                s.live().for_each(|v| self.val(v));
                self.opt_props(&s.props);
            }
            HeapObj::WeakMap(w) => {
                self.opt(w.proto);
                for &(_, v) in w.symbols.entries() {
                    self.val(v);
                }
                self.opt_props(&w.props);
            }
            HeapObj::ArrayBuffer(b) => self.opt(b.proto),
            HeapObj::TypedArray(t) => {
                self.obj(t.buffer);
                self.opt(t.proto);
                self.opt_props(&t.props);
            }
            HeapObj::DataView(dv) => {
                self.obj(dv.buffer);
                self.opt(dv.proto);
                self.opt_props(&dv.props);
            }
            HeapObj::Iterator(it) => {
                self.opt(it.proto);
                match &it.kind {
                    JsIterKind::Array(a)
                    | JsIterKind::ArrayKeys(a)
                    | JsIterKind::ArrayEntries(a)
                    | JsIterKind::Map(a)
                    | JsIterKind::MapKeys(a)
                    | JsIterKind::MapValues(a)
                    | JsIterKind::Set(a)
                    | JsIterKind::SetEntries(a)
                    => self.obj(*a),
                    JsIterKind::Keys(target, names) => {
                        self.opt(*target);
                        for &n in names {
                            self.str(n);
                        }
                    }
                    JsIterKind::Custom(iter, next_fn) => {
                        self.obj(*iter);
                        self.val(*next_fn);
                    }
                    JsIterKind::String(s) => self.str(*s),
                }
            }
            HeapObj::Generator(g) => {
                self.program(g.prog_id);
                self.obj(g.scope);
                self.opt(g.proto);
                self.opt(g.async_promise);
                for &(_, v, p) in &g.async_queue {
                    self.val(v);
                    self.obj(p);
                }
                self.opt(g.delegate);
                if let Some(next_fn) = g.delegate_next {
                    self.val(next_fn);
                }
                self.val(g.this_val);
                self.val(g.callee);
                self.val(g.pending_resume_val);
                self.vals(&g.saved_args);
                self.vals(&g.saved_stack);
                for tf in &g.saved_try_frames {
                    self.try_frame(tf);
                }
            }
            HeapObj::Promise(p) => {
                self.opt(p.proto);
                self.val(p.result);
                self.opt_props(&p.props);
                for rx in &p.reactions {
                    self.reaction(rx);
                }
            }
            HeapObj::PromiseResolver(pr) => {
                self.opt(pr.partner);
                self.obj(pr.promise);
                self.opt(pr.proto);
            }
            HeapObj::Proxy(px) => {
                self.obj(px.target);
                self.opt(px.handler);
            }
            HeapObj::ProxyRevoker(pr) => self.obj(*pr),
            HeapObj::PrivateBrand(pb) => {
                self.opt(pb.method);
                self.opt(pb.get);
                self.opt(pb.set);
            }
            HeapObj::AutoAccessorFn(af) => {
                self.obj(af.storage);
                self.opt(af.proto);
            }
            HeapObj::DecoratorList(dl) => {
                for &(recv, fn_ref) in dl {
                    self.val(recv);
                    self.obj(fn_ref);
                }
            }
            HeapObj::SuperRef(sr) => {
                self.val(sr.receiver);
                self.opt(sr.proto);
            }
            HeapObj::Registry(r) => {
                self.val(r.callback);
                for v in r.held() {
                    self.val(v);
                }
            }
            HeapObj::Native(_) | HeapObj::BigInt(_) => {}
        }
    }
}

pub(crate) struct HeapSlot {
    pub(crate) obj: Option<HeapObj>,
    // Survivors keep the mark until the next full collection. A write means the next
    // young collection must visit the slot again, even if it still has the mark.
    marked: bool,
    changed: bool,
    /// See `portable.rs`
    pub(crate) boot: bool,
    /// See `Heap::mark_htmldda`
    htmldda: bool,
    /// For kinds without fields of their own for this
    ext: Option<Box<SlotExt>>,
}

#[derive(Default)]
struct SlotExt {
    non_extensible: bool,
    props: PropList,
    class: Option<ClassExt>,
}

/// What a constructor of a class needs
#[derive(Default)]
pub(crate) struct ClassExt {
    /// What runs once the class is complete
    pub static_inits: Vec<ClassInitItem>,
    /// What each new object gets
    pub instance_inits: Vec<ClassInitItem>,
    /// Whether a class without a constructor in its source has `extends`
    pub is_derived: bool,
    /// Program and position of a class without a constructor in its source
    pub site: Option<(usize, usize)>,
}

impl HeapSlot {
    #[inline]
    pub(crate) fn obj_is_none(&self) -> bool {
        self.obj.is_none()
    }
}

/// Arena-based precise mark-and-sweep GC heap.
pub struct Heap {
    /// Bytes that came with the last message of the host: see `vm_attach_bytes`
    pub(crate) received: Vec<Vec<u8>>,
    /// Values that a module of the host exports, with their names
    pub(crate) kept_for_modules: Vec<(String, JsValue)>,
    /// Time zones that were used last
    pub(crate) zones: crate::temporal::ZoneCache,
    /// The zone of `Date`, as an index in `ZONE_NAMES`. `None` is UTC.
    pub(crate) time_zone: Option<usize>,
    pub(crate) slots: Vec<HeapSlot>,
    pub(crate) free_list: Vec<u32>,
    live_count: usize,
    gc_threshold: usize,
    total_collections: usize,
    /// How many young collections may run before the next full one.
    minors_left: u8,
    mark_stack: Vec<GcRef>,
    /// Reachable objects with weak contents, found while marking
    weak: Vec<GcRef>,
    /// Targets of `WeakRef` that were read or made in the current job. They have to stay until it ends.
    kept: Vec<GcRef>,
    kept_limit: usize,
    /// Registries with callbacks to run
    finalized: VecDeque<GcRef>,
    pub alloc_realm_id: u16,
    /// While set, safepoints never collect. Used when live VM state is parked in Rust locals.
    pub(crate) gc_suspended: bool,
    /// SplitMix64 state behind `Math.random`; the host seeds it with `vm_seed_random`.
    pub(crate) random_state: u64,
    /// `length` and `name` of the functions passed to a promise executor
    pub resolver_props: PropList,
    /// One entry per realm that has matched a RegExp
    pub last_matches: Vec<crate::regexp::LastMatch>,
    /// Which of the VMs of this instance it is
    pub agent: u32,
    /// Whether `Atomics.wait` stops the VM until another one wakes it. Alone, it would wait for ever.
    pub can_block: bool,
    /// Whether any object was ever marked, so that programs without one pay nothing
    has_htmldda: bool,
    /// The functions that settle the promises of `Atomics.waitAsync`, by the number of the call
    pub wait_resolvers: Vec<(u32, JsValue)>,
    pub boot_groups: Vec<crate::portable::boot::BootGroup>,
    pub last_wait: u32,
}

impl Heap {
    pub fn new() -> Self {
        Self {
            received: Vec::new(),
            kept_for_modules: Vec::new(),
            time_zone: None,
            slots: Vec::with_capacity(256),
            free_list: Vec::new(),
            live_count: 0,
            gc_threshold: 8192,
            total_collections: 0,
            minors_left: 0,
            mark_stack: Vec::with_capacity(128),
            weak: Vec::new(),
            kept: Vec::new(),
            kept_limit: 0,
            finalized: VecDeque::new(),
            alloc_realm_id: 0,
            gc_suspended: false,
            zones: Default::default(),
            boot_groups: Vec::new(),
            random_state: 0,
            resolver_props: PropList::new(),
            last_matches: Vec::new(),
            agent: 0,
            can_block: false,
            has_htmldda: false,
            wait_resolvers: Vec::new(),
            last_wait: 0,
        }
    }

    /// Next `Math.random` value in [0, 1).
    pub(crate) fn next_random(&mut self) -> f64 {
        self.random_state = self.random_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.random_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn reset(&mut self) {
        self.slots.clear();
        self.free_list.clear();
        self.live_count = 0;
        self.gc_threshold = 8192;
        self.minors_left = 0;
        self.mark_stack.clear();
        self.weak.clear();
        self.kept.clear();
        self.finalized.clear();
    }

    #[inline(always)]
    pub fn should_collect(&self) -> bool {
        self.should_collect_after(0)
    }

    #[inline(always)]
    pub(crate) fn should_collect_after(&self, allocations: usize) -> bool {
        self.live_count + allocations >= self.gc_threshold
    }

    #[inline(always)]
    pub fn live_count(&self) -> usize {
        self.live_count
    }

    #[inline(always)]
    pub fn slot_capacity(&self) -> usize {
        self.slots.len()
    }

    #[inline(always)]
    pub fn total_collections(&self) -> usize {
        self.total_collections
    }

    #[inline(always)]
    pub fn gc_threshold(&self) -> usize {
        self.gc_threshold
    }

    pub fn set_gc_threshold(&mut self, threshold: usize) {
        self.gc_threshold = threshold.max(1);
        self.minors_left = 0;
    }

    pub(crate) fn can_collect_young(&self) -> bool {
        self.minors_left != 0 && self.should_collect()
    }

    #[inline(always)]
    pub fn alloc(&mut self, mut obj: HeapObj) -> GcRef {
        match &mut obj {
            HeapObj::Fn(f) => f.realm_id = self.alloc_realm_id,
            HeapObj::NativeFn(nf) => nf.realm_id = self.alloc_realm_id,
            // Losing the last strong reference can be observable for these.
            HeapObj::Registry(_) | HeapObj::Native(_) => self.minors_left = 0,
            HeapObj::Object(o) if o.cls == CLS_WEAKREF => self.minors_left = 0,
            HeapObj::ArrayBuffer(b) if b.shared => self.minors_left = 0,
            HeapObj::Iterator(it) => {
                if let Some(r) = it.collection() {
                    match self.get_mut(r) {
                        HeapObj::Map(m) => m.entries.iters += 1,
                        HeapObj::Set(s) => s.entries.iters += 1,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        self.live_count += 1;
        if let Some(idx) = self.free_list.pop() {
            let slot = &mut self.slots[idx as usize];
            slot.obj = Some(obj);
            slot.marked = false;
            slot.changed = false;
            slot.boot = false;
            slot.htmldda = false;
            slot.ext = None;
            GcRef(idx)
        } else {
            self.append_slot(obj)
        }
    }

    #[inline(never)]
    fn append_slot(&mut self, obj: HeapObj) -> GcRef {
        let idx = self.slots.len() as u32;
        // An instruction can allocate several objects before a GC safepoint.
        // Allow one small extension when the arena fills at the threshold.
        // Further growth before collection uses the ordinary doubling policy.
        if self.slots.len() == self.gc_threshold && self.slots.len() == self.slots.capacity() {
            self.slots.reserve_exact(64);
        }
        self.slots.push(HeapSlot {
            obj: Some(obj),
            marked: false,
            changed: false,
            boot: false,
            htmldda: false,
            ext: None,
        });
        GcRef(idx)
    }

    pub fn hash_value(&self, key: JsValue) -> u32 {
        hash_value(key, || match self.get(key.as_bigint()?) {
            HeapObj::BigInt(b) => Some(b),
            _ => None,
        })
    }

    /// An iterator over the map or set `r` finished or was collected.
    pub fn release_collection_iter(&mut self, r: GcRef) {
        fn release<E: Entry>(entries: &mut Entries<E>) {
            entries.iters = entries.iters.saturating_sub(1);
            entries.tidy();
        }
        match self.slots[r.0 as usize].obj.as_mut() {
            Some(HeapObj::Map(m)) => release(&mut m.entries),
            Some(HeapObj::Set(s)) => release(&mut s.entries),
            _ => {}
        }
    }

    /// Delete an entry of the map or set `r`, or all of them, without making its iterators skip an entry.
    pub fn delete_collection_entry(&mut self, r: GcRef, position: Option<usize>) {
        fn delete<E: Entry>(entries: &mut Entries<E>, position: Option<usize>, slots: usize) -> bool {
            match position {
                Some(i) => entries.delete(i),
                None => entries.clear(),
            }
            entries.has_much_garbage(slots)
        }
        let slots = self.slots.len();
        let has_much_garbage = match self.get_mut(r) {
            HeapObj::Map(m) => delete(&mut m.entries, position, slots),
            HeapObj::Set(s) => delete(&mut s.entries, position, slots),
            _ => false,
        };
        // Abandoned iterators keep `iters` up until the next collection. Compacting walks the whole
        // heap, so wait until the deleted entries are worth it.
        if has_much_garbage {
            self.compact_collection(r);
        }
    }

    #[cold]
    fn compact_collection(&mut self, r: GcRef) {
        /// For every position, the number of entries before it
        fn before<E: Entry>(entries: &Entries<E>) -> Vec<usize> {
            let mut live = 0;
            (0..entries.end()).map(|i| (live, live += !entries.at(i).key().is_empty() as usize).0).collect()
        }
        fn compact<E: Entry>(entries: &mut Entries<E>, iters: usize) {
            entries.compact();
            entries.iters = iters;
        }
        let (live_before, live) = match self.get(r) {
            HeapObj::Map(m) => (before(&m.entries), m.len()),
            HeapObj::Set(s) => (before(&s.entries), s.len()),
            _ => return,
        };
        let mut iters = 0;
        for slot in &mut self.slots {
            if let Some(HeapObj::Iterator(it)) = slot.obj.as_mut() {
                if it.collection() == Some(r) {
                    iters += 1;
                    it.index = live_before.get(it.index).copied().unwrap_or(live);
                }
            }
        }
        match self.get_mut(r) {
            HeapObj::Map(m) => compact(&mut m.entries, iters),
            HeapObj::Set(s) => compact(&mut s.entries, iters),
            _ => {}
        }
    }

    #[inline(always)]
    pub fn get(&self, r: GcRef) -> &HeapObj {
        self.slots[r.0 as usize]
            .obj
            .as_ref()
            .expect("dangling GcRef")
    }

    #[inline(always)]
    pub fn get_opt(&self, idx: usize) -> Option<&HeapObj> {
        self.slots.get(idx).and_then(|s| s.obj.as_ref())
    }

    /// The write barrier covers the object and any extra properties in this slot.
    #[inline(always)]
    fn writable_slot(&mut self, r: GcRef) -> &mut HeapSlot {
        let slot = &mut self.slots[r.0 as usize];
        slot.changed = true;
        slot
    }

    #[inline(always)]
    pub fn get_mut(&mut self, r: GcRef) -> &mut HeapObj {
        self.writable_slot(r).obj.as_mut().expect("dangling GcRef")
    }

    /// Overwrite a plain dense element. A miss must not mark unrelated
    /// objects as changed. A hit uses the same write barrier as get_mut.
    #[inline(always)]
    pub(crate) fn overwrite_dense(&mut self, r: GcRef, index: usize, value: JsValue) -> bool {
        let slot = &mut self.slots[r.0 as usize];
        let Some(HeapObj::Array(a)) = &mut slot.obj else { return false };
        if a.props.is_some() { return false; }
        let Some(element) = a.elements.get_mut(index) else { return false };
        if element.is_empty() { return false; }
        *element = value;
        slot.changed = true;
        true
    }

    #[inline(always)]
    pub fn is_live(&self, r: GcRef) -> bool {
        self.slots
            .get(r.0 as usize)
            .map_or(false, |s| s.obj.is_some())
    }

    #[inline(always)]
    pub fn get_env(&self, r: GcRef) -> &JsEnv {
        match self.get(r) {
            HeapObj::Env(e) => e,
            _ => panic!("expected Env"),
        }
    }

    #[inline(always)]
    pub fn get_env_mut(&mut self, r: GcRef) -> &mut JsEnv {
        match self.get_mut(r) {
            HeapObj::Env(e) => e,
            _ => panic!("expected Env"),
        }
    }

    /// Walk `depth` parent links from `scope`.
    #[inline(always)]
    pub fn env_outer(&self, mut scope: GcRef, mut depth: u32) -> GcRef {
        while depth > 0 {
            scope = self.get_env(scope).parent.expect("missing parent env");
            depth -= 1;
        }
        scope
    }

    /// Resolve a variable name dynamically up the scope chain.
    #[inline]
    pub fn env_resolve_opt(&self, start: GcRef, name: StrRef) -> Option<(GcRef, usize)> {
        let mut cur = Some(start);
        while let Some(c) = cur {
            let env = self.get_env(c);
            if let Some(idx) = env.resolve_index(name) {
                return Some((c, idx));
            }
            if let Some(ind) = &env.indirect {
                if let Some(&(_, tenv, tname)) = ind.iter().find(|(ln, _, _)| *ln == name) {
                    if let Some(slot) = self.get_env(tenv).resolve_index(tname) {
                        return Some((tenv, slot));
                    }
                }
            }
            cur = env.parent;
        }
        None
    }

    /// Get prototype of any heap object.
    pub fn proto_of(&self, r: GcRef) -> Option<GcRef> {
        match self.get(r) {
            HeapObj::Object(o) => o.proto,
            HeapObj::Array(a) => a.proto,
            HeapObj::Fn(f) => f.proto,
            HeapObj::NativeFn(f) => f.proto,
            HeapObj::BoundFn(f) => f.proto,
            HeapObj::Map(m) => m.proto,
            HeapObj::Set(s) => s.proto,
            HeapObj::WeakMap(w) => w.proto,
            HeapObj::ArrayBuffer(b) => b.proto,
            HeapObj::TypedArray(t) => t.proto,
            HeapObj::DataView(dv) => dv.proto,
            HeapObj::Iterator(it) => it.proto,
            HeapObj::Generator(g) => g.proto,
            HeapObj::Promise(p) => p.proto,
            HeapObj::PromiseResolver(pr) => pr.proto,
            HeapObj::RegExp(re) => re.proto,
            _ => None,
        }
    }

    pub fn set_proto(&mut self, r: GcRef, proto: Option<GcRef>) {
        match self.get_mut(r) {
            HeapObj::Object(o) => o.proto = proto,
            HeapObj::Array(a) => a.proto = proto,
            HeapObj::Fn(f) => f.proto = proto,
            HeapObj::NativeFn(f) => f.proto = proto,
            HeapObj::BoundFn(f) => f.proto = proto,
            HeapObj::Map(m) => m.proto = proto,
            HeapObj::Set(s) => s.proto = proto,
            HeapObj::WeakMap(w) => w.proto = proto,
            HeapObj::ArrayBuffer(b) => b.proto = proto,
            HeapObj::TypedArray(t) => t.proto = proto,
            HeapObj::DataView(dv) => dv.proto = proto,
            HeapObj::Iterator(it) => it.proto = proto,
            HeapObj::Generator(g) => g.proto = proto,
            HeapObj::Promise(p) => p.proto = proto,
            HeapObj::PromiseResolver(pr) => pr.proto = proto,
            HeapObj::RegExp(re) => re.proto = proto,
            _ => {}
        }
    }

    pub fn own_props(&self, r: GcRef) -> Option<&PropList> {
        match self.get(r) {
            HeapObj::Object(o) => Some(&o.props),
            HeapObj::Array(a) => a.props.as_deref(),
            HeapObj::TypedArray(t) => t.props.as_deref(),
            HeapObj::DataView(dv) => dv.props.as_deref(),
            HeapObj::Fn(f) => f.props.as_ref(),
            HeapObj::NativeFn(f) => f.props.as_deref(),
            HeapObj::BoundFn(f) => f.props.as_deref(),
            HeapObj::RegExp(re) => re.props.as_deref(),
            HeapObj::Map(m) => m.props.as_deref(),
            HeapObj::Set(s) => s.props.as_deref(),
            HeapObj::WeakMap(w) => w.props.as_deref(),
            HeapObj::Promise(p) => p.props.as_deref(),
            HeapObj::ArrayBuffer(_) | HeapObj::Iterator(_) | HeapObj::Generator(_) | HeapObj::AutoAccessorFn(_) => {
                self.slots[r.0 as usize].ext.as_ref().map(|e| &e.props)
            }
            HeapObj::PromiseResolver(_) => {
                Some(self.slots[r.0 as usize].ext.as_ref().map_or(&self.resolver_props, |e| &e.props))
            }
            _ => None,
        }
    }

    pub fn own_props_mut(&mut self, r: GcRef) -> Option<&mut PropList> {
        if matches!(
            self.get(r),
            HeapObj::ArrayBuffer(_) | HeapObj::Iterator(_) | HeapObj::Generator(_) | HeapObj::AutoAccessorFn(_) | HeapObj::PromiseResolver(_)
        ) {
            return Some(&mut self.slot_ext(r).props);
        }
        match self.get_mut(r) {
            HeapObj::Object(o) => Some(&mut o.props),
            HeapObj::Array(a) => Some(a.props.get_or_insert_with(|| Box::new(PropList::new()))),
            HeapObj::TypedArray(t) => Some(t.props.get_or_insert_with(|| Box::new(PropList::new()))),
            HeapObj::DataView(dv) => Some(dv.props.get_or_insert_with(|| Box::new(PropList::new()))),
            HeapObj::Fn(f) => Some(f.props.get_or_insert_with(PropList::new)),
            HeapObj::NativeFn(f) => Some(f.props.get_or_insert_with(|| Box::new(PropList::new()))),
            HeapObj::BoundFn(f) => Some(f.props.get_or_insert_with(|| Box::new(PropList::new()))),
            HeapObj::RegExp(re) => Some(re.props.get_or_insert_with(|| Box::new(PropList::new()))),
            HeapObj::Map(m) => Some(m.props.get_or_insert_with(|| Box::new(PropList::new()))),
            HeapObj::Set(s) => Some(s.props.get_or_insert_with(|| Box::new(PropList::new()))),
            HeapObj::WeakMap(w) => Some(w.props.get_or_insert_with(|| Box::new(PropList::new()))),
            HeapObj::Promise(p) => Some(p.props.get_or_insert_with(|| Box::new(PropList::new()))),
            _ => None,
        }
    }

    pub fn is_extensible(&self, r: GcRef) -> bool {
        match self.get(r) {
            HeapObj::Object(o) => o.extensible,
            HeapObj::Array(a) => a.extensible,
            _ => !self.slots[r.0 as usize].ext.as_ref().map_or(false, |e| e.non_extensible),
        }
    }

    pub fn is_immutable_proto(&self, r: GcRef) -> bool {
        matches!(self.get(r), HeapObj::Object(o) if o.cls == CLS_OBJECT_PROTO)
    }

    /// False for a typed array whose length can change, which must stay extensible
    pub fn is_fixed_length(&self, r: GcRef) -> bool {
        let HeapObj::TypedArray(t) = self.get(r) else { return true };
        let HeapObj::ArrayBuffer(b) = self.get(t.buffer) else { return true };
        !t.length_tracking && (b.shared || b.max_byte_length.is_none())
    }

    pub fn prevent_extensions(&mut self, r: GcRef) {
        match self.get_mut(r) {
            HeapObj::Object(o) => o.extensible = false,
            HeapObj::Array(a) => a.extensible = false,
            _ => self.slot_ext(r).non_extensible = true,
        }
    }

    /// Fill an object that was just made and that nothing has looked at.
    pub(crate) fn replace_obj(&mut self, r: GcRef, obj: HeapObj) {
        self.writable_slot(r).obj = Some(obj);
    }

    /// Private arrays used by a built-in. As with get_mut, an old array
    /// receiving a new value needs tracing on the next young collection.
    pub(crate) fn raw_lists_mut<const N: usize>(&mut self, lists: [GcRef; N]) -> Option<[&mut Vec<JsValue>; N]> {
        let slots = self.slots.get_disjoint_mut(lists.map(|r| r.0 as usize)).ok()?;
        if !slots.iter().all(|s| matches!(s.obj.as_ref(), Some(HeapObj::Array(a))
            if a.proto.is_none() && a.props.is_none() && a.sparse.is_none() && a.extensible))
        {
            return None;
        }
        Some(slots.map(|slot| {
            slot.changed = true;
            let Some(HeapObj::Array(a)) = slot.obj.as_mut() else { unreachable!() };
            &mut a.elements
        }))
    }

    /// Borrow both sides of a copy only when the backing stores are distinct. Two
    /// SharedArrayBuffer objects can refer to the same bytes even in different slots.
    pub(crate) fn distinct_buffers(&mut self, from: GcRef, to: GcRef) -> Option<(&crate::agents::Bytes, &mut crate::agents::Bytes)> {
        let [a, b] = self.slots.get_disjoint_mut([from.0 as usize, to.0 as usize]).ok()?;
        let (HeapObj::ArrayBuffer(src), HeapObj::ArrayBuffer(dst)) = (a.obj.as_ref()?, b.obj.as_mut()?) else { return None };
        if src.data.is_same(&dst.data) {
            return None;
        }
        Some((&src.data, &mut dst.data))
    }

    pub fn array_len(&self, r: GcRef) -> usize {
        match self.get(r) {
            HeapObj::Array(a) => a.len(),
            _ => 0,
        }
    }

    /// Give an object the [[IsHTMLDDA]] slot of ES262 Annex B, which browsers use for `document.all`: `typeof` says
    /// "undefined", it is falsy, and it equals `null` and `undefined` with `==`. A proxy has a mark of its own.
    pub fn mark_htmldda(&mut self, r: GcRef) {
        self.has_htmldda = true;
        self.slots[r.0 as usize].htmldda = true;
    }

    #[inline(always)]
    pub fn is_htmldda(&self, v: JsValue) -> bool {
        self.has_htmldda && v.as_obj().is_some_and(|r| self.slots[r.0 as usize].htmldda)
    }

    pub fn is_callable(&self, mut r: GcRef) -> bool {
        loop {
            match self.get(r) {
                HeapObj::Fn(_)
                | HeapObj::NativeFn(_)
                | HeapObj::BoundFn(_)
                | HeapObj::PromiseResolver(_)
                | HeapObj::AutoAccessorFn(_)
                | HeapObj::ProxyRevoker(_) => return true,
                HeapObj::Proxy(px) => r = px.target,
                _ => return false,
            }
        }
    }

    fn slot_ext(&mut self, r: GcRef) -> &mut SlotExt {
        // The functions of a promise share their initial properties
        let shared = match self.get(r) {
            HeapObj::PromiseResolver(_) if self.slots[r.0 as usize].ext.is_none() => self.resolver_props.clone(),
            _ => PropList::new(),
        };
        self.writable_slot(r).ext.get_or_insert_with(|| Box::new(SlotExt { non_extensible: false, props: shared, class: None }))
    }

    pub(crate) fn class_ext(&self, r: GcRef) -> Option<&ClassExt> {
        self.slots[r.0 as usize].ext.as_ref()?.class.as_ref()
    }

    pub(crate) fn class_ext_mut(&mut self, r: GcRef) -> &mut ClassExt {
        self.slot_ext(r).class.get_or_insert_with(ClassExt::default)
    }

    pub fn array_len_writable(&self, a: &JsArray, length: StrRef) -> bool {
        a.props
            .as_deref()
            .and_then(|p| prop_list_get(p, PropKey::Str(length)))
            .map_or(true, |d| !matches!(d.kind, PropKind::Data { writable: false, .. }))
    }

    /// ArraySetLength: false when a non-configurable element stopped the array from shrinking further.
    pub fn set_array_len(&mut self, r: GcRef, new_len: usize, strings: &StringPool) -> bool {
        let HeapObj::Array(a) = self.get_mut(r) else { return true };
        let mut len = new_len;
        if let Some(props) = a.props.as_mut().filter(|_| new_len < a.elements.len().max(a.sparse.as_ref().map_or(0, |t| t.len))) {
            let index = |k: &PropKey| match k {
                PropKey::Str(s) => strings.get(*s).array_index(),
                _ => None,
            };
            for (k, d) in props.iter() {
                if let Some(i) = index(k).filter(|&i| i >= len && !d.configurable) {
                    len = i + 1;
                }
            }
            props.retain(|k| index(k).map_or(true, |i| i < len));
            REMOVED_PROPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        a.resize(len);
        len == new_len
    }

    pub fn define_own_prop(&mut self, r: GcRef, key: PropKey, desc: PropDesc) {
        if let Some(props) = self.own_props_mut(r) {
            prop_list_define(props, key, desc);
        }
    }

    pub fn define_own_str_prop(&mut self, r: GcRef, key: StrRef, desc: PropDesc) {
        self.define_own_prop(r, PropKey::Str(key), desc);
    }

    #[inline(always)]
    fn mark_ref(&mut self, r: GcRef) {
        let slot = &mut self.slots[r.0 as usize];
        if !slot.marked && slot.obj.is_some() {
            slot.marked = true;
            self.mark_stack.push(r);
        }
    }

    fn drain_mark_stack(&mut self, strings: &mut StringPool, marks: &mut ProgramMarks, programs: &[CompiledProgram]) {
        // Values of weak maps whose key is not marked yet: the last one for each key, and the one before each
        let mut waiting: HashMap<u32, usize> = HashMap::new();
        let mut values: Vec<(JsValue, usize)> = Vec::new();
        let mut child_refs: Vec<GcRef> = Vec::new();
        loop {
            let Some(r) = self.mark_stack.pop() else {
                let Some(i) = marks.pending.pop() else { return };
                programs[i].trace(&mut Tracer { refs: &mut child_refs, strings: &mut *strings, programs: &mut *marks });
                for cr in child_refs.drain(..) {
                    self.mark_ref(cr);
                }
                continue;
            };
            if let Some(obj) = self.slots[r.0 as usize].obj.as_ref() {
                let mut tracer = Tracer { refs: &mut child_refs, strings: &mut *strings, programs: &mut *marks };
                tracer.children(obj);
                if let Some(ext) = &self.slots[r.0 as usize].ext {
                    tracer.props(&ext.props);
                    if let Some(class) = &ext.class {
                        for item in class.static_inits.iter().chain(&class.instance_inits) {
                            tracer.class_init(item);
                        }
                        if let Some((prog_id, _)) = class.site {
                            tracer.program(prog_id);
                        }
                    }
                }
                let entries = match obj {
                    HeapObj::WeakMap(w) => Some(&w.objects),
                    HeapObj::PrivateBrand(brand) => Some(&brand.entries),
                    HeapObj::Registry(_) | HeapObj::Object(JsObject { cls: CLS_WEAKREF, .. }) => {
                        self.minors_left = 0;
                        self.weak.push(r);
                        None
                    }
                    HeapObj::Native(_) | HeapObj::ArrayBuffer(JsArrayBuffer { shared: true, .. }) => {
                        self.minors_left = 0;
                        None
                    }
                    _ => None,
                };
                if let Some(objects) = entries {
                    self.weak.push(r);
                    for &(key, value) in objects.entries() {
                        if self.slots[key as usize].marked {
                            tracer.val(value);
                        } else if value.as_gc_ref().is_some() || value.is_str() {
                            values.push((value, waiting.insert(key, values.len()).unwrap_or(usize::MAX)));
                        }
                    }
                }
                if !waiting.is_empty() {
                    let mut next = waiting.remove(&r.0).unwrap_or(usize::MAX);
                    while next != usize::MAX {
                        tracer.val(values[next].0);
                        next = values[next].1;
                    }
                }
            }
            for cr in child_refs.drain(..) {
                self.mark_ref(cr);
            }
        }
    }

    /// The job that runs has seen this target of a `WeakRef`, so it has to stay until the job ends.
    pub fn keep_for_job(&mut self, target: JsValue) {
        let Some(r) = target.as_obj() else { return };
        if self.kept.last() == Some(&r) {
            return;
        }
        self.kept.push(r);
        if self.kept.len() > self.kept_limit {
            self.kept.sort_unstable_by_key(|r| r.0);
            self.kept.dedup();
            self.kept_limit = (self.kept.len() * 2).max(1024);
        }
    }

    pub fn release_kept(&mut self) {
        self.kept.clear();
    }

    pub fn has_finalized(&self) -> bool {
        !self.finalized.is_empty()
    }

    /// The callback of a `FinalizationRegistry` that has to run, and its argument
    pub fn next_finalized(&mut self) -> Option<(JsValue, JsValue)> {
        while let Some(&r) = self.finalized.front() {
            if let HeapObj::Registry(reg) = self.get_mut(r) {
                if let Some(held) = reg.next_gone() {
                    return Some((reg.callback, held));
                }
            }
            self.finalized.pop_front();
        }
        None
    }

    /// Give back the slots after the last object. Nothing refers to them.
    pub fn trim(&mut self) {
        let used = self.slots.iter().rposition(|slot| slot.obj.is_some()).map_or(0, |i| i + 1);
        self.slots.truncate(used);
        self.slots.shrink_to_fit();
        for slot in self.slots.iter_mut().filter(|slot| slot.obj.is_none() && slot.ext.is_none()) {
            // SAFETY: the slot owns nothing. Its old content would only take space in a snapshot.
            unsafe {
                core::ptr::write_bytes(slot, 0, 1);
                core::ptr::addr_of_mut!((*(slot as *mut HeapSlot)).obj).write(None);
            }
        }
        self.free_list.retain(|&i| (i as usize) < used);
        self.free_list.shrink_to_fit();
        self.mark_stack = Vec::new();
        self.weak = Vec::new();
    }

    /// A full collection starts without marks. For a young collection, unchanged survivors
    /// are already marked, and every changed survivor is a root. All survivors become old.
    pub(crate) fn collect(
        &mut self, strings: &mut StringPool, marks: &mut ProgramMarks, programs: &[CompiledProgram],
        root_refs: &[GcRef], young_only: bool,
    ) {
        self.mark_stack.clear();
        self.weak.clear();
        if young_only {
            debug_assert!(self.minors_left > 0);
            self.minors_left -= 1;
            for (i, slot) in self.slots.iter().enumerate() {
                if slot.marked && slot.changed {
                    self.mark_stack.push(GcRef(i as u32));
                }
            }
        } else {
            self.minors_left = 3;
            for slot in &mut self.slots {
                slot.marked = false;
            }
        }

        for &r in root_refs {
            self.mark_ref(r);
        }
        for i in 0..self.kept.len() {
            self.mark_ref(self.kept[i]);
        }
        for i in 0..self.finalized.len() {
            self.mark_ref(self.finalized[i]);
        }
        self.drain_mark_stack(strings, marks, programs);

        let mut weak = core::mem::take(&mut self.weak);
        for r in weak.drain(..) {
            // Taken out, so that it can look at the other slots
            let mut obj = self.slots[r.0 as usize].obj.take();
            let is_live = |id: GcRef| self.slots[id.0 as usize].marked;
            match &mut obj {
                Some(HeapObj::WeakMap(w)) => w.objects.retain(|id| is_live(GcRef(id))),
                Some(HeapObj::PrivateBrand(pb)) => pb.entries.retain(|id| is_live(GcRef(id))),
                Some(HeapObj::Registry(reg)) => {
                    if reg.sweep(is_live) && !self.finalized.contains(&r) {
                        self.finalized.push_back(r);
                    }
                }
                Some(HeapObj::Object(o)) => {
                    if o.primitive.and_then(|v| v.as_obj()).is_some_and(|target| !is_live(target)) {
                        o.primitive = Some(JsValue::UNDEFINED);
                    }
                }
                _ => {}
            }
            self.slots[r.0 as usize].obj = obj;
        }

        self.weak = weak;

        // Sweep: drop unmarked objects (running Rust Drop finalizers immediately).
        let mut live = 0usize;
        let mut dead_iters = Vec::new();
        // Backwards, so that the first free slots are used first
        for (i, slot) in self.slots.iter_mut().enumerate().rev() {
            if slot.obj.is_some() {
                if slot.marked {
                    slot.changed = false;
                    live += 1;
                } else {
                    if let Some(HeapObj::Iterator(it)) = &slot.obj {
                        dead_iters.extend(it.collection());
                    }
                    slot.obj = None;
                    slot.boot = false;
                    slot.ext = None;
                    self.free_list.push(i as u32);
                }
            }
        }
        for r in dead_iters {
            self.release_collection_iter(r);
        }
        self.live_count = live;
        self.gc_threshold = (live * 2).max(live + 8192);
        self.total_collections += 1;
        if young_only {
            // An unvisited old object may still refer to any string.
            strings.marks.fill(false);
        } else {
            strings.sweep();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_agree_for_all_tail_lengths_and_encodings() {
        let mut pool = StringPool::new();
        let bytes: Vec<_> = (0u8..=255).collect();
        let units: Vec<_> = bytes.iter().map(|&b| u16::from(b) * 257).collect();
        for len in 0..=bytes.len() {
            let expected = |s: &[u16]| {
                s.iter().fold(0u64, |h, &u| h.wrapping_mul(HASH_MUL).wrapping_add(u as u64 + 1))
            };
            let latin: Vec<_> = bytes[..len].iter().copied().map(u16::from).collect();
            assert_eq!(hash_units(&bytes[..len]), expected(&latin));
            assert_eq!(hash_units(&units[..len]), expected(&units[..len]));
            let a = pool.intern_latin1(&bytes[..len]);
            let b = pool.intern_utf16(&units[len..]);
            let rope = pool.concat(a, b);
            assert_eq!(rope, pool.intern_utf16(&[latin.as_slice(), &units[len..]].concat()));
        }
    }

    #[test]
    fn heap_slot_size() {
        // Large, infrequent objects should not increase the cost of every scope, object and array.
        assert!(core::mem::size_of::<HeapObj>() <= 120);
        assert!(core::mem::size_of::<HeapSlot>() <= 136);
    }

    #[test]
    fn young_collection_traces_changes_to_survivors_and_weak_tables() {
        let mut heap = Heap::new();
        let mut strings = StringPool::new();
        let key = heap.alloc(HeapObj::Object(JsObject::new(None)));
        let parent = heap.alloc(HeapObj::Array(JsArray::new(None)));
        let weak = heap.alloc(HeapObj::WeakMap(Box::new(JsWeakMap::new(None))));
        let iter = heap.alloc(HeapObj::Iterator(JsIterator { kind: JsIterKind::Array(parent), index: 0, done: false, proto: None }));
        let roots = [key, parent, weak, iter];
        heap.collect(&mut strings, &mut ProgramMarks::new(0), &[], &roots, false);
        let name = strings.intern_str("child");
        let value = heap.alloc(HeapObj::Object(JsObject::new(None)));
        let unrooted = heap.alloc(HeapObj::Object(JsObject::new(None)));
        let dead = heap.alloc(HeapObj::Array(JsArray::new(None)));
        if let HeapObj::WeakMap(w) = heap.get_mut(weak) {
            w.set(key, JsValue::from_obj(value));
            w.set(unrooted, JsValue::from_obj(dead));
        }
        let child = heap.alloc(HeapObj::Object(JsObject::new(None)));
        let extra = heap.alloc(HeapObj::Object(JsObject::new(None)));
        heap.define_own_str_prop(iter, name, PropDesc::data(JsValue::from_obj(extra)));
        if let HeapObj::Array(a) = heap.get_mut(parent) {
            a.elements.push(JsValue::from_obj(child));
        }
        heap.collect(&mut strings, &mut ProgramMarks::new(0), &[], &roots, true);
        assert!(heap.is_live(child) && heap.is_live(value) && heap.is_live(extra));
        assert!(!heap.is_live(unrooted) && !heap.is_live(dead));

        let nested = heap.alloc(HeapObj::Array(JsArray::new(None)));
        heap.define_own_str_prop(child, name, PropDesc::data(JsValue::from_obj(nested)));
        heap.collect(&mut strings, &mut ProgramMarks::new(0), &[], &roots, true);
        assert!(heap.is_live(nested));
        heap.collect(&mut strings, &mut ProgramMarks::new(0), &[], &[weak], false);
        assert_eq!(heap.live_count(), 1);
        assert_eq!(strings.len(), 0);
    }

    #[test]
    fn large_activations_can_change_their_bindings_independently() {
        let n = INLINE_ENV_CAP + 1;
        let keys = (0..n).map(|i| StrRef(i as u32)).collect::<Vec<_>>();
        let mut layout = JsEnv::new_with_flags(None, &keys, &vec![SLOT_TDZ; n]);
        layout.share_layout();
        let mut a = layout.clone();
        let mut b = layout.clone();
        assert!(core::ptr::eq(a.names(), b.names()));
        assert!(core::ptr::eq(a.flags(), b.flags()));
        a.set_slot(0, JsValue::TRUE);
        a.set_flag(0, 0);
        assert!(core::ptr::eq(a.names(), b.names()));
        assert_eq!(a.get_flag(0), 0);
        assert_eq!(b.get_flag(0), SLOT_TDZ);
        a.delete_slot(1);
        b.push_binding(StrRef(42), JsValue::FALSE, SLOT_VAR);

        assert_eq!(layout.names(), keys);
        assert_eq!(layout.flags(), vec![SLOT_TDZ; n]);
        assert_eq!(a.len(), n);
        assert_eq!(a.names()[1], StrRef(u32::MAX));
        assert_eq!(b.names()[1], keys[1]);
        assert_eq!(b.get_flag(0), SLOT_TDZ);
        assert!(b.get_slot(0).is_undefined());
        assert_eq!(b.get_slot(n), JsValue::FALSE);
    }

    #[test]
    fn bindings_survive_growing_and_rebinding() {
        let mut env = JsEnv::new(None, &[]);
        for i in 0..2 * INLINE_ENV_CAP + 1 {
            let key = StrRef(i as u32);
            assert_eq!(env.push_binding(key, JsValue::from_i32(i as i32), SLOT_TDZ), i);
            assert_eq!(env.push_binding(key, JsValue::from_i32(i as i32 + 1), SLOT_VAR), i);
            assert_eq!(env.len(), i + 1);
        }
        env.delete_slot(1);
        for i in 0..env.len() {
            if i == 1 {
                assert_eq!(env.names()[i], StrRef(u32::MAX));
                assert!(env.slots()[i].is_undefined());
                assert_eq!(env.flags()[i], 0);
            } else {
                assert_eq!(env.names()[i], StrRef(i as u32));
                assert_eq!(env.slots()[i], JsValue::from_i32(i as i32 + 1));
                assert_eq!(env.flags()[i], SLOT_VAR);
            }
        }
    }
}

impl Default for Heap {
    fn default() -> Self {
        Self::new()
    }
}
