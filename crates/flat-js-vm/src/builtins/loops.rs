//! The loops of built-ins whose other parts are in JS: those convert the arguments and create the result.
//! Nothing here can run code of the script.

use super::*;
use crate::heap::{JsString, MAX_STRING_LEN};
use crate::limits;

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
    wk: &WellKnownStrings,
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
            let Ok(copied) = copy(to, number(1), from, number(3), number(4), arg(5), heap) else {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Cannot allocate the typed array copy"));
            };
            JsValue::from_bool(copied)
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
                        if b.data.is_parallel() {
                            let bits = u64::from_le_bytes(item);
                            for i in from..to { b.data.write(start + i * size, size, bits); }
                            return Ok(JsValue::UNDEFINED);
                        }
                        let data = &mut b.data[start + from * size..start + to * size];
                        match size {
                            1 => data.fill(item[0]),
                            2 => data.as_chunks_mut::<2>().0.fill(item[..2].try_into().unwrap()),
                            4 => data.as_chunks_mut::<4>().0.fill(item[..4].try_into().unwrap()),
                            8 => data.as_chunks_mut::<8>().0.fill(item),
                            _ => unreachable!(),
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
            let len = number(1);
            if let Some(View { buffer, kind, start, .. }) = object.and_then(|r| view(r, heap)).filter(|v| v.len >= len) {
                let size = kind.elem_size();
                if limits::spend(len as u64 / 2) {
                    if let Some(out) = arg(2).as_obj().and_then(|r| view(r, heap)) {
                        // toReversed observes the source last-to-first, even if another agent writes to it.
                        if out.len < len || out.kind != kind { return Ok(JsValue::UNDEFINED); }
                        let Some((src, dst)) = heap.distinct_buffers(buffer, out.buffer) else { return Ok(JsValue::UNDEFINED) };
                        for i in 0..len {
                            let bits = src.read(start + (len - 1 - i) * size, size);
                            dst.write(out.start + i * size, size, bits);
                        }
                    } else if let HeapObj::ArrayBuffer(b) = heap.get_mut(buffer) {
                        if b.data.is_parallel() {
                            for i in 0..len / 2 {
                                let lo = start + i * size;
                                let hi = start + (len - 1 - i) * size;
                                let left = b.data.read(lo, size);
                                let right = b.data.read(hi, size);
                                b.data.write(lo, size, right);
                                b.data.write(hi, size, left);
                            }
                            return Ok(JsValue::UNDEFINED);
                        }
                        let data = &mut b.data[start..start + len * size];
                        match size {
                            1 => data.reverse(),
                            2 => data.as_chunks_mut::<2>().0.reverse(),
                            4 => data.as_chunks_mut::<4>().0.reverse(),
                            8 => data.as_chunks_mut::<8>().0.reverse(),
                            _ => unreachable!(),
                        }
                    }
                }
            }
            JsValue::UNDEFINED
        }
        B_VM_TYPED_ARRAY_JOIN => object
            .zip(arg(1).as_str())
            .and_then(|(r, separator)| join(r, separator, number(2), heap, strings))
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

/// Whether two buffer objects are for the same memory
pub(super) fn shares_memory(a: GcRef, b: GcRef, heap: &Heap) -> bool {
    a == b || matches!((heap.get(a), heap.get(b)), (HeapObj::ArrayBuffer(a), HeapObj::ArrayBuffer(b)) if a.data.is_same(&b.data))
}

