//! ECMAScript `RegExp` objects on top of the `regress` engine.
//!
//! `builtins-js/regexp.js` does everything observable (`exec`, `flags`, species); this module compiles
//! patterns and matches them on code units.

use crate::builtins::{make_error_obj, Realm, WellKnownStrings};
use crate::heap::{
    prop_list_define, Heap, HeapObj, JsArray, JsObject, JsString, PropDesc, PropKey, PropKind, PropList,
    StringPool, MAX_STRING_LEN,
};
use crate::limits;
use crate::portable::codec::{load_field, portable_struct, save_field, Portable, Reader, Res, Writer};
use crate::value::{GcRef, JsValue, StrRef};

use core::ops::Range;
use std::rc::Rc;

/// Cache only fresh templates, before a script can change lastIndex or
/// attach properties. A string sweep discards these before reusing any key.
#[derive(Default)]
pub(crate) struct PatternCache(Vec<Option<Box<(StrRef, StrRef, JsRegExp)>>>);

struct Pattern {
    regex: regress::Regex,
    /// Group names in source order, each with the capture indexes that share the name.
    names: Vec<(String, Vec<usize>)>,
}

#[derive(Clone)]
pub struct JsRegExp {
    compiled: Rc<Pattern>,
    /// As it was given
    pub pattern: StrRef,
    /// Escaped so that `/source/` is a valid literal
    pub source: StrRef,
    pub flags: StrRef,
    pub has_indices: bool,
    pub global: bool,
    pub ignore_case: bool,
    pub multiline: bool,
    pub dot_all: bool,
    pub unicode: bool,
    pub unicode_sets: bool,
    pub sticky: bool,
    pub proto: Option<GcRef>,
    /// `RegExp.prototype` of the realm whose `RegExp.$1` and so on this updates; none for subclass instances
    pub legacy_home: Option<GcRef>,
    /// `lastIndex` is always the first property
    pub props: Option<Box<PropList>>,
}

/// `regress` handles nested groups and classes recursively.
const MAX_NESTING: usize = 500;

impl JsRegExp {
    pub(crate) fn from_strings(pattern: StrRef, flags: StrRef, strings: &mut StringPool, proto: GcRef) -> Result<Self, String> {
        const CAPACITY: usize = 64;
        let slot = (pattern.0 as usize ^ (flags.0 as usize).wrapping_mul(31)) % CAPACITY;
        if let Some((p, f, original)) = strings.patterns.0.get(slot).and_then(Option::as_deref) {
            if *p == pattern && *f == flags {
                return Ok(Self { proto: Some(proto), legacy_home: Some(proto), ..original.clone() });
            }
        }
        let source = strings.get(pattern).to_utf16();
        let flag_text = strings.get(flags).to_rust_string();
        let mut re = Self::compile(&source, &flag_text, strings, None)?;
        if source.len() <= 512 {
            strings.patterns.0.resize_with(CAPACITY, || None);
            strings.patterns.0[slot] = Some(Box::new((pattern, flags, re.clone())));
        }
        re.proto = Some(proto);
        re.legacy_home = Some(proto);
        Ok(re)
    }

    pub fn compile(source: &[u16], flags_str: &str, strings: &mut StringPool, proto: Option<GcRef>) -> Result<Self, String> {
        let mut seen = [false; 8];
        for ch in flags_str.chars() {
            match "dgimsuvy".find(ch) {
                Some(i) if !seen[i] => seen[i] = true,
                _ => return Err(format!("Invalid regular expression flags: '{flags_str}'")),
            }
        }
        let [has_indices, global, ignore_case, multiline, dot_all, unicode, unicode_sets, sticky] = seen;
        if unicode && unicode_sets {
            return Err(format!("Invalid regular expression flags: '{flags_str}'"));
        }
        let mut flags = regress::Flags::default();
        flags.icase = ignore_case;
        flags.multiline = multiline;
        flags.dot_all = dot_all;
        flags.unicode = unicode || unicode_sets;
        flags.unicode_sets = unicode_sets;
        let (names, pattern) = scan_groups(source, unicode || unicode_sets, unicode_sets)?;
        let regex = regress::Regex::from_unicode(pattern.iter().copied(), flags)
            .map_err(|e| format!("Invalid regular expression: {e}"))?;
        let canon_flags: String = "dgimsuvy".chars().zip(seen).filter(|f| f.1).map(|f| f.0).collect();
        let mut props = PropList::with_capacity(1);
        let last_index = PropKey::Str(strings.intern_str("lastIndex"));
        prop_list_define(&mut props, last_index, PropDesc {
            kind: PropKind::Data { value: JsValue::from_i32(0), writable: true },
            enumerable: false,
            configurable: false,
        });
        Ok(Self {
            compiled: Rc::new(Pattern { regex, names }),
            pattern: strings.intern_utf16(source),
            source: strings.intern_utf16(&escape_source(source)),
            flags: strings.intern_str(&canon_flags),
            has_indices,
            global,
            ignore_case,
            multiline,
            dot_all,
            unicode,
            unicode_sets,
            sticky,
            proto,
            legacy_home: proto,
            props: Some(Box::new(props)),
        })
    }

