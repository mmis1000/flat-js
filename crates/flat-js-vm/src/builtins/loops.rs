//! The loops of built-ins whose other parts are in JS: those convert the arguments and create the result.
//! Nothing here can run code of the script.

use super::*;
use crate::heap::{JsString, MAX_STRING_LEN};
use crate::limits::{self, Exceeded};

// Modes of `typedArrayFind`, as in `stdlib/typed-array.js`
const FIND_FIRST: i32 = 0;
const FIND_LAST: i32 = 1;

pub(super) fn call_loop(
    id: u16,
    _this_val: JsValue,
    args: &[JsValue],
    heap: &mut Heap,
    strings: &mut StringPool,
    _symbols: &mut SymbolTable,
    _wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let arg = |i: usize| args.get(i).copied().unwrap_or(JsValue::UNDEFINED);
    let number = |i: usize| args.get(i).map_or(0, |v| v.to_f64() as usize);
    let object = arg(0).as_obj();
    Ok(match id {
        B_VM_JSON_TEXT => json_text(arg(0), arg(1), heap, strings, realm),
        B_VM_REPLACE_TEXT => crate::regexp::replace_text(args, strings),
        B_VM_WELL_FORMED => match arg(0).as_str() {
            Some(s) => JsValue::from_str(well_formed(s, strings)),
            None => arg(0),
        },
        B_VM_TYPED_ARRAY_COPY => {
            let (Some(to), Some(from)) = (object, arg(2).as_obj()) else { return Ok(JsValue::FALSE) };
            JsValue::from_bool(copy(to, number(1), from, number(3), number(4), arg(5) == JsValue::TRUE, heap))
        }
        B_VM_SHARES_MEMORY => {
            JsValue::from_bool(matches!((object, arg(1).as_obj()), (Some(a), Some(b)) if shares_memory(a, b, heap)))
        }
        B_VM_TYPED_ARRAY_FILL => {
            if let Some(View { buffer, kind, start, len }) = object.and_then(|r| view(r, heap)) {
                let size = kind.elem_size();
                let item = encode(arg(1), kind, heap);
                let (from, to) = (number(2).min(len), number(3).min(len));
                if from < to && limits::spend((to - from) as u64 / 4) {
                    if let HeapObj::ArrayBuffer(b) = heap.get_mut(buffer) {
                        for chunk in b.data[start + from * size..start + to * size].chunks_exact_mut(size) {
                            chunk.copy_from_slice(&item[..size]);
                        }
                    }
                }
            }
            JsValue::UNDEFINED
        }
        B_VM_TYPED_ARRAY_FIND => {
            let found = object.and_then(|r| find(r, arg(1), number(2), number(3), arg(4).to_f64() as i32, heap));
            JsValue::from_i32(found.map_or(-1, |i| i as i32))
        }
        B_VM_TYPED_ARRAY_REVERSE => {
            if let Some(View { buffer, kind, start, len }) = object.and_then(|r| view(r, heap)) {
                let size = kind.elem_size();
                if limits::spend(len as u64 / 2) {
                    if let HeapObj::ArrayBuffer(b) = heap.get_mut(buffer) {
                        let data = &mut b.data[start..start + len * size];
                        // Every element backwards, then the bytes in each element again
                        data.reverse();
                        data.chunks_exact_mut(size).for_each(|item| item.reverse());
                    }
                }
            }
            JsValue::UNDEFINED
        }
        B_VM_TYPED_ARRAY_JOIN => object
            .zip(arg(1).as_str())
            .and_then(|(r, separator)| join(r, separator, heap, strings))
            .map_or(JsValue::UNDEFINED, |text| JsValue::from_str(strings.intern_js(text))),
        _ => unreachable!(),
    })
}

// --- Strings ---

