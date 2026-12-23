//! Managed linear-memory heap with custom arena mark-and-sweep GC,
//! ephemeron (`WeakMap`) fixpoint tracing, full JS objects/prototypes/accessors,
//! and WTF-16 / Latin-1 interned strings.

use std::collections::HashMap;

use crate::bigint::JsBigInt;
use crate::value::{GcRef, JsValue, StrRef};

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
        for (&k, &v) in &self.global_registry {
            if v == id {
                return Some(k);
            }
        }
        None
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

    pub fn code_unit_at(&self, idx: usize) -> Option<u16> {
        match self {
            JsString::Latin1(b) => b.get(idx).map(|&c| c as u16),
            JsString::Utf16(u) => u.get(idx).copied(),
        }
    }

    pub fn to_utf16(&self) -> Vec<u16> {
        match self {
            JsString::Latin1(b) => b.iter().map(|&c| c as u16).collect(),
            JsString::Utf16(u) => u.clone(),
        }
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

    pub fn cmp_utf16(&self, other: &Self) -> core::cmp::Ordering {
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

/// Interned string pool. Identical strings map to the same `StrRef(u32)` so `===` is O(1).
#[derive(Default)]
pub struct StringPool {
    pub(crate) strings: Vec<JsString>,
    intern: HashMap<JsString, StrRef>,
}

impl StringPool {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.strings.clear();
        self.intern.clear();
    }

    pub fn intern_utf16(&mut self, units: &[u16]) -> StrRef {
        let s = JsString::from_utf16(units);
        if let Some(&id) = self.intern.get(&s) {
            return id;
        }
        let id = StrRef(self.strings.len() as u32);
        self.intern.insert(s.clone(), id);
        self.strings.push(s);
        id
    }

    pub fn intern_str(&mut self, s: &str) -> StrRef {
        let js = JsString::from_str_slice(s);
        if let Some(&id) = self.intern.get(&js) {
            return id;
        }
        let id = StrRef(self.strings.len() as u32);
        self.intern.insert(js.clone(), id);
        self.strings.push(js);
        id
    }

    pub fn concat(&mut self, a: StrRef, b: StrRef) -> StrRef {
        match (&self.strings[a.0 as usize], &self.strings[b.0 as usize]) {
            (JsString::Latin1(la), JsString::Latin1(lb)) => {
                let mut out = Vec::with_capacity(la.len() + lb.len());
                out.extend_from_slice(la);
                out.extend_from_slice(lb);
                let js = JsString::Latin1(out);
                if let Some(&id) = self.intern.get(&js) {
                    return id;
                }
                let id = StrRef(self.strings.len() as u32);
                self.intern.insert(js.clone(), id);
                self.strings.push(js);
                id
            }
            (sa, sb) => {
                let mut out = sa.to_utf16();
                out.extend(sb.to_utf16());
                self.intern_utf16(&out)
            }
        }
    }

    #[inline(always)]
    pub fn get(&self, r: StrRef) -> &JsString {
        &self.strings[r.0 as usize]
    }

    #[inline(always)]
    pub fn is_empty(&self, r: StrRef) -> bool {
        self.strings[r.0 as usize].is_empty()
    }

    pub fn len(&self) -> usize {
        self.strings.len()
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

pub const ENV_BLOCK: u8 = 0;
pub const ENV_VAR: u8 = 1;
pub const ENV_PARAM: u8 = 2;
pub const ENV_GLOBAL: u8 = 3;

const INLINE_ENV_CAP: usize = 6;

pub struct JsEnv {
    pub parent: Option<GcRef>,
    pub with_obj: Option<GcRef>,
    pub env_kind: u8,
    /// Live ES module indirect bindings: `(local_name, target_env, target_name)`.
    pub indirect: Option<Box<Vec<(StrRef, GcRef, StrRef)>>>,
    len: usize,
    inline_names: [StrRef; INLINE_ENV_CAP],
    inline_slots: [JsValue; INLINE_ENV_CAP],
    inline_flags: [u8; INLINE_ENV_CAP],
    spill_names: Vec<StrRef>,
    spill_slots: Vec<JsValue>,
    spill_flags: Vec<u8>,
}

impl JsEnv {
    #[inline]
    pub fn new(parent: Option<GcRef>, names: &[StrRef]) -> Self {
        let len = names.len();
        let mut inline_names = [StrRef(0); INLINE_ENV_CAP];
        let inline_slots = [JsValue::UNDEFINED; INLINE_ENV_CAP];
        let inline_flags = [0u8; INLINE_ENV_CAP];
        if len <= INLINE_ENV_CAP {
            inline_names[..len].copy_from_slice(names);
            Self {
                parent,
                with_obj: None,
                env_kind: ENV_BLOCK,
                indirect: None,
                len,
                inline_names,
                inline_slots,
                inline_flags,
                spill_names: Vec::new(),
                spill_slots: Vec::new(),
                spill_flags: Vec::new(),
            }
        } else {
            Self {
                parent,
                with_obj: None,
                env_kind: ENV_BLOCK,
                indirect: None,
                len,
                inline_names,
                inline_slots,
                inline_flags,
                spill_names: names.to_vec(),
                spill_slots: vec![JsValue::UNDEFINED; len],
                spill_flags: vec![0u8; len],
            }
        }
    }

    pub fn new_with_obj(parent: Option<GcRef>, with_obj: GcRef) -> Self {
        let mut e = Self::new(parent, &[]);
        e.with_obj = Some(with_obj);
        e
    }

    pub fn new_with_flags(parent: Option<GcRef>, names: &[StrRef], flags: &[u8]) -> Self {
        let mut env = Self::new(parent, names);
        if env.len <= INLINE_ENV_CAP {
            env.inline_flags[..env.len].copy_from_slice(flags);
        } else {
            env.spill_flags.copy_from_slice(flags);
        }
        env
    }

    pub fn push_binding(&mut self, name: StrRef, value: JsValue, flag: u8) -> usize {
        if let Some(idx) = self.resolve_index(name) {
            self.set_slot(idx, value);
            self.set_flag(idx, flag);
            return idx;
        }
        if self.len < INLINE_ENV_CAP && self.spill_names.is_empty() {
            let idx = self.len;
            self.inline_names[idx] = name;
            self.inline_slots[idx] = value;
            self.inline_flags[idx] = flag;
            self.len += 1;
            idx
        } else {
            if self.spill_names.is_empty() && self.len > 0 {
                self.spill_names.extend_from_slice(&self.inline_names[..self.len]);
                self.spill_slots.extend_from_slice(&self.inline_slots[..self.len]);
                self.spill_flags.extend_from_slice(&self.inline_flags[..self.len]);
            }
            let idx = self.len;
            self.spill_names.push(name);
            self.spill_slots.push(value);
            self.spill_flags.push(flag);
            self.len += 1;
            idx
        }
    }

    pub fn delete_slot(&mut self, idx: usize) {
        if idx >= self.len {
            return;
        }
        if self.spill_names.is_empty() {
            self.inline_names[idx] = StrRef(u32::MAX);
            self.inline_slots[idx] = JsValue::UNDEFINED;
            self.inline_flags[idx] = 0;
        } else {
            self.spill_names[idx] = StrRef(u32::MAX);
            self.spill_slots[idx] = JsValue::UNDEFINED;
            self.spill_flags[idx] = 0;
        }
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline(always)]
    pub fn slots(&self) -> &[JsValue] {
        if self.spill_names.is_empty() {
            &self.inline_slots[..self.len]
        } else {
            &self.spill_slots
        }
    }

    #[inline(always)]
    pub fn names(&self) -> &[StrRef] {
        if self.spill_names.is_empty() {
            &self.inline_names[..self.len]
        } else {
            &self.spill_names
        }
    }

    #[inline(always)]
    pub fn flags(&self) -> &[u8] {
        if self.spill_names.is_empty() {
            &self.inline_flags[..self.len]
        } else {
            &self.spill_flags
        }
    }

    #[inline(always)]
    pub fn get_slot(&self, idx: usize) -> JsValue {
        if self.spill_names.is_empty() {
            self.inline_slots[idx]
        } else {
            self.spill_slots[idx]
        }
    }

    #[inline(always)]
    pub fn set_slot(&mut self, idx: usize, v: JsValue) {
        if self.spill_names.is_empty() {
            self.inline_slots[idx] = v;
        } else {
            self.spill_slots[idx] = v;
        }
    }

    #[inline(always)]
    pub fn get_flag(&self, idx: usize) -> u8 {
        if self.spill_names.is_empty() {
            self.inline_flags[idx]
        } else {
            self.spill_flags[idx]
        }
    }

    #[inline(always)]
    pub fn set_flag(&mut self, idx: usize, f: u8) {
        if self.spill_names.is_empty() {
            self.inline_flags[idx] = f;
        } else {
            self.spill_flags[idx] = f;
        }
    }

    #[inline]
    pub fn resolve_index(&self, name: StrRef) -> Option<usize> {
        let names = self.names();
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

pub type PropList = Vec<(PropKey, PropDesc)>;

pub fn prop_list_get(props: &PropList, key: PropKey) -> Option<&PropDesc> {
    for (k, d) in props {
        if *k == key {
            return Some(d);
        }
    }
    None
}

pub fn prop_list_get_mut(props: &mut PropList, key: PropKey) -> Option<&mut PropDesc> {
    for (k, d) in props.iter_mut() {
        if *k == key {
            return Some(d);
        }
    }
    None
}

pub fn prop_list_set_data(props: &mut PropList, key: PropKey, value: JsValue) {
    for (k, d) in props.iter_mut() {
        if *k == key {
            d.kind = PropKind::Data { value, writable: true };
            return;
        }
    }
    props.push((key, PropDesc::data(value)));
}

pub fn prop_list_define(props: &mut PropList, key: PropKey, desc: PropDesc) {
    for (k, d) in props.iter_mut() {
        if *k == key {
            *d = desc;
            return;
        }
    }
    props.push((key, desc));
}

pub fn prop_list_delete(props: &mut PropList, key: PropKey) -> bool {
    if let Some(pos) = props.iter().position(|(k, _)| *k == key) {
        if !props[pos].1.configurable {
            return false;
        }
        props.remove(pos);
    }
    true
}

pub struct JsObject {
    pub proto: Option<GcRef>,
    pub props: PropList,
    pub extensible: bool,
    pub is_error: bool,
    pub primitive: Option<JsValue>,
    /// ES262 10.4.4 Mapped Arguments exotic object: `(param_env, [(PropKey, env_slot)])`.
    pub mapped_args: Option<Box<(GcRef, Vec<(PropKey, usize)>)>>,
    /// ES262 10.4.6 Module Namespace exotic object: `(export_name, target_env, target_name)`.
    pub module_ns: Option<Box<Vec<(StrRef, GcRef, StrRef)>>>,
}

impl JsObject {
    pub fn new(proto: Option<GcRef>) -> Self {
        Self {
            proto,
            props: Vec::new(),
            extensible: true,
            is_error: false,
            primitive: None,
            mapped_args: None,
            module_ns: None,
        }
    }

    pub fn new_boxed(proto: Option<GcRef>, primitive: JsValue) -> Self {
        Self {
            proto,
            props: Vec::new(),
            extensible: true,
            is_error: false,
            primitive: Some(primitive),
            mapped_args: None,
            module_ns: None,
        }
    }
}

/// Dense JS array backed by a contiguous `Vec<JsValue>`.
pub struct JsArray {
    pub elements: Vec<JsValue>,
    pub proto: Option<GcRef>,
    pub props: Option<Box<PropList>>,
    pub extensible: bool,
}

impl JsArray {
    #[inline]
    pub fn new(proto: Option<GcRef>) -> Self {
        Self {
            elements: Vec::with_capacity(8),
            proto,
            props: None,
            extensible: true,
        }
    }

    #[inline]
    pub fn from_vec(elements: Vec<JsValue>, proto: Option<GcRef>) -> Self {
        Self {
            elements,
            proto,
            props: None,
            extensible: true,
        }
    }

    #[inline(always)]
    pub fn get(&self, idx: usize) -> JsValue {
        self.elements
            .get(idx)
            .copied()
            .filter(|v| !v.is_empty())
            .unwrap_or(JsValue::UNDEFINED)
    }

    #[inline(always)]
    pub fn get_present(&self, idx: usize) -> Option<JsValue> {
        self.elements.get(idx).copied().filter(|v| !v.is_empty())
    }

    #[inline(always)]
    pub fn set(&mut self, idx: usize, v: JsValue) {
        if idx >= 1_000_000 {
            return;
        }
        if idx >= self.elements.len() {
            self.elements.resize(idx + 1, JsValue::EMPTY);
        }
        self.elements[idx] = v;
    }
}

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
    pub props: Option<Box<PropList>>,
}

/// Leaf native Rust builtin function.
#[derive(Clone)]
pub struct JsNativeFn {
    pub id: u16,
    pub realm_id: u16,
    pub name: StrRef,
    pub length: u32,
    pub proto: Option<GcRef>,
    pub props: Option<Box<PropList>>,
}

/// ES262 `Map` (insertion-ordered SameValueZero key-value store).
pub struct JsMap {
    pub entries: Vec<(JsValue, JsValue)>,
    pub proto: Option<GcRef>,
    pub props: Option<Box<PropList>>,
}

/// ES262 `Set` (insertion-ordered SameValueZero value store).
pub struct JsSet {
    pub entries: Vec<JsValue>,
    pub proto: Option<GcRef>,
    pub props: Option<Box<PropList>>,
}

/// Ephemeron `WeakMap`: entries are retained only while their key `GcRef` is reachable.
#[derive(Default)]
pub struct JsWeakMap {
    pub entries: Vec<(GcRef, JsValue)>,
    pub sym_entries: Vec<(u32, JsValue)>,
    pub proto: Option<GcRef>,
    pub props: Option<Box<PropList>>,
}

impl JsWeakMap {
    pub fn new(proto: Option<GcRef>) -> Self {
        Self {
            entries: Vec::new(),
            sym_entries: Vec::new(),
            proto,
            props: None,
        }
    }

    pub fn set(&mut self, key: GcRef, val: JsValue) {
        for (k, v) in &mut self.entries {
            if *k == key {
                *v = val;
                return;
            }
        }
        self.entries.push((key, val));
    }

    pub fn get(&self, key: GcRef) -> JsValue {
        for &(k, v) in &self.entries {
            if k == key {
                return v;
            }
        }
        JsValue::UNDEFINED
    }

    pub fn has(&self, key: GcRef) -> bool {
        self.entries.iter().any(|&(k, _)| k == key)
    }

    pub fn delete(&mut self, key: GcRef) -> bool {
        if let Some(pos) = self.entries.iter().position(|&(k, _)| k == key) {
            self.entries.remove(pos);
            true
        } else {
            false
        }
    }

    pub fn set_sym(&mut self, key: u32, val: JsValue) {
        for (k, v) in &mut self.sym_entries {
            if *k == key {
                *v = val;
                return;
            }
        }
        self.sym_entries.push((key, val));
    }

    pub fn get_sym(&self, key: u32) -> JsValue {
        for &(k, v) in &self.sym_entries {
            if k == key {
                return v;
            }
        }
        JsValue::UNDEFINED
    }

    pub fn has_sym(&self, key: u32) -> bool {
        self.sym_entries.iter().any(|&(k, _)| k == key)
    }

    pub fn delete_sym(&mut self, key: u32) -> bool {
        if let Some(pos) = self.sym_entries.iter().position(|&(k, _)| k == key) {
            self.sym_entries.remove(pos);
            true
        } else {
            false
        }
    }
}

/// Raw linear-memory `ArrayBuffer`.
pub struct JsArrayBuffer {
    pub data: Vec<u8>,
    pub max_byte_length: Option<usize>,
    pub detached: bool,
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
}

impl TypedArrayKind {
    pub fn elem_size(self) -> usize {
        match self {
            Self::Int8 | Self::Uint8 | Self::Uint8Clamped => 1,
            Self::Int16 | Self::Uint16 => 2,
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
    /// Returns `Some(effective_len)` if in-bounds and buffer not detached, or `None` if detached/out-of-bounds.
    pub fn effective_length(&self, heap: &Heap) -> Option<usize> {
        let HeapObj::ArrayBuffer(ab) = heap.get(self.buffer) else { return None; };
        if ab.detached { return None; }
        let bl = ab.data.len();
        let esize = self.kind.elem_size();
        if self.length_tracking {
            if self.byte_offset > bl { return None; }
            Some((bl - self.byte_offset) / esize)
        } else {
            let end = self.byte_offset.checked_add(self.length.checked_mul(esize)?)?;
            if end > bl { return None; }
            Some(self.length)
        }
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
    Custom(GcRef, JsValue),
    AsyncFromSync(GcRef),
}

pub struct JsIterator {
    pub kind: JsIterKind,
    pub index: usize,
    pub done: bool,
    pub proto: Option<GcRef>,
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
}

pub const PROMISE_PENDING: u8 = 0;
pub const PROMISE_FULFILLED: u8 = 1;
pub const PROMISE_REJECTED: u8 = 2;

pub const COMB_ALL: u8 = 0;
pub const COMB_ALL_SETTLED: u8 = 1;
pub const COMB_RACE: u8 = 2;
pub const COMB_ANY: u8 = 3;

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
    Combinator {
        combinator: GcRef,
        index: usize,
    },
    AsyncGenDrain {
        gen_ref: GcRef,
    },
    AsyncFromSyncWrap {
        result_p: GcRef,
        done: bool,
    },
}

pub struct JsPromiseCombinator {
    pub kind: u8,
    pub target_promise: GcRef,
    pub results: Vec<JsValue>,
    pub remaining: usize,
    pub settled: bool,
}

pub struct JsPromise {
    pub state: u8,
    pub result: JsValue,
    pub reactions: Vec<PromiseReaction>,
    pub proto: Option<GcRef>,
    pub props: Option<Box<PropList>>,
}

/// Internal resolve/reject callable passed to `new Promise((resolve, reject) => ...)`.
#[derive(Copy, Clone, Debug)]
pub struct JsPromiseResolver {
    pub promise: GcRef,
    pub is_reject: bool,
    pub proto: Option<GcRef>,
}

/// ECMAScript `Proxy` exotic object (`handler == None` means revoked).
#[derive(Copy, Clone, Debug)]
pub struct JsProxy {
    pub target: GcRef,
    pub handler: Option<GcRef>,
}

/// Private field / method / accessor brand storage (`#name`).
pub struct JsPrivateBrand {
    pub entries: Vec<(GcRef, JsValue)>,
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
    pub awaiting_ys_kind: u8,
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

/// ECMAScript `RegExp` backed by pure-Rust `regress::Regex` (freed automatically by GC sweep Drop).
pub struct JsRegExp {
    pub regex: regress::Regex,
    pub source: StrRef,
    pub flags: StrRef,
    pub last_index: usize,
    pub global: bool,
    pub sticky: bool,
    pub ignore_case: bool,
    pub multiline: bool,
    pub dot_all: bool,
    pub unicode: bool,
    pub proto: Option<GcRef>,
    pub props: Option<Box<PropList>>,
}

impl JsRegExp {
    pub fn compile(
        source_str: &str,
        flags_str: &str,
        strings: &mut StringPool,
        proto: Option<GcRef>,
    ) -> Result<Self, String> {
        let mut flags = regress::Flags::default();
        let (mut global, mut sticky, mut icase, mut multiline, mut dot_all, mut unicode, mut has_indices, mut unicode_sets) =
            (false, false, false, false, false, false, false, false);
        for ch in flags_str.chars() {
            match ch {
                'd' if !has_indices => has_indices = true,
                'g' if !global => global = true,
                'i' if !icase => { icase = true; flags.icase = true; }
                'm' if !multiline => { multiline = true; flags.multiline = true; }
                's' if !dot_all => { dot_all = true; flags.dot_all = true; }
                'u' if !unicode => { unicode = true; flags.unicode = true; }
                'v' if !unicode_sets => { unicode_sets = true; flags.unicode_sets = true; }
                'y' if !sticky => sticky = true,
                _ => return Err(format!("Invalid regular expression flags: '{flags_str}'")),
            }
        }
        if unicode && unicode_sets {
            return Err(format!("Invalid regular expression flags: '{flags_str}'"));
        }
        let pattern = if source_str.is_empty() { "(?:)" } else { source_str };
        let regex = regress::Regex::with_flags(pattern, flags)
            .map_err(|e| format!("Invalid regular expression: {e}"))?;
        let src_ref = strings.intern_str(if source_str.is_empty() { "(?:)" } else { source_str });
        let mut canon_flags = String::with_capacity(8);
        if has_indices { canon_flags.push('d'); }
        if global { canon_flags.push('g'); }
        if icase { canon_flags.push('i'); }
        if multiline { canon_flags.push('m'); }
        if dot_all { canon_flags.push('s'); }
        if unicode { canon_flags.push('u'); }
        if unicode_sets { canon_flags.push('v'); }
        if sticky { canon_flags.push('y'); }
        let flg_ref = strings.intern_str(&canon_flags);
        let li_key = strings.intern_str("lastIndex");
        let mut props = Vec::with_capacity(1);
        prop_list_define(
            &mut props,
            PropKey::Str(li_key),
            PropDesc {
                kind: PropKind::Data { value: JsValue::from_i32(0), writable: true },
                enumerable: false,
                configurable: false,
            },
        );
        Ok(Self {
            regex,
            source: src_ref,
            flags: flg_ref,
            last_index: 0,
            global,
            sticky,
            ignore_case: icase,
            multiline,
            dot_all,
            unicode,
            proto,
            props: Some(Box::new(props)),
        })
    }
}

pub enum HeapObj {
    Env(JsEnv),
    Object(JsObject),
    Array(JsArray),
    Fn(JsFn),
    NativeFn(JsNativeFn),
    BoundFn(JsBoundFn),
    BigInt(JsBigInt),
    RegExp(JsRegExp),
    Map(JsMap),
    Set(JsSet),
    WeakMap(JsWeakMap),
    ArrayBuffer(JsArrayBuffer),
    TypedArray(JsTypedArray),
    DataView(JsDataView),
    Iterator(JsIterator),
    Generator(JsGenerator),
    Promise(JsPromise),
    PromiseResolver(JsPromiseResolver),
    PromiseCombinator(JsPromiseCombinator),
    Proxy(JsProxy),
    ProxyRevoker(GcRef),
    PrivateBrand(JsPrivateBrand),
    AutoAccessorFn(JsAutoAccessorFn),
    DecoratorList(Vec<(JsValue, GcRef)>),
    SuperRef(JsSuperRef),
    Native(NativeFinalizer),
}

pub(crate) struct HeapSlot {
    obj: Option<HeapObj>,
    marked: bool,
}

impl HeapSlot {
    #[inline]
    pub(crate) fn obj_is_none(&self) -> bool {
        self.obj.is_none()
    }
}

/// Arena-based precise mark-and-sweep GC heap.
pub struct Heap {
    pub(crate) slots: Vec<HeapSlot>,
    pub(crate) free_list: Vec<u32>,
    live_count: usize,
    gc_threshold: usize,
    total_collections: usize,
    mark_stack: Vec<GcRef>,
    weak_maps: Vec<GcRef>,
    pub alloc_realm_id: u16,
}

impl Heap {
    pub fn new() -> Self {
        Self {
            slots: Vec::with_capacity(256),
            free_list: Vec::new(),
            live_count: 0,
            gc_threshold: 8192,
            total_collections: 0,
            mark_stack: Vec::with_capacity(128),
            weak_maps: Vec::new(),
            alloc_realm_id: 0,
        }
    }

    pub fn reset(&mut self) {
        self.slots.clear();
        self.free_list.clear();
        self.live_count = 0;
        self.gc_threshold = 8192;
        self.mark_stack.clear();
        self.weak_maps.clear();
    }

    #[inline(always)]
    pub fn should_collect(&self) -> bool {
        self.live_count >= self.gc_threshold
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
    }

    #[inline(always)]
    pub fn alloc(&mut self, mut obj: HeapObj) -> GcRef {
        match &mut obj {
            HeapObj::Fn(f) => f.realm_id = self.alloc_realm_id,
            HeapObj::NativeFn(nf) => nf.realm_id = self.alloc_realm_id,
            _ => {}
        }
        self.live_count += 1;
        if let Some(idx) = self.free_list.pop() {
            let slot = &mut self.slots[idx as usize];
            slot.obj = Some(obj);
            slot.marked = false;
            GcRef(idx)
        } else {
            let idx = self.slots.len() as u32;
            self.slots.push(HeapSlot {
                obj: Some(obj),
                marked: false,
            });
            GcRef(idx)
        }
    }

    pub(crate) fn alloc_at_raw(&mut self, obj: Option<HeapObj>) {
        if obj.is_some() {
            self.live_count += 1;
        } else {
            self.free_list.push(self.slots.len() as u32);
        }
        self.slots.push(HeapSlot { obj, marked: false });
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

    #[inline(always)]
    pub fn get_mut(&mut self, r: GcRef) -> &mut HeapObj {
        self.slots[r.0 as usize]
            .obj
            .as_mut()
            .expect("dangling GcRef")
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
            HeapObj::Fn(f) => f.props.as_deref(),
            HeapObj::NativeFn(f) => f.props.as_deref(),
            HeapObj::BoundFn(f) => f.props.as_deref(),
            HeapObj::RegExp(re) => re.props.as_deref(),
            HeapObj::Map(m) => m.props.as_deref(),
            HeapObj::Set(s) => s.props.as_deref(),
            HeapObj::WeakMap(w) => w.props.as_deref(),
            HeapObj::Promise(p) => p.props.as_deref(),
            _ => None,
        }
    }

    pub fn own_props_mut(&mut self, r: GcRef) -> Option<&mut PropList> {
        match self.get_mut(r) {
            HeapObj::Object(o) => Some(&mut o.props),
            HeapObj::Array(a) => Some(a.props.get_or_insert_with(|| Box::new(Vec::new()))),
            HeapObj::TypedArray(t) => Some(t.props.get_or_insert_with(|| Box::new(Vec::new()))),
            HeapObj::DataView(dv) => Some(dv.props.get_or_insert_with(|| Box::new(Vec::new()))),
            HeapObj::Fn(f) => Some(f.props.get_or_insert_with(|| Box::new(Vec::new()))),
            HeapObj::NativeFn(f) => Some(f.props.get_or_insert_with(|| Box::new(Vec::new()))),
            HeapObj::BoundFn(f) => Some(f.props.get_or_insert_with(|| Box::new(Vec::new()))),
            HeapObj::RegExp(re) => Some(re.props.get_or_insert_with(|| Box::new(Vec::new()))),
            HeapObj::Map(m) => Some(m.props.get_or_insert_with(|| Box::new(Vec::new()))),
            HeapObj::Set(s) => Some(s.props.get_or_insert_with(|| Box::new(Vec::new()))),
            HeapObj::WeakMap(w) => Some(w.props.get_or_insert_with(|| Box::new(Vec::new()))),
            HeapObj::Promise(p) => Some(p.props.get_or_insert_with(|| Box::new(Vec::new()))),
            _ => None,
        }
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

    #[inline(always)]
    fn mark_value(&mut self, v: JsValue) {
        if let Some(r) = v.as_gc_ref() {
            self.mark_ref(r);
        }
    }

    fn drain_mark_stack(&mut self) {
        let mut child_refs: Vec<GcRef> = Vec::new();
        while let Some(r) = self.mark_stack.pop() {
            child_refs.clear();
            match self.slots[r.0 as usize].obj.as_ref() {
                Some(HeapObj::Env(env)) => {
                    if let Some(p) = env.parent {
                        child_refs.push(p);
                    }
                    if let Some(wo) = env.with_obj {
                        child_refs.push(wo);
                    }
                    if let Some(ind) = &env.indirect {
                        for &(_, target_env, _) in ind.iter() {
                            child_refs.push(target_env);
                        }
                    }
                    for &v in env.slots() {
                        if let Some(cr) = v.as_gc_ref() {
                            child_refs.push(cr);
                        }
                    }
                }
                Some(HeapObj::Object(o)) => {
                    if let Some(p) = o.proto {
                        child_refs.push(p);
                    }
                    if let Some(pv) = o.primitive {
                        if let Some(cr) = pv.as_gc_ref() {
                            child_refs.push(cr);
                        }
                    }
                    if let Some(ma) = &o.mapped_args {
                        child_refs.push(ma.0);
                    }
                    if let Some(mns) = &o.module_ns {
                        for &(_, target_env, _) in mns.iter() {
                            child_refs.push(target_env);
                        }
                    }
                    for (_, d) in &o.props {
                        match d.kind {
                            PropKind::Data { value, .. } => {
                                if let Some(cr) = value.as_gc_ref() {
                                    child_refs.push(cr);
                                }
                            }
                            PropKind::Accessor { get, set } => {
                                if let Some(g) = get {
                                    child_refs.push(g);
                                }
                                if let Some(s) = set {
                                    child_refs.push(s);
                                }
                            }
                        }
                    }
                }
                Some(HeapObj::Array(arr)) => {
                    if let Some(p) = arr.proto {
                        child_refs.push(p);
                    }
                    for &v in &arr.elements {
                        if let Some(cr) = v.as_gc_ref() {
                            child_refs.push(cr);
                        }
                    }
                    if let Some(props) = &arr.props {
                        for (_, d) in props.iter() {
                            match d.kind {
                                PropKind::Data { value, .. } => {
                                    if let Some(cr) = value.as_gc_ref() {
                                        child_refs.push(cr);
                                    }
                                }
                                PropKind::Accessor { get, set } => {
                                    if let Some(g) = get {
                                        child_refs.push(g);
                                    }
                                    if let Some(s) = set {
                                        child_refs.push(s);
                                    }
                                }
                            }
                        }
                    }
                }
                Some(HeapObj::Fn(f)) => {
                    child_refs.push(f.capture);
                    if let Some(p) = f.proto {
                        child_refs.push(p);
                    }
                    if let Some(h) = f.home_object {
                        child_refs.push(h);
                    }
                    if let Some(props) = &f.props {
                        for (_, d) in props.iter() {
                            match d.kind {
                                PropKind::Data { value, .. } => {
                                    if let Some(cr) = value.as_gc_ref() {
                                        child_refs.push(cr);
                                    }
                                }
                                PropKind::Accessor { get, set } => {
                                    if let Some(g) = get {
                                        child_refs.push(g);
                                    }
                                    if let Some(s) = set {
                                        child_refs.push(s);
                                    }
                                }
                            }
                        }
                    }
                }
                Some(HeapObj::NativeFn(f)) => {
                    if let Some(p) = f.proto {
                        child_refs.push(p);
                    }
                    if let Some(props) = &f.props {
                        for (_, d) in props.iter() {
                            match d.kind {
                                PropKind::Data { value, .. } => {
                                    if let Some(cr) = value.as_gc_ref() {
                                        child_refs.push(cr);
                                    }
                                }
                                PropKind::Accessor { get, set } => {
                                    if let Some(g) = get {
                                        child_refs.push(g);
                                    }
                                    if let Some(s) = set {
                                        child_refs.push(s);
                                    }
                                }
                            }
                        }
                    }
                }
                Some(HeapObj::BoundFn(bf)) => {
                    child_refs.push(bf.target);
                    if let Some(p) = bf.proto { child_refs.push(p); }
                    if let Some(cr) = bf.bound_this.as_gc_ref() { child_refs.push(cr); }
                    for &a in &bf.bound_args {
                        if let Some(cr) = a.as_gc_ref() { child_refs.push(cr); }
                    }
                    if let Some(props) = &bf.props {
                        for (_, d) in props.iter() {
                            match d.kind {
                                PropKind::Data { value, .. } => {
                                    if let Some(cr) = value.as_gc_ref() { child_refs.push(cr); }
                                }
                                PropKind::Accessor { get, set } => {
                                    if let Some(g) = get { child_refs.push(g); }
                                    if let Some(s) = set { child_refs.push(s); }
                                }
                            }
                        }
                    }
                }
                Some(HeapObj::Map(m)) => {
                    if let Some(p) = m.proto {
                        child_refs.push(p);
                    }
                    for &(k, v) in &m.entries {
                        if let Some(cr) = k.as_gc_ref() {
                            child_refs.push(cr);
                        }
                        if let Some(cr) = v.as_gc_ref() {
                            child_refs.push(cr);
                        }
                    }
                    if let Some(props) = &m.props {
                        for (_, d) in props.iter() {
                            match d.kind {
                                PropKind::Data { value, .. } => {
                                    if let Some(cr) = value.as_gc_ref() { child_refs.push(cr); }
                                }
                                PropKind::Accessor { get, set } => {
                                    if let Some(g) = get { child_refs.push(g); }
                                    if let Some(s) = set { child_refs.push(s); }
                                }
                            }
                        }
                    }
                }
                Some(HeapObj::Set(s)) => {
                    if let Some(p) = s.proto {
                        child_refs.push(p);
                    }
                    for &v in &s.entries {
                        if let Some(cr) = v.as_gc_ref() {
                            child_refs.push(cr);
                        }
                    }
                    if let Some(props) = &s.props {
                        for (_, d) in props.iter() {
                            match d.kind {
                                PropKind::Data { value, .. } => {
                                    if let Some(cr) = value.as_gc_ref() { child_refs.push(cr); }
                                }
                                PropKind::Accessor { get, set } => {
                                    if let Some(g) = get { child_refs.push(g); }
                                    if let Some(s) = set { child_refs.push(s); }
                                }
                            }
                        }
                    }
                }
                Some(HeapObj::WeakMap(w)) => {
                    if let Some(p) = w.proto {
                        child_refs.push(p);
                    }
                    for &(_, v) in &w.sym_entries {
                        if let Some(cr) = v.as_gc_ref() {
                            child_refs.push(cr);
                        }
                    }
                    if let Some(props) = &w.props {
                        for (_, d) in props.iter() {
                            match d.kind {
                                PropKind::Data { value, .. } => {
                                    if let Some(cr) = value.as_gc_ref() { child_refs.push(cr); }
                                }
                                PropKind::Accessor { get, set } => {
                                    if let Some(g) = get { child_refs.push(g); }
                                    if let Some(s) = set { child_refs.push(s); }
                                }
                            }
                        }
                    }
                    self.weak_maps.push(r);
                }
                Some(HeapObj::ArrayBuffer(b)) => {
                    if let Some(p) = b.proto {
                        child_refs.push(p);
                    }
                }
                Some(HeapObj::TypedArray(t)) => {
                    child_refs.push(t.buffer);
                    if let Some(p) = t.proto {
                        child_refs.push(p);
                    }
                    if let Some(props) = &t.props {
                        for (_, d) in props.iter() {
                            match d.kind {
                                PropKind::Data { value, .. } => {
                                    if let Some(cr) = value.as_gc_ref() {
                                        child_refs.push(cr);
                                    }
                                }
                                PropKind::Accessor { get, set } => {
                                    if let Some(g) = get { child_refs.push(g); }
                                    if let Some(s) = set { child_refs.push(s); }
                                }
                            }
                        }
                    }
                }
                Some(HeapObj::DataView(dv)) => {
                    child_refs.push(dv.buffer);
                    if let Some(p) = dv.proto {
                        child_refs.push(p);
                    }
                    if let Some(props) = &dv.props {
                        for (_, d) in props.iter() {
                            match d.kind {
                                PropKind::Data { value, .. } => {
                                    if let Some(cr) = value.as_gc_ref() {
                                        child_refs.push(cr);
                                    }
                                }
                                PropKind::Accessor { get, set } => {
                                    if let Some(g) = get { child_refs.push(g); }
                                    if let Some(s) = set { child_refs.push(s); }
                                }
                            }
                        }
                    }
                }
                Some(HeapObj::Iterator(it)) => {
                    if let Some(p) = it.proto { child_refs.push(p); }
                    match it.kind {
                        JsIterKind::Array(a)
                        | JsIterKind::ArrayKeys(a)
                        | JsIterKind::ArrayEntries(a)
                        | JsIterKind::Map(a)
                        | JsIterKind::MapKeys(a)
                        | JsIterKind::MapValues(a)
                        | JsIterKind::Set(a) => {
                            child_refs.push(a);
                        }
                        JsIterKind::Keys(target_opt, _) => {
                            if let Some(t) = target_opt { child_refs.push(t); }
                        }
                        JsIterKind::Custom(ir, nf) => {
                            child_refs.push(ir);
                            if let Some(r) = nf.as_obj() { child_refs.push(r); }
                        }
                        JsIterKind::AsyncFromSync(ir) => {
                            child_refs.push(ir);
                        }
                        JsIterKind::String(_) => {}
                    }
                }
                Some(HeapObj::Generator(g)) => {
                    child_refs.push(g.scope);
                    if let Some(p) = g.proto { child_refs.push(p); }
                    if let Some(ap) = g.async_promise { child_refs.push(ap); }
                    for &(_, qv, qp) in &g.async_queue {
                        if let Some(r) = qv.as_gc_ref() { child_refs.push(r); }
                        child_refs.push(qp);
                    }
                    if let Some(dl) = g.delegate { child_refs.push(dl); }
                    if let Some(dn) = g.delegate_next { if let Some(r) = dn.as_gc_ref() { child_refs.push(r); } }
                    if let Some(r) = g.this_val.as_gc_ref() { child_refs.push(r); }
                    if let Some(r) = g.callee.as_gc_ref() { child_refs.push(r); }
                    if let Some(r) = g.pending_resume_val.as_gc_ref() { child_refs.push(r); }
                    for &v in &g.saved_args {
                        if let Some(r) = v.as_gc_ref() { child_refs.push(r); }
                    }
                    for &v in &g.saved_stack {
                        if let Some(r) = v.as_gc_ref() { child_refs.push(r); }
                    }
                    for tf in &g.saved_try_frames {
                        child_refs.push(tf.saved_scope);
                        if let Some(r) = tf.value.as_gc_ref() { child_refs.push(r); }
                        if let Some(r) = tf.saved_eval_result.as_gc_ref() { child_refs.push(r); }
                    }
                }
                Some(HeapObj::Promise(p)) => {
                    if let Some(pr) = p.proto { child_refs.push(pr); }
                    if let Some(r) = p.result.as_gc_ref() { child_refs.push(r); }
                    if let Some(props) = &p.props {
                        for (_, d) in props.iter() {
                            match d.kind {
                                PropKind::Data { value, .. } => {
                                    if let Some(cr) = value.as_gc_ref() { child_refs.push(cr); }
                                }
                                PropKind::Accessor { get, set } => {
                                    if let Some(g) = get { child_refs.push(g); }
                                    if let Some(s) = set { child_refs.push(s); }
                                }
                            }
                        }
                    }
                    for rx in &p.reactions {
                        match *rx {
                            PromiseReaction::Then { target_promise, on_fulfilled, on_rejected } => {
                                child_refs.push(target_promise);
                                if let Some(f) = on_fulfilled { child_refs.push(f); }
                                if let Some(f) = on_rejected { child_refs.push(f); }
                            }
                            PromiseReaction::ResumeAsync { gen_ref } => {
                                child_refs.push(gen_ref);
                            }
                            PromiseReaction::ResolveThenable { target_promise, thenable, then_fn } => {
                                child_refs.push(target_promise);
                                child_refs.push(thenable);
                                child_refs.push(then_fn);
                            }
                            PromiseReaction::Combinator { combinator, .. } => {
                                child_refs.push(combinator);
                            }
                            PromiseReaction::AsyncGenDrain { gen_ref } => {
                                child_refs.push(gen_ref);
                            }
                            PromiseReaction::AsyncFromSyncWrap { result_p, .. } => {
                                child_refs.push(result_p);
                            }
                        }
                    }
                }
                Some(HeapObj::PromiseResolver(pr)) => {
                    child_refs.push(pr.promise);
                    if let Some(p) = pr.proto { child_refs.push(p); }
                }
                Some(HeapObj::PromiseCombinator(pc)) => {
                    child_refs.push(pc.target_promise);
                    for &v in &pc.results {
                        if let Some(r) = v.as_gc_ref() { child_refs.push(r); }
                    }
                }
                Some(HeapObj::Proxy(px)) => {
                    child_refs.push(px.target);
                    if let Some(h) = px.handler { child_refs.push(h); }
                }
                Some(HeapObj::ProxyRevoker(pr)) => {
                    child_refs.push(*pr);
                }
                Some(HeapObj::PrivateBrand(pb)) => {
                    for &(k, v) in &pb.entries {
                        child_refs.push(k);
                        if let Some(vr) = v.as_gc_ref() { child_refs.push(vr); }
                    }
                    if let Some(m) = pb.method { child_refs.push(m); }
                    if let Some(g) = pb.get { child_refs.push(g); }
                    if let Some(s) = pb.set { child_refs.push(s); }
                }
                Some(HeapObj::AutoAccessorFn(af)) => {
                    child_refs.push(af.storage);
                    if let Some(p) = af.proto { child_refs.push(p); }
                }
                Some(HeapObj::DecoratorList(dl)) => {
                    for &(recv, fn_ref) in dl {
                        if let Some(r) = recv.as_gc_ref() { child_refs.push(r); }
                        child_refs.push(fn_ref);
                    }
                }
                Some(HeapObj::SuperRef(sr)) => {
                    if let Some(cr) = sr.receiver.as_obj() {
                        child_refs.push(cr);
                    }
                    if let Some(p) = sr.proto {
                        child_refs.push(p);
                    }
                }
                Some(HeapObj::RegExp(re)) => {
                    if let Some(p) = re.proto { child_refs.push(p); }
                    if let Some(props) = &re.props {
                        for (_, d) in props.iter() {
                            match d.kind {
                                PropKind::Data { value, .. } => {
                                    if let Some(cr) = value.as_gc_ref() { child_refs.push(cr); }
                                }
                                PropKind::Accessor { get, set } => {
                                    if let Some(gr) = get { child_refs.push(gr); }
                                    if let Some(sr) = set { child_refs.push(sr); }
                                }
                            }
                        }
                    }
                }
                Some(HeapObj::Native(_)) | Some(HeapObj::BigInt(_)) | None => {}
            }
            for cr in &child_refs {
                self.mark_ref(*cr);
            }
        }
    }

    /// Run a full precise mark-and-sweep collection from the explicit root set.
    pub fn collect(&mut self, root_refs: &[GcRef], root_values: &[JsValue]) {
        self.mark_stack.clear();
        self.weak_maps.clear();

        for &r in root_refs {
            self.mark_ref(r);
        }
        for &v in root_values {
            self.mark_value(v);
        }
        self.drain_mark_stack();

        // Ephemeron fixpoint loop for reachable WeakMaps.
        if !self.weak_maps.is_empty() {
            let mut changed = true;
            while changed {
                changed = false;
                for i in 0..self.weak_maps.len() {
                    let wm_ref = self.weak_maps[i];
                    let entries_len = match self.slots[wm_ref.0 as usize].obj.as_ref() {
                        Some(HeapObj::WeakMap(wm)) => wm.entries.len(),
                        _ => 0,
                    };
                    for j in 0..entries_len {
                        let (k, v) = match self.slots[wm_ref.0 as usize].obj.as_ref() {
                            Some(HeapObj::WeakMap(wm)) => wm.entries[j],
                            _ => unreachable!(),
                        };
                        if self.slots[k.0 as usize].marked {
                            if let Some(vr) = v.as_obj() {
                                if !self.slots[vr.0 as usize].marked {
                                    self.mark_ref(vr);
                                    changed = true;
                                }
                            }
                        }
                    }
                }
                if changed {
                    self.drain_mark_stack();
                }
            }

            // Prune unmarked keys from all reachable WeakMaps.
            let weak_maps = core::mem::take(&mut self.weak_maps);
            for wm_ref in weak_maps {
                let mut keep = Vec::new();
                if let Some(HeapObj::WeakMap(wm)) = self.slots[wm_ref.0 as usize].obj.as_ref() {
                    keep.reserve(wm.entries.len());
                    for &(k, _) in &wm.entries {
                        keep.push(self.slots[k.0 as usize].marked);
                    }
                }
                if let Some(HeapObj::WeakMap(wm)) = self.slots[wm_ref.0 as usize].obj.as_mut() {
                    let mut idx = 0;
                    wm.entries.retain(|_| {
                        let k = keep[idx];
                        idx += 1;
                        k
                    });
                }
            }
        }

        // Sweep: drop unmarked objects (running Rust Drop finalizers immediately).
        let mut live = 0usize;
        for (i, slot) in self.slots.iter_mut().enumerate() {
            if slot.obj.is_some() {
                if slot.marked {
                    slot.marked = false;
                    live += 1;
                } else {
                    slot.obj = None;
                    self.free_list.push(i as u32);
                }
            }
        }
        self.live_count = live;
        self.gc_threshold = (live * 2).max(live + 8192);
        self.total_collections += 1;
    }
}

impl Default for Heap {
    fn default() -> Self {
        Self::new()
    }
}