    /// Take over what `other` matches, but no properties.
    pub fn replace_pattern(&mut self, mut other: JsRegExp) {
        other.proto = self.proto;
        other.legacy_home = self.legacy_home;
        other.props = self.props.take();
        *self = other;
    }

    pub fn last_index(&self) -> (JsValue, bool) {
        match self.props.as_ref().and_then(|p| p.first()).map(|p| p.kind) {
            Some(PropKind::Data { value, writable }) => (value, writable),
            _ => (JsValue::from_i32(0), true),
        }
    }

    pub fn set_last_index(&mut self, v: JsValue, set_writable: Option<bool>) {
        if let Some(p) = self.props.as_mut().and_then(|p| p.first_mut()) {
            if let PropKind::Data { value, writable } = &mut p.kind {
                *value = v;
                *writable = set_writable.unwrap_or(*writable);
            }
        }
    }

    /// Call `f` for each match from code unit `start` on, until it returns false.
    pub fn is_match(&self, s: &JsString) -> bool {
        let mut found = false;
        self.each_match(s, 0, |_| {
            found = true;
            false
        });
        found
    }

    fn each_match(&self, s: &JsString, start: usize, f: impl FnMut(regress::Match) -> bool) {
        crate::limits::metered(|| self.each_match_unmetered(s, start, f));
    }

    fn each_match_unmetered(&self, s: &JsString, start: usize, f: impl FnMut(regress::Match) -> bool) {
        let regex = &self.compiled.regex;
        match s {
            JsString::Latin1(b) => regex.find_from_latin1(b, start).all(f),
            JsString::Utf16(u) if self.unicode || self.unicode_sets => regex.find_from_utf16(u, start).all(f),
            JsString::Utf16(u) => regex.find_from_ucs2(u, start).all(f),
        };
    }
}

fn is_lead(u: u16) -> bool {
    (0xD800..0xDC00).contains(&u)
}
fn is_trail(u: u16) -> bool {
    (0xDC00..0xE000).contains(&u)
}

/// Code points of `units`; a lone surrogate stays as it is.
fn code_points(units: &[u16]) -> Vec<u32> {
    let mut out = Vec::with_capacity(units.len());
    let mut i = 0;
    while i < units.len() {
        let u = units[i];
        if is_lead(u) && units.get(i + 1).map_or(false, |&t| is_trail(t)) {
            out.push(0x10000 + ((u as u32 - 0xD800) << 10) + (units[i + 1] as u32 - 0xDC00));
            i += 2;
        } else {
            out.push(u as u32);
            i += 1;
        }
    }
    out
}

/// EscapeRegExpPattern
fn escape_source(units: &[u16]) -> Vec<u16> {
    if units.is_empty() {
        return "(?:)".encode_utf16().collect();
    }
    let mut out = Vec::with_capacity(units.len());
    let (mut escaped, mut in_class) = (false, false);
    for &u in units {
        let newline = match u {
            0x0A => "n",
            0x0D => "r",
            0x2028 => "u2028",
            0x2029 => "u2029",
            _ => "",
        };
        if !newline.is_empty() || (u == b'/' as u16 && !in_class) {
            if !escaped {
                out.push(b'\\' as u16);
            }
            if newline.is_empty() { out.push(u) } else { out.extend(newline.encode_utf16()) }
            escaped = false;
            continue;
        }
        out.push(u);
        if escaped {
            escaped = false;
        } else if u == b'\\' as u16 {
            escaped = true;
        } else if u == b'[' as u16 {
            in_class = true;
        } else if u == b']' as u16 {
            in_class = false;
        }
    }
    out
}

/// The text of a group name, with `\u` escapes decoded, and the position after its `>`. None if it is not valid.
fn group_name(units: &[u16], start: usize) -> Option<(String, usize)> {
    let hex = |range: Range<usize>| {
        units.get(range).filter(|digits| !digits.is_empty())?.iter().try_fold(0u32, |value, &unit| {
            let digit = char::from_u32(unit as u32)?.to_digit(16)?;
            Some(value * 16 + digit).filter(|&v| v <= 0x10FFFF)
        })
    };
    let pair = |lead: u32, trail: u32| 0x10000 + ((lead - 0xD800) << 10) + (trail - 0xDC00);
    let is_pair = |a: u32, b: u32| (0xD800..0xDC00).contains(&a) && (0xDC00..0xE000).contains(&b);
    let at = |i: usize| units.get(i).map_or(0, |&u| u as u32);
    let escape = |i: usize| at(i) == b'\\' as u32 && at(i + 1) == b'u' as u32;
    let mut name = String::new();
    let mut i = start;
    while at(i) != b'>' as u32 {
        let code;
        if !escape(i) {
            (code, i) = if is_pair(at(i), at(i + 1)) { (pair(at(i), at(i + 1)), i + 2) } else { (at(i), i + 1) };
        } else if at(i + 2) == b'{' as u32 {
            let end = i + 3 + units[i + 3..].iter().position(|&u| u == b'}' as u16)?;
            (code, i) = (hex(i + 3..end)?, end + 1);
        } else {
            let unit = hex(i + 2..i + 6)?;
            let next = if escape(i + 6) { hex(i + 8..i + 12).unwrap_or(0) } else { 0 };
            (code, i) = if is_pair(unit, next) { (pair(unit, next), i + 12) } else { (unit, i + 6) };
        }
        name.push(char::from_u32(code).filter(|&c| regress::is_identifier_char(c, name.is_empty()))?);
    }
    if name.is_empty() { None } else { Some((name, i + 1)) }
}