/// The string with U+FFFD for every surrogate that is not in a pair
fn well_formed(s: StrRef, strings: &mut StringPool) -> StrRef {
    let JsString::Utf16(units) = strings.get(s) else { return s };
    limits::scan(units.len());
    let lone = |units: &[u16], i: usize| match units[i] {
        0xD800..=0xDBFF => !matches!(units.get(i + 1), Some(0xDC00..=0xDFFF)),
        0xDC00..=0xDFFF => i == 0 || !matches!(units[i - 1], 0xD800..=0xDBFF),
        _ => false,
    };
    let Some(first) = (0..units.len()).find(|&i| lone(units, i)) else { return s };
    let mut out = units.clone();
    for i in first..units.len() {
        if lone(units, i) {
            out[i] = 0xFFFD;
        }
    }
    strings.intern_js(JsString::Utf16(out))
}

// --- Typed arrays ---

/// The memory that a typed array shows now
struct View {
    buffer: GcRef,
    kind: TypedArrayKind,
    start: usize,
    len: usize,
}

fn view(array: GcRef, heap: &Heap) -> Option<View> {
    let HeapObj::TypedArray(t) = heap.get(array) else { return None };
    Some(View { buffer: t.buffer, kind: t.kind, start: t.byte_offset, len: t.effective_length(heap)? })
}

fn is_big(kind: TypedArrayKind) -> bool {
    matches!(kind, TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64)
}

fn encode(value: JsValue, kind: TypedArrayKind, heap: &Heap) -> [u8; 8] {
    if let Some(HeapObj::BigInt(b)) = value.as_bigint().map(|r| heap.get(r)) {
        return b.to_i64_wrapping().to_le_bytes();
    }
    let mut item = [0; 8];
    write_ta_elem_f64(&mut item, 0, kind, value.to_f64());
    item
}

pub(super) fn number_at(data: &[u8], at: usize, kind: TypedArrayKind) -> f64 {
    macro_rules! read {
        ($t:ty) => {{
            let mut bytes = [0; size_of::<$t>()];
            bytes.copy_from_slice(&data[at..at + size_of::<$t>()]);
            <$t>::from_le_bytes(bytes) as f64
        }};
    }
    match kind {
        TypedArrayKind::Int8 => read!(i8),
        TypedArrayKind::Uint8 | TypedArrayKind::Uint8Clamped => read!(u8),
        TypedArrayKind::Int16 => read!(i16),
        TypedArrayKind::Uint16 => read!(u16),
        TypedArrayKind::Int32 => read!(i32),
        TypedArrayKind::Uint32 => read!(u32),
        TypedArrayKind::Float16 => f16_bits_to_f64(read!(u16) as u16),
        TypedArrayKind::Float32 => read!(f32),
        TypedArrayKind::Float64 => read!(f64),
        TypedArrayKind::BigInt64 => read!(i64),
        TypedArrayKind::BigUint64 => read!(u64),
    }
}

/// How many elements are copied at once from one buffer to another
const COPY_PIECE: usize = 4096;

/// Whether two buffer objects are for the same memory
pub(super) fn shares_memory(a: GcRef, b: GcRef, heap: &Heap) -> bool {
    a == b || matches!((heap.get(a), heap.get(b)), (HeapObj::ArrayBuffer(a), HeapObj::ArrayBuffer(b)) if a.data.is_same(&b.data))
}

