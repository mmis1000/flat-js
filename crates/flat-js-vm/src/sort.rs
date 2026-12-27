//! `sort` without a comparison function, where no code of the script can run.

use core::cmp::Ordering;

use crate::builtins::{f16_bits_to_f64, value_to_string, WellKnownStrings};
use crate::heap::{Heap, HeapObj, JsString, StringPool, TypedArrayKind};
use crate::limits::{self, Exceeded};
use crate::value::{js_number_to_string, GcRef, JsValue, StrRef};

/// Count the work before it starts, since a sort cannot stop half way. False means that the run is over.
fn allowed(len: usize, unit: u64, bytes: usize) -> bool {
    let rounds = usize::BITS - len.leading_zeros();
    if !limits::spend((len as u64).saturating_mul(rounds as u64 * unit)) {
        return false;
    }
    if !limits::fits(bytes) {
        limits::exceed(Exceeded::Memory);
        return false;
    }
    true
}

/// Sort the elements of a typed array: -0 comes before +0, and NaN last.
pub fn typed_array(heap: &mut Heap, array: GcRef) {
    let HeapObj::TypedArray(t) = heap.get(array) else { return };
    let Some(len) = t.effective_length(heap) else { return };
    let (buffer, kind, start) = (t.buffer, t.kind, t.byte_offset);
    let size = len * kind.elem_size();
    if !allowed(len, 1, size) {
        return;
    }
    let HeapObj::ArrayBuffer(b) = heap.get_mut(buffer) else { return };
    let data = &mut b.data[start..start + size];

    macro_rules! sort {
        ($t:ty, $compare:expr) => {{
            let (chunks, _) = data.as_chunks_mut::<{ size_of::<$t>() }>();
            let mut items: Vec<$t> = chunks.iter().map(|c| <$t>::from_le_bytes(*c)).collect();
            items.sort_unstable_by($compare);
            for (chunk, item) in chunks.iter_mut().zip(items) {
                *chunk = item.to_le_bytes();
            }
        }};
    }
    match kind {
        TypedArrayKind::Int8 => sort!(i8, Ord::cmp),
        TypedArrayKind::Uint8 | TypedArrayKind::Uint8Clamped => data.sort_unstable(),
        TypedArrayKind::Int16 => sort!(i16, Ord::cmp),
        TypedArrayKind::Uint16 => sort!(u16, Ord::cmp),
        TypedArrayKind::Int32 => sort!(i32, Ord::cmp),
        TypedArrayKind::Uint32 => sort!(u32, Ord::cmp),
        TypedArrayKind::Float16 => sort!(u16, |&a, &b| {
            let (a, b) = (f16_bits_to_f64(a), f16_bits_to_f64(b));
            a.is_nan().cmp(&b.is_nan()).then_with(|| a.total_cmp(&b))
        }),
        TypedArrayKind::Float32 => sort!(f32, |a, b| a.is_nan().cmp(&b.is_nan()).then_with(|| a.total_cmp(b))),
        TypedArrayKind::Float64 => sort!(f64, |a, b| a.is_nan().cmp(&b.is_nan()).then_with(|| a.total_cmp(b))),
        TypedArrayKind::BigInt64 => sort!(i64, Ord::cmp),
        TypedArrayKind::BigUint64 => sort!(u64, Ord::cmp),
    }
}

/// What a value is compared by
enum Key {
    Pool(StrRef),
    /// Not in the pool, which would keep the text of every number until the next collection
    Number(JsString),
}

impl Key {
    fn text<'a>(&'a self, strings: &'a StringPool) -> &'a JsString {
        match self {
            Key::Pool(r) => strings.get(*r),
            Key::Number(s) => s,
        }
    }
}

fn compare(a: &JsString, b: &JsString) -> Ordering {
    // Long strings may differ only at the end
    limits::scan(a.len().min(b.len()));
    match (a, b) {
        (JsString::Latin1(a), JsString::Latin1(b)) => a.cmp(b),
        (JsString::Utf16(a), JsString::Utf16(b)) => a.cmp(b),
        (JsString::Latin1(a), JsString::Utf16(b)) => a.iter().map(|&c| c as u16).cmp(b.iter().copied()),
        (JsString::Utf16(a), JsString::Latin1(b)) => a.iter().copied().cmp(b.iter().map(|&c| c as u16)),
    }
}

/// Sort an array by the text of its values. False if that is up to the caller, because the array contains something
/// other than primitive values with a text, or is not a plain list of `len` values. It is unchanged then.
pub fn primitives(heap: &mut Heap, strings: &mut StringPool, wk: &WellKnownStrings, array: GcRef, len: usize) -> bool {
    let HeapObj::Array(list) = heap.get(array) else { return false };
    let has_text = |v: &JsValue| {
        v.is_str() || v.is_int32() || v.is_f64() || v.is_bool() || v.is_null() || v.is_bigint()
    };
    if list.sparse.is_some() || list.elements.len() != len || !limits::scanned(&list.elements).iter().all(has_text) {
        return false;
    }
    if !allowed(len, 8, len * 2 * size_of::<(Key, JsValue)>()) {
        return true;
    }
    let mut keyed = Vec::with_capacity(len);
    for &v in &list.elements {
        let key = if v.is_int32() || v.is_f64() {
            Key::Number(JsString::from_str_slice(&js_number_to_string(v.to_f64())))
        } else {
            Key::Pool(value_to_string(v, heap, strings, wk))
        };
        // The text of a large BigInt takes long
        if limits::exceeded() {
            return true;
        }
        keyed.push((key, v));
    }
    // Stable: `1` and `"1"` are equal
    keyed.sort_by(|(a, _), (b, _)| compare(a.text(strings), b.text(strings)));
    if let HeapObj::Array(list) = heap.get_mut(array) {
        list.elements.clear();
        list.elements.extend(keyed.into_iter().map(|(_, v)| v));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_by_code_units() {
        let s = |t: &str| JsString::from_str_slice(t);
        assert_eq!(compare(&s("a"), &s("ab")), Ordering::Less);
        assert_eq!(compare(&s("é"), &s("z")), Ordering::Greater);
        assert_eq!(compare(&s("é"), &s("é\u{4e00}")), Ordering::Less);
        // A surrogate is less than U+FF5E, unlike in UTF-8
        assert_eq!(compare(&s("\u{1f600}"), &s("\u{ff5e}")), Ordering::Less);
    }
}