/// Find the named groups and return the pattern for `regress`, which takes code points in Unicode mode and
/// code units otherwise. It does not know names shared by several alternatives, so all get names of their own,
/// and `\k<name>` becomes a reference to all groups with it: at most one took part, the others match nothing.
fn scan_groups(units: &[u16], unicode: bool, nested_classes: bool) -> Result<(Vec<(String, Vec<usize>)>, Vec<u32>), String> {
    let at = |i: usize| units.get(i).map_or(0, |&u| if u < 0x80 { u as u8 } else { 0 });
    // Name, its position in the pattern, capture index, and the enclosing (disjunction, alternative) pairs
    let mut groups: Vec<(String, Range<usize>, usize, Vec<(usize, usize)>)> = Vec::new();
    let mut references: Vec<(Option<String>, Range<usize>)> = Vec::new();
    let mut path = vec![(0usize, 0usize)];
    let (mut captures, mut disjunctions, mut class_depth, mut i) = (0, 0, 0usize, 0);
    while i < units.len() {
        match at(i) {
            b'\\' => {
                if class_depth == 0 && at(i + 1) == b'k' {
                    let name = if at(i + 2) == b'<' { group_name(units, i + 3) } else { None };
                    let end = name.as_ref().map_or(i + 2, |n| n.1);
                    references.push((name.map(|n| n.0), i..end));
                    i = end;
                    continue;
                }
                i += 2;
                continue;
            }
            b'[' if class_depth == 0 || nested_classes => {
                class_depth += 1;
                if class_depth > MAX_NESTING {
                    return Err("Invalid regular expression: too deeply nested".to_string());
                }
            }
            b']' if class_depth > 0 => class_depth -= 1,
            _ if class_depth > 0 => {}
            b'|' => {
                if let Some(top) = path.last_mut() { top.1 += 1; }
            }
            b')' => {
                if path.len() > 1 { path.pop(); }
            }
            b'(' => {
                let named = at(i + 1) == b'?' && at(i + 2) == b'<' && at(i + 3) != b'=' && at(i + 3) != b'!';
                if named || at(i + 1) != b'?' {
                    captures += 1;
                }
                if named {
                    let Some((name, end)) = group_name(units, i + 3) else {
                        return Err("Invalid regular expression: Invalid capture group name".to_string());
                    };
                    groups.push((name, i + 3..end - 1, captures, path.clone()));
                    i = end - 1;
                }
                disjunctions += 1;
                path.push((disjunctions, 0));
                if path.len() > MAX_NESTING {
                    return Err("Invalid regular expression: too deeply nested".to_string());
                }
            }
            _ => {}
        }
        i += 1;
    }

    let mut names: Vec<(String, Vec<usize>)> = Vec::new();
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for (g, (name, range, index, path)) in groups.iter().enumerate() {
        let clash = groups[..g].iter().any(|(other, _, _, p)| {
            other == name && !p.iter().zip(path).any(|(a, b)| a.0 == b.0 && a.1 != b.1)
        });
        if clash {
            return Err("Invalid regular expression: Duplicate capture group name".to_string());
        }
        edits.push((range.clone(), format!("g{index}")));
        match names.iter_mut().find(|n| n.0 == *name) {
            Some(n) => n.1.push(*index),
            None => names.push((name.clone(), vec![*index])),
        }
    }
    // Without named groups, `\k` is just a letter in old patterns
    if unicode || !names.is_empty() {
        for (name, range) in references {
            let Some((_, indexes)) = names.iter().find(|n| Some(&n.0) == name.as_ref()) else {
                return Err("Invalid regular expression: Invalid named reference".to_string());
            };
            let all: String = indexes.iter().map(|k| format!("\\k<g{k}>")).collect();
            edits.push((range, format!("(?:{all})")));
        }
    }
    edits.sort_by_key(|e| e.0.start);

    let mut from = 0;
    let mut out: Vec<u32> = Vec::with_capacity(units.len() + 16);
    let convert = |part: &[u16]| if unicode { code_points(part) } else { part.iter().map(|&u| u as u32).collect() };
    for (range, text) in edits {
        out.extend(convert(&units[from..range.start]));
        out.extend(text.chars().map(|c| c as u32));
        from = range.end;
    }
    out.extend(convert(&units[from..]));
    Ok((names, out))
}

/// Capture groups that `RegExp.$1` to `RegExp.$9` give access to
const LEGACY_GROUPS: usize = 9;

/// The last successful match in a realm, for `RegExp.$1`, `RegExp.lastMatch` and so on
#[derive(Clone)]
pub struct LastMatch {
    /// `RegExp.prototype` of the realm
    home: GcRef,
    /// `RegExp.input`, which user code can change
    pub input: StrRef,
    pub subject: StrRef,
    spans: LastSpans,
}

#[derive(Clone, Default)]
struct LastSpans {
    whole: (u32, u32),
    groups: [Option<(u32, u32)>; LEGACY_GROUPS],
    last_paren: Option<(u32, u32)>,
}

