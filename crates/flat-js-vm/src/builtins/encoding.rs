//! UTF-8, base64, access to bytes and copies of plain objects for `src/embed/guest/kernel.js`

use super::*;
use crate::heap::{JsString, MAX_STRING_LEN};
use crate::limits::scan;
use std::borrow::Cow;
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

/// Encode complete code points directly into the caller's view. The two counts
/// are in UTF-16 code units and bytes respectively.
fn encode_into(text: &JsString, dst: &mut [u8]) -> (usize, usize) {
    fn write(chars: impl Iterator<Item = char>, dst: &mut [u8]) -> (usize, usize) {
        let (mut read, mut written) = (0, 0);
        for ch in chars {
            if ch.len_utf8() > dst.len() - written {
                break;
            }
            written += ch.encode_utf8(&mut dst[written..]).len();
            read += ch.len_utf16();
        }
        (read, written)
    }
    match text {
        JsString::Latin1(b) => {
            let prefix = &b[..b.len().min(dst.len())];
            if prefix.is_ascii() {
                dst[..prefix.len()].copy_from_slice(prefix);
                (prefix.len(), prefix.len())
            } else {
                write(prefix.iter().copied().map(char::from), dst)
            }
        }
        JsString::Utf16(u) => write(char::decode_utf16(u.iter().copied()).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)), dst),
    }
}

/// The bytes of a typed array, `DataView` or `ArrayBuffer`
pub(crate) fn bytes_of(v: JsValue, heap: &Heap) -> Option<Cow<'_, [u8]>> {
    let (buffer, view) = match heap.get(v.as_obj()?) {
        HeapObj::TypedArray(ta) => (ta.buffer, Some((ta.byte_offset, ta.effective_length(heap)? * ta.kind.elem_size()))),
        HeapObj::DataView(view) => (view.buffer, Some((view.byte_offset, view.effective_byte_length(heap)?))),
        HeapObj::ArrayBuffer(_) => (v.as_obj()?, None),
        _ => return None,
    };
    let HeapObj::ArrayBuffer(ab) = heap.get(buffer) else { return None };
    let (start, len) = view.unwrap_or_else(|| (0, ab.data.len()));
    if ab.data.is_parallel() {
        if !crate::limits::fits(len) {
            crate::limits::exceed(crate::limits::Exceeded::Memory);
            return None;
        }
        let mut copy = vec![0; len];
        ab.data.copy_out(start, &mut copy);
        Some(Cow::Owned(copy))
    } else {
        Some(Cow::Borrowed(ab.data.get(start..start + len)?))
    }
}

fn latin1_result(bytes: &[u8], strings: &mut StringPool) -> JsValue {
    if bytes.len() > MAX_STRING_LEN { JsValue::UNDEFINED } else { JsValue::from_str(strings.intern_latin1(bytes)) }
}

fn text_result(text: JsString, strings: &mut StringPool) -> JsValue {
    if text.len() > MAX_STRING_LEN { JsValue::UNDEFINED } else { JsValue::from_str(strings.intern_js(text)) }
}

