//! What each heap object consists of, as a list of named fields: to find the way to an object, and to notice changes.
//!
//! Every struct is taken apart without `..`, so a new field does not compile until someone decides here what it means.

use super::*;

/// What leads from an object to one of its fields. Sorted by how likely it is to stay the same in other versions.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// Scripts can get there as well.
    Public,
    /// A variable of a function of the built-ins, for example
    Internal,
}

#[derive(Clone, Copy)]
pub enum Content {
    Value(JsValue),
    /// Numbers and flags, mixed into one
    Raw(u64),
}

/// The name of a field, unique among the fields of an object
#[derive(Clone, Copy)]
pub enum Step {
    Name(&'static str),
    /// One of a list, and what about it
    At(&'static str, usize, &'static str),
    /// A property, and what about it: nothing, or `get`, `set` or `flags`
    Prop(PropKey, &'static str),
    /// A variable
    Var(StrRef, &'static str),
    /// An entry of a weak table, by its key
    Entry(JsValue),
}

/// Between the name of a property and what the step is about
const ABOUT: char = '\u{1e}';

impl Step {
    pub fn text(self, strings: &StringPool, symbols: &SymbolTable) -> String {
        let with = |name: String, about: &str| if about.is_empty() { name } else { format!("{name}{ABOUT}{about}") };
        match self {
            Step::Name(name) => name.to_string(),
            Step::At(list, i, about) => with(format!("{list}{i}"), about),
            Step::Var(name, about) => with(format!("${}", strings.get(name).to_rust_string()), about),
            Step::Entry(key) => format!("entry of {:x}", key.0),
            Step::Prop(PropKey::Str(s), about) => with(format!(".{}", strings.get(s).to_rust_string()), about),
            Step::Prop(PropKey::Sym(id), about) => match symbols.description(id) {
                Some(s) if id <= LAST_WELL_KNOWN_SYMBOL => with(format!(".@{}", strings.get(s).to_rust_string()), about),
                _ => with(format!(".@#{id}"), about),
            },
        }
    }
}

/// Receives the fields of an object: whether scripts can get there, the name, and the content
pub trait Sink {
    fn add(&mut self, reach: Reach, step: Step, content: Content);
}

impl<F: FnMut(Reach, Step, Content)> Sink for F {
    fn add(&mut self, reach: Reach, step: Step, content: Content) {
        self(reach, step, content)
    }
}

pub fn mix(hash: u64, word: u64) -> u64 {
    let x = (hash ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^ x >> 29
}

struct Fields<'a, S: Sink> {
    sink: &'a mut S,
}

impl<S: Sink> Fields<'_, S> {
    fn add(&mut self, reach: Reach, step: Step, content: Content) {
        self.sink.add(reach, step, content);
    }

    fn at(&mut self, list: &'static str, i: usize, about: &'static str, v: JsValue) {
        self.add(Reach::Internal, Step::At(list, i, about), Content::Value(v));
    }

    fn val(&mut self, step: &'static str, v: JsValue) {
        self.add(Reach::Internal, Step::Name(step), Content::Value(v));
    }

    fn obj(&mut self, step: &'static str, r: GcRef) {
        self.val(step, JsValue::from_obj(r));
    }

    fn opt(&mut self, step: &'static str, r: Option<GcRef>) {
        self.val(step, or_undefined(r));
    }

    fn vals(&mut self, step: &'static str, list: &[JsValue]) {
        for (i, &v) in list.iter().enumerate() {
            self.at(step, i, "", v);
        }
    }

    fn raw(&mut self, step: &'static str, words: &[u64]) {
        self.add(Reach::Internal, Step::Name(step), Content::Raw(words.iter().fold(words.len() as u64, |h, &w| mix(h, w))));
    }

    fn proto(&mut self, proto: Option<GcRef>) {
        self.add(Reach::Public, Step::Name("^"), Content::Value(proto.map_or(JsValue::NULL, JsValue::from_obj)));
    }

    fn props(&mut self, props: &PropList) {
        for &(key, PropDesc { kind, enumerable, configurable }) in props.iter() {
            let writable = match kind {
                PropKind::Data { value, writable } => {
                    self.add(Reach::Public, Step::Prop(key, ""), Content::Value(value));
                    writable as u64
                }
                PropKind::Accessor { get, set } => {
                    for (name, f) in [("get", get), ("set", set)] {
                        if let Some(f) = f {
                            self.add(Reach::Public, Step::Prop(key, name), Content::Value(JsValue::from_obj(f)));
                        }
                    }
                    2
                }
            };
            self.add(Reach::Internal, Step::Prop(key, "flags"), Content::Raw(writable | (enumerable as u64) << 2 | (configurable as u64) << 3));
        }
    }

    fn opt_props(&mut self, props: &Option<Box<PropList>>) {
        if let Some(props) = props {
            self.props(props);
        }
    }

    fn table(&mut self, table: &IdTable, key: fn(u32) -> JsValue) {
        for &(id, value) in table.entries() {
            self.add(Reach::Internal, Step::Entry(key(id)), Content::Value(value));
        }
    }
}

fn or_undefined(r: Option<GcRef>) -> JsValue {
    r.map_or(JsValue::UNDEFINED, JsValue::from_obj)
}

impl Heap {
    /// Tell `sink` about all fields of an object. Entries of weak tables come in any order.
    pub fn each_field(&self, r: GcRef, sink: &mut impl Sink) {
        let mut f = Fields { sink };
        let HeapSlot { obj: Some(obj), marked: _, boot: _, htmldda, ext } = &self.slots[r.0 as usize] else { return };
        if *htmldda {
            f.raw("htmldda", &[1]);
        }
        if let Some(ext) = ext {
            let SlotExt { non_extensible, props, class } = &**ext;
            if *non_extensible {
                f.raw("non-extensible", &[1]);
            }
            f.props(props);
            if let Some(class) = class {
                let ClassExt { static_inits, instance_inits, is_derived, site } = class;
                if *is_derived {
                    f.raw("derived", &[1]);
                }
                if let Some((program, position)) = site {
                    f.raw("site", &[*program as u64, *position as u64]);
                }
                for (list, items) in [("static", static_inits), ("instance", instance_inits)] {
                    for (i, item) in items.iter().enumerate() {
                        match item {
                            ClassInitItem::Field { name, storage, initializer } => {
                                f.at(list, i, "name", *name);
                                f.at(list, i, "storage", or_undefined(*storage));
                                f.at(list, i, "value", JsValue::from_obj(*initializer));
                            }
                            ClassInitItem::PrivateBrandInstall { brand } => f.at(list, i, "brand", JsValue::from_obj(*brand)),
                            ClassInitItem::StaticBlock { block_fn } => f.at(list, i, "block", JsValue::from_obj(*block_fn)),
                        }
                    }
                }
            }
        }
        match obj {
            HeapObj::Env(env) => {
                let JsEnv { parent, with_obj, env_kind, indirect, len, inline_names, inline_slots, inline_flags, spill_names, spill_slots, spill_flags } = env;
                f.opt("parent", *parent);
                f.opt("with", *with_obj);
                f.raw("kind", &[*env_kind as u64]);
                for (i, &(name, target, target_name)) in indirect.iter().flat_map(|list| list.iter()).enumerate() {
                    f.at("binding", i, "name", JsValue::from_str(name));
                    f.at("binding", i, "", JsValue::from_obj(target));
                    f.at("binding", i, "target", JsValue::from_str(target_name));
                }
                let (names, slots, flags) = if spill_names.is_empty() {
                    (&inline_names[..*len], &inline_slots[..*len], &inline_flags[..*len])
                } else {
                    (&spill_names[..], &spill_slots[..], &spill_flags[..])
                };
                for i in 0..*len {
                    let step = |about| if names[i].0 == u32::MAX { Step::At("deleted", i, about) } else { Step::Var(names[i], about) };
                    f.add(Reach::Internal, step(""), Content::Value(slots[i]));
                    f.add(Reach::Internal, step("flags"), Content::Raw(flags[i] as u64));
                }
            }
            HeapObj::Object(o) => {
                let JsObject { proto, props, extensible, is_error, cls, primitive, mapped_args, module_ns } = o;
                f.proto(*proto);
                f.props(props);
                f.raw("object", &[*extensible as u64, *is_error as u64, *cls as u64]);
                if let Some(v) = primitive {
                    f.val("primitive", *v);
                }
                if let Some(mapped) = mapped_args {
                    f.obj("arguments", mapped.0);
                    f.raw("arguments slots", &mapped.1.iter().map(|m| m.1 as u64).collect::<Vec<_>>());
                }
                for (i, &(name, target, target_name)) in module_ns.iter().flat_map(|list| list.iter()).enumerate() {
                    f.at("export", i, "name", JsValue::from_str(name));
                    f.at("export", i, "", JsValue::from_obj(target));
                    f.at("export", i, "target", JsValue::from_str(target_name));
                }
            }
            HeapObj::Array(a) => {
                let JsArray { elements, sparse, proto, props, extensible } = a;
                f.proto(*proto);
                f.opt_props(props);
                f.raw("array", &[*extensible as u64, a.len() as u64, sparse.is_some() as u64]);
                for (i, &v) in elements.iter().enumerate() {
                    f.add(Reach::Public, Step::At(".", i as usize, ""), Content::Value(v));
                }
                if let Some(tail) = sparse {
                    let SparseTail { len: _, elements } = &**tail;
                    for (&i, &v) in elements {
                        f.add(Reach::Public, Step::At(".", i as usize, ""), Content::Value(v));
                    }
                }
            }
            HeapObj::Fn(func) => {
                let JsFn { prog_id, entry, body_offset, capture, fn_type, is_builtin, in_class_init, realm_id, name, length, proto, home_object, props } = func;
                f.proto(*proto);
                f.opt_props(props);
                f.obj("scope", *capture);
                f.opt("home", *home_object);
                f.val("name", JsValue::from_str(*name));
                f.raw("function", &[
                    *prog_id as u64, *entry as u64, *body_offset as u64, *fn_type as u64, *is_builtin as u64, *in_class_init as u64,
                    *realm_id as u64, *length as u64,
                ]);
            }
            HeapObj::NativeFn(func) => {
                let JsNativeFn { id, realm_id, name, length, proto, props, fallback, fb_mode } = func;
                f.proto(*proto);
                f.opt_props(props);
                f.opt("fallback", *fallback);
                f.val("name", JsValue::from_str(*name));
                // This one is set as long as some globals are not made yet, which the accessors of those show
                f.raw("native", &[*id as u64, *realm_id as u64, *length as u64, (*fb_mode & !FB_LAZY_GLOBALS) as u64]);
            }
            HeapObj::BoundFn(func) => {
                let JsBoundFn { target, bound_this, bound_args, proto, props } = func;
                f.proto(*proto);
                f.opt_props(props);
                f.obj("target", *target);
                f.val("this", *bound_this);
                f.vals("argument", bound_args);
            }
            HeapObj::BigInt(n) => f.raw("bigint", &std::iter::once(n.neg as u64).chain(n.limbs.iter().map(|&l| l as u64)).collect::<Vec<_>>()),
            HeapObj::RegExp(re) => {
                // Everything else follows from the pattern and the flags
                f.proto(re.proto);
                f.opt_props(&re.props);
                f.opt("home", re.legacy_home);
                f.val("source", JsValue::from_str(re.source));
                f.val("flags", JsValue::from_str(re.flags));
            }
            HeapObj::Map(m) => {
                let JsMap { entries, proto, props } = m;
                f.proto(*proto);
                f.opt_props(props);
                for (i, (key, value)) in entries.iter().enumerate() {
                    f.at("entry", i, "key", key);
                    f.at("entry", i, "", value);
                }
            }
            HeapObj::Set(s) => {
                let JsSet { entries, proto, props } = s;
                f.proto(*proto);
                f.opt_props(props);
                for (i, value) in entries.iter().enumerate() {
                    f.at("entry", i, "", value);
                }
            }
            HeapObj::WeakMap(w) => {
                let JsWeakMap { objects, symbols, is_set, proto, props } = w;
                f.proto(*proto);
                f.raw("set", &[*is_set as u64]);
                f.opt_props(props);
                f.table(objects, |id| JsValue::from_obj(GcRef(id)));
                f.table(symbols, JsValue::from_sym);
            }
            HeapObj::ArrayBuffer(b) => {
                let JsArrayBuffer { data, max_byte_length, shared, detached, immutable, proto } = b;
                f.proto(*proto);
                f.raw("buffer", &[max_byte_length.map_or(0, |n| n as u64 + 1), *shared as u64, *detached as u64, *immutable as u64]);
                f.raw("data", &data.iter().map(|&b| b as u64).collect::<Vec<_>>());
            }
            HeapObj::TypedArray(t) => {
                let JsTypedArray { buffer, kind, byte_offset, length, length_tracking, proto, props } = t;
                f.proto(*proto);
                f.opt_props(props);
                f.obj("buffer", *buffer);
                f.raw("view", &[*kind as u64, *byte_offset as u64, *length as u64, *length_tracking as u64]);
            }
            HeapObj::DataView(d) => {
                let JsDataView { buffer, byte_offset, byte_length, length_tracking, proto, props } = d;
                f.proto(*proto);
                f.opt_props(props);
                f.obj("buffer", *buffer);
                f.raw("view", &[*byte_offset as u64, *byte_length as u64, *length_tracking as u64]);
            }
            HeapObj::Promise(p) => {
                let JsPromise { state, result, reactions, proto, props, handled } = p;
                f.proto(*proto);
                f.opt_props(props);
                f.val("result", *result);
                f.raw("promise", &[*state as u64, *handled as u64, reactions.len() as u64]);
            }
            HeapObj::PromiseResolver(p) => {
                let JsPromiseResolver { promise, is_reject, partner, called, proto } = p;
                f.proto(*proto);
                f.obj("promise", *promise);
                f.opt("partner", *partner);
                f.raw("resolver", &[*is_reject as u64, *called as u64]);
            }
            HeapObj::Proxy(p) => {
                let JsProxy { target, handler, unchecked } = p;
                f.obj("target", *target);
                f.opt("handler", *handler);
                f.raw("proxy", &[*unchecked as u64]);
            }
            HeapObj::ProxyRevoker(p) => f.obj("proxy", *p),
            HeapObj::PrivateBrand(b) => {
                let JsPrivateBrand { entries, is_method_or_accessor, method, get, set } = b;
                f.table(entries, |id| JsValue::from_obj(GcRef(id)));
                f.raw("brand", &[*is_method_or_accessor as u64]);
                f.opt("method", *method);
                f.opt("getter", *get);
                f.opt("setter", *set);
            }
            HeapObj::AutoAccessorFn(a) => {
                let JsAutoAccessorFn { storage, is_setter, proto } = a;
                f.proto(*proto);
                f.obj("storage", *storage);
                f.raw("accessor", &[*is_setter as u64]);
            }
            HeapObj::SuperRef(s) => {
                let JsSuperRef { receiver, proto } = s;
                f.proto(*proto);
                f.val("receiver", *receiver);
            }
            HeapObj::DecoratorList(list) => {
                for (i, &(receiver, func)) in list.iter().enumerate() {
                    f.at("receiver", i, "", receiver);
                    f.at("decorator", i, "", JsValue::from_obj(func));
                }
            }
            HeapObj::Registry(registry) => {
                f.val("callback", registry.callback);
                f.vals("held", &registry.held().collect::<Vec<_>>());
            }
            // The prototype only looks at built-ins, and none of them is one of these.
            HeapObj::Iterator(_) => f.raw("unknown", &[1]),
            HeapObj::Generator(_) => f.raw("unknown", &[2]),
            HeapObj::Native(_) => f.raw("unknown", &[3]),
        }
    }

    /// Whether the object exists since the start: see `portable.rs`. Its slot is not reused as long as this is set.
    pub fn is_boot(&self, r: GcRef) -> bool {
        self.slots[r.0 as usize].boot
    }

    pub fn mark_boot(&mut self, r: GcRef) {
        self.slots[r.0 as usize].boot = true;
    }
}