/// Copies `count` elements. With `forward`, elements that were written are read again.
/// False means that the caller has to copy them one by one.
fn copy(to: GcRef, to_index: usize, from: GcRef, from_index: usize, count: usize, forward: bool, heap: &mut Heap) -> bool {
    let (Some(target), Some(source)) = (view(to, heap), view(from, heap)) else { return true };
    let count = count.min(target.len.saturating_sub(to_index)).min(source.len.saturating_sub(from_index));
    if count == 0 {
        return true;
    }
    let is_same_memory = shares_memory(target.buffer, source.buffer, heap);
    if (forward && is_same_memory && target.kind != source.kind) || is_big(target.kind) != is_big(source.kind) {
        return false;
    }
    let (to_size, from_size) = (target.kind.elem_size(), source.kind.elem_size());
    let to_start = target.start + to_index * to_size;
    let from_start = source.start + from_index * from_size;
    let raw = target.kind == source.kind || is_big(target.kind);
    if !limits::spend(if raw { count as u64 * to_size as u64 / 16 } else { count as u64 / 2 }) {
        return true;
    }
    if forward && is_same_memory {
        let HeapObj::ArrayBuffer(b) = heap.get_mut(target.buffer) else { return true };
        for i in 0..count * to_size {
            b.data[to_start + i] = b.data[from_start + i];
        }
        return true;
    }
    // What was written must not be read again, so only other memory can be copied in pieces
    let piece = if is_same_memory { count } else { count.min(COPY_PIECE) };
    if !limits::fits(piece * from_size) {
        limits::exceed(Exceeded::Memory);
        return true;
    }
    let mut items = Vec::with_capacity(piece * from_size);
    for first in (0..count).step_by(piece) {
        let count = piece.min(count - first);
        let (to_start, from_start) = (to_start + first * to_size, from_start + first * from_size);
        let HeapObj::ArrayBuffer(b) = heap.get(source.buffer) else { return true };
        items.clear();
        items.extend_from_slice(&b.data[from_start..from_start + count * from_size]);
        let HeapObj::ArrayBuffer(b) = heap.get_mut(target.buffer) else { return true };
        if raw {
            b.data[to_start..to_start + items.len()].copy_from_slice(&items);
        } else {
            for i in 0..count {
                write_ta_elem_f64(&mut b.data, to_start + i * to_size, target.kind, number_at(&items, i * from_size, source.kind));
            }
        }
    }
    true
}

/// The first index from `from` to before `to` with this value, or the last one that is not after `from`
fn find(array: GcRef, value: JsValue, from: usize, to: usize, mode: i32, heap: &Heap) -> Option<usize> {
    let View { buffer, kind, start, len } = view(array, heap)?;
    let HeapObj::ArrayBuffer(b) = heap.get(buffer) else { return None };
    let size = kind.elem_size();
    let data = &b.data[start..start + len * size];
    let range = if mode == FIND_LAST { 0..(from + 1).min(len) } else { from..to.min(len) };
    limits::scan(range.len() * 4);
    fn search(mut range: core::ops::Range<usize>, mode: i32, is_match: impl Fn(usize) -> bool) -> Option<usize> {
        if mode == FIND_LAST { range.rev().find(|&i| is_match(i)) } else { range.find(|&i| is_match(i)) }
    }
    if is_big(kind) {
        let HeapObj::BigInt(wanted) = heap.get(value.as_bigint()?) else { return None };
        let item = wanted.to_i64_wrapping();
        let same = if kind == TypedArrayKind::BigInt64 { JsBigInt::from_i64(item) } else { JsBigInt::from_u64(item as u64) };
        if same != *wanted {
            return None;
        }
        let item = item.to_le_bytes();
        return search(range, mode, |i| data[i * 8..i * 8 + 8] == item);
    }
    if !value.is_number() {
        return None;
    }
    let wanted = value.to_f64();
    if wanted.is_nan() {
        // Only `includes` finds NaN
        if mode == FIND_FIRST || mode == FIND_LAST {
            return None;
        }
        return search(range, mode, |i| number_at(data, i * size, kind).is_nan());
    }
    search(range, mode, |i| number_at(data, i * size, kind) == wanted)
}