impl LastSpans {
    fn new(whole: &Range<usize>, captures: &[Option<Range<usize>>]) -> Self {
        let span = |r: &Range<usize>| (r.start as u32, r.end as u32);
        let mut groups = [None; LEGACY_GROUPS];
        for (to, from) in groups.iter_mut().zip(captures) {
            *to = from.as_ref().map(span);
        }
        Self { whole: span(whole), groups, last_paren: captures.last().and_then(|c| c.as_ref()).map(span) }
    }
}

portable_struct! {
    LastMatch { home, input, subject, spans }
    LastSpans { whole, groups, last_paren }
}

/// The compiled form differs between versions, and follows from the text.
impl Portable for JsRegExp {
    fn save(&self, w: &mut Writer) {
        let JsRegExp {
            pattern, flags, proto, legacy_home, props, source: _, compiled: _, has_indices: _, global: _, ignore_case: _, multiline: _, dot_all: _,
            unicode: _, unicode_sets: _, sticky: _,
        } = self;
        pattern.save(w);
        flags.save(w);
        proto.save(w);
        legacy_home.save(w);
        props.save(w);
    }
    fn load(r: &mut Reader) -> Res<Self> {
        let pattern = r.string()?;
        let flags = r.string()?;
        let (units, flags) = (r.pool.get(pattern).to_utf16(), r.pool.get(flags).to_rust_string());
        let re = JsRegExp::compile(&units, &flags, r.pool, None)?;
        Ok(JsRegExp { pattern, proto: Portable::load(r)?, legacy_home: Portable::load(r)?, props: Portable::load(r)?, ..re })
    }
}

fn note_match(home: Option<GcRef>, s: StrRef, spans: LastSpans, heap: &mut Heap, realm: &Realm) {
    if home != Some(realm.regexp_proto) {
        return;
    }
    let last = LastMatch { home: realm.regexp_proto, input: s, subject: s, spans };
    match heap.last_matches.iter_mut().find(|m| m.home == last.home) {
        Some(m) => *m = last,
        None => heap.last_matches.push(last),
    }
}

// What `__vm__.regexpLast` can return, as in `annexb.js`
const LAST_INPUT: usize = 0;
const LAST_MATCH: usize = 1;
const LAST_PAREN: usize = 2;
const LAST_LEFT_CONTEXT: usize = 3;
const LAST_RIGHT_CONTEXT: usize = 4;
/// Plus the number of the group, from 1
const LAST_GROUP: usize = 10;

/// `__vm__.regexpLast(which)`
pub fn last_match(which: JsValue, heap: &Heap, strings: &mut StringPool, wk: &WellKnownStrings, realm: &Realm) -> JsValue {
    let empty = JsValue::from_str(wk.empty);
    let Some(m) = heap.last_matches.iter().find(|m| m.home == realm.regexp_proto) else { return empty };
    let (start, end) = m.spans.whole;
    let span = match crate::builtins::value_to_f64(which, strings) as usize {
        LAST_INPUT => return JsValue::from_str(m.input),
        LAST_MATCH => Some((start, end)),
        LAST_PAREN => m.spans.last_paren,
        LAST_LEFT_CONTEXT => Some((0, start)),
        LAST_RIGHT_CONTEXT => Some((end, strings.len_of(m.subject) as u32)),
        n => m.spans.groups.get(n.wrapping_sub(LAST_GROUP + 1)).copied().flatten(),
    };
    span.map_or(empty, |(a, b)| slice(strings, m.subject, a as usize..b as usize))
}

pub fn set_last_input(s: StrRef, heap: &mut Heap, wk: &WellKnownStrings, realm: &Realm) {
    match heap.last_matches.iter_mut().find(|m| m.home == realm.regexp_proto) {
        Some(m) => m.input = s,
        None => heap.last_matches.push(LastMatch {
            home: realm.regexp_proto,
            input: s,
            subject: wk.empty,
            spans: LastSpans::default(),
        }),
    }
}

fn slice(strings: &mut StringPool, s: StrRef, r: Range<usize>) -> JsValue {
    if r.start == 0 && r.end == strings.len_of(s) {
        return JsValue::from_str(s);
    }
    JsValue::from_str(strings.slice(s, r.start, r.end))
}

fn type_error(heap: &mut Heap, strings: &mut StringPool, wk: &WellKnownStrings, realm: &Realm, msg: &str) -> JsValue {
    make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", msg)
}