/// Slice (true) copies forward, copyWithin (false) chooses a direction,
/// set (undefined) snapshots a shared source when the target aliases it.
/// False means that the caller has to copy them one by one. Err means the source snapshot did not fit.
fn copy(to: GcRef, to_index: usize, from: GcRef, from_index: usize, count: usize, mode: JsValue, heap: &mut Heap) -> Result<bool, ()> {
    let forward = mode == JsValue::TRUE;
    let (Some(target), Some(source)) = (view(to, heap), view(from, heap)) else { return Ok(true) };
    let count = count.min(target.len.saturating_sub(to_index)).min(source.len.saturating_sub(from_index));
    if count == 0 {
        return Ok(true);
    }
    let is_same_memory = shares_memory(target.buffer, source.buffer, heap);
    if (forward && is_same_memory && target.kind != source.kind) || is_big(target.kind) != is_big(source.kind) {
        return Ok(false);
    }
    let (to_size, from_size) = (target.kind.elem_size(), source.kind.elem_size());
    let to_start = target.start + to_index * to_size;
    let from_start = source.start + from_index * from_size;
    let raw = target.kind == source.kind || is_big(target.kind);
    if !limits::spend(if raw { count as u64 * to_size as u64 / 16 } else { count as u64 / 2 }) {
        return Ok(true);
    }
    let bytes = count * from_size;
    let copy_elements = |src: &Bytes, offset: usize, dst: &mut Bytes| {
        for i in 0..count {
            let bits = src.read(offset + i * from_size, from_size);
            let dest = to_start + i * to_size;
            if raw {
                dst.write(dest, to_size, bits);
            } else {
                dst.write_number(dest, target.kind, number_at(&bits.to_le_bytes(), 0, source.kind));
            }
        }
    };
    if is_same_memory && matches!(heap.get(target.buffer), HeapObj::ArrayBuffer(b) if b.data.is_parallel()) {
        let HeapObj::ArrayBuffer(b) = heap.get_mut(target.buffer) else { unreachable!() };
        if mode.is_undefined() {
            if !limits::has_memory(bytes) { return Err(()); }
            let snapshot = Bytes::Own(b.data.elements(from_start, count, from_size));
            copy_elements(&snapshot, 0, &mut b.data);
        } else {
            let backwards = !forward && from_start < to_start && to_start < from_start + bytes;
            for i in 0..count {
                let index = if backwards { count - 1 - i } else { i };
                let bits = b.data.read(from_start + index * from_size, from_size);
                b.data.write(to_start + index * to_size, to_size, bits);
            }
        }
        return Ok(true);
    }
    if is_same_memory && raw {
        let HeapObj::ArrayBuffer(b) = heap.get_mut(target.buffer) else { return Ok(true) };
        if forward && from_start < to_start && to_start < from_start + bytes {
            // A forward copy that overlaps its source repeats the prefix already written.
            let mut copied = 0;
            while copied < bytes {
                let n = (to_start - from_start + copied).min(bytes - copied);
                b.data.copy_within(from_start..from_start + n, to_start + copied);
                copied += n;
            }
        } else {
            b.data.copy_within(from_start..from_start + bytes, to_start);
        }
        return Ok(true);
    }
    let convert = |src: &[u8], dst: &mut [u8]| {
        for i in 0..count {
            write_ta_elem_f64(dst, i * to_size, target.kind, number_at(src, i * from_size, source.kind));
        }
    };
    if is_same_memory {
        // Different element types can overlap at any byte, so convert a snapshot of the source.
        if !limits::has_memory(bytes) { return Err(()); }
        let HeapObj::ArrayBuffer(b) = heap.get_mut(target.buffer) else { return Ok(true) };
        let src = b.data[from_start..from_start + bytes].to_vec();
        convert(&src, &mut b.data[to_start..to_start + count * to_size]);
    } else {
        let Some((src, dst)) = heap.distinct_buffers(source.buffer, target.buffer) else { return Ok(false) };
        if src.is_parallel() || dst.is_parallel() {
            copy_elements(src, from_start, dst);
            return Ok(true);
        }
        let src = &src[from_start..from_start + bytes];
        let dst = &mut dst[to_start..to_start + count * to_size];
        if raw {
            dst.copy_from_slice(src);
        } else {
            convert(src, dst);
        }
    }
    Ok(true)
}

/// The first index from `from` to before `to` with this value, or the last one that is not after `from`
fn find(array: GcRef, value: JsValue, from: usize, to: usize, mode: i32, heap: &Heap) -> Option<usize> {
    let View { buffer, kind, start, len } = view(array, heap)?;
    let HeapObj::ArrayBuffer(b) = heap.get(buffer) else { return None };
    let size = kind.elem_size();
    let range = if mode == FIND_LAST { 0..from.saturating_add(1).min(len) } else { from..to.min(len) };
    limits::scan(range.len() * 4);
    if range.is_empty() {
        return None;
    }

    let read = |i| number_at(&b.data.read(start + i * size, size).to_le_bytes(), 0, kind);
    // Compare fixed-width representations after checking that conversion is exact.
    // Floating-point zero and NaN can each have more than one representation.
    let item = if is_big(kind) {
        let HeapObj::BigInt(wanted) = heap.get(value.as_bigint()?) else { return None };
        let item = wanted.to_i64_wrapping();
        let same = if kind == TypedArrayKind::BigInt64 { JsBigInt::from_i64(item) } else { JsBigInt::from_u64(item as u64) };
        if same != *wanted {
            return None;
        }
        item.to_le_bytes()
    } else {
        if !value.is_number() {
            return None;
        }
        let wanted = value.to_f64();
        if wanted.is_nan() {
            if mode == FIND_FIRST || mode == FIND_LAST {
                return None;
            }
            return range.into_iter().find(|&i| read(i).is_nan());
        }
        if wanted == 0.0 && matches!(kind, TypedArrayKind::Float16 | TypedArrayKind::Float32 | TypedArrayKind::Float64) {
            let is_zero = |&i: &usize| read(i) == 0.0;
            return if mode == FIND_LAST { range.rev().find(is_zero) } else { range.into_iter().find(is_zero) };
        }
        let item = encode(value, kind, heap);
        if number_at(&item, 0, kind) != wanted {
            return None;
        }
        item
    };
    fn search<const N: usize>(bytes: &[u8], item: &[u8; 8], mode: i32) -> Option<usize> {
        let chunks = bytes.as_chunks::<N>().0;
        let key: &[u8; N] = item[..N].try_into().unwrap();
        // Check four elements per branch, then locate the first or last
        // match in the group. The remaining partial group uses the same scan.
        let any = |[a, b, c, d]: &[[u8; N]; 4]| (a == key) | (b == key) | (c == key) | (d == key);
        if mode == FIND_LAST {
            let (head, groups) = chunks.as_rchunks::<4>();
            let end = groups.iter().rposition(any).map_or(head.len(), |i| head.len() + 4 * (i + 1));
            chunks[..end].iter().rposition(|v| v == key)
        } else {
            let (groups, _) = chunks.as_chunks::<4>();
            let skip = groups.iter().position(any).unwrap_or(groups.len()) * 4;
            chunks[skip..].iter().position(|v| v == key).map(|i| skip + i)
        }
    }
    if b.data.is_parallel() {
        let bits = u64::from_le_bytes(item);
        let equal = |&i: &usize| b.data.read(start + i * size, size) == bits;
        return if mode == FIND_LAST { range.rev().find(equal) } else { range.into_iter().find(equal) };
    }
    let bytes = &b.data[start + range.start * size..start + range.end * size];
    let offset = match size {
        1 => search::<1>(bytes, &item, mode),
        2 => search::<2>(bytes, &item, mode),
        4 => search::<4>(bytes, &item, mode),
        8 => search::<8>(bytes, &item, mode),
        _ => unreachable!(),
    };
    offset.map(|i| range.start + i)
}