fn join(array: GcRef, separator: StrRef, heap: &Heap, strings: &StringPool) -> Option<JsString> {
    let View { buffer, kind, start, len } = view(array, heap)?;
    let HeapObj::ArrayBuffer(b) = heap.get(buffer) else { return None };
    let separator = strings.get(separator);
    // No number takes more than 26 characters
    let most = len.checked_mul(separator.len() + 26)?;
    if most > MAX_STRING_LEN || !limits::fits(most) || !limits::spend(len as u64 * 8 + most as u64 / 8) {
        return None;
    }
    let size = kind.elem_size();
    let data = &b.data[start..start + len * size];
    let text = |i: usize| -> String {
        match kind {
            TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64 => {
                let mut bytes = [0; 8];
                bytes.copy_from_slice(&data[i * 8..i * 8 + 8]);
                if kind == TypedArrayKind::BigInt64 { i64::from_le_bytes(bytes).to_string() } else { u64::from_le_bytes(bytes).to_string() }
            }
            TypedArrayKind::Float16 | TypedArrayKind::Float32 | TypedArrayKind::Float64 => js_number_to_string(number_at(data, i * size, kind)),
            _ => (number_at(data, i * size, kind) as i64).to_string(),
        }
    };
    Some(match separator {
        JsString::Latin1(separator) => {
            let mut out: Vec<u8> = Vec::new();
            for i in 0..len {
                if i > 0 {
                    out.extend_from_slice(separator);
                }
                out.extend_from_slice(text(i).as_bytes());
            }
            JsString::Latin1(out)
        }
        JsString::Utf16(separator) => {
            let mut out: Vec<u16> = Vec::new();
            for i in 0..len {
                if i > 0 {
                    out.extend_from_slice(separator);
                }
                out.extend(text(i).bytes().map(u16::from));
            }
            JsString::from_utf16(&out)
        }
    })
}

// --- JSON.stringify ---

/// `jsonText(value, gap)`: the text for plain data, where no getter, `toJSON` or proxy can run. Undefined for anything
/// else, also for what has no text.
fn json_text(value: JsValue, gap: JsValue, heap: &Heap, strings: &mut StringPool, realm: &Realm) -> JsValue {
    let to_json = strings.intern_str("toJSON");
    let raw_json = strings.intern_str("rawJSON");
    let gap = gap.as_str().map_or(Vec::new(), |s| strings.get(s).to_utf16());
    let mut writer = JsonWriter {
        heap,
        strings,
        to_json: PropKey::Str(to_json),
        raw_json: PropKey::Str(raw_json),
        array_proto: realm.array_proto,
        clean_protos: Vec::new(),
        gap,
        out: Vec::new(),
        open: Vec::new(),
    };
    match writer.value(value) {
        Some(true) => {
            let out = writer.out;
            JsValue::from_str(strings.intern_utf16(&out))
        }
        _ => JsValue::UNDEFINED,
    }
}

struct JsonWriter<'a> {
    heap: &'a Heap,
    strings: &'a StringPool,
    to_json: PropKey,
    raw_json: PropKey,
    array_proto: GcRef,
    /// Prototypes known to have no `toJSON`, also not further up
    clean_protos: Vec<GcRef>,
    gap: Vec<u16>,
    out: Vec<u16>,
    /// The objects around the current value
    open: Vec<GcRef>,
}