/// `__vm__.regexpMatch(R, S, lastIndex)`: RegExpBuiltinExec, or undefined if `S` or `lastIndex` needs a conversion first.
pub fn regexp_match(
    args: &[JsValue],
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let re_ref = args.first().and_then(|v| v.as_obj());
    let Some((r, HeapObj::RegExp(re))) = re_ref.map(|r| (r, heap.get(r))) else {
        return Err(type_error(heap, strings, wk, realm, "RegExp.prototype.exec requires a RegExp"));
    };
    let last_index = args.get(2).copied().filter(|v| !v.is_undefined()).unwrap_or(re.last_index().0);
    let Some(s) = args.get(1).and_then(|v| v.as_str()) else { return Ok(JsValue::UNDEFINED) };
    if !last_index.is_number() {
        return Ok(JsValue::UNDEFINED);
    }
    let tracks = re.global || re.sticky;
    let mut start = 0usize;
    if tracks {
        let f = crate::builtins::value_to_f64(last_index, strings);
        start = if f > 0.0 { f as usize } else { 0 };
    }
    let text = strings.get(s);
    let mut found: Option<(Range<usize>, Vec<Option<Range<usize>>>)> = None;
    if start <= text.len() {
        // In Unicode mode an index inside a surrogate pair means the whole pair
        if (re.unicode || re.unicode_sets)
            && start > 0
            && text.code_unit_at(start).map_or(false, is_trail)
            && text.code_unit_at(start - 1).map_or(false, is_lead)
        {
            start -= 1;
        }
        re.each_match(text, start, |m| {
            if !re.sticky || m.start() == start {
                found = Some((m.range(), m.captures));
            }
            false
        });
    }
    let (writable, sticky, has_indices, home) = (re.last_index().1, re.sticky, re.has_indices, re.legacy_home);
    let compiled = re.compiled.clone();
    let new_index = match &found {
        Some((m, _)) if tracks => Some(m.end),
        None if tracks || sticky => Some(0),
        _ => None,
    };
    if let Some(i) = new_index {
        if !writable {
            return Err(type_error(heap, strings, wk, realm, "Cannot assign to read only property 'lastIndex'"));
        }
        if let HeapObj::RegExp(re) = heap.get_mut(r) {
            re.set_last_index(JsValue::from_f64(i as f64), None);
        }
    }
    let Some((whole, captures)) = found else { return Ok(JsValue::NULL) };
    note_match(home, s, LastSpans::new(&whole, &captures), heap, realm);
    // The built-in test method only checks whether the result was null.
    if args.get(3) == Some(&JsValue::TRUE) {
        return Ok(JsValue::TRUE);
    }
    let names = &compiled.names;

    let index = JsValue::from_i32(whole.start as i32);
    // Borrow the capture spans for both arrays. Only the d flag needs
    // the second pass, and neither pass needs a copy of the span list.
    let ranges = || core::iter::once(Some(whole.clone())).chain(captures.iter().cloned());
    let values: Vec<JsValue> = ranges()
        .map(|g| g.map_or(JsValue::UNDEFINED, |g| slice(strings, s, g)))
        .collect();
    let groups = groups_object(names, &values, heap, strings);
    let mut out = JsArray::from_vec(values, Some(realm.array_proto));
    let mut props = PropList::with_capacity(3 + has_indices as usize);
    let groups_key = PropKey::Str(strings.intern_str("groups"));
    props.push((PropKey::Str(strings.intern_str("index")), PropDesc::data(index)));
    props.push((PropKey::Str(strings.intern_str("input")), PropDesc::data(JsValue::from_str(s))));
    props.push((groups_key, PropDesc::data(groups)));
    if has_indices {
        let mut pairs = Vec::with_capacity(captures.len() + 1);
        for g in ranges() {
            pairs.push(g.map_or(JsValue::UNDEFINED, |g| {
                let pair = vec![JsValue::from_i32(g.start as i32), JsValue::from_i32(g.end as i32)];
                JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(pair, Some(realm.array_proto)))))
            }));
        }
        let groups = groups_object(names, &pairs, heap, strings);
        let mut indices = JsArray::from_vec(pairs, Some(realm.array_proto));
        indices.props = Some(Box::new([(groups_key, PropDesc::data(groups))].into_iter().collect()));
        let indices = JsValue::from_obj(heap.alloc(HeapObj::Array(indices)));
        props.push((PropKey::Str(strings.intern_str("indices")), PropDesc::data(indices)));
    }
    out.props = Some(Box::new(props));
    Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))))
}

fn groups_object(names: &[(String, Vec<usize>)], values: &[JsValue], heap: &mut Heap, strings: &mut StringPool) -> JsValue {
    if names.is_empty() {
        return JsValue::UNDEFINED;
    }
    // scan_groups already combined duplicate names across disjunctions.
    let mut obj = JsObject::new(None);
    let mut props = PropList::with_capacity(names.len());
    for (name, indexes) in names {
        let value = indexes.iter().filter_map(|&i| values.get(i)).find(|v| !v.is_undefined());
        let key = PropKey::Str(strings.intern_str(name));
        props.push((key, PropDesc::data(value.copied().unwrap_or(JsValue::UNDEFINED))));
    }
    obj.props = props.into();
    JsValue::from_obj(heap.alloc(HeapObj::Object(obj)))
}