/// Decode UTF-8, with U+FFFD for what is not valid. Returns the length of a character at the end that is not complete.
fn decode_utf8(mut bytes: &[u8], fatal: bool, stream: bool) -> Option<(JsString, usize)> {
    let mut units: Vec<u16> = Vec::with_capacity(bytes.len());
    let mut rest = 0;
    loop {
        let error = match core::str::from_utf8(bytes) {
            Ok(text) => {
                units.extend(text.encode_utf16());
                break;
            }
            Err(error) => error,
        };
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
    Some((JsString::Utf16(units), rest))
}

const BASE64_DIGITS: [u8; 256] = {
    let mut digits = [u8::MAX; 256];
    let mut i = 0;
    while i < BASE64.len() {
        digits[BASE64[i] as usize] = i as u8;
        i += 1;
    }
    digits
};

fn from_base64(text: &JsString) -> Option<Vec<u8>> {
    let JsString::Latin1(text) = text else { return None };
    let filtered;
    let mut digits = if text.iter().any(u8::is_ascii_whitespace) {
        filtered = text.iter().copied().filter(|c| !c.is_ascii_whitespace()).collect::<Vec<_>>();
        filtered.as_slice()
    } else {
        text.as_slice()
    };
    if digits.len() % 4 == 0 {
        digits = digits.strip_suffix(b"==").or_else(|| digits.strip_suffix(b"=")).unwrap_or(digits);
    }
    let (blocks, tail) = digits.as_chunks::<4>();
    if tail.len() == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(blocks.len() * 3 + tail.len().saturating_sub(1));
    let digit = |c: u8| BASE64_DIGITS[c as usize];
    for &[a, b, c, d] in blocks {
        let (a, b, c, d) = (digit(a), digit(b), digit(c), digit(d));
        if a | b | c | d > 63 {
            return None;
        }
        out.extend_from_slice(&[a << 2 | b >> 4, b << 4 | c >> 2, c << 6 | d]);
    }
    if !tail.is_empty() {
        let (a, b) = (digit(tail[0]), digit(tail[1]));
        let c = tail.get(2).copied().map_or(0, digit);
        if a | b | c > 63 {
            return None;
        }
        out.push(a << 2 | b >> 4);
        if tail.len() == 3 {
            out.push(b << 4 | c >> 2);
        }
    }
    Some(out)
}

fn to_base64(bytes: &[u8]) -> Vec<u8> {
    let encode = |a: u8, b: u8, c: u8| [
        BASE64[(a >> 2) as usize],
        BASE64[((a & 3) << 4 | b >> 4) as usize],
        BASE64[((b & 15) << 2 | c >> 6) as usize],
        BASE64[(c & 63) as usize],
    ];
    let (blocks, tail) = bytes.as_chunks::<3>();
    let mut out = Vec::with_capacity(bytes.len().div_ceil(3) * 4);
    for &[a, b, c] in blocks {
        out.extend_from_slice(&encode(a, b, c));
    }
    if !tail.is_empty() {
        let mut end = encode(tail[0], tail.get(1).copied().unwrap_or(0), 0);
        end[tail.len() + 1..].fill(b'=');
        out.extend_from_slice(&end);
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
            let mut counts = (0, 0);
            if let Some(HeapObj::TypedArray(ta)) = arg(1).as_obj().map(|r| heap.get(r)) {
                if let Some(len) = ta.effective_length(heap) {
                    let (buffer, at) = (ta.buffer, ta.byte_offset);
                    if let HeapObj::ArrayBuffer(ab) = heap.get_mut(buffer) {
                        if ab.data.is_parallel() {
                            let capacity = len.min(strings.len_of(s).saturating_mul(3));
                            if !crate::limits::fits(capacity) {
                                crate::limits::exceed(crate::limits::Exceeded::Memory);
                                return Ok(JsValue::UNDEFINED);
                            }
                            let mut bytes = vec![0; capacity];
                            counts = encode_into(strings.get(s), &mut bytes);
                            ab.data.copy_in(at, &bytes[..counts.1]);
                        } else {
                            counts = encode_into(strings.get(s), &mut ab.data[at..at + len]);
                        }
                    }
                }
            }
            let (read, written) = counts;
            scan(written);
            let pair = vec![JsValue::from_i32(read as i32), JsValue::from_i32(written as i32)];
            JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(pair, None))))
        }
        // decode(bytes, fatal, stream): [text, length of an incomplete character at the end], or null for an error
        (B_TEXT_DECODE, None) => {
            let bytes = bytes_of(arg(0), heap).unwrap_or_default();
            scan(bytes.len());
            let (value, rest) = if bytes.is_ascii() {
                (latin1_result(&bytes, strings), 0)
            } else {
                let Some((text, rest)) = decode_utf8(&bytes, arg(1) == JsValue::TRUE, arg(2) == JsValue::TRUE) else {
                    return Ok(JsValue::NULL);
                };
                (text_result(text, strings), rest)
            };
            let pair = vec![value, JsValue::from_i32(rest as i32)];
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
            latin1_result(&bytes, strings)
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
        // clonePlain(value): a copy of a value that has only plain objects, arrays and primitives, or undefined.
        // Optional mode 1: clone a SharedArrayBuffer wrapper over the same shared bytes.
        // Optional mode 2: whether a TypedArray or DataView is length-tracking.
        (B_CLONE_PLAIN, _) => {
            if args.len() >= 2 {
                match arg(1).to_f64() as i32 {
                    1 => {
                        let Some(r) = arg(0).as_obj() else { return Ok(JsValue::UNDEFINED) };
                        let (data, max_byte_length) = match heap.get(r) {
                            HeapObj::ArrayBuffer(ab) if ab.shared => {
                                let Some(data) = ab.data.clone_shared() else { return Ok(JsValue::UNDEFINED) };
                                (data, ab.max_byte_length)
                            }
                            _ => return Ok(JsValue::UNDEFINED),
                        };
                        return Ok(JsValue::from_obj(heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer {
                            data,
                            max_byte_length,
                            shared: true,
                            detached: false,
                            immutable: false,
                            proto: Some(realm.sab_proto),
                        }))));
                    }
                    2 => {
                        let tracking = arg(0).as_obj().map_or(false, |r| match heap.get(r) {
                            HeapObj::TypedArray(ta) => ta.length_tracking,
                            HeapObj::DataView(dv) => dv.length_tracking,
                            _ => false,
                        });
                        return Ok(JsValue::from_bool(tracking));
                    }
                    _ => {}
                }
            }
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
                for (key, prop) in o.props.iter() {
                    if !prop.enumerable || !matches!(key, PropKey::Str(_)) {
                        continue;
                    }
                    let PropKind::Data { value, .. } = prop.kind else { return None };
                    props.push((*key, PropDesc::data(value)));
                }
                let copy = self.heap.alloc(HeapObj::Object(JsObject::new(Some(self.object_proto))));
                self.copies.insert(r.0, copy);
                for (_, prop) in props.iter_mut() {
                    if let PropKind::Data { value, .. } = &mut prop.kind {
                        *value = self.value(*value, depth + 1)?;
                    }
                }
                let mut object = JsObject::new(Some(self.object_proto));
                object.props = props.into();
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
