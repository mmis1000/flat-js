//! `JSON`

use super::*;

/// `JSON`
pub(super) fn call_json(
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
    match id {
        B_JSON_STRINGIFY => {
            let mut out = Vec::new();
            Ok(if json_primitive(arg(0), strings, &mut out) {
                JsValue::from_str(strings.intern_utf16(&out))
            } else {
                JsValue::UNDEFINED
            })
        }
        // Argument 1 asks for the node tree instead of the bare value
        B_JSON_PARSE => {
            parse_text(arg(0), arg(1) == JsValue::TRUE, heap, strings, wk, realm)
        }
        _ => unreachable!(),
    }
}

pub fn json_parse(text: JsValue, heap: &mut Heap, strings: &mut StringPool, wk: &WellKnownStrings, realm: &Realm) -> Result<JsValue, JsValue> {
    parse_text(text, false, heap, strings, wk, realm)
}

fn parse_text(
    text: JsValue,
    track: bool,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let sr = value_to_string(text, heap, strings, wk);
    let units = strings.get(sr).to_utf16();
    let mut parser = JsonParser { units: &units, pos: 0, track, depth: 0 };
    let res = parser.parse_value(heap, strings, realm).and_then(|(v, node)| {
        parser.skip_ws();
        if parser.pos == units.len() { Ok(if track { node } else { v }) } else { Err("Unexpected token in JSON") }
    });
    res.map_err(|msg| make_error_obj(heap, strings, wk, realm.syntax_error_proto, "SyntaxError", msg))
}

/// Append the JSON text of a primitive directly to the surrounding document.
pub(super) fn json_primitive(v: JsValue, strings: &StringPool, out: &mut Vec<u16>) -> bool {
    if v.is_null() || (v.is_f64() && !v.as_f64_unchecked().is_finite()) {
        out.extend("null".encode_utf16());
    } else if v.is_bool() {
        out.extend(if v.as_bool_unchecked() { "true" } else { "false" }.encode_utf16());
    } else if v.is_int32() {
        let mut buf = [0; 11];
        out.extend(crate::value::decimal_i32(v.as_i32_unchecked(), &mut buf).iter().copied().map(u16::from));
    } else if v.is_f64() {
        out.extend(js_number_to_string(v.as_f64_unchecked()).bytes().map(u16::from));
    } else if let Some(sr) = v.as_str() {
        json_escape_str(strings.get(sr), out);
    } else {
        return false;
    }
    true
}

pub(super) fn json_escape_str(s: &crate::heap::JsString, out: &mut Vec<u16>) {
    use crate::heap::JsString;
    if let JsString::Latin1(bytes) = s {
        if bytes.iter().all(|&b| b >= 0x20 && !matches!(b, b'"' | b'\\')) {
            out.push(b'"' as u16);
            out.extend(bytes.iter().copied().map(u16::from));
            out.push(b'"' as u16);
            return;
        }
    }
    out.push(b'"' as u16);
    for i in 0..s.len() {
        let u = s.code_unit_at(i).unwrap();
        let lone_surrogate = match u {
            0xD800..=0xDBFF => !matches!(s.code_unit_at(i + 1), Some(0xDC00..=0xDFFF)),
            0xDC00..=0xDFFF => i == 0 || !matches!(s.code_unit_at(i - 1), Some(0xD800..=0xDBFF)),
            _ => false,
        };
        let short = match u {
            0x22 => b'"',
            0x5C => b'\\',
            0x08 => b'b',
            0x09 => b't',
            0x0A => b'n',
            0x0C => b'f',
            0x0D => b'r',
            _ => 0,
        };
        if short != 0 {
            out.extend([b'\\' as u16, short as u16]);
        } else if u < 0x20 || lone_surrogate {
            out.extend([b'\\' as u16, b'u' as u16]);
            for shift in [12, 8, 4, 0] {
                out.push(b"0123456789abcdef"[((u >> shift) & 15) as usize] as u16);
            }
        } else {
            out.push(u);
        }
    }
    out.push(b'"' as u16);
}