/// Match short literal replacements without running the JS dispatcher.
/// A global empty pattern can match at every offset, including the end.
/// Bound both the range list and the worst case result before scanning.
pub(crate) fn replace_literal(
    r: GcRef, input: StrRef, replacement: StrRef, heap: &mut Heap, strings: &mut StringPool, realm: &Realm,
) -> Option<JsValue> {
    let HeapObj::RegExp(re) = heap.get(r) else { return None };
    if re.sticky || !re.global && !re.last_index().0.is_number() { return None; }
    let len = strings.len_of(input);
    let size = strings.len_of(replacement);
    if len >= limits::LONG || size >= limits::LONG { return None; }
    let matches = if re.global { len + 1 } else { 1 };
    let max = len + matches * size;
    if max >= limits::LONG { return None; }
    let literal = strings.get(replacement);
    let has_substitution = match literal {
        JsString::Latin1(b) => b.contains(&b'$'),
        JsString::Utf16(u) => u.contains(&(b'$' as u16)),
    };
    if has_substitution { return None; }
    let text = strings.get(input);
    let range_bytes = matches.max(4).next_power_of_two() * size_of::<Range<usize>>();
    if !limits::fits(max * 4 + range_bytes) { return None; }
    let mut last = None;
    let mut ranges = Vec::new();
    // There is no user code between the guarded lastIndex write and the
    // final failed match. Publish the reset once the scan has succeeded.
    re.each_match(text, 0, |m| {
        last = Some(LastSpans::new(&m.range(), &m.captures));
        ranges.push(m.range());
        re.global
    });
    if limits::exceeded() { return Some(JsValue::UNDEFINED); }
    let home = re.legacy_home;
    let out = if ranges.is_empty() {
        None
    } else {
        let parts = [Part::Literal(0..size)];
        let template = if size == 0 { &[][..] } else { &parts[..] };
        let Some(result) = substitute(text, literal, template, &ranges, &[], 0) else {
            return limits::exceeded().then_some(JsValue::UNDEFINED);
        };
        Some(result)
    };
    if re.global {
        let HeapObj::RegExp(re) = heap.get_mut(r) else { unreachable!() };
        re.set_last_index(JsValue::ZERO, None);
    }
    if let Some(spans) = last { note_match(home, input, spans, heap, realm); }
    Some(JsValue::from_str(out.map_or(input, |s| strings.intern_js(s))))
}

// Modes of `__vm__.regexpScan`, explained in `regexp.js`
const SCAN_STRINGS: u32 = 0;
const SCAN_REPLACE: u32 = 1;
const SCAN_SPLIT: u32 = 2;

/// `__vm__.regexpScan(R, S, mode, arg)`
pub fn regexp_scan(args: &[JsValue], heap: &mut Heap, strings: &mut StringPool, realm: &Realm) -> JsValue {
    let (Some(HeapObj::RegExp(re)), Some(s)) =
        (args.first().and_then(|v| v.as_obj()).map(|r| heap.get(r)), args.get(1).and_then(|v| v.as_str()))
    else {
        return JsValue::UNDEFINED;
    };
    let home = re.legacy_home;
    let mut last: Option<LastSpans> = None;
    let mode = args.get(2).map_or(SCAN_STRINGS, |v| crate::builtins::value_to_f64(*v, strings) as u32);
    let text = strings.get(s);
    let len = text.len();
    let array = |heap: &mut Heap, v: Vec<JsValue>| {
        JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(v, Some(realm.array_proto)))))
    };
    if mode == SCAN_SPLIT {
        let limit = args.get(3).map_or(u32::MAX as f64, |v| crate::builtins::value_to_f64(*v, strings)) as usize;
        let mut parts: Vec<Option<Range<usize>>> = Vec::new();
        let mut p = 0;
        let mut whole = false;
        re.each_match(text, 0, |m| {
            if len == 0 {
                last = Some(LastSpans::new(&m.range(), &m.captures));
                whole = true;
                return false;
            }
            // An empty match splits only between two characters
            if m.start() >= len || m.end() == p {
                return m.start() < len;
            }
            last = Some(LastSpans::new(&m.range(), &m.captures));
            parts.push(Some(p..m.start()));
            parts.extend(m.captures.iter().cloned());
            p = m.end();
            parts.len() < limit
        });
        if !whole {
            parts.push(Some(p..len));
        }
        parts.truncate(limit);
        if let Some(spans) = last {
            note_match(home, s, spans, heap, realm);
        }
        let parts = parts.into_iter().map(|g| g.map_or(JsValue::UNDEFINED, |g| slice(strings, s, g))).collect();
        return array(heap, parts);
    }
    let replacement = args.get(3).and_then(|v| v.as_str()).map_or(&NO_TEXT, |r| strings.get(r));
    let mut template: Vec<Part> = Vec::new();
    let mut uses_groups = false;
    // The groups of all matches, one match after the other
    let mut groups: Vec<Option<Range<usize>>> = Vec::new();
    let mut group_count = 0;
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut end = 0;
    re.each_match(text, 0, |m| {
        // Sticky matches have to follow each other; after an empty one the search moved on by a character
        if re.sticky && m.start() != end && !(ranges.last().map_or(false, |l| l.is_empty()) && m.start() == next_char(text, end, re)) {
            return false;
        }
        end = m.end();
        last = Some(LastSpans::new(&m.range(), &m.captures));
        if mode == SCAN_REPLACE && ranges.is_empty() {
            group_count = m.captures.len();
            template = parse_template(replacement, &re.compiled.names, group_count);
            uses_groups = template.iter().any(|p| matches!(p, Part::Group(_)));
        }
        ranges.push(m.range());
        if uses_groups {
            groups.extend_from_slice(&m.captures);
        }
        re.global
    });
    if let Some(spans) = last {
        note_match(home, s, spans, heap, realm);
    }
    let text = strings.get(s);
    if mode == SCAN_STRINGS {
        if ranges.is_empty() {
            return JsValue::NULL;
        }
        let found = ranges.into_iter().map(|g| slice(strings, s, g)).collect();
        return array(heap, found);
    }
    if ranges.is_empty() {
        return JsValue::from_str(s);
    }
    let replacement = args.get(3).and_then(|v| v.as_str()).map_or(&NO_TEXT, |r| strings.get(r));
    match substitute(text, replacement, &template, &ranges, &groups, group_count) {
        Some(out) => JsValue::from_str(strings.intern_js(out)),
        None => JsValue::UNDEFINED,
    }
}

