//! UTF-8, base64, access to bytes and copies of plain objects for `src/embed/guest/kernel.js`

use super::*;
use crate::heap::{JsString, PropList, MAX_STRING_LEN};
use crate::limits::scan;
use std::collections::HashMap;

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// The object that `vm_define_text_tools` gives to the host's own code. Its functions trust their arguments.
pub fn make_text_tools(heap: &mut Heap, strings: &mut StringPool, realm: &Realm) -> GcRef {
    let obj = heap.alloc(HeapObj::Object(JsObject::new(None)));
    def_method(heap, strings, realm.function_proto, obj, "encode", B_TEXT_ENCODE, 1);
    def_method(heap, strings, realm.function_proto, obj, "encodeInto", B_TEXT_ENCODE_INTO, 2);
    def_method(heap, strings, realm.function_proto, obj, "decode", B_TEXT_DECODE, 3);
    def_method(heap, strings, realm.function_proto, obj, "toBase64", B_TEXT_TO_BASE64, 1);
    def_method(heap, strings, realm.function_proto, obj, "fromBase64", B_TEXT_FROM_BASE64, 1);
    def_method(heap, strings, realm.function_proto, obj, "copyBytes", B_BYTES_COPY, 3);
    def_method(heap, strings, realm.function_proto, obj, "bytesToText", B_BYTES_TO_TEXT, 1);
    def_method(heap, strings, realm.function_proto, obj, "received", B_BYTES_RECEIVED, 1);
    def_method(heap, strings, realm.function_proto, obj, "keepForModule", B_KEEP_FOR_MODULE, 2);
    def_method(heap, strings, realm.function_proto, obj, "clonePlain", B_CLONE_PLAIN, 1);
    obj
}

/// UTF-8 of a string. A lone surrogate becomes U+FFFD.
fn utf8(s: &JsString) -> Vec<u8> {
    match s {
        JsString::Latin1(b) if b.is_ascii() => b.clone(),
        _ => s.to_rust_string().into_bytes(),
    }
}

/// The bytes of a typed array, `DataView` or `ArrayBuffer`
pub(crate) fn bytes_of(v: JsValue, heap: &Heap) -> Option<&[u8]> {
    let (buffer, view) = match heap.get(v.as_obj()?) {
        HeapObj::TypedArray(ta) => (ta.buffer, Some((ta.byte_offset, ta.effective_length(heap)? * ta.kind.elem_size()))),
        HeapObj::DataView(view) => (view.buffer, Some((view.byte_offset, view.effective_byte_length(heap)?))),
        HeapObj::ArrayBuffer(_) => (v.as_obj()?, None),
        _ => return None,
    };
    let HeapObj::ArrayBuffer(ab) = heap.get(buffer) else { return None };
    match view {
        Some((start, len)) => ab.data.get(start..start + len),
        None => ab.data.get(..),
    }
}

fn text_result(text: JsString, strings: &mut StringPool) -> JsValue {
    if text.len() > MAX_STRING_LEN { JsValue::UNDEFINED } else { JsValue::from_str(strings.intern_js(text)) }
}

/// Decode UTF-8, with U+FFFD for what is not valid. Returns the length of a character at the end that is not complete.
fn decode_utf8(mut bytes: &[u8], fatal: bool, stream: bool) -> Option<(JsString, usize)> {
    if bytes.is_ascii() {
        return Some((JsString::Latin1(bytes.to_vec()), 0));
    }
    let mut units: Vec<u16> = Vec::with_capacity(bytes.len());
    let mut rest = 0;
    while let Err(error) = core::str::from_utf8(bytes) {
        let (valid, tail) = bytes.split_at(error.valid_up_to());
        units.extend(core::str::from_utf8(valid).unwrap_or_default().encode_utf16());
        bytes = match error.error_len() {
            Some(n) => &tail[n..],
            None if stream => {
                rest = tail.len();
                &[]
            }
            None => &[],
        };
        if rest == 0 {
            if fatal {
                return None;
            }
            units.push(0xFFFD);
        }
    }
    units.extend(core::str::from_utf8(bytes).unwrap_or_default().encode_utf16());
    Some((JsString::from_utf16(&units), rest))
}