pub(super) struct JsonParser<'a> {
    units: &'a [u16],
    pos: usize,
    /// Also build a tree of `[value, source text or children]` nodes for `JSON.parse` revivers.
    track: bool,
    depth: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    /// The current code unit, with every non-ASCII one mapped to 0xFF.
    fn peek(&self) -> Option<u8> {
        self.units.get(self.pos).map(|&u| if u < 0x80 { u as u8 } else { 0xFF })
    }

    fn eat(&mut self, b: u8) -> bool {
        let hit = self.peek() == Some(b);
        self.pos += hit as usize;
        hit
    }

    fn digits(&mut self) -> Result<(), &'static str> {
        let start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        if self.pos == start { Err("Invalid number") } else { Ok(()) }
    }

    fn node(&self, value: JsValue, rest: JsValue, heap: &mut Heap) -> JsValue {
        JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(vec![value, rest], None))))
    }

    /// Returns the value and, if `track` is set, its node.
    fn parse_value(&mut self, heap: &mut Heap, strings: &mut StringPool, realm: &Realm) -> Result<(JsValue, JsValue), &'static str> {
        if self.depth == MAX_NESTING {
            return Err("JSON is nested too deeply");
        }
        self.depth += 1;
        let parsed = self.parse_nested(heap, strings, realm);
        self.depth -= 1;
        parsed
    }

    fn parse_nested(&mut self, heap: &mut Heap, strings: &mut StringPool, realm: &Realm) -> Result<(JsValue, JsValue), &'static str> {
        self.skip_ws();
        let start = self.pos;
        let value = match self.peek() {
            Some(c @ (b'n' | b't' | b'f')) => {
                let (word, value) = match c {
                    b'n' => ("null", JsValue::NULL),
                    b't' => ("true", JsValue::TRUE),
                    _ => ("false", JsValue::FALSE),
                };
                if !word.bytes().all(|b| self.eat(b)) {
                    return Err("Unexpected token");
                }
                value
            }
            Some(b'"') => {
                let s = self.parse_string()?;
                JsValue::from_str(strings.intern_utf16(&s))
            }
            Some(b'[') => {
                self.pos += 1;
                let mut arr = JsArray::new(Some(realm.array_proto));
                let mut nodes = JsArray::new(None);
                self.skip_ws();
                if !self.eat(b']') {
                    loop {
                        let (v, node) = self.parse_value(heap, strings, realm)?;
                        arr.elements.push(v);
                        if self.track { nodes.elements.push(node); }
                        self.skip_ws();
                        if self.eat(b']') { break; }
                        if !self.eat(b',') { return Err("Expected ',' or ']'"); }
                    }
                }
                let value = JsValue::from_obj(heap.alloc(HeapObj::Array(arr)));
                if !self.track { return Ok((value, JsValue::UNDEFINED)); }
                let nodes = JsValue::from_obj(heap.alloc(HeapObj::Array(nodes)));
                return Ok((value, self.node(value, nodes, heap)));
            }
            Some(b'{') => {
                self.pos += 1;
                let mut obj = JsObject::new(Some(realm.object_proto));
                let mut nodes = JsObject::new(None);
                self.skip_ws();
                if !self.eat(b'}') {
                    loop {
                        self.skip_ws();
                        if self.peek() != Some(b'"') { return Err("Expected string key"); }
                        let k = self.parse_string()?;
                        self.skip_ws();
                        if !self.eat(b':') { return Err("Expected ':'"); }
                        let (v, node) = self.parse_value(heap, strings, realm)?;
                        let ks = strings.intern_utf16(&k);
                        prop_list_set_data(&mut obj.props, PropKey::Str(ks), v);
                        if self.track { prop_list_set_data(&mut nodes.props, PropKey::Str(ks), node); }
                        self.skip_ws();
                        if self.eat(b'}') { break; }
                        if !self.eat(b',') { return Err("Expected ',' or '}'"); }
                    }
                }
                let value = JsValue::from_obj(heap.alloc(HeapObj::Object(obj)));
                if !self.track { return Ok((value, JsValue::UNDEFINED)); }
                let nodes = JsValue::from_obj(heap.alloc(HeapObj::Object(nodes)));
                return Ok((value, self.node(value, nodes, heap)));
            }
            Some(b'-' | b'0'..=b'9') => {
                self.eat(b'-');
                if !self.eat(b'0') { self.digits()?; }
                if self.eat(b'.') { self.digits()?; }
                if self.eat(b'e') || self.eat(b'E') {
                    if !self.eat(b'+') { self.eat(b'-'); }
                    self.digits()?;
                }
                let units = &self.units[start..self.pos];
                let digits = if units[0] == b'-' as u16 { &units[1..] } else { units };
                if digits.len() <= 9 && digits.iter().all(|&u| (48..=57).contains(&u)) {
                    let n = digits.iter().fold(0i32, |n, &u| n * 10 + (u as i32 - 48));
                    if units.len() == digits.len() { JsValue::from_i32(n) } else { JsValue::from_number(-(n as f64)) }
                } else {
                    let s: String = units.iter().map(|&u| u as u8 as char).collect();
                    JsValue::from_number(s.parse::<f64>().map_err(|_| "Invalid number")?)
                }
            }
            None => return Err("Unexpected end of JSON input"),
            _ => return Err("Unexpected token in JSON"),
        };
        if !self.track { return Ok((value, JsValue::UNDEFINED)); }
        let source = JsValue::from_str(strings.intern_utf16(&self.units[start..self.pos]));
        Ok((value, self.node(value, source, heap)))
    }

    fn parse_string(&mut self) -> Result<std::borrow::Cow<'a, [u16]>, &'static str> {
        self.pos += 1; // skip '"'
        let mut start = self.pos;
        let mut out = Vec::new();
        while let Some(&u) = self.units.get(self.pos) {
            self.pos += 1;
            match u {
                0x22 => {
                    let tail = &self.units[start..self.pos - 1];
                    if out.is_empty() {
                        return Ok(std::borrow::Cow::Borrowed(tail));
                    }
                    out.extend_from_slice(tail);
                    return Ok(std::borrow::Cow::Owned(out));
                }
                0..=0x1F => return Err("Bad control character in string literal in JSON"),
                0x5C => {
                    out.extend_from_slice(&self.units[start..self.pos - 1]);
                    let esc = self.peek().ok_or("Unterminated escape")?;
                    self.pos += 1;
                    out.push(match esc {
                        b'"' | b'\\' | b'/' => esc as u16,
                        b'b' => 8,
                        b'f' => 12,
                        b'n' => 10,
                        b'r' => 13,
                        b't' => 9,
                        b'u' => {
                            let mut code = 0u32;
                            for _ in 0..4 {
                                let d = self.peek().and_then(|c| (c as char).to_digit(16)).ok_or("Invalid unicode escape")?;
                                self.pos += 1;
                                code = code * 16 + d;
                            }
                            code as u16
                        }
                        _ => return Err("Invalid escape sequence"),
                    });
                    start = self.pos;
                }
                _ => {}
            }
        }
        Err("Unterminated string")
    }
}