/// `__vm__.replaceText(string, search, replacement, all)`
pub fn replace_text(args: &[JsValue], strings: &mut StringPool) -> JsValue {
    let string = |i: usize| args.get(i).and_then(|v| v.as_str());
    let (Some(s), Some(search), Some(replacement)) = (string(0), string(1), string(2)) else { return JsValue::UNDEFINED };
    let all = args.get(3) == Some(&JsValue::TRUE);
    let (text, search, replacement) = (strings.get(s), strings.get(search), strings.get(replacement));
    if !limits::spend(text.len() as u64 / 8) {
        return JsValue::UNDEFINED;
    }
    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut from = 0;
    while let Some(at) = crate::builtins::find_units(text, search, from) {
        ranges.push(at..at + search.len());
        from = at + search.len().max(1);
        if !all || from > text.len() {
            break;
        }
    }
    if ranges.is_empty() {
        return JsValue::from_str(s);
    }
    let template = parse_template(replacement, &[], 0);
    match substitute(text, replacement, &template, &ranges, &[], 0) {
        Some(out) => JsValue::from_str(strings.intern_js(out)),
        None => JsValue::UNDEFINED,
    }
}

/// The text with every range replaced. `None` if that is too large for here.
fn substitute(
    text: &JsString,
    replacement: &JsString,
    template: &[Part],
    ranges: &[Range<usize>],
    groups: &[Option<Range<usize>>],
    group_count: usize,
) -> Option<JsString> {
    let len = text.len();
    if !limits::spend(ranges.len() as u64 * template.len() as u64) {
        return None;
    }
    // Calls `emit` with each piece of the result: whether it is from the text or the replacement, and where it is
    let pieces = |emit: &mut dyn FnMut(bool, Range<usize>)| {
        let mut from = 0;
        for (i, g) in ranges.iter().enumerate() {
            emit(true, from..g.start);
            for part in template {
                match part {
                    Part::Literal(r) => emit(false, r.clone()),
                    Part::Match => emit(true, g.clone()),
                    Part::Before => emit(true, 0..g.start),
                    Part::After => emit(true, g.end..len),
                    Part::Group(indexes) => {
                        let captures = &groups[i * group_count..][..group_count];
                        if let Some(c) = indexes.iter().find_map(|&n| captures[n - 1].clone()) {
                            emit(true, c);
                        }
                    }
                }
            }
            from = g.end;
        }
        emit(true, from..len);
    };
    let literal = match template {
        [] => Some(0..0),
        [Part::Literal(r)] => Some(r.clone()),
        _ => None,
    };
    let size = if let Some(r) = &literal {
        // Matches are disjoint. Empty matches insert text without removing any.
        let removed = ranges.iter().map(Range::len).sum::<usize>();
        (len - removed).saturating_add(r.len().saturating_mul(ranges.len()))
    } else {
        let mut size = 0usize;
        pieces(&mut |_, r| size = size.saturating_add(r.len()));
        size
    };
    // Ropes share the text, so the JS version may succeed; if not, it throws the right error
    if size > MAX_STRING_LEN || !limits::fits(size.saturating_mul(4)) || !limits::spend(size as u64 / 8) {
        return None;
    }
    Some(match (text, replacement) {
        (JsString::Latin1(t), JsString::Latin1(r)) => {
            let mut out: Vec<u8> = Vec::with_capacity(size);
            if let Some(range) = literal {
                let replacement = &r[range];
                let mut from = 0;
                for m in ranges {
                    out.extend_from_slice(&t[from..m.start]);
                    out.extend_from_slice(replacement);
                    from = m.end;
                }
                out.extend_from_slice(&t[from..]);
            } else {
                pieces(&mut |in_text, range| out.extend_from_slice(&(if in_text { t } else { r })[range]));
            }
            JsString::Latin1(out)
        }
        _ => {
            let mut out: Vec<u16> = Vec::with_capacity(size);
            pieces(&mut |in_text, range| {
                match if in_text { text } else { replacement } {
                    JsString::Latin1(b) => out.extend(b[range].iter().copied().map(u16::from)),
                    JsString::Utf16(u) => out.extend_from_slice(&u[range]),
                }
            });
            JsString::Utf16(out)
        }
    })
}

static NO_TEXT: JsString = JsString::Latin1(Vec::new());

/// A piece of the replacement in `replace`
#[derive(Debug, PartialEq)]
enum Part {
    /// This range of the replacement
    Literal(Range<usize>),
    /// `$&`
    Match,
    /// `$\``
    Before,
    /// `$'`
    After,
    /// `$1`, or `$<name>` with all groups of that name, of which at most one took part
    Group(Vec<usize>),
}