fn from_base64(text: &JsString) -> Option<Vec<u8>> {
    let JsString::Latin1(text) = text else { return None };
    let mut digits: Vec<u8> = text.iter().copied().filter(|c| !matches!(c, b' ' | b'\t' | b'\n' | 0x0C | b'\r')).collect();
    if digits.len() % 4 == 0 {
        for _ in 0..2 {
            if digits.last() == Some(&b'=') {
                digits.pop();
            }
        }
    }
    if digits.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(digits.len() / 4 * 3 + 2);
    let (mut bits, mut count) = (0u32, 0);
    for c in digits {
        let digit = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | digit as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}

fn to_base64(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let bits = (part[0] as u32) << 16 | (*part.get(1).unwrap_or(&0) as u32) << 8 | *part.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= part.len() { BASE64[(bits >> (18 - 6 * i) & 63) as usize] } else { b'=' });
        }
    }
    out
}

pub(super) fn call_encoding(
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
    let text = arg(0).as_str();
    Ok(match (id, text) {
        // encode(text)
        (B_TEXT_ENCODE, Some(s)) => {
            scan(strings.len_of(s));
            let data = utf8(strings.get(s));
            new_uint8_array(data, false, heap, realm)
        }
        // encodeInto(text, target): [units read, bytes written]
        (B_TEXT_ENCODE_INTO, Some(s)) => {
            let room = bytes_of(arg(1), heap).map_or(0, |b| b.len());
            let (mut read, mut out) = (0, Vec::new());
            // A code unit takes at least a byte
            let units = match strings.get(s) {
                JsString::Latin1(b) => b.iter().take(room).map(|&b| b as u16).collect(),
                JsString::Utf16(u) => u[..u.len().min(room + 1)].to_vec(),
            };
            for c in char::decode_utf16(units.iter().copied()) {
                let c = c.unwrap_or('\u{FFFD}');
                if out.len() + c.len_utf8() > room {
                    break;
                }
                out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                read += c.len_utf16();
            }
            scan(out.len());
            if let Some(HeapObj::TypedArray(ta)) = arg(1).as_obj().map(|r| heap.get(r)) {
                let (buffer, at) = (ta.buffer, ta.byte_offset);
                if let HeapObj::ArrayBuffer(ab) = heap.get_mut(buffer) {
                    ab.data[at..at + out.len()].copy_from_slice(&out);
                }
            }
            let pair = vec![JsValue::from_i32(read as i32), JsValue::from_i32(out.len() as i32)];
            JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(pair, None))))
        }
        // decode(bytes, fatal, stream): [text, length of an incomplete character at the end], or null for an error
        (B_TEXT_DECODE, None) => {
            let bytes = bytes_of(arg(0), heap).unwrap_or_default();
            scan(bytes.len());
            let Some((text, rest)) = decode_utf8(bytes, arg(1) == JsValue::TRUE, arg(2) == JsValue::TRUE) else {
                return Ok(JsValue::NULL);
            };
            let pair = vec![text_result(text, strings), JsValue::from_i32(rest as i32)];
            JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(pair, None))))
        }
        // Both return null for text that is not valid
        (B_TEXT_TO_BASE64, Some(s)) => {
            scan(strings.len_of(s));
            let JsString::Latin1(bytes) = strings.get(s) else { return Ok(JsValue::NULL) };
            let out = to_base64(bytes);
            text_result(JsString::Latin1(out), strings)
        }
        (B_TEXT_FROM_BASE64, Some(s)) => {
            scan(strings.len_of(s));
            let Some(bytes) = from_base64(strings.get(s)) else { return Ok(JsValue::NULL) };
            text_result(JsString::Latin1(bytes), strings)
        }
        // copyBytes(source, start, end): a `Uint8Array`
        (B_BYTES_COPY, _) => {
            let bytes = bytes_of(arg(0), heap).unwrap_or_default();
            let index = |v: JsValue, default: usize| if v.is_number() { (v.to_f64() as usize).min(bytes.len()) } else { default };
            let end = index(arg(2), bytes.len());
            let part = &bytes[index(arg(1), 0).min(end)..end];
            scan(part.len());
            if !crate::limits::fits(part.len()) {
                return Ok(JsValue::UNDEFINED);
            }
            let data = part.to_vec();
            new_uint8_array(data, false, heap, realm)
        }
        // A character for each byte
        (B_BYTES_TO_TEXT, _) => {
            let bytes = bytes_of(arg(0), heap).unwrap_or_default();
            scan(bytes.len());
            text_result(JsString::Latin1(bytes.to_vec()), strings)
        }
        // received(index): a `Uint8Array` that came with the last message of the host. It can be taken once.
        (B_BYTES_RECEIVED, _) => {
            let data = heap.received.get_mut(arg(0).to_f64() as usize).map(core::mem::take).unwrap_or_default();
            new_uint8_array(data, false, heap, realm)
        }
        // keepForModule(name, value): for `MODULE_VALUE_KEPT`
        (B_KEEP_FOR_MODULE, Some(s)) => {
            heap.kept_for_modules.push((strings.get(s).to_rust_string(), arg(1)));
            JsValue::UNDEFINED
        }
        // clonePlain(value): a copy of a value that has only plain objects, arrays and primitives, or undefined
        (B_CLONE_PLAIN, _) => {
            let mut cloner = Cloner { heap, object_proto: realm.object_proto, array_proto: realm.array_proto, copies: HashMap::new() };
            cloner.value(arg(0), 0).unwrap_or(JsValue::UNDEFINED)
        }
        _ => JsValue::UNDEFINED,
    })
}

