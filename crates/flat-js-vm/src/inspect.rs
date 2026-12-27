//! Text for a value as the console of a browser shows it. It reads the objects directly, so no code of the program runs:
//! no getter, no `toJSON` and no trap of a proxy.

use crate::builtins::{date_to_iso, f16_bits_to_f64, lookup_data_prop_chain};
use crate::heap::{
    HeapObj, JsArray, JsObject, JsTypedArray, PropKey, PropKind, TypedArrayKind, CLS_ARGUMENTS, CLS_DATE, CLS_RECORD, CLS_WEAKREF,
    SYM_TO_STRING_TAG,
};
use crate::value::{js_number_to_string, GcRef, JsValue};
use crate::vm::Vm;

/// Objects that are deeper than this are only named
const MAX_DEPTH: usize = 6;
/// How many elements or properties of one object are shown
const MAX_ITEMS: usize = 100;
/// How many values one text can have, as objects can be shared a lot
const MAX_VALUES: usize = 5_000;
/// How much of a string inside an object is shown
const MAX_STRING: usize = 10_000;
/// An object that is longer than this has a line for each item
const LINE_WIDTH: usize = 76;

const PROMISE_PENDING: u8 = 0;
const PROMISE_FULFILLED: u8 = 1;

struct Inspector<'a> {
    vm: &'a Vm,
    /// The objects around the current one
    path: Vec<GcRef>,
    values_left: usize,
}

impl Vm {
    /// `is_plain`: a string has no quotes, as in `console.log(string)`
    pub fn inspect_value(&mut self, value: JsValue, is_plain: bool) -> String {
        let is_function = value.as_obj().is_some_and(|r| matches!(self.heap.get(r), HeapObj::Fn(_) | HeapObj::NativeFn(_)));
        if is_function || (is_plain && value.is_str()) {
            return self.format_value(value);
        }
        Inspector { vm: self, path: Vec::new(), values_left: MAX_VALUES }.value(value)
    }
}

/// `prefix { a, b }`, or a line for each item
fn group(prefix: &str, [open, close]: [&str; 2], items: &[String]) -> String {
    let space = if prefix.is_empty() { "" } else { " " };
    if items.is_empty() {
        return format!("{prefix}{space}{open}{close}");
    }
    let width: usize = items.iter().map(|item| item.chars().count() + 2).sum();
    if width <= LINE_WIDTH && !items.iter().any(|item| item.contains('\n')) {
        return format!("{prefix}{space}{open} {} {close}", items.join(", "));
    }
    let lines: Vec<String> = items.iter().map(|item| format!("  {}", item.replace('\n', "\n  "))).collect();
    format!("{prefix}{space}{open}\n{}\n{close}", lines.join(",\n"))
}

const BRACES: [&str; 2] = ["{", "}"];
const BRACKETS: [&str; 2] = ["[", "]"];