/// GetSubstitution, up to what depends on the match
fn parse_template(template: &JsString, names: &[(String, Vec<usize>)], group_count: usize) -> Vec<Part> {
    let len = template.len();
    limits::scan(len);
    let at = |i: usize| template.code_unit_at(i).filter(|&u| u < 0x80).map_or(0, |u| u as u8);
    let digit = |i: usize| at(i).is_ascii_digit().then(|| (at(i) - b'0') as usize);
    let find = |c: u8, from: usize| (from..len).find(|&i| at(i) == c);
    let last_close = if names.is_empty() { 0 } else { (0..len).rev().find(|&i| at(i) == b'>').unwrap_or(0) };
    let mut parts = Vec::new();
    // Where the text that was not added yet starts
    let mut from = 0;
    let mut i = 0;
    while let Some(dollar) = find(b'$', i) {
        let next = dollar + 2;
        let (part, end) = match at(dollar + 1) {
            b'$' => (Part::Literal(dollar..dollar + 1), next),
            b'&' => (Part::Match, next),
            b'`' => (Part::Before, next),
            b'\'' => (Part::After, next),
            b'0'..=b'9' => {
                let one = digit(dollar + 1).unwrap_or(0);
                let two = digit(next).map(|d| one * 10 + d).filter(|n| (1..=group_count).contains(n));
                match two {
                    Some(n) => (Part::Group(vec![n]), next + 1),
                    None if (1..=group_count).contains(&one) => (Part::Group(vec![one]), next),
                    None => {
                        i = next;
                        continue;
                    }
                }
            }
            b'<' if !names.is_empty() && next <= last_close => {
                let end = find(b'>', next).unwrap_or(last_close);
                let name = String::from_utf16(&(next..end).filter_map(|i| template.code_unit_at(i)).collect::<Vec<_>>());
                let indexes = names.iter().find(|n| name.as_ref().ok() == Some(&n.0)).map_or(Vec::new(), |n| n.1.clone());
                (Part::Group(indexes), end + 1)
            }
            _ => {
                i = dollar + 1;
                continue;
            }
        };
        if from < dollar {
            parts.push(Part::Literal(from..dollar));
        }
        parts.push(part);
        from = end;
        i = end;
    }
    if from < len {
        parts.push(Part::Literal(from..len));
    }
    parts
}

fn next_char(text: &JsString, i: usize, re: &JsRegExp) -> usize {
    let pair = (re.unicode || re.unicode_sets)
        && text.code_unit_at(i).map_or(false, is_lead)
        && text.code_unit_at(i + 1).map_or(false, is_trail);
    i + if pair { 2 } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latin1_preserves_spans_and_matcher_work() {
        let mut bytes: Vec<u8> = (0..=255).collect();
        bytes.extend_from_slice(b"aaabAab");
        let wide: Vec<u16> = bytes.iter().copied().map(u16::from).collect();
        let spans = |m: regress::Match| (m.range(), m.captures);
        for (pattern, flags) in [
            (r"(?<=(.))([À-ÿ])", "iu"),
            (r"(.)\1|[\s\d]", "i"),
            (r"(?:a|ab)+(?=b)", "u"),
            (r"(?<!x)([A-Z])|()", "iu"),
            (r"[\q{ä|xy}]", "iv"),
        ] {
            let mut options = regress::Flags::from(flags);
            options.unicode |= options.unicode_sets;
            let re = regress::Regex::with_flags(pattern, options).unwrap();
            for start in [0, 7, 64, 191, 233, 252, 255, bytes.len(), bytes.len() + 1] {
                for budget in [3, 100, 100_000] {
                    regress::budget::set(budget);
                    let actual: Vec<_> = re.find_from_latin1(&bytes, start).map(spans).collect();
                    let left = regress::budget::left();
                    regress::budget::set(budget);
                    let expected: Vec<_> = if options.unicode {
                        re.find_from_utf16(&wide, start).map(spans).collect()
                    } else {
                        re.find_from_ucs2(&wide, start).map(spans).collect()
                    };
                    assert_eq!(actual, expected, "{pattern} at {start} with {budget}");
                    assert_eq!(left, regress::budget::left(), "{pattern} at {start} with {budget}");
                    regress::budget::set(u64::MAX);
                }
            }
        }
    }

    #[test]
    fn templates() {
        let names = [("a".to_string(), vec![1, 3])];
        let parse = |t: &str| parse_template(&JsString::from_str_slice(t), &names, 11);
        assert_eq!(parse("x$$y"), [Part::Literal(0..1), Part::Literal(1..2), Part::Literal(3..4)]);
        assert_eq!(parse("$11$12$0"), [Part::Group(vec![11]), Part::Group(vec![1]), Part::Literal(5..8)]);
        assert_eq!(parse("$<a>$<b>$<a"), [Part::Group(vec![1, 3]), Part::Group(vec![]), Part::Literal(8..11)]);
        assert_eq!(parse("$<>"), [Part::Group(vec![])]);
        assert_eq!(parse("$&$"), [Part::Match, Part::Literal(2..3)]);
    }
}
