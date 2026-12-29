//! The parts of sorting that cannot call the script.

use core::cmp::Ordering;

use crate::builtins::{f16_bits_to_f64, value_to_string, WellKnownStrings};
use crate::heap::{Heap, HeapObj, JsString, StringPool, TypedArrayKind};
use crate::limits::{self, Exceeded};
use crate::value::{js_number_to_string, GcRef, JsValue, StrRef};

/// The list is private to sortedValues. Collect before calling the comparator,
/// then check the destination again after the last conversion of its result.
pub(crate) fn copy_elements(heap: &mut Heap, list: GcRef, array: GcRef, mode: i32) -> bool {
    let (HeapObj::Array(raw), HeapObj::Array(a)) = (heap.get(list), heap.get(array)) else { return false };
    if list == array || raw.proto.is_some() || raw.props.is_some() || raw.sparse.is_some()
        || a.props.is_some() || a.sparse.is_some()
    {
        return false;
    }
    if mode == 0 {
        // Undefined values are counted separately from the values being sorted.
        if !raw.elements.is_empty() || !limits::fits(a.elements.len() * size_of::<JsValue>())
            || limits::scanned(&a.elements).iter().any(|v| v.is_empty() || v.is_undefined())
        {
            return false;
        }
        limits::copied(a.elements.len());
        let elements = a.elements.clone();
        let HeapObj::Array(raw) = heap.get_mut(list) else { unreachable!() };
        raw.elements = elements;
    } else {
        // sort writes through [[Set]] and must not skip an inherited setter.
        // toSorted creates own data properties on its fresh result.
        if !a.extensible || raw.elements.len() != a.elements.len()
            || mode == 1 && limits::scanned(&a.elements).iter().any(|v| v.is_empty())
        {
            return false;
        }
        let HeapObj::Array(raw) = heap.get_mut(list) else { unreachable!() };
        let elements = core::mem::take(&mut raw.elements);
        let HeapObj::Array(a) = heap.get_mut(array) else { unreachable!() };
        a.elements = elements;
    }
    true
}

/// Resume a bottom-up merge at the last comparison. The two lists and the
/// cursor live on the JS heap so a callback may suspend or save the VM.
/// On true the first slots hold the next pair. On false slot zero is the result.
pub(crate) fn merge_next(heap: &mut Heap, state: GcRef, items: GcRef, scratch: GcRef, order: JsValue) -> Option<bool> {
    let [cursor, a, b] = heap.raw_lists_mut([state, items, scratch])?;
    let n = a.len();
    if n < 2 || !order.is_number() { return None; }
    let mut compared = !cursor.is_empty();
    let (mut width, mut left, mut i, mut j) = if compared {
        if cursor.len() != 6 || b.len() != n { return None; }
        let index = |k: usize| cursor[k].to_f64() as usize;
        (index(2), index(3), index(4), index(5))
    } else {
        if !limits::fits(n * size_of::<JsValue>()) {
            limits::exceed(Exceeded::Memory);
            return Some(false);
        }
        limits::copied(n);
        b.resize(n, JsValue::UNDEFINED);
        cursor.resize(6, JsValue::UNDEFINED);
        (1, 0, 0, 1)
    };
    if !width.is_power_of_two() || left >= n { return None; }
    loop {
        let even = width.trailing_zeros() % 2 == 0;
        if width >= n {
            cursor[0] = JsValue::from_obj(if even { items } else { scratch });
            return Some(false);
        }
        let (src, dst) = if even { (&*a, &mut *b) } else { (&*b, &mut *a) };
        let mid = (left + width).min(n);
        let right = (mid + width).min(n);
        if compared {
            if i < left || i >= mid || j < mid || j >= right { return None; }
            let k = i + (j - mid);
            // A tie, including NaN, picks the earlier item.
            let next = if order.to_f64() > 0.0 { &mut j } else { &mut i };
            dst[k] = src[*next];
            *next += 1;
            compared = false;
        }
        if i < mid && j < right {
            cursor[0] = src[i];
            cursor[1] = src[j];
            for (slot, value) in cursor[2..].iter_mut().zip([width, left, i, j]) {
                *slot = JsValue::from_number(value as f64);
            }
            return Some(true);
        }
        let tail = if i < mid { &src[i..mid] } else { &src[j..right] };
        limits::copied(tail.len());
        dst[right - tail.len()..right].copy_from_slice(tail);
        left = right;
        if left == n {
            width *= 2;
            left = 0;
        }
        i = left;
        j = (left + width).min(n);
    }
}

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
pub fn typed_array(heap: &mut Heap, array: GcRef, len: usize) {
    let HeapObj::TypedArray(t) = heap.get(array) else { return };
    if !t.effective_length(heap).is_some_and(|n| n >= len) { return; }
    let (buffer, kind, start) = (t.buffer, t.kind, t.byte_offset);
    let size = len * kind.elem_size();
    if !allowed(len, 1, size) {
        return;
    }
    let HeapObj::ArrayBuffer(b) = heap.get_mut(buffer) else { return };

    macro_rules! sort {
        ($t:ty, $compare:expr) => {{
            const WIDTH: usize = size_of::<$t>();
            if b.data.is_parallel() {
                let mut items: Vec<$t> = (0..len).map(|i| {
                    let bits = b.data.read(start + i * WIDTH, WIDTH).to_le_bytes();
                    <$t>::from_le_bytes(bits[..WIDTH].try_into().unwrap())
                }).collect();
                items.sort_unstable_by($compare);
                for (i, item) in items.into_iter().enumerate() {
                    let mut bits = [0; 8];
                    bits[..WIDTH].copy_from_slice(&item.to_le_bytes());
                    b.data.write(start + i * WIDTH, WIDTH, u64::from_le_bytes(bits));
                }
            } else {
                let (chunks, _) = b.data[start..start + size].as_chunks_mut::<WIDTH>();
                let mut items: Vec<$t> = chunks.iter().map(|c| <$t>::from_le_bytes(*c)).collect();
                items.sort_unstable_by($compare);
                for (chunk, item) in chunks.iter_mut().zip(items) {
                    *chunk = item.to_le_bytes();
                }
            }
        }};
    }
    match kind {
        TypedArrayKind::Int8 => sort!(i8, Ord::cmp),
        TypedArrayKind::Uint8 | TypedArrayKind::Uint8Clamped if !b.data.is_parallel() => b.data[start..start + size].sort_unstable(),
        TypedArrayKind::Uint8 | TypedArrayKind::Uint8Clamped => sort!(u8, Ord::cmp),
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