/// Objects that nest deeper are left to the kernel.
const MAX_CLONE_DEPTH: usize = 500;

/// Copies plain data for `structuredClone`. It gives up with `None` where it would have to run code of the script.
struct Cloner<'a> {
    heap: &'a mut Heap,
    object_proto: GcRef,
    array_proto: GcRef,
    copies: HashMap<u32, GcRef>,
}

impl Cloner<'_> {
    fn value(&mut self, value: JsValue, depth: usize) -> Option<JsValue> {
        if value.as_sym().is_some() {
            return None;
        }
        let Some(r) = value.as_obj() else { return Some(value) };
        if let Some(&copy) = self.copies.get(&r.0) {
            return Some(JsValue::from_obj(copy));
        }
        if depth > MAX_CLONE_DEPTH || self.heap.is_htmldda(value) {
            return None;
        }
        // The copy is known before its content, because that may refer to it
        match self.heap.get(r) {
            HeapObj::Array(a) => {
                if a.sparse.is_some() || a.props.as_ref().is_some_and(|p| !p.is_empty()) || !Self::fits(a.elements.len()) {
                    return None;
                }
                let mut items = a.elements.clone();
                let copy = self.heap.alloc(HeapObj::Array(JsArray::new(Some(self.array_proto))));
                self.copies.insert(r.0, copy);
                for item in &mut items {
                    *item = self.value(*item, depth + 1)?;
                }
                self.heap.replace_obj(copy, HeapObj::Array(JsArray::from_vec(items, Some(self.array_proto))));
                Some(JsValue::from_obj(copy))
            }
            HeapObj::Object(o) => {
                let is_plain = o.cls == CLS_NONE && !o.is_error && o.primitive.is_none() && o.mapped_args.is_none() && o.module_ns.is_none();
                if !is_plain || !Self::fits(o.props.len()) {
                    return None;
                }
                let mut props = PropList::with_capacity(o.props.len());
                for (key, prop) in &o.props {
                    if !prop.enumerable || !matches!(key, PropKey::Str(_)) {
                        continue;
                    }
                    let PropKind::Data { value, .. } = prop.kind else { return None };
                    props.push((*key, PropDesc::data(value)));
                }
                let copy = self.heap.alloc(HeapObj::Object(JsObject::new(Some(self.object_proto))));
                self.copies.insert(r.0, copy);
                for (_, prop) in &mut props {
                    if let PropKind::Data { value, .. } = &mut prop.kind {
                        *value = self.value(*value, depth + 1)?;
                    }
                }
                let mut object = JsObject::new(Some(self.object_proto));
                object.props = props;
                self.heap.replace_obj(copy, HeapObj::Object(object));
                Some(JsValue::from_obj(copy))
            }
            _ => None,
        }
    }

    fn fits(items: usize) -> bool {
        crate::limits::spend(items as u64 * 8 + 16) && crate::limits::fits(items * size_of::<(PropKey, PropDesc)>())
    }
}

/// A new `Uint8Array` with a buffer of its own
pub fn new_uint8_array(data: Vec<u8>, immutable: bool, heap: &mut Heap, realm: &Realm) -> JsValue {
    let length = data.len();
    let buffer = heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer {
        data: Bytes::new(data, false),
        max_byte_length: None,
        shared: false,
        detached: false,
        immutable,
        proto: Some(realm.array_buffer_proto),
    }));
    JsValue::from_obj(heap.alloc(HeapObj::TypedArray(JsTypedArray {
        buffer,
        kind: TypedArrayKind::Uint8,
        byte_offset: 0,
        length,
        length_tracking: false,
        proto: Some(realm.typed_array_protos[TypedArrayKind::Uint8 as usize]),
        props: None,
    })))
}