fn quoted(text: &str) -> String {
    let mut out = String::from("'");
    for (i, ch) in text.chars().enumerate() {
        if i == MAX_STRING {
            out.push('…');
            break;
        }
        match ch {
            '\'' => out.push_str("\\'"),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

fn is_identifier(name: &str) -> bool {
    let is_part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    !name.is_empty() && name.chars().all(is_part) && (!name.starts_with(|c: char| c.is_ascii_digit()) || array_index(name).is_some())
}

fn array_index(name: &str) -> Option<u32> {
    let index: u32 = name.parse().ok()?;
    (index != u32::MAX && index.to_string() == name).then_some(index)
}

fn typed_element(bytes: &[u8], kind: TypedArrayKind) -> String {
    macro_rules! read {
        ($t:ty) => {
            <$t>::from_le_bytes(bytes.try_into().unwrap())
        };
    }
    match kind {
        TypedArrayKind::Int8 => read!(i8).to_string(),
        TypedArrayKind::Uint8 | TypedArrayKind::Uint8Clamped => read!(u8).to_string(),
        TypedArrayKind::Int16 => read!(i16).to_string(),
        TypedArrayKind::Uint16 => read!(u16).to_string(),
        TypedArrayKind::Int32 => read!(i32).to_string(),
        TypedArrayKind::Uint32 => read!(u32).to_string(),
        TypedArrayKind::Float16 => number(f16_bits_to_f64(read!(u16))),
        TypedArrayKind::Float32 => number(read!(f32) as f64),
        TypedArrayKind::Float64 => number(read!(f64)),
        TypedArrayKind::BigInt64 => format!("{}n", read!(i64)),
        TypedArrayKind::BigUint64 => format!("{}n", read!(u64)),
    }
}

fn number(n: f64) -> String {
    if n == 0.0 && n.is_sign_negative() { "-0".to_string() } else { js_number_to_string(n) }
}

fn push_rest(items: &mut Vec<String>, count: usize) {
    if count > 0 {
        items.push(format!("… {count} more"));
    }
}

impl Inspector<'_> {
    fn string(&self, r: crate::value::StrRef) -> String {
        self.vm.strings.get(r).to_rust_string()
    }

    fn symbol(&self, id: u32) -> String {
        let description = self.vm.symbols.description(id).map(|r| self.string(r)).unwrap_or_default();
        format!("Symbol({description})")
    }

    fn data_prop(&self, r: GcRef, key: PropKey) -> Option<String> {
        lookup_data_prop_chain(&self.vm.heap, r, key)?.as_str().map(|text| self.string(text))
    }

    /// The name of the constructor, by the prototype chain. Empty if there is none.
    fn class_name(&self, r: GcRef) -> String {
        let heap = &self.vm.heap;
        let mut proto = heap.proto_of(r);
        while let Some(current) = proto {
            let own = heap.own_props(current).and_then(|props| props.get(PropKey::Str(self.vm.wk.constructor)));
            if let Some(PropKind::Data { value, .. }) = own.map(|desc| desc.kind) {
                let name = value.as_obj().and_then(|constructor| match heap.get(constructor) {
                    HeapObj::Fn(f) => Some(f.name),
                    HeapObj::NativeFn(f) => Some(f.name),
                    _ => None,
                });
                if let Some(name) = name.map(|name| self.string(name)).filter(|name| !name.is_empty()) {
                    return name;
                }
            }
            proto = heap.proto_of(current);
        }
        String::new()
    }

    fn value(&mut self, value: JsValue) -> String {
        if self.values_left == 0 {
            return "…".to_string();
        }
        self.values_left -= 1;
        if value.is_empty() {
            return "<uninitialized>".to_string();
        }
        if value.is_undefined() {
            return "undefined".to_string();
        }
        if value.is_null() {
            return "null".to_string();
        }
        if value.is_bool() {
            return value.as_bool_unchecked().to_string();
        }
        if value.is_number() {
            return number(value.to_f64());
        }
        if let Some(text) = value.as_str() {
            return quoted(&self.string(text));
        }
        if let Some(id) = value.as_sym() {
            return self.symbol(id);
        }
        let Some(r) = value.as_obj().or(value.as_bigint()) else { return "undefined".to_string() };
        if self.path.contains(&r) {
            return "[Circular]".to_string();
        }
        self.path.push(r);
        let text = self.object(r);
        self.path.pop();
        text
    }

    /// The enumerable properties. The ones with a number as their name come first, as in the language.
    fn props(&mut self, r: GcRef, room: usize) -> Vec<String> {
        let Some(props) = self.vm.heap.own_props(r) else { return Vec::new() };
        let mut found = Vec::new();
        for (key, desc) in props.into_iter().filter(|(_, desc)| desc.enumerable) {
            let (index, name) = match *key {
                PropKey::Str(name) => {
                    let name = self.string(name);
                    (array_index(&name), if is_identifier(&name) { name } else { quoted(&name) })
                }
                PropKey::Sym(id) => (None, format!("[{}]", self.symbol(id))),
            };
            found.push((index.unwrap_or(u32::MAX), name, desc.kind));
        }
        found.sort_by_key(|(index, ..)| *index);
        let count = found.len();
        let mut items = Vec::new();
        for (_, name, kind) in found.into_iter().take(room) {
            let text = match kind {
                PropKind::Data { value, .. } => self.value(value),
                PropKind::Accessor { get, set } => match (get, set) {
                    (Some(_), Some(_)) => "[Getter/Setter]".to_string(),
                    (None, Some(_)) => "[Setter]".to_string(),
                    _ => "[Getter]".to_string(),
                },
            };
            items.push(format!("{name}: {text}"));
        }
        push_rest(&mut items, count.saturating_sub(room));
        items
    }

    /// `items`, and then the properties
    fn with_props(&mut self, r: GcRef, prefix: &str, brackets: [&str; 2], mut items: Vec<String>) -> String {
        items.extend(self.props(r, MAX_ITEMS));
        group(prefix, brackets, &items)
    }

    /// `text`, and the properties if there are any
    fn named(&mut self, r: GcRef, text: String) -> String {
        let items = self.props(r, MAX_ITEMS);
        if items.is_empty() { text } else { group(&text, BRACES, &items) }
    }

    fn object(&mut self, r: GcRef) -> String {
        let vm = self.vm;
        let is_too_deep = self.path.len() > MAX_DEPTH;
        let name = self.class_name(r);
        let or = |fallback: &str| if name.is_empty() { fallback.to_string() } else { name.clone() };
        match vm.heap.get(r) {
            HeapObj::BigInt(n) => format!("{}n", n.to_decimal_string()),
            HeapObj::Fn(f) => {
                let own = self.string(f.name);
                let text = if vm.heap.class_ext(r).is_some() { format!("class {own}").trim_end().to_string() } else { format!("ƒ {own}()") };
                if is_too_deep { text } else { self.named(r, text) }
            }
            HeapObj::NativeFn(f) => {
                let own = self.string(f.name);
                let text = if vm.heap.class_ext(r).is_some() { format!("class {own}").trim_end().to_string() } else { format!("ƒ {own}()") };
                if is_too_deep { text } else { self.named(r, text) }
            }
            HeapObj::BoundFn(_) => "ƒ bound()".to_string(),
            HeapObj::PromiseResolver(_) | HeapObj::ProxyRevoker(_) | HeapObj::AutoAccessorFn(_) => "ƒ ()".to_string(),
            HeapObj::RegExp(re) => format!("/{}/{}", self.string(re.source), self.string(re.flags)),
            HeapObj::ArrayBuffer(buffer) => format!("{}({})", or("ArrayBuffer"), buffer.data.len()),
            HeapObj::Object(o) => self.plain_object(r, o, &name, is_too_deep),
            _ if is_too_deep => match vm.heap.get(r) {
                HeapObj::Array(a) => format!("{}({})", or("Array"), a.len()),
                HeapObj::Proxy(_) => "Proxy".to_string(),
                _ => format!("[{}]", or("Object")),
            },
            HeapObj::Proxy(proxy) => {
                let Some(handler) = proxy.handler else { return "Proxy { <revoked> }".to_string() };
                let target = self.value(JsValue::from_obj(proxy.target));
                let handler = self.value(JsValue::from_obj(handler));
                group("Proxy", BRACES, &[format!("[[Target]]: {target}"), format!("[[Handler]]: {handler}")])
            }
            HeapObj::Array(a) => {
                let items = self.elements(a);
                let prefix = if name == "Array" { String::new() } else { format!("{}({})", or("Array"), a.len()) };
                self.with_props(r, &prefix, BRACKETS, items)
            }
            HeapObj::TypedArray(t) => {
                let items = self.typed_elements(t);
                let len = t.effective_length(&vm.heap).unwrap_or(0);
                self.with_props(r, &format!("{}({len})", or("TypedArray")), BRACKETS, items)
            }
            HeapObj::Map(m) => {
                let mut items = Vec::new();
                for (key, value) in m.live().take(MAX_ITEMS) {
                    let key = self.value(key);
                    items.push(format!("{key} => {}", self.value(value)));
                }
                push_rest(&mut items, m.len().saturating_sub(MAX_ITEMS));
                self.with_props(r, &format!("{}({})", or("Map"), m.len()), BRACES, items)
            }
            HeapObj::Set(s) => {
                let mut items: Vec<String> = s.live().take(MAX_ITEMS).map(|value| self.value(value)).collect();
                push_rest(&mut items, s.len().saturating_sub(MAX_ITEMS));
                self.with_props(r, &format!("{}({})", or("Set"), s.len()), BRACES, items)
            }
            HeapObj::Promise(promise) => {
                let state = match promise.state {
                    PROMISE_PENDING => "<pending>".to_string(),
                    PROMISE_FULFILLED => self.value(promise.result),
                    _ => format!("<rejected> {}", self.value(promise.result)),
                };
                self.with_props(r, &or("Promise"), BRACES, vec![state])
            }
            HeapObj::WeakMap(w) => self.with_props(r, &or(if w.is_set { "WeakSet" } else { "WeakMap" }), BRACES, vec!["<items unknown>".to_string()]),
            _ => {
                let prefix = self.tagged(r, &name);
                self.with_props(r, &prefix, BRACES, Vec::new())
            }
        }
    }

    /// The class, and the `Symbol.toStringTag` if it says something else
    fn tagged(&self, r: GcRef, name: &str) -> String {
        match self.data_prop(r, PropKey::Sym(SYM_TO_STRING_TAG)).filter(|tag| !tag.is_empty() && tag != name) {
            Some(tag) => format!("{} [{tag}]", if name.is_empty() { "Object" } else { name }),
            None if name == "Object" => String::new(),
            None => name.to_string(),
        }
    }

    fn plain_object(&mut self, r: GcRef, o: &JsObject, name: &str, is_too_deep: bool) -> String {
        if let Some(exports) = &o.module_ns {
            let mut items = Vec::new();
            for &(export, env, target) in exports.iter().take(MAX_ITEMS) {
                let value = match self.vm.heap.get(env) {
                    HeapObj::Env(env) => env.resolve_index(target).map(|slot| env.get_slot(slot)),
                    _ => None,
                };
                items.push(format!("{}: {}", self.string(export), self.value(value.unwrap_or(JsValue::EMPTY))));
            }
            push_rest(&mut items, exports.len().saturating_sub(MAX_ITEMS));
            return group("Module", BRACES, &items);
        }
        if o.is_error {
            let text = self.error(r);
            return self.named(r, text);
        }
        match (o.cls, o.primitive) {
            (CLS_DATE, Some(time)) => {
                let text = date_to_iso(time.to_f64()).unwrap_or_else(|| "Invalid Date".to_string());
                return self.named(r, text);
            }
            (CLS_RECORD | CLS_WEAKREF, _) | (_, None) => {}
            (_, Some(value)) if value.is_str() || value.is_number() || value.is_bool() || value.is_sym() || value.is_bigint() => {
                let text = format!("[{}: {}]", if name.is_empty() { "Object" } else { name }, self.value(value));
                // The characters of a string are properties too
                return if value.is_str() { text } else { self.named(r, text) };
            }
            _ => {}
        }
        let prefix = if o.cls == CLS_ARGUMENTS { "Arguments".to_string() } else { self.tagged(r, name) };
        if is_too_deep {
            return if prefix.is_empty() { "{…}".to_string() } else { format!("[{prefix}]") };
        }
        self.with_props(r, &prefix, BRACES, Vec::new())
    }

    fn error(&self, r: GcRef) -> String {
        let vm = self.vm;
        let name = self.data_prop(r, PropKey::Str(vm.wk.name)).unwrap_or_else(|| "Error".to_string());
        let message = self.data_prop(r, PropKey::Str(vm.wk.message)).unwrap_or_default();
        let title = if message.is_empty() { name } else { format!("{name}: {message}") };
        let stack = vm.heap.own_props(r).into_iter().flatten().find_map(|(key, desc)| match (key, desc.kind) {
            (PropKey::Str(key), PropKind::Data { value, .. }) if self.string(*key) == "stack" => value.as_str(),
            _ => None,
        });
        let stack = stack.map(|text| self.string(text));
        match stack.filter(|stack| !stack.is_empty()) {
            Some(stack) if stack.starts_with(&title) => stack,
            Some(stack) => format!("{title}\n{stack}"),
            None => title,
        }
    }

    fn elements(&mut self, a: &JsArray) -> Vec<String> {
        let mut items = Vec::new();
        let mut next = 0;
        let empty = |count: usize| format!("<{count} empty>");
        for (index, value) in a.present() {
            if items.len() >= MAX_ITEMS {
                break;
            }
            if index > next {
                items.push(empty(index - next));
            }
            items.push(self.value(value));
            next = index + 1;
        }
        if items.len() >= MAX_ITEMS {
            push_rest(&mut items, a.len() - next);
        } else if a.len() > next {
            items.push(empty(a.len() - next));
        }
        items
    }

    fn typed_elements(&mut self, t: &JsTypedArray) -> Vec<String> {
        let heap = &self.vm.heap;
        let (Some(len), HeapObj::ArrayBuffer(buffer)) = (t.effective_length(heap), heap.get(t.buffer)) else { return Vec::new() };
        let bytes = buffer.data.iter().copied().skip(t.byte_offset).take(len.min(MAX_ITEMS) * t.kind.elem_size()).collect::<Vec<u8>>();
        let mut items: Vec<String> = bytes.chunks_exact(t.kind.elem_size()).map(|bytes| typed_element(bytes, t.kind)).collect();
        push_rest(&mut items, len.saturating_sub(MAX_ITEMS));
        items
    }
}