fn join(array: GcRef, separator: StrRef, len: usize, heap: &Heap, strings: &StringPool) -> Option<JsString> {
    // Use the original length after separator coercion. A shorter view needs the guest's undefined handling.
    let View { buffer, kind, start, .. } = view(array, heap).filter(|v| v.len >= len)?;
    let HeapObj::ArrayBuffer(b) = heap.get(buffer) else { return None };
    let separator = strings.get(separator);
    // No number takes more than 26 characters
    let most = len.checked_mul(separator.len() + 26)?;
    if most > MAX_STRING_LEN || !limits::fits(most) || !limits::spend(len as u64 * 8 + most as u64 / 8) {
        return None;
    }
    let size = kind.elem_size();
    let mut out = JsString::Latin1(Vec::with_capacity(len));
    for i in 0..len {
        if i > 0 {
            out.push_string(separator);
        }
        let bytes = b.data.read(start + i * size, size).to_le_bytes();
        if is_big(kind) {
            let text = if kind == TypedArrayKind::BigInt64 {
                i64::from_le_bytes(bytes).to_string()
            } else {
                u64::from_le_bytes(bytes).to_string()
            };
            out.push_latin1(text.as_bytes());
        } else {
            let n = number_at(&bytes, 0, kind);
            let int = n as i32;
            if int as f64 == n {
                out.push_latin1(crate::value::decimal_i32(int, &mut [0; 11]));
            } else {
                out.push_latin1(js_number_to_string(n).as_bytes());
            }
        }
    }
    Some(out)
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
            return Some(json_primitive(value, self.strings, &mut self.out));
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
                if o.cls != CLS_NONE || o.primitive.is_some() || o.mapped_args.is_some() || o.module_ns.is_some() {
                    return None;
                }
                // An object from JSON.rawJSON has no prototype.
                let plain_key = |k| k != self.to_json && !(o.proto.is_none() && k == self.raw_json);
                let shared = o.props.shared_data();
                let is_plain = match shared {
                    Some((keys, _)) => keys.iter().all(|&k| plain_key(PropKey::Str(k))),
                    None => o.props.iter().all(|(k, d)| matches!(d.kind, PropKind::Data { .. }) && plain_key(*k)),
                };
                if !is_plain || !self.is_clean(o.proto) || !limits::spend(o.props.len() as u64 * 8 + 8) {
                    return None;
                }
                self.open.push(r);
                self.out.push(b'{' as u16);
                let mut is_first = true;
                if let Some((keys, values)) = shared {
                    let indexed = keys.iter().any(|&k| self.strings.get(k).array_index().is_some());
                    self.entries(keys.iter().copied().zip(values.iter().copied()), indexed, &mut is_first)?;
                } else {
                    let entries = o.props.iter().filter(|(_, d)| d.enumerable).filter_map(|(k, d)| match (k, d.kind) {
                        (PropKey::Str(k), PropKind::Data { value, .. }) => Some((*k, value)),
                        _ => None,
                    });
                    let indexed = o.props.iter().any(|(k, _)| matches!(k, PropKey::Str(k) if self.strings.get(*k).array_index().is_some()));
                    self.entries(entries, indexed, &mut is_first)?;
                }
                self.open.pop();
                self.close(is_first, b'}');
            }
            _ => return None,
        }
        Some(true)
    }

    fn entries(&mut self, entries: impl Iterator<Item = (StrRef, JsValue)>, indexed: bool, first: &mut bool) -> Option<()> {
        if indexed {
            let mut sorted: Vec<_> = entries.collect();
            sort_ordinary_str_keys(&mut sorted, self.strings);
            for (key, value) in sorted { self.entry(key, value, first)?; }
        } else {
            for (key, value) in entries { self.entry(key, value, first)?; }
        }
        Some(())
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