impl JsonWriter<'_> {
    /// Whether the value has a text, which is then written. `None` ends the attempt.
    fn value(&mut self, value: JsValue) -> Option<bool> {
        let Some(r) = value.as_obj() else {
            if value.is_bigint() || value.is_empty() {
                return None;
            }
            if value.is_int32() {
                self.out.extend(value.as_i32_unchecked().to_string().bytes().map(u16::from));
                return Some(true);
            }
            let Some(text) = json_stringify_val(value, self.strings) else { return Some(false) };
            self.out.extend_from_slice(&text);
            return Some(true);
        };
        // An object that contains itself ends in the JS version, which throws. Shared objects can grow without bound.
        if self.open.len() >= MAX_NESTING / 4
            || self.open.contains(&r)
            || self.out.len() > MAX_STRING_LEN
            || !limits::fits(self.out.len() * 4)
        {
            return None;
        }
        let heap = self.heap;
        match heap.get(r) {
            HeapObj::Array(a) => {
                if a.sparse.is_some() || a.props.as_ref().is_some_and(|p| !p.is_empty()) || !self.is_clean(a.proto) {
                    return None;
                }
                if !limits::spend(a.elements.len() as u64 * 4 + 8) {
                    return None;
                }
                self.open.push(r);
                self.out.push(b'[' as u16);
                for (i, &item) in a.elements.iter().enumerate() {
                    self.separate(i == 0);
                    if !self.value(item)? {
                        self.out.extend("null".bytes().map(u16::from));
                    }
                }
                self.open.pop();
                self.close(a.elements.is_empty(), b']');
            }
            HeapObj::Object(o) => {
                let is_plain = o.cls == CLS_NONE
                    && o.primitive.is_none()
                    && o.mapped_args.is_none()
                    && o.module_ns.is_none()
                    && o.props.iter().all(|(k, d)| {
                        // An object from `JSON.rawJSON` has no prototype
                        matches!(d.kind, PropKind::Data { .. }) && *k != self.to_json && !(o.proto.is_none() && *k == self.raw_json)
                    });
                if !is_plain || !self.is_clean(o.proto) || !limits::spend(o.props.len() as u64 * 8 + 8) {
                    return None;
                }
                self.open.push(r);
                self.out.push(b'{' as u16);
                let mut is_first = true;
                let entries = o.props.iter().filter(|(_, d)| d.enumerable).filter_map(|(k, d)| match (k, d.kind) {
                    (PropKey::Str(k), PropKind::Data { value, .. }) => Some((*k, value)),
                    _ => None,
                });
                if o.props.iter().any(|(k, _)| matches!(k, PropKey::Str(k) if self.strings.get(*k).array_index().is_some())) {
                    let mut entries: Vec<_> = entries.collect();
                    sort_ordinary_str_keys(&mut entries, self.strings);
                    for (key, value) in entries {
                        self.entry(key, value, &mut is_first)?;
                    }
                } else {
                    for (key, value) in entries {
                        self.entry(key, value, &mut is_first)?;
                    }
                }
                self.open.pop();
                self.close(is_first, b'}');
            }
            _ => return None,
        }
        Some(true)
    }

    fn entry(&mut self, key: StrRef, value: JsValue, is_first: &mut bool) -> Option<()> {
        let before = self.out.len();
        self.separate(*is_first);
        json_escape_str(self.strings.get(key), &mut self.out);
        self.out.push(b':' as u16);
        if !self.gap.is_empty() {
            self.out.push(b' ' as u16);
        }
        if self.value(value)? {
            *is_first = false;
        } else {
            self.out.truncate(before);
        }
        Some(())
    }

    fn separate(&mut self, is_first: bool) {
        if !is_first {
            self.out.push(b',' as u16);
        }
        self.new_line();
    }

    fn close(&mut self, is_empty: bool, bracket: u8) {
        if !is_empty {
            self.new_line();
        }
        self.out.push(bracket as u16);
    }

    fn new_line(&mut self) {
        if self.gap.is_empty() {
            return;
        }
        self.out.push(b'\n' as u16);
        for _ in 0..self.open.len() {
            self.out.extend_from_slice(&self.gap);
        }
    }

    /// Whether `toJSON` is certainly not inherited
    fn is_clean(&mut self, proto: Option<GcRef>) -> bool {
        let Some(first) = proto else { return true };
        if self.clean_protos.contains(&first) {
            return true;
        }
        let mut next = proto;
        while let Some(r) = next {
            match self.heap.get(r) {
                HeapObj::Object(o) if o.module_ns.is_none() => {}
                HeapObj::Array(_) if r == self.array_proto => {}
                _ => return false,
            }
            if self.heap.own_props(r).is_some_and(|p| prop_list_get(p, self.to_json).is_some()) {
                return false;
            }
            next = self.heap.proto_of(r);
        }
        self.clean_protos.push(first);
        true
    }
}
