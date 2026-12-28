//! The objects that every realm has

use super::*;

#[derive(Copy, Clone, Debug)]
pub struct WellKnownStrings {
    pub empty: StrRef,
    pub length: StrRef,
    pub prototype: StrRef,
    pub constructor: StrRef,
    pub name: StrRef,
    pub message: StrRef,
    pub to_string: StrRef,
    pub value_of: StrRef,
    pub value: StrRef,
    pub done: StrRef,
    pub next: StrRef,
    pub has: StrRef,
    pub keys: StrRef,
    pub size: StrRef,
    pub byte_length: StrRef,
    pub byte_offset: StrRef,
    pub buffer: StrRef,
    pub arguments: StrRef,
    pub special_this: StrRef,
    pub special_new_target: StrRef,
    pub special_super: StrRef,
    pub special_super_home: StrRef,
    /// The derived class whose constructor runs, also for arrow functions and `eval` in it
    pub special_derived_ctor: StrRef,
    pub typeof_undefined: StrRef,
    pub typeof_object: StrRef,
    pub typeof_boolean: StrRef,
    pub typeof_number: StrRef,
    pub typeof_string: StrRef,
    pub typeof_symbol: StrRef,
    pub typeof_bigint: StrRef,
    pub typeof_function: StrRef,
    pub str_true: StrRef,
    pub str_false: StrRef,
    pub str_null: StrRef,
    pub str_undefined: StrRef,
    pub str_nan: StrRef,
    pub str_infinity: StrRef,
    pub str_neg_infinity: StrRef,
    pub str_object_object: StrRef,
    pub str_comma: StrRef,
    pub special_in_class_init: StrRef,
    pub set: StrRef,
    pub add: StrRef,
    pub callee: StrRef,
    pub return_: StrRef,
    pub synthetic_scope: StrRef,
    pub regexp_flags: [StrRef; 8],
    pub regexp_exec: StrRef,
    pub regexp_flags_key: StrRef,
}

impl WellKnownStrings {
    pub fn new(strings: &mut StringPool) -> Self {
        Self {
            empty: strings.intern_str(""),
            return_: strings.intern_str("return"),
            length: strings.intern_str("length"),
            prototype: strings.intern_str("prototype"),
            constructor: strings.intern_str("constructor"),
            name: strings.intern_str("name"),
            message: strings.intern_str("message"),
            to_string: strings.intern_str("toString"),
            value_of: strings.intern_str("valueOf"),
            value: strings.intern_str("value"),
            done: strings.intern_str("done"),
            next: strings.intern_str("next"),
            has: strings.intern_str("has"),
            keys: strings.intern_str("keys"),
            size: strings.intern_str("size"),
            byte_length: strings.intern_str("byteLength"),
            byte_offset: strings.intern_str("byteOffset"),
            buffer: strings.intern_str("buffer"),
            arguments: strings.intern_str("arguments"),
            special_this: strings.intern_str("[this]"),
            special_new_target: strings.intern_str("[newTarget]"),
            special_super: strings.intern_str("[super]"),
            special_super_home: strings.intern_str("[superHome]"),
            special_derived_ctor: strings.intern_str("[derivedConstructor]"),
            typeof_undefined: strings.intern_str("undefined"),
            typeof_object: strings.intern_str("object"),
            typeof_boolean: strings.intern_str("boolean"),
            typeof_number: strings.intern_str("number"),
            typeof_string: strings.intern_str("string"),
            typeof_symbol: strings.intern_str("symbol"),
            typeof_bigint: strings.intern_str("bigint"),
            typeof_function: strings.intern_str("function"),
            str_true: strings.intern_str("true"),
            str_false: strings.intern_str("false"),
            str_null: strings.intern_str("null"),
            str_undefined: strings.intern_str("undefined"),
            str_nan: strings.intern_str("NaN"),
            str_infinity: strings.intern_str("Infinity"),
            str_neg_infinity: strings.intern_str("-Infinity"),
            str_object_object: strings.intern_str("[object Object]"),
            str_comma: strings.intern_str(","),
            special_in_class_init: strings.intern_str("[inClassInit]"),
            set: strings.intern_str("set"),
            add: strings.intern_str("add"),
            callee: strings.intern_str("callee"),
            synthetic_scope: strings.intern_str("[syntheticScope]"),
            regexp_exec: strings.intern_str("exec"),
            regexp_flags_key: strings.intern_str("flags"),
            regexp_flags: ["hasIndices", "global", "ignoreCase", "multiline", "dotAll", "unicode", "unicodeSets", "sticky"]
                .map(|s| strings.intern_str(s)),
        }
    }
}

#[derive(Copy, Clone, Debug)]
pub struct Realm {
    /// The `__vm__` object of its built-ins
    pub internals: GcRef,
    pub global_obj: GcRef,
    pub root_env: GcRef,
    pub object_proto: GcRef,
    pub function_proto: GcRef,
    pub array_proto: GcRef,
    pub string_proto: GcRef,
    pub number_proto: GcRef,
    pub boolean_proto: GcRef,
    pub symbol_proto: GcRef,
    pub bigint_proto: GcRef,
    pub error_proto: GcRef,
    pub type_error_proto: GcRef,
    pub reference_error_proto: GcRef,
    pub range_error_proto: GcRef,
    pub syntax_error_proto: GcRef,
    pub eval_error_proto: GcRef,
    pub uri_error_proto: GcRef,
    pub aggregate_error_proto: GcRef,
    pub suppressed_error_proto: GcRef,
    pub map_proto: GcRef,
    pub set_proto: GcRef,
    pub weakmap_proto: GcRef,
    pub weakset_proto: GcRef,
    pub array_buffer_proto: GcRef,
    pub sab_proto: GcRef,
    pub typed_array_proto: GcRef,
    pub typed_array_protos: [GcRef; 12],
    pub data_view_proto: GcRef,
    pub weakref_proto: GcRef,
    pub iterator_proto: GcRef,
    pub array_iterator_proto: GcRef,
    pub map_iterator_proto: GcRef,
    pub set_iterator_proto: GcRef,
    pub string_iterator_proto: GcRef,
    pub fin_reg_proto: GcRef,
    pub disp_stack_proto: GcRef,
    pub async_disp_stack_proto: GcRef,
    pub async_iterator_proto: GcRef,
    pub generator_proto: GcRef,
    pub async_generator_proto: GcRef,
    pub generator_function_proto: GcRef,
    pub async_function_proto: GcRef,
    pub async_generator_function_proto: GcRef,
    pub regexp_proto: GcRef,
    pub promise_proto: GcRef,
    pub promise_ctor: GcRef,
    pub date_proto: GcRef,
    pub throw_type_error: GcRef,
    /// The first `Array.prototype.values`
    pub array_values: GcRef,
}

impl Realm {
    pub fn push_roots(&self, out: &mut Vec<GcRef>) {
        out.extend_from_slice(&[
            self.internals,
            self.global_obj,
            self.object_proto,
            self.function_proto,
            self.array_proto,
            self.string_proto,
            self.number_proto,
            self.boolean_proto,
            self.symbol_proto,
            self.bigint_proto,
            self.error_proto,
            self.type_error_proto,
            self.reference_error_proto,
            self.range_error_proto,
            self.syntax_error_proto,
            self.eval_error_proto,
            self.uri_error_proto,
            self.aggregate_error_proto,
            self.suppressed_error_proto,
            self.map_proto,
            self.set_proto,
            self.weakmap_proto,
            self.weakset_proto,
            self.array_buffer_proto,
            self.sab_proto,
            self.typed_array_proto,
            self.data_view_proto,
            self.weakref_proto,
            self.iterator_proto,
            self.array_iterator_proto,
            self.map_iterator_proto,
            self.set_iterator_proto,
            self.string_iterator_proto,
            self.fin_reg_proto,
            self.disp_stack_proto,
            self.async_disp_stack_proto,
            self.async_iterator_proto,
            self.generator_proto,
            self.async_generator_proto,
            self.generator_function_proto,
            self.async_function_proto,
            self.async_generator_function_proto,
            self.regexp_proto,
            self.promise_proto,
            self.promise_ctor,
            self.date_proto,
            self.throw_type_error,
            self.array_values,
        ]);
        out.extend_from_slice(&self.typed_array_protos);
    }

    #[inline]
    pub fn typed_array_proto_for(&self, kind: TypedArrayKind) -> GcRef {
        self.typed_array_protos[kind as usize]
    }
}

pub fn is_native_constructor(id: u16) -> bool {
    matches!(
        id,
        B_OBJECT_CTOR
            | B_SYMBOL_CTOR
            | B_BIGINT_CTOR
            | B_FUNCTION_CTOR
            | B_GENERATOR_FUNCTION_CTOR
            | B_ASYNC_FUNCTION_CTOR
            | B_ASYNC_GENERATOR_FUNCTION_CTOR
            | B_ARRAY_CTOR
            | B_STRING_CTOR
            | B_NUMBER_CTOR
            | B_BOOLEAN_CTOR
            | B_DATE_CTOR
            | B_REGEXP_CTOR
            | B_ERROR_CTOR
            | B_TYPE_ERROR_CTOR
            | B_REF_ERROR_CTOR
            | B_RANGE_ERROR_CTOR
            | B_SYNTAX_ERROR_CTOR
            | B_EVAL_ERROR_CTOR
            | B_URI_ERROR_CTOR
            | B_AGGREGATE_ERROR_CTOR
            | B_SUPPRESSED_ERROR_CTOR
            | B_MAP_CTOR
            | B_SET_CTOR
            | B_WEAKMAP_CTOR
            | B_WEAKSET_CTOR
            | B_WEAKREF_CTOR
            | B_ARRAY_BUFFER_CTOR
            | B_SAB_CTOR
            | B_DV_CTOR
            | B_ITERATOR_CTOR
            | B_DISP_STACK_CTOR
            | B_FIN_REG_CTOR
            | B_TYPED_ARRAY_BASE_CTOR
            | B_INT8_ARRAY_CTOR
            | B_UINT8_ARRAY_CTOR
            | B_UINT8_CLAMPED_ARRAY_CTOR
            | B_INT16_ARRAY_CTOR
            | B_UINT16_ARRAY_CTOR
            | B_INT32_ARRAY_CTOR
            | B_UINT32_ARRAY_CTOR
            | B_FLOAT32_ARRAY_CTOR
            | B_FLOAT64_ARRAY_CTOR
            | B_BIGINT64_ARRAY_CTOR
            | B_BIGUINT64_ARRAY_CTOR
            | B_FLOAT16_ARRAY_CTOR
            | B_PROMISE_CTOR
            | B_PROXY_CTOR
            | B_DEFAULT_CLASS_CTOR
    )
}

pub(crate) fn make_native_fn(
    heap: &mut Heap,
    strings: &mut StringPool,
    function_proto: GcRef,
    id: u16,
    name: &str,
    length: u32,
) -> GcRef {
    let n = strings.intern_str(name);
    let k_len = strings.intern_str("length");
    let k_name = strings.intern_str("name");
    let props = [
        (PropKey::Str(k_len), PropDesc::readonly(JsValue::from_i32(length as i32), false, true)),
        (PropKey::Str(k_name), PropDesc::readonly(JsValue::from_str(n), false, true)),
    ];
    heap.alloc(HeapObj::NativeFn(JsNativeFn {
        id,
        realm_id: 0,
        name: n,
        length,
        proto: Some(function_proto),
        props: Some(Box::new(PropList::from_iter(props))),
        fallback: None,
        fb_mode: 0,
    }))
}

pub(super) fn def_method(
    heap: &mut Heap,
    strings: &mut StringPool,
    function_proto: GcRef,
    target: GcRef,
    name: &str,
    id: u16,
    length: u32,
) {
    let f = make_native_fn(heap, strings, function_proto, id, name, length);
    let k = strings.intern_str(name);
    heap.define_own_str_prop(target, k, PropDesc::method(JsValue::from_obj(f), false));
}

pub(super) fn def_getter(
    heap: &mut Heap,
    strings: &mut StringPool,
    function_proto: GcRef,
    target: GcRef,
    name: &str,
    id: u16,
) {
    let gname = format!("get {name}");
    let f = make_native_fn(heap, strings, function_proto, id, &gname, 0);
    let k = strings.intern_str(name);
    heap.define_own_str_prop(
        target,
        k,
        PropDesc { kind: PropKind::Accessor { get: Some(f), set: None }, enumerable: false, configurable: true },
    );
}

pub(super) fn wire_ctor(
    heap: &mut Heap,
    wk: &WellKnownStrings,
    ctor: GcRef,
    proto: GcRef,
) {
    heap.define_own_str_prop(ctor, wk.prototype, PropDesc::readonly(JsValue::from_obj(proto), false, false));
    heap.define_own_str_prop(proto, wk.constructor, PropDesc::method(JsValue::from_obj(ctor), false));
}

pub fn init_realm(
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    root_env: GcRef,
) -> Realm {
    let mut object_proto = JsObject::new(None);
    object_proto.cls = crate::heap::CLS_OBJECT_PROTO;
    let object_proto = heap.alloc(HeapObj::Object(object_proto));
    let function_proto = make_native_fn(heap, strings, object_proto, B_FUNCTION_PROTO, "", 0);
    let array_proto = heap.alloc(HeapObj::Array(JsArray::from_vec(Vec::new(), Some(object_proto))));
    heap.define_own_str_prop(
        array_proto,
        wk.length,
        PropDesc {
            kind: PropKind::Data { value: JsValue::from_i32(0), writable: true },
            enumerable: false,
            configurable: false,
        },
    );
    let string_proto = heap.alloc(HeapObj::Object(JsObject::new_boxed(Some(object_proto), JsValue::from_str(wk.empty))));
    heap.define_own_str_prop(
        string_proto,
        wk.length,
        PropDesc::readonly(JsValue::from_i32(0), false, false),
    );
    let number_proto = heap.alloc(HeapObj::Object(JsObject::new_boxed(Some(object_proto), JsValue::ZERO)));
    let boolean_proto = heap.alloc(HeapObj::Object(JsObject::new_boxed(Some(object_proto), JsValue::FALSE)));
    let symbol_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let bigint_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let error_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let type_error_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(error_proto))));
    let reference_error_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(error_proto))));
    let range_error_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(error_proto))));
    let syntax_error_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(error_proto))));
    let eval_error_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(error_proto))));
    let uri_error_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(error_proto))));
    let aggregate_error_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(error_proto))));
    let suppressed_error_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(error_proto))));
    let map_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let set_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let weakmap_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let array_buffer_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let typed_array_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let data_view_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let iterator_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let array_iterator_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(iterator_proto))));
    let async_iterator_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let generator_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(iterator_proto))));
    let async_generator_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(async_iterator_proto))));
    let generator_function_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(function_proto))));
    let async_function_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(function_proto))));
    let async_generator_function_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(function_proto))));
    let regexp_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let promise_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let global_obj = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));

    // Promise & Promise.prototype
    let promise_ctor = make_native_fn(heap, strings, function_proto, B_PROMISE_CTOR, "Promise", 1);
    wire_ctor(heap, wk, promise_ctor, promise_proto);
    def_method(heap, strings, function_proto, promise_proto, "then", B_PROMISE_THEN, 2);

    let s_promise_tag = strings.intern_str("Promise");
    heap.define_own_prop(promise_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_promise_tag), false, true));

    // RegExp & RegExp.prototype
    let regexp_ctor = make_native_fn(heap, strings, function_proto, B_REGEXP_CTOR, "RegExp", 2);
    wire_ctor(heap, wk, regexp_ctor, regexp_proto);
    def_getter(heap, strings, function_proto, regexp_proto, "source", B_RE_SOURCE_GET);
    def_getter(heap, strings, function_proto, regexp_proto, "flags", B_RE_FLAGS_GET);
    def_getter(heap, strings, function_proto, regexp_proto, "hasIndices", B_RE_HAS_INDICES_GET);
    def_getter(heap, strings, function_proto, regexp_proto, "global", B_RE_GLOBAL_GET);
    def_getter(heap, strings, function_proto, regexp_proto, "ignoreCase", B_RE_ICASE_GET);
    def_getter(heap, strings, function_proto, regexp_proto, "multiline", B_RE_MULTILINE_GET);
    def_getter(heap, strings, function_proto, regexp_proto, "dotAll", B_RE_DOTALL_GET);
    def_getter(heap, strings, function_proto, regexp_proto, "unicode", B_RE_UNICODE_GET);
    def_getter(heap, strings, function_proto, regexp_proto, "unicodeSets", B_RE_UNICODE_SETS_GET);
    def_getter(heap, strings, function_proto, regexp_proto, "sticky", B_RE_STICKY_GET);

    // Proxy
    let proxy_ctor = make_native_fn(heap, strings, function_proto, B_PROXY_CTOR, "Proxy", 2);
    def_method(heap, strings, function_proto, proxy_ctor, "revocable", B_PROXY_REVOCABLE, 2);

    // Reflect (all 13 ES262 methods)
    let reflect_obj = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let s_reflect_tag = strings.intern_str("Reflect");
    heap.define_own_prop(reflect_obj, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_reflect_tag), false, true));
    def_method(heap, strings, function_proto, reflect_obj, "get", B_REFLECT_GET, 2);
    def_method(heap, strings, function_proto, reflect_obj, "set", B_REFLECT_SET, 3);
    def_method(heap, strings, function_proto, reflect_obj, "apply", B_REFLECT_APPLY, 3);
    def_method(heap, strings, function_proto, reflect_obj, "construct", B_REFLECT_CONSTRUCT, 2);
    def_method(heap, strings, function_proto, reflect_obj, "has", B_REFLECT_HAS, 2);
    def_method(heap, strings, function_proto, reflect_obj, "deleteProperty", B_REFLECT_DELETE, 2);
    def_method(heap, strings, function_proto, reflect_obj, "ownKeys", B_REFLECT_OWN_KEYS, 1);
    def_method(heap, strings, function_proto, reflect_obj, "getPrototypeOf", B_REFLECT_GET_PROTO, 1);
    def_method(heap, strings, function_proto, reflect_obj, "setPrototypeOf", B_REFLECT_SET_PROTO, 2);
    def_method(heap, strings, function_proto, reflect_obj, "isExtensible", B_OBJECT_IS_EXTENSIBLE, 1);
    def_method(heap, strings, function_proto, reflect_obj, "preventExtensions", B_REFLECT_PREVENT_EXT, 1);
    def_method(heap, strings, function_proto, reflect_obj, "defineProperty", B_REFLECT_DEFINE_PROP, 3);
    def_method(heap, strings, function_proto, reflect_obj, "getOwnPropertyDescriptor", B_OBJECT_GET_OWN_PROP_DESC, 2);

    // Iterator, Iterator.prototype & Generator.prototype
    let iterator_ctor = make_native_fn(heap, strings, function_proto, B_ITERATOR_CTOR, "Iterator", 0);
    wire_ctor(heap, wk, iterator_ctor, iterator_proto);
    def_method(heap, strings, function_proto, iterator_ctor, "from", B_ITERATOR_FROM, 1);
    def_method(heap, strings, function_proto, iterator_proto, "toArray", B_ITERATOR_TO_ARRAY, 0);
    let iter_self_fn = make_native_fn(heap, strings, function_proto, B_ITER_SELF, "[Symbol.iterator]", 0);
    heap.define_own_prop(iterator_proto, PropKey::Sym(SYM_ITERATOR), PropDesc::method(JsValue::from_obj(iter_self_fn), false));
    def_method(heap, strings, function_proto, array_iterator_proto, "next", B_ITER_NEXT, 0);
    let arr_iter_tag = strings.intern_str("Array Iterator");
    heap.define_own_prop(array_iterator_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(arr_iter_tag), false, true));
    def_method(heap, strings, function_proto, iterator_proto, "next", B_ITER_NEXT, 0);
    let [map_iterator_proto, set_iterator_proto, string_iterator_proto] = [
        ("Map Iterator", B_MAP_ITER_NEXT),
        ("Set Iterator", B_SET_ITER_NEXT),
        ("String Iterator", B_STRING_ITER_NEXT),
    ]
    .map(|(tag, next_id)| {
        let p = heap.alloc(HeapObj::Object(JsObject::new(Some(iterator_proto))));
        def_method(heap, strings, function_proto, p, "next", next_id, 0);
        let ts = strings.intern_str(tag);
        heap.define_own_prop(p, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(ts), false, true));
        p
    });
    def_method(heap, strings, function_proto, generator_proto, "next", B_GEN_NEXT, 1);
    def_method(heap, strings, function_proto, generator_proto, "return", B_GEN_RETURN, 1);
    def_method(heap, strings, function_proto, generator_proto, "throw", B_GEN_THROW, 1);

    // Error prototype names
    for (p, n) in [
        (error_proto, "Error"),
        (type_error_proto, "TypeError"),
        (reference_error_proto, "ReferenceError"),
        (range_error_proto, "RangeError"),
        (syntax_error_proto, "SyntaxError"),
        (eval_error_proto, "EvalError"),
        (uri_error_proto, "URIError"),
        (aggregate_error_proto, "AggregateError"),
        (suppressed_error_proto, "SuppressedError"),
    ] {
        let ns = strings.intern_str(n);
        heap.define_own_str_prop(p, wk.name, PropDesc::method(JsValue::from_str(ns), false));
        heap.define_own_str_prop(p, wk.message, PropDesc::method(JsValue::from_str(wk.empty), false));
    }
    def_method(heap, strings, function_proto, error_proto, "toString", B_ERROR_PROTO_TO_STRING, 0);

    // Object.prototype & Object
    def_method(heap, strings, function_proto, object_proto, "hasOwnProperty", B_OBJECT_PROTO_HAS_OWN, 1);
    def_method(heap, strings, function_proto, object_proto, "toString", B_OBJECT_PROTO_TO_STRING, 0);
    def_method(heap, strings, function_proto, object_proto, "toLocaleString", B_OBJECT_PROTO_TO_STRING, 0);
    def_method(heap, strings, function_proto, object_proto, "valueOf", B_OBJECT_PROTO_VALUE_OF, 0);
    def_method(heap, strings, function_proto, object_proto, "isPrototypeOf", B_OBJECT_PROTO_IS_PROTO_OF, 1);
    def_method(heap, strings, function_proto, object_proto, "propertyIsEnumerable", B_OBJECT_PROTO_PROP_IS_ENUM, 1);

    let object_ctor = make_native_fn(heap, strings, function_proto, B_OBJECT_CTOR, "Object", 1);
    wire_ctor(heap, wk, object_ctor, object_proto);
    def_method(heap, strings, function_proto, object_ctor, "keys", B_OBJECT_KEYS, 1);
    def_method(heap, strings, function_proto, object_ctor, "values", B_OBJECT_VALUES, 1);
    def_method(heap, strings, function_proto, object_ctor, "entries", B_OBJECT_ENTRIES, 1);
    def_method(heap, strings, function_proto, object_ctor, "assign", B_OBJECT_ASSIGN, 2);
    def_method(heap, strings, function_proto, object_ctor, "create", B_OBJECT_CREATE, 2);
    def_method(heap, strings, function_proto, object_ctor, "getPrototypeOf", B_OBJECT_GET_PROTO, 1);
    def_method(heap, strings, function_proto, object_ctor, "setPrototypeOf", B_OBJECT_SET_PROTO, 2);
    def_method(heap, strings, function_proto, object_ctor, "hasOwn", B_OBJECT_HAS_OWN, 2);
    def_method(heap, strings, function_proto, object_ctor, "is", B_OBJECT_IS, 2);
    def_method(heap, strings, function_proto, object_ctor, "freeze", B_OBJECT_FREEZE, 1);
    def_method(heap, strings, function_proto, object_ctor, "seal", B_OBJECT_SEAL, 1);
    def_method(heap, strings, function_proto, object_ctor, "isSealed", B_OBJECT_IS_SEALED, 1);
    def_method(heap, strings, function_proto, object_ctor, "defineProperty", B_OBJECT_DEFINE_PROP, 3);
    def_method(heap, strings, function_proto, object_ctor, "defineProperties", B_OBJECT_DEFINE_PROPS, 2);
    def_method(heap, strings, function_proto, object_ctor, "getOwnPropertyDescriptor", B_OBJECT_GET_OWN_PROP_DESC, 2);
    def_method(heap, strings, function_proto, object_ctor, "getOwnPropertyDescriptors", B_OBJECT_GET_OWN_PROP_DESCS, 1);
    def_method(heap, strings, function_proto, object_ctor, "getOwnPropertyNames", B_OBJECT_GET_OWN_PROP_NAMES, 1);
    def_method(heap, strings, function_proto, object_ctor, "getOwnPropertySymbols", B_OBJECT_GET_OWN_PROP_SYMS, 1);
    def_method(heap, strings, function_proto, object_ctor, "preventExtensions", B_OBJECT_PREVENT_EXT, 1);
    def_method(heap, strings, function_proto, object_ctor, "isExtensible", B_OBJECT_IS_EXTENSIBLE, 1);
    def_method(heap, strings, function_proto, object_ctor, "isFrozen", B_OBJECT_IS_FROZEN, 1);
    def_method(heap, strings, function_proto, object_ctor, "fromEntries", B_OBJECT_FROM_ENTRIES, 1);

    // Function & Function.prototype
    let function_ctor = make_native_fn(heap, strings, function_proto, B_FUNCTION_CTOR, "Function", 1);
    wire_ctor(heap, wk, function_ctor, function_proto);
    def_method(heap, strings, function_proto, function_proto, "call", B_FN_CALL, 1);
    def_method(heap, strings, function_proto, function_proto, "apply", B_FN_APPLY, 2);
    def_method(heap, strings, function_proto, function_proto, "bind", B_FN_BIND, 1);
    def_method(heap, strings, function_proto, function_proto, "toString", B_FN_PROTO_TO_STRING, 0);
    // Function.prototype[Symbol.hasInstance] is defined non-writable/non-configurable in stdlib/object.js

    // %GeneratorFunction%, %AsyncFunction%, %AsyncGeneratorFunction% & prototypes
    let gen_fn_ctor = make_native_fn(heap, strings, function_ctor, B_GENERATOR_FUNCTION_CTOR, "GeneratorFunction", 1);
    heap.define_own_str_prop(gen_fn_ctor, wk.prototype, PropDesc::readonly(JsValue::from_obj(generator_function_proto), false, false));
    heap.define_own_str_prop(generator_function_proto, wk.constructor, PropDesc::readonly(JsValue::from_obj(gen_fn_ctor), false, true));
    heap.define_own_str_prop(generator_function_proto, wk.prototype, PropDesc::readonly(JsValue::from_obj(generator_proto), false, true));
    let s_gen_fn = strings.intern_str("GeneratorFunction");
    heap.define_own_prop(generator_function_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_gen_fn), false, true));
    heap.define_own_str_prop(generator_proto, wk.constructor, PropDesc::readonly(JsValue::from_obj(generator_function_proto), false, true));
    let s_gen = strings.intern_str("Generator");
    heap.define_own_prop(generator_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_gen), false, true));

    let async_fn_ctor = make_native_fn(heap, strings, function_ctor, B_ASYNC_FUNCTION_CTOR, "AsyncFunction", 1);
    heap.define_own_str_prop(async_fn_ctor, wk.prototype, PropDesc::readonly(JsValue::from_obj(async_function_proto), false, false));
    heap.define_own_str_prop(async_function_proto, wk.constructor, PropDesc::readonly(JsValue::from_obj(async_fn_ctor), false, true));
    let s_async_fn = strings.intern_str("AsyncFunction");
    heap.define_own_prop(async_function_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_async_fn), false, true));

    let async_gen_fn_ctor = make_native_fn(heap, strings, function_ctor, B_ASYNC_GENERATOR_FUNCTION_CTOR, "AsyncGeneratorFunction", 1);
    heap.define_own_str_prop(async_gen_fn_ctor, wk.prototype, PropDesc::readonly(JsValue::from_obj(async_generator_function_proto), false, false));
    heap.define_own_str_prop(async_generator_function_proto, wk.constructor, PropDesc::readonly(JsValue::from_obj(async_gen_fn_ctor), false, true));
    heap.define_own_str_prop(async_generator_function_proto, wk.prototype, PropDesc::readonly(JsValue::from_obj(async_generator_proto), false, true));
    let s_async_gen_fn = strings.intern_str("AsyncGeneratorFunction");
    heap.define_own_prop(async_generator_function_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_async_gen_fn), false, true));
    heap.define_own_str_prop(async_generator_proto, wk.constructor, PropDesc::readonly(JsValue::from_obj(async_generator_function_proto), false, true));
    let s_async_gen = strings.intern_str("AsyncGenerator");
    heap.define_own_prop(async_generator_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_async_gen), false, true));
    def_method(heap, strings, function_proto, async_generator_proto, "next", B_ASYNC_GEN_NEXT, 1);
    def_method(heap, strings, function_proto, async_generator_proto, "return", B_ASYNC_GEN_RETURN, 1);
    def_method(heap, strings, function_proto, async_generator_proto, "throw", B_ASYNC_GEN_THROW, 1);
    let async_iter_self = make_native_fn(heap, strings, function_proto, B_ITER_SELF, "[Symbol.asyncIterator]", 0);
    heap.define_own_prop(async_iterator_proto, PropKey::Sym(SYM_ASYNC_ITERATOR), PropDesc::method(JsValue::from_obj(async_iter_self), false));

    // Symbol & well-known symbols
    let symbol_ctor = make_native_fn(heap, strings, function_proto, B_SYMBOL_CTOR, "Symbol", 0);
    wire_ctor(heap, wk, symbol_ctor, symbol_proto);
    def_method(heap, strings, function_proto, symbol_ctor, "for", B_SYMBOL_FOR, 1);
    def_method(heap, strings, function_proto, symbol_ctor, "keyFor", B_SYMBOL_KEY_FOR, 1);
    def_method(heap, strings, function_proto, symbol_proto, "toString", B_SYMBOL_TO_STRING, 0);
    def_method(heap, strings, function_proto, symbol_proto, "valueOf", B_SYMBOL_VALUE_OF, 0);
    let sym_to_prim = make_native_fn(heap, strings, function_proto, B_SYMBOL_VALUE_OF, "[Symbol.toPrimitive]", 1);
    heap.define_own_prop(symbol_proto, PropKey::Sym(SYM_TO_PRIMITIVE), PropDesc::readonly(JsValue::from_obj(sym_to_prim), false, true));
    let s_sym_tag = strings.intern_str("Symbol");
    heap.define_own_prop(symbol_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_sym_tag), false, true));
    let sym_desc_get = make_native_fn(heap, strings, function_proto, B_SYMBOL_DESC_GET, "get description", 0);
    let k_desc = strings.intern_str("description");
    heap.define_own_str_prop(symbol_proto, k_desc, PropDesc {
        kind: PropKind::Accessor { get: Some(sym_desc_get), set: None },
        enumerable: false,
        configurable: true,
    });
    for (name, id) in [
        ("iterator", SYM_ITERATOR),
        ("toPrimitive", SYM_TO_PRIMITIVE),
        ("toStringTag", SYM_TO_STRING_TAG),
        ("hasInstance", SYM_HAS_INSTANCE),
        ("unscopables", SYM_UNSCOPABLES),
        ("asyncIterator", SYM_ASYNC_ITERATOR),
        ("species", SYM_SPECIES),
        ("isConcatSpreadable", SYM_IS_CONCAT_SPREADABLE),
        ("match", SYM_MATCH),
        ("replace", SYM_REPLACE),
        ("search", SYM_SEARCH),
        ("split", SYM_SPLIT),
        ("dispose", SYM_DISPOSE),
        ("asyncDispose", SYM_ASYNC_DISPOSE),
        ("metadata", SYM_METADATA),
        ("matchAll", SYM_MATCH_ALL),
    ] {
        let ks = strings.intern_str(name);
        heap.define_own_str_prop(symbol_ctor, ks, PropDesc::readonly(JsValue::from_sym(id), false, false));
    }

    // BigInt
    let bigint_ctor = make_native_fn(heap, strings, function_proto, B_BIGINT_CTOR, "BigInt", 1);
    wire_ctor(heap, wk, bigint_ctor, bigint_proto);
    let s_bigint_tag = strings.intern_str("BigInt");
    heap.define_own_prop(bigint_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_bigint_tag), false, true));
    def_method(heap, strings, function_proto, bigint_ctor, "asIntN", B_BIGINT_AS_INT_N, 2);
    def_method(heap, strings, function_proto, bigint_ctor, "asUintN", B_BIGINT_AS_UINT_N, 2);
    def_method(heap, strings, function_proto, bigint_proto, "toString", B_BIGINT_TO_STRING, 0);
    def_method(heap, strings, function_proto, bigint_proto, "toLocaleString", B_BIGINT_TO_STRING, 0);
    def_method(heap, strings, function_proto, bigint_proto, "valueOf", B_BIGINT_VALUE_OF, 0);

    // Array.prototype & Array
    let array_ctor = make_native_fn(heap, strings, function_proto, B_ARRAY_CTOR, "Array", 1);
    wire_ctor(heap, wk, array_ctor, array_proto);
    def_method(heap, strings, function_proto, array_ctor, "isArray", B_ARRAY_IS_ARRAY, 1);
    def_method(heap, strings, function_proto, array_ctor, "of", B_ARRAY_OF, 0);
    def_method(heap, strings, function_proto, array_ctor, "from", B_ARRAY_FROM, 1);
    for (name, id, len) in [
        ("push", B_ARRAY_PUSH, 1),
        ("pop", B_ARRAY_POP, 0),
        ("shift", B_ARRAY_SHIFT, 0),
        ("unshift", B_ARRAY_UNSHIFT, 1),
        ("slice", B_ARRAY_SLICE, 2),
        ("splice", B_ARRAY_SPLICE, 2),
        ("concat", B_ARRAY_CONCAT, 1),
        ("join", B_ARRAY_JOIN, 1),
        ("indexOf", B_ARRAY_INDEX_OF, 1),
        ("lastIndexOf", B_ARRAY_LAST_INDEX_OF, 1),
        ("includes", B_ARRAY_INCLUDES, 1),
        ("reverse", B_ARRAY_REVERSE, 0),
        ("fill", B_ARRAY_FILL, 1),
        ("at", B_ARRAY_AT, 1),
        ("flat", B_ARRAY_FLAT, 0),
        ("copyWithin", B_ARRAY_COPY_WITHIN, 2),
        ("toReversed", B_ARRAY_TO_REVERSED, 0),
        ("toSpliced", B_ARRAY_TO_SPLICED, 2),
        ("with", B_ARRAY_WITH, 2),
        ("sort", B_ARRAY_SORT, 1),
        ("map", B_ARRAY_MAP, 1),
        ("filter", B_ARRAY_FILTER, 1),
        ("reduce", B_ARRAY_REDUCE, 1),
        ("forEach", B_ARRAY_FOR_EACH, 1),
        ("some", B_ARRAY_SOME, 1),
        ("every", B_ARRAY_EVERY, 1),
        ("find", B_ARRAY_FIND, 1),
        ("findIndex", B_ARRAY_FIND_INDEX, 1),
        ("values", B_ARRAY_VALUES, 0),
        ("keys", B_ARRAY_KEYS, 0),
        ("entries", B_ARRAY_ENTRIES, 0),
        ("toString", B_ARRAY_JOIN, 0),
        ("toLocaleString", B_ARRAY_JOIN, 0),
    ] {
        def_method(heap, strings, function_proto, array_proto, name, id, len);
    }
    let values = PropKey::Str(strings.intern_str("values"));
    let array_values = lookup_data_prop_chain(heap, array_proto, values).and_then(|v| v.as_obj()).expect("defined above");
    heap.define_own_prop(array_proto, PropKey::Sym(SYM_ITERATOR), PropDesc::method(JsValue::from_obj(array_values), false));

    // String.prototype & String
    let string_ctor = make_native_fn(heap, strings, function_proto, B_STRING_CTOR, "String", 1);
    wire_ctor(heap, wk, string_ctor, string_proto);
    def_method(heap, strings, function_proto, string_ctor, "fromCharCode", B_STRING_FROM_CHAR_CODE, 1);
    def_method(heap, strings, function_proto, string_ctor, "fromCodePoint", B_STRING_FROM_CODE_POINT, 1);
    for (name, id, len) in [
        ("charAt", B_STRING_CHAR_AT, 1),
        ("charCodeAt", B_STRING_CHAR_CODE_AT, 1),
        ("codePointAt", B_STRING_CODE_POINT_AT, 1),
        ("at", B_STRING_AT, 1),
        ("concat", B_STRING_CONCAT, 1),
        ("slice", B_STRING_SLICE, 2),
        ("substring", B_STRING_SUBSTRING, 2),
        ("indexOf", B_STRING_INDEX_OF, 1),
        ("lastIndexOf", B_STRING_LAST_INDEX_OF, 1),
        ("includes", B_STRING_INCLUDES, 1),
        ("startsWith", B_STRING_STARTS_WITH, 1),
        ("endsWith", B_STRING_ENDS_WITH, 1),
        ("split", B_STRING_SPLIT, 2),
        ("trim", B_STRING_TRIM, 0),
        ("trimStart", B_STRING_TRIM_START, 0),
        ("trimEnd", B_STRING_TRIM_END, 0),
        ("trimLeft", B_STRING_TRIM_START, 0),
        ("trimRight", B_STRING_TRIM_END, 0),
        ("padStart", B_STRING_PAD_START, 1),
        ("padEnd", B_STRING_PAD_END, 1),
        ("toLowerCase", B_STRING_TO_LOWER, 0),
        ("toUpperCase", B_STRING_TO_UPPER, 0),
        ("repeat", B_STRING_REPEAT, 1),
        ("replaceAll", B_STRING_REPLACE_ALL, 2),
        ("localeCompare", B_STRING_LOCALE_COMPARE, 1),
        ("normalize", B_STRING_NORMALIZE, 0),
        ("valueOf", B_PRIMITIVE_VALUE_OF, 0),
        ("toString", B_STRING_PROTO_TO_STRING, 0),
    ] {
        def_method(heap, strings, function_proto, string_proto, name, id, len);
    }
    let str_iter_fn = make_native_fn(heap, strings, function_proto, B_STRING_ITER, "[Symbol.iterator]", 0);
    heap.define_own_prop(string_proto, PropKey::Sym(SYM_ITERATOR), PropDesc::method(JsValue::from_obj(str_iter_fn), false));

    let parse_int_fn = make_native_fn(heap, strings, function_proto, B_GLOBAL_PARSE_INT, "parseInt", 2);
    let parse_float_fn = make_native_fn(heap, strings, function_proto, B_GLOBAL_PARSE_FLOAT, "parseFloat", 1);

    // Number & Boolean
    let number_ctor = make_native_fn(heap, strings, function_proto, B_NUMBER_CTOR, "Number", 1);
    wire_ctor(heap, wk, number_ctor, number_proto);
    def_method(heap, strings, function_proto, number_ctor, "isNaN", B_NUMBER_IS_NAN, 1);
    def_method(heap, strings, function_proto, number_ctor, "isFinite", B_NUMBER_IS_FINITE, 1);
    def_method(heap, strings, function_proto, number_ctor, "isInteger", B_NUMBER_IS_INTEGER, 1);
    def_method(heap, strings, function_proto, number_ctor, "isSafeInteger", B_NUMBER_IS_SAFE_INTEGER, 1);
    let k_pi = strings.intern_str("parseInt");
    let k_pf = strings.intern_str("parseFloat");
    heap.define_own_str_prop(number_ctor, k_pi, PropDesc::method(JsValue::from_obj(parse_int_fn), false));
    heap.define_own_str_prop(number_ctor, k_pf, PropDesc::method(JsValue::from_obj(parse_float_fn), false));
    def_method(heap, strings, function_proto, number_proto, "toFixed", B_NUMBER_TO_FIXED, 1);
    def_method(heap, strings, function_proto, number_proto, "toExponential", B_NUMBER_TO_EXPONENTIAL, 1);
    def_method(heap, strings, function_proto, number_proto, "toPrecision", B_NUMBER_TO_PRECISION, 1);
    def_method(heap, strings, function_proto, number_proto, "toString", B_NUMBER_TO_STRING, 1);
    def_method(heap, strings, function_proto, number_proto, "toLocaleString", B_NUMBER_TO_STRING, 0);
    def_method(heap, strings, function_proto, number_proto, "valueOf", B_NUMBER_VALUE_OF, 0);
    for (k, v) in [
        ("MAX_SAFE_INTEGER", 9007199254740991.0),
        ("MIN_SAFE_INTEGER", -9007199254740991.0),
        ("MAX_VALUE", f64::MAX),
        ("MIN_VALUE", 5e-324_f64),
        ("EPSILON", f64::EPSILON),
        ("POSITIVE_INFINITY", f64::INFINITY),
        ("NEGATIVE_INFINITY", f64::NEG_INFINITY),
        ("NaN", f64::NAN),
    ] {
        let ks = strings.intern_str(k);
        heap.define_own_str_prop(number_ctor, ks, PropDesc::readonly(JsValue::from_f64(v), false, false));
    }

    let boolean_ctor = make_native_fn(heap, strings, function_proto, B_BOOLEAN_CTOR, "Boolean", 1);
    wire_ctor(heap, wk, boolean_ctor, boolean_proto);
    def_method(heap, strings, function_proto, boolean_proto, "valueOf", B_BOOL_VALUE_OF, 0);
    def_method(heap, strings, function_proto, boolean_proto, "toString", B_BOOL_PROTO_TO_STRING, 0);

    // Date (minimal spec-compliant timestamp wrapper)
    let date_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let date_ctor = make_native_fn(heap, strings, function_proto, B_DATE_CTOR, "Date", 7);
    wire_ctor(heap, wk, date_ctor, date_proto);
    def_method(heap, strings, function_proto, date_ctor, "now", B_DATE_NOW, 0);
    def_method(heap, strings, function_proto, date_ctor, "UTC", B_DATE_UTC, 7);
    def_method(heap, strings, function_proto, date_ctor, "parse", B_DATE_PARSE, 1);
    def_method(heap, strings, function_proto, date_proto, "valueOf", B_DATE_VALUE_OF, 0);
    def_method(heap, strings, function_proto, date_proto, "getTime", B_DATE_VALUE_OF, 0);
    def_method(heap, strings, function_proto, date_proto, "toISOString", B_DATE_TO_ISO_STRING, 0);
    def_method(heap, strings, function_proto, date_proto, "toJSON", B_DATE_TO_ISO_STRING, 1);
    def_method(heap, strings, function_proto, date_proto, "toUTCString", B_DATE_TO_UTC_STRING, 0);
    def_method(heap, strings, function_proto, date_proto, "toString", B_DATE_TO_STRING, 0);
    def_method(heap, strings, function_proto, date_proto, "toDateString", B_DATE_TO_DATE_STRING, 0);
    def_method(heap, strings, function_proto, date_proto, "toTimeString", B_DATE_TO_TIME_STRING, 0);
    def_method(heap, strings, function_proto, date_proto, "toLocaleString", B_DATE_TO_UTC_STRING, 0);
    def_method(heap, strings, function_proto, date_proto, "getUTCFullYear", B_DATE_GET_YEAR, 0);
    def_method(heap, strings, function_proto, date_proto, "getFullYear", B_DATE_GET_LOCAL_YEAR, 0);
    def_method(heap, strings, function_proto, date_proto, "getUTCMonth", B_DATE_GET_MONTH, 0);
    def_method(heap, strings, function_proto, date_proto, "getMonth", B_DATE_GET_LOCAL_MONTH, 0);
    def_method(heap, strings, function_proto, date_proto, "getUTCDate", B_DATE_GET_DATE, 0);
    def_method(heap, strings, function_proto, date_proto, "getDate", B_DATE_GET_LOCAL_DATE, 0);
    def_method(heap, strings, function_proto, date_proto, "getUTCDay", B_DATE_GET_DAY, 0);
    def_method(heap, strings, function_proto, date_proto, "getDay", B_DATE_GET_LOCAL_DAY, 0);
    def_method(heap, strings, function_proto, date_proto, "getUTCHours", B_DATE_GET_HOURS, 0);
    def_method(heap, strings, function_proto, date_proto, "getHours", B_DATE_GET_LOCAL_HOURS, 0);
    def_method(heap, strings, function_proto, date_proto, "getUTCMinutes", B_DATE_GET_MINUTES, 0);
    def_method(heap, strings, function_proto, date_proto, "getMinutes", B_DATE_GET_LOCAL_MINUTES, 0);
    def_method(heap, strings, function_proto, date_proto, "getUTCSeconds", B_DATE_GET_SECONDS, 0);
    def_method(heap, strings, function_proto, date_proto, "getSeconds", B_DATE_GET_LOCAL_SECONDS, 0);
    def_method(heap, strings, function_proto, date_proto, "getUTCMilliseconds", B_DATE_GET_MS, 0);
    def_method(heap, strings, function_proto, date_proto, "getMilliseconds", B_DATE_GET_LOCAL_MS, 0);
    def_method(heap, strings, function_proto, date_proto, "getTimezoneOffset", B_DATE_GET_TZ_OFFSET, 0);
    def_method(heap, strings, function_proto, date_proto, "setTime", B_DATE_SET_TIME, 1);

    // Math
    let math_obj = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let math_tag = strings.intern_str("Math");
    heap.define_own_prop(math_obj, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(math_tag), false, true));
    for (name, id, len) in [
        ("abs", B_MATH_ABS, 1),
        ("acos", B_MATH_ACOS, 1),
        ("acosh", B_MATH_ACOSH, 1),
        ("asin", B_MATH_ASIN, 1),
        ("asinh", B_MATH_ASINH, 1),
        ("atan", B_MATH_ATAN, 1),
        ("atanh", B_MATH_ATANH, 1),
        ("atan2", B_MATH_ATAN2, 2),
        ("cbrt", B_MATH_CBRT, 1),
        ("ceil", B_MATH_CEIL, 1),
        ("clz32", B_MATH_CLZ32, 1),
        ("cos", B_MATH_COS, 1),
        ("cosh", B_MATH_COSH, 1),
        ("exp", B_MATH_EXP, 1),
        ("expm1", B_MATH_EXPM1, 1),
        ("floor", B_MATH_FLOOR, 1),
        ("fround", B_MATH_FROUND, 1),
        ("f16round", B_MATH_F16ROUND, 1),
        ("hypot", B_MATH_HYPOT, 2),
        ("imul", B_MATH_IMUL, 2),
        ("log", B_MATH_LOG, 1),
        ("log1p", B_MATH_LOG1P, 1),
        ("log10", B_MATH_LOG10, 1),
        ("log2", B_MATH_LOG2, 1),
        ("max", B_MATH_MAX, 2),
        ("min", B_MATH_MIN, 2),
        ("pow", B_MATH_POW, 2),
        ("random", B_MATH_RANDOM, 0),
        ("round", B_MATH_ROUND, 1),
        ("sign", B_MATH_SIGN, 1),
        ("sin", B_MATH_SIN, 1),
        ("sinh", B_MATH_SINH, 1),
        ("sqrt", B_MATH_SQRT, 1),
        ("sumPrecise", B_MATH_SUM_PRECISE, 1),
        ("tan", B_MATH_TAN, 1),
        ("tanh", B_MATH_TANH, 1),
        ("trunc", B_MATH_TRUNC, 1),
    ] {
        def_method(heap, strings, function_proto, math_obj, name, id, len);
    }
    for (k, v) in [
        ("PI", core::f64::consts::PI),
        ("E", core::f64::consts::E),
        ("LN2", core::f64::consts::LN_2),
        ("LN10", core::f64::consts::LN_10),
        ("LOG2E", core::f64::consts::LOG2_E),
        ("LOG10E", core::f64::consts::LOG10_E),
        ("SQRT1_2", core::f64::consts::FRAC_1_SQRT_2),
        ("SQRT2", core::f64::consts::SQRT_2),
    ] {
        let ks = strings.intern_str(k);
        heap.define_own_str_prop(math_obj, ks, PropDesc::readonly(JsValue::from_f64(v), false, false));
    }

    // Error constructors
    let error_ctor = make_native_fn(heap, strings, function_proto, B_ERROR_CTOR, "Error", 1);
    wire_ctor(heap, wk, error_ctor, error_proto);
    let type_error_ctor = make_native_fn(heap, strings, error_ctor, B_TYPE_ERROR_CTOR, "TypeError", 1);
    wire_ctor(heap, wk, type_error_ctor, type_error_proto);
    let ref_error_ctor = make_native_fn(heap, strings, error_ctor, B_REF_ERROR_CTOR, "ReferenceError", 1);
    wire_ctor(heap, wk, ref_error_ctor, reference_error_proto);
    let range_error_ctor = make_native_fn(heap, strings, error_ctor, B_RANGE_ERROR_CTOR, "RangeError", 1);
    wire_ctor(heap, wk, range_error_ctor, range_error_proto);
    let syntax_error_ctor = make_native_fn(heap, strings, error_ctor, B_SYNTAX_ERROR_CTOR, "SyntaxError", 1);
    wire_ctor(heap, wk, syntax_error_ctor, syntax_error_proto);
    let eval_error_ctor = make_native_fn(heap, strings, error_ctor, B_EVAL_ERROR_CTOR, "EvalError", 1);
    wire_ctor(heap, wk, eval_error_ctor, eval_error_proto);
    let uri_error_ctor = make_native_fn(heap, strings, error_ctor, B_URI_ERROR_CTOR, "URIError", 1);
    wire_ctor(heap, wk, uri_error_ctor, uri_error_proto);
    let agg_error_ctor = make_native_fn(heap, strings, error_ctor, B_AGGREGATE_ERROR_CTOR, "AggregateError", 2);
    wire_ctor(heap, wk, agg_error_ctor, aggregate_error_proto);
    let sup_error_ctor = make_native_fn(heap, strings, error_ctor, B_SUPPRESSED_ERROR_CTOR, "SuppressedError", 3);
    wire_ctor(heap, wk, sup_error_ctor, suppressed_error_proto);

    // Map / Set / WeakMap
    let map_ctor = make_native_fn(heap, strings, function_proto, B_MAP_CTOR, "Map", 0);
    wire_ctor(heap, wk, map_ctor, map_proto);
    def_method(heap, strings, function_proto, map_proto, "get", B_MAP_GET, 1);
    def_method(heap, strings, function_proto, map_proto, "set", B_MAP_SET, 2);
    def_method(heap, strings, function_proto, map_proto, "has", B_MAP_HAS, 1);
    def_method(heap, strings, function_proto, map_proto, "delete", B_MAP_DELETE, 1);
    def_method(heap, strings, function_proto, map_proto, "clear", B_MAP_CLEAR, 0);
    def_getter(heap, strings, function_proto, map_proto, "size", B_MAP_SIZE_GET);
    let map_iter_fn = make_native_fn(heap, strings, function_proto, B_MAP_ITER, "entries", 0);
    heap.define_own_prop(map_proto, PropKey::Sym(SYM_ITERATOR), PropDesc::method(JsValue::from_obj(map_iter_fn), false));
    let k_entries = strings.intern_str("entries");
    heap.define_own_str_prop(map_proto, k_entries, PropDesc::method(JsValue::from_obj(map_iter_fn), false));
    def_method(heap, strings, function_proto, map_proto, "keys", B_MAP_KEYS, 0);
    def_method(heap, strings, function_proto, map_proto, "values", B_MAP_VALUES, 0);
    let s_map_tag = strings.intern_str("Map");
    heap.define_own_prop(map_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_map_tag), false, true));

    let set_ctor = make_native_fn(heap, strings, function_proto, B_SET_CTOR, "Set", 0);
    wire_ctor(heap, wk, set_ctor, set_proto);
    def_method(heap, strings, function_proto, set_proto, "add", B_SET_ADD, 1);
    def_method(heap, strings, function_proto, set_proto, "has", B_SET_HAS, 1);
    def_method(heap, strings, function_proto, set_proto, "delete", B_SET_DELETE, 1);
    def_method(heap, strings, function_proto, set_proto, "clear", B_SET_CLEAR, 0);
    def_getter(heap, strings, function_proto, set_proto, "size", B_SET_SIZE_GET);
    def_method(heap, strings, function_proto, set_proto, "union", B_SET_UNION, 1);
    def_method(heap, strings, function_proto, set_proto, "intersection", B_SET_INTERSECTION, 1);
    def_method(heap, strings, function_proto, set_proto, "difference", B_SET_DIFFERENCE, 1);
    def_method(heap, strings, function_proto, set_proto, "symmetricDifference", B_SET_SYM_DIFF, 1);
    def_method(heap, strings, function_proto, set_proto, "isSubsetOf", B_SET_IS_SUBSET, 1);
    def_method(heap, strings, function_proto, set_proto, "isSupersetOf", B_SET_IS_SUPERSET, 1);
    def_method(heap, strings, function_proto, set_proto, "isDisjointFrom", B_SET_IS_DISJOINT, 1);
    def_method(heap, strings, function_proto, set_proto, "entries", B_SET_ENTRIES, 0);
    let set_iter_fn = make_native_fn(heap, strings, function_proto, B_SET_ITER, "values", 0);
    heap.define_own_prop(set_proto, PropKey::Sym(SYM_ITERATOR), PropDesc::method(JsValue::from_obj(set_iter_fn), false));
    let k_values = strings.intern_str("values");
    let k_keys = strings.intern_str("keys");
    heap.define_own_str_prop(set_proto, k_values, PropDesc::method(JsValue::from_obj(set_iter_fn), false));
    heap.define_own_str_prop(set_proto, k_keys, PropDesc::method(JsValue::from_obj(set_iter_fn), false));
    let s_set_tag = strings.intern_str("Set");
    heap.define_own_prop(set_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_set_tag), false, true));

    let weakmap_ctor = make_native_fn(heap, strings, function_proto, B_WEAKMAP_CTOR, "WeakMap", 0);
    wire_ctor(heap, wk, weakmap_ctor, weakmap_proto);
    def_method(heap, strings, function_proto, weakmap_proto, "get", B_WEAKMAP_GET, 1);
    def_method(heap, strings, function_proto, weakmap_proto, "set", B_WEAKMAP_SET, 2);
    def_method(heap, strings, function_proto, weakmap_proto, "has", B_WEAKMAP_HAS, 1);
    def_method(heap, strings, function_proto, weakmap_proto, "delete", B_WEAKMAP_DELETE, 1);
    let s_weakmap_tag = strings.intern_str("WeakMap");
    heap.define_own_prop(weakmap_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_weakmap_tag), false, true));

    let weakset_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let weakset_ctor = make_native_fn(heap, strings, function_proto, B_WEAKSET_CTOR, "WeakSet", 0);
    wire_ctor(heap, wk, weakset_ctor, weakset_proto);
    def_method(heap, strings, function_proto, weakset_proto, "add", B_WEAKSET_ADD, 1);
    def_method(heap, strings, function_proto, weakset_proto, "has", B_WEAKSET_HAS, 1);
    def_method(heap, strings, function_proto, weakset_proto, "delete", B_WEAKSET_DELETE, 1);
    let s_weakset_tag = strings.intern_str("WeakSet");
    heap.define_own_prop(weakset_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_weakset_tag), false, true));

    let weakref_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let weakref_ctor = make_native_fn(heap, strings, function_proto, B_WEAKREF_CTOR, "WeakRef", 1);
    wire_ctor(heap, wk, weakref_ctor, weakref_proto);
    def_method(heap, strings, function_proto, weakref_proto, "deref", B_WEAKREF_DEREF, 0);
    let s_weakref_tag = strings.intern_str("WeakRef");
    heap.define_own_prop(weakref_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_weakref_tag), false, true));

    let encode_uri_fn = make_native_fn(heap, strings, function_proto, B_ENCODE_URI, "encodeURI", 1);
    let decode_uri_fn = make_native_fn(heap, strings, function_proto, B_DECODE_URI, "decodeURI", 1);
    let encode_uric_fn = make_native_fn(heap, strings, function_proto, B_ENCODE_URI_COMP, "encodeURIComponent", 1);
    let decode_uric_fn = make_native_fn(heap, strings, function_proto, B_DECODE_URI_COMP, "decodeURIComponent", 1);

    // ArrayBuffer, DataView & TypedArrays
    let ab_ctor = make_native_fn(heap, strings, function_proto, B_ARRAY_BUFFER_CTOR, "ArrayBuffer", 1);
    wire_ctor(heap, wk, ab_ctor, array_buffer_proto);
    def_method(heap, strings, function_proto, ab_ctor, "isView", B_AB_IS_VIEW, 1);
    def_getter(heap, strings, function_proto, array_buffer_proto, "byteLength", B_AB_BYTE_LENGTH_GET);
    def_getter(heap, strings, function_proto, array_buffer_proto, "detached", B_AB_DETACHED_GET);
    def_getter(heap, strings, function_proto, array_buffer_proto, "resizable", B_AB_RESIZABLE_GET);
    def_getter(heap, strings, function_proto, array_buffer_proto, "maxByteLength", B_AB_MAX_BYTE_LENGTH_GET);
    def_method(heap, strings, function_proto, array_buffer_proto, "resize", B_AB_RESIZE, 1);
    def_method(heap, strings, function_proto, array_buffer_proto, "slice", B_AB_SLICE, 2);
    def_method(heap, strings, function_proto, array_buffer_proto, "transfer", B_AB_TRANSFER, 0);
    def_method(heap, strings, function_proto, array_buffer_proto, "transferToFixedLength", B_AB_TRANSFER_FIXED, 0);
    def_method(heap, strings, function_proto, array_buffer_proto, "transferToImmutable", B_AB_TRANSFER_IMMUTABLE, 0);
    def_getter(heap, strings, function_proto, array_buffer_proto, "immutable", B_AB_IMMUTABLE_GET);
    let s_ab_tag = strings.intern_str("ArrayBuffer");
    heap.define_own_prop(array_buffer_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_ab_tag), false, true));

    let sab_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let sab_ctor = make_native_fn(heap, strings, function_proto, B_SAB_CTOR, "SharedArrayBuffer", 1);
    wire_ctor(heap, wk, sab_ctor, sab_proto);
    def_getter(heap, strings, function_proto, sab_proto, "byteLength", B_SAB_BYTE_LENGTH_GET);
    def_getter(heap, strings, function_proto, sab_proto, "growable", B_SAB_GROWABLE_GET);
    def_getter(heap, strings, function_proto, sab_proto, "maxByteLength", B_SAB_MAX_BYTE_LENGTH_GET);
    def_method(heap, strings, function_proto, sab_proto, "grow", B_SAB_GROW, 1);
    def_method(heap, strings, function_proto, sab_proto, "slice", B_SAB_SLICE, 2);
    let s_sab_tag = strings.intern_str("SharedArrayBuffer");
    heap.define_own_prop(sab_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_sab_tag), false, true));

    let atomics_obj = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let atomics_tag = strings.intern_str("Atomics");
    heap.define_own_prop(atomics_obj, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(atomics_tag), false, true));
    for (name, id, len) in [
        ("load", B_ATOMICS_LOAD, 2),
        ("store", B_ATOMICS_STORE, 3),
        ("add", B_ATOMICS_ADD, 3),
        ("sub", B_ATOMICS_SUB, 3),
        ("and", B_ATOMICS_AND, 3),
        ("or", B_ATOMICS_OR, 3),
        ("xor", B_ATOMICS_XOR, 3),
        ("exchange", B_ATOMICS_EXCHANGE, 3),
        ("compareExchange", B_ATOMICS_CMP_EXCHANGE, 4),
        ("isLockFree", B_ATOMICS_IS_LOCK_FREE, 1),
        ("wait", B_ATOMICS_WAIT, 4),
        ("notify", B_ATOMICS_NOTIFY, 3),
        ("pause", B_ATOMICS_PAUSE, 0),
    ] {
        def_method(heap, strings, function_proto, atomics_obj, name, id, len);
    }

    let disp_stack_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let disp_stack_ctor = make_native_fn(heap, strings, function_proto, B_DISP_STACK_CTOR, "DisposableStack", 0);
    wire_ctor(heap, wk, disp_stack_ctor, disp_stack_proto);
    def_getter(heap, strings, function_proto, disp_stack_proto, "disposed", B_DISP_STACK_DISPOSED_GET);
    def_method(heap, strings, function_proto, disp_stack_proto, "use", B_DISP_STACK_USE, 1);
    def_method(heap, strings, function_proto, disp_stack_proto, "adopt", B_DISP_STACK_USE, 2);
    def_method(heap, strings, function_proto, disp_stack_proto, "defer", B_DISP_STACK_USE, 1);
    def_method(heap, strings, function_proto, disp_stack_proto, "dispose", B_DISP_STACK_DISPOSE, 0);
    def_method(heap, strings, function_proto, disp_stack_proto, "move", B_DISP_STACK_MOVE, 0);
    let disp_fn = make_native_fn(heap, strings, function_proto, B_DISP_STACK_DISPOSE, "dispose", 0);
    heap.define_own_prop(disp_stack_proto, PropKey::Sym(SYM_DISPOSE), PropDesc::method(JsValue::from_obj(disp_fn), false));

    let adisp_stack_ctor = make_native_fn(heap, strings, function_proto, B_DISP_STACK_CTOR, "AsyncDisposableStack", 0);
    let async_disp_stack_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    wire_ctor(heap, wk, adisp_stack_ctor, async_disp_stack_proto);

    let fin_reg_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let fin_reg_ctor = make_native_fn(heap, strings, function_proto, B_FIN_REG_CTOR, "FinalizationRegistry", 1);
    wire_ctor(heap, wk, fin_reg_ctor, fin_reg_proto);
    def_method(heap, strings, function_proto, fin_reg_proto, "register", B_FIN_REG_REGISTER, 2);
    def_method(heap, strings, function_proto, fin_reg_proto, "unregister", B_FIN_REG_UNREGISTER, 1);
    let s_fin_tag = strings.intern_str("FinalizationRegistry");
    heap.define_own_prop(fin_reg_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_fin_tag), false, true));

    let dv_ctor = make_native_fn(heap, strings, function_proto, B_DV_CTOR, "DataView", 1);
    wire_ctor(heap, wk, dv_ctor, data_view_proto);
    let s_dv_tag = strings.intern_str("DataView");
    heap.define_own_prop(data_view_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_dv_tag), false, true));
    def_getter(heap, strings, function_proto, data_view_proto, "byteLength", B_DV_BYTE_LENGTH_GET);
    def_getter(heap, strings, function_proto, data_view_proto, "byteOffset", B_DV_BYTE_OFFSET_GET);
    def_getter(heap, strings, function_proto, data_view_proto, "buffer", B_DV_BUFFER_GET);
    for (name, id, len) in [
        ("getInt8", B_DV_GET_I8, 1),
        ("getUint8", B_DV_GET_U8, 1),
        ("getInt16", B_DV_GET_I16, 1),
        ("getUint16", B_DV_GET_U16, 1),
        ("getInt32", B_DV_GET_I32, 1),
        ("getUint32", B_DV_GET_U32, 1),
        ("getFloat16", B_DV_GET_F16, 1),
        ("getFloat32", B_DV_GET_F32, 1),
        ("getFloat64", B_DV_GET_F64, 1),
        ("setInt8", B_DV_SET_I8, 2),
        ("setUint8", B_DV_SET_U8, 2),
        ("setInt16", B_DV_SET_I16, 2),
        ("setUint16", B_DV_SET_U16, 2),
        ("setInt32", B_DV_SET_I32, 2),
        ("setUint32", B_DV_SET_U32, 2),
        ("setFloat16", B_DV_SET_F16, 2),
        ("setFloat32", B_DV_SET_F32, 2),
        ("setFloat64", B_DV_SET_F64, 2),
        ("getBigInt64", B_DV_GET_BI64, 1),
        ("getBigUint64", B_DV_GET_BU64, 1),
        ("setBigInt64", B_DV_SET_BI64, 2),
        ("setBigUint64", B_DV_SET_BU64, 2),
    ] {
        def_method(heap, strings, function_proto, data_view_proto, name, id, len);
    }

    let typed_array_ctor = make_native_fn(heap, strings, function_proto, B_TYPED_ARRAY_BASE_CTOR, "TypedArray", 0);
    wire_ctor(heap, wk, typed_array_ctor, typed_array_proto);
    def_getter(heap, strings, function_proto, typed_array_proto, "length", B_TA_LENGTH_GET);
    def_getter(heap, strings, function_proto, typed_array_proto, "byteLength", B_TA_BYTE_LENGTH_GET);
    def_getter(heap, strings, function_proto, typed_array_proto, "byteOffset", B_TA_BYTE_OFFSET_GET);
    def_getter(heap, strings, function_proto, typed_array_proto, "buffer", B_TA_BUFFER_GET);
    let ta_tag_getter = make_native_fn(heap, strings, function_proto, B_TA_TO_STRING_TAG_GET, "get [Symbol.toStringTag]", 0);
    heap.define_own_prop(
        typed_array_proto,
        PropKey::Sym(SYM_TO_STRING_TAG),
        PropDesc { kind: PropKind::Accessor { get: Some(ta_tag_getter), set: None }, enumerable: false, configurable: true },
    );
    def_method(heap, strings, function_proto, typed_array_proto, "subarray", B_TA_SUBARRAY, 2);
    def_method(heap, strings, function_proto, typed_array_proto, "slice", B_TA_SLICE, 2);
    def_method(heap, strings, function_proto, typed_array_proto, "fill", B_TA_FILL, 1);
    def_method(heap, strings, function_proto, typed_array_proto, "set", B_TA_SET, 1);
    let i8_ctor = make_native_fn(heap, strings, typed_array_ctor, B_INT8_ARRAY_CTOR, "Int8Array", 3);
    let u8_ctor = make_native_fn(heap, strings, typed_array_ctor, B_UINT8_ARRAY_CTOR, "Uint8Array", 3);
    let u8c_ctor = make_native_fn(heap, strings, typed_array_ctor, B_UINT8_CLAMPED_ARRAY_CTOR, "Uint8ClampedArray", 3);
    let i16_ctor = make_native_fn(heap, strings, typed_array_ctor, B_INT16_ARRAY_CTOR, "Int16Array", 3);
    let u16_ctor = make_native_fn(heap, strings, typed_array_ctor, B_UINT16_ARRAY_CTOR, "Uint16Array", 3);
    let i32_ctor = make_native_fn(heap, strings, typed_array_ctor, B_INT32_ARRAY_CTOR, "Int32Array", 3);
    let u32_ctor = make_native_fn(heap, strings, typed_array_ctor, B_UINT32_ARRAY_CTOR, "Uint32Array", 3);
    let f32_ctor = make_native_fn(heap, strings, typed_array_ctor, B_FLOAT32_ARRAY_CTOR, "Float32Array", 3);
    let f64_ctor = make_native_fn(heap, strings, typed_array_ctor, B_FLOAT64_ARRAY_CTOR, "Float64Array", 3);
    let bi64_ctor = make_native_fn(heap, strings, typed_array_ctor, B_BIGINT64_ARRAY_CTOR, "BigInt64Array", 3);
    let bu64_ctor = make_native_fn(heap, strings, typed_array_ctor, B_BIGUINT64_ARRAY_CTOR, "BigUint64Array", 3);
    let f16_ctor = make_native_fn(heap, strings, typed_array_ctor, B_FLOAT16_ARRAY_CTOR, "Float16Array", 3);
    let k_bpe = strings.intern_str("BYTES_PER_ELEMENT");
    let mut typed_array_protos = [typed_array_proto; 12];
    for (idx, (c, bpe)) in [
        (i8_ctor, 1), (u8_ctor, 1), (u8c_ctor, 1),
        (i16_ctor, 2), (u16_ctor, 2),
        (i32_ctor, 4), (u32_ctor, 4), (f32_ctor, 4),
        (f64_ctor, 8), (bi64_ctor, 8), (bu64_ctor, 8), (f16_ctor, 2),
    ].into_iter().enumerate() {
        let sub_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(typed_array_proto))));
        typed_array_protos[idx] = sub_proto;
        wire_ctor(heap, wk, c, sub_proto);
        heap.define_own_str_prop(c, k_bpe, PropDesc::readonly(JsValue::from_i32(bpe), false, false));
        heap.define_own_str_prop(sub_proto, k_bpe, PropDesc::readonly(JsValue::from_i32(bpe), false, false));
    }

    // Symbol.species accessors (`get [Symbol.species]() { return this }`)
    for c in [map_ctor, set_ctor, array_ctor, promise_ctor, regexp_ctor, ab_ctor, sab_ctor, typed_array_ctor] {
        let getter = make_native_fn(heap, strings, function_proto, B_ITER_SELF, "get [Symbol.species]", 0);
        heap.define_own_prop(
            c,
            PropKey::Sym(SYM_SPECIES),
            PropDesc { kind: PropKind::Accessor { get: Some(getter), set: None }, enumerable: false, configurable: true },
        );
    }

    // %ThrowTypeError% + Function.prototype.{caller, arguments}
    let throw_type_error = make_native_fn(heap, strings, function_proto, B_THROW_TYPE_ERROR, "", 0);
    heap.define_own_str_prop(throw_type_error, wk.length, PropDesc::readonly(JsValue::from_i32(0), false, false));
    heap.define_own_str_prop(throw_type_error, wk.name, PropDesc::readonly(JsValue::from_str(wk.empty), false, false));
    heap.prevent_extensions(throw_type_error);
    let k_caller = strings.intern_str("caller");
    let k_arguments = strings.intern_str("arguments");
    let tte_desc = PropDesc {
        kind: PropKind::Accessor { get: Some(throw_type_error), set: Some(throw_type_error) },
        enumerable: false,
        configurable: true,
    };
    heap.define_own_str_prop(function_proto, k_caller, tte_desc);
    heap.define_own_str_prop(function_proto, k_arguments, tte_desc);

    // JSON
    let json_obj = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let s_json_tag = strings.intern_str("JSON");
    heap.define_own_prop(json_obj, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_json_tag), false, true));
    def_method(heap, strings, function_proto, json_obj, "stringify", B_JSON_STRINGIFY, 3);
    def_method(heap, strings, function_proto, json_obj, "parse", B_JSON_PARSE, 2);

    // Global functions
    let is_nan_fn = make_native_fn(heap, strings, function_proto, B_GLOBAL_IS_NAN, "isNaN", 1);
    let is_finite_fn = make_native_fn(heap, strings, function_proto, B_GLOBAL_IS_FINITE, "isFinite", 1);
    let eval_fn = make_native_fn(heap, strings, function_proto, B_GLOBAL_EVAL, "eval", 1);

    // Bind globals on both `root_env` and `global_obj` (`globalThis`)
    let globals: [(&str, JsValue); 28] = [
        ("globalThis", JsValue::from_obj(global_obj)),
        ("undefined", JsValue::UNDEFINED),
        ("NaN", JsValue::NAN),
        ("Infinity", JsValue::from_f64(f64::INFINITY)),
        ("isNaN", JsValue::from_obj(is_nan_fn)),
        ("isFinite", JsValue::from_obj(is_finite_fn)),
        ("parseInt", JsValue::from_obj(parse_int_fn)),
        ("parseFloat", JsValue::from_obj(parse_float_fn)),
        ("Object", JsValue::from_obj(object_ctor)),
        ("Array", JsValue::from_obj(array_ctor)),
        ("String", JsValue::from_obj(string_ctor)),
        ("Number", JsValue::from_obj(number_ctor)),
        ("Boolean", JsValue::from_obj(boolean_ctor)),
        ("Math", JsValue::from_obj(math_obj)),
        ("Error", JsValue::from_obj(error_ctor)),
        ("TypeError", JsValue::from_obj(type_error_ctor)),
        ("ReferenceError", JsValue::from_obj(ref_error_ctor)),
        ("RangeError", JsValue::from_obj(range_error_ctor)),
        ("SyntaxError", JsValue::from_obj(syntax_error_ctor)),
        ("Map", JsValue::from_obj(map_ctor)),
        ("Set", JsValue::from_obj(set_ctor)),
        ("WeakMap", JsValue::from_obj(weakmap_ctor)),
        ("ArrayBuffer", JsValue::from_obj(ab_ctor)),
        ("DataView", JsValue::from_obj(dv_ctor)),
        ("Int8Array", JsValue::from_obj(i8_ctor)),
        ("Uint8Array", JsValue::from_obj(u8_ctor)),
        ("Int32Array", JsValue::from_obj(i32_ctor)),
        ("Uint32Array", JsValue::from_obj(u32_ctor)),
    ];
    for (name, val) in globals {
        let k = strings.intern_str(name);
        let desc = if matches!(name, "undefined" | "NaN" | "Infinity") {
            PropDesc::readonly(val, false, false)
        } else {
            PropDesc::method(val, false)
        };
        heap.define_own_str_prop(global_obj, k, desc);
    }
    for (name, val) in [
        ("Float64Array", JsValue::from_obj(f64_ctor)),
        ("Uint8ClampedArray", JsValue::from_obj(u8c_ctor)),
        ("Int16Array", JsValue::from_obj(i16_ctor)),
        ("Uint16Array", JsValue::from_obj(u16_ctor)),
        ("Float32Array", JsValue::from_obj(f32_ctor)),
        ("Float16Array", JsValue::from_obj(f16_ctor)),
        ("BigInt64Array", JsValue::from_obj(bi64_ctor)),
        ("BigUint64Array", JsValue::from_obj(bu64_ctor)),
        ("EvalError", JsValue::from_obj(eval_error_ctor)),
        ("URIError", JsValue::from_obj(uri_error_ctor)),
        ("AggregateError", JsValue::from_obj(agg_error_ctor)),
        ("SuppressedError", JsValue::from_obj(sup_error_ctor)),
        ("Promise", JsValue::from_obj(promise_ctor)),
        ("JSON", JsValue::from_obj(json_obj)),
        ("Function", JsValue::from_obj(function_ctor)),
        ("Symbol", JsValue::from_obj(symbol_ctor)),
        ("BigInt", JsValue::from_obj(bigint_ctor)),
        ("eval", JsValue::from_obj(eval_fn)),
        ("Date", JsValue::from_obj(date_ctor)),
        ("RegExp", JsValue::from_obj(regexp_ctor)),
        ("Proxy", JsValue::from_obj(proxy_ctor)),
        ("Reflect", JsValue::from_obj(reflect_obj)),
        ("WeakSet", JsValue::from_obj(weakset_ctor)),
        ("WeakRef", JsValue::from_obj(weakref_ctor)),
        ("Iterator", JsValue::from_obj(iterator_ctor)),
        ("DisposableStack", JsValue::from_obj(disp_stack_ctor)),
        ("AsyncDisposableStack", JsValue::from_obj(adisp_stack_ctor)),
        ("SharedArrayBuffer", JsValue::from_obj(sab_ctor)),
        ("Atomics", JsValue::from_obj(atomics_obj)),
        ("FinalizationRegistry", JsValue::from_obj(fin_reg_ctor)),
        ("encodeURI", JsValue::from_obj(encode_uri_fn)),
        ("decodeURI", JsValue::from_obj(decode_uri_fn)),
        ("encodeURIComponent", JsValue::from_obj(encode_uric_fn)),
        ("decodeURIComponent", JsValue::from_obj(decode_uric_fn)),
    ] {
        let k = strings.intern_str(name);
        heap.define_own_str_prop(global_obj, k, PropDesc::method(val, false));
    }
    Realm {
        // Set once it is made
        internals: root_env,
        global_obj,
        root_env,
        object_proto,
        function_proto,
        array_proto,
        string_proto,
        number_proto,
        boolean_proto,
        symbol_proto,
        bigint_proto,
        error_proto,
        type_error_proto,
        reference_error_proto,
        range_error_proto,
        syntax_error_proto,
        eval_error_proto,
        uri_error_proto,
        aggregate_error_proto,
        suppressed_error_proto,
        map_proto,
        set_proto,
        weakmap_proto,
        weakset_proto,
        array_buffer_proto,
        sab_proto,
        typed_array_proto,
        typed_array_protos,
        data_view_proto,
        weakref_proto,
        iterator_proto,
        array_iterator_proto,
        map_iterator_proto,
        set_iterator_proto,
        string_iterator_proto,
        fin_reg_proto,
        disp_stack_proto,
        async_disp_stack_proto,
        async_iterator_proto,
        generator_proto,
        async_generator_proto,
        generator_function_proto,
        async_function_proto,
        async_generator_function_proto,
        regexp_proto,
        promise_proto,
        promise_ctor,
        date_proto,
        throw_type_error,
        array_values,
    }
}

pub(super) fn format_function_name(
    key: JsValue,
    prefix: &str,
    heap: &Heap,
    strings: &mut StringPool,
    symbols: &SymbolTable,
    wk: &WellKnownStrings,
) -> StrRef {
    let base = if key.is_sym() {
        match symbols.description(key.as_sym_unchecked()) {
            Some(desc_sr) => strings.enclose("[", desc_sr, "]"),
            None => wk.empty,
        }
    } else {
        value_to_string(key, heap, strings, wk)
    };
    if prefix.is_empty() { base } else { strings.enclose(prefix, base, "") }
}

pub(super) fn apply_builtin_fn_meta(
    heap: &mut Heap,
    wk: &WellKnownStrings,
    fr: GcRef,
    name_opt: Option<StrRef>,
    len_opt: Option<u32>,
    ctor_opt: Option<bool>,
) {
    if let HeapObj::Fn(f) = heap.get_mut(fr) {
        f.is_builtin = true;
        if let Some(ns) = name_opt {
            f.name = ns;
        }
        if let Some(l) = len_opt {
            f.length = l;
        }
        if let Some(is_ctor) = ctor_opt {
            if is_ctor {
                f.fn_type = fn_type::FUNCTION_EXPRESSION;
            } else if matches!(f.fn_type, fn_type::FUNCTION_DECLARATION | fn_type::FUNCTION_EXPRESSION | fn_type::CONSTRUCTOR | fn_type::DERIVED_CONSTRUCTOR) {
                f.fn_type = fn_type::METHOD_DECLARATION;
            }
        }
        let props = f.props.get_or_insert_with(PropList::new);
        if let Some(ns) = name_opt {
            prop_list_define(props, PropKey::Str(wk.name), PropDesc {
                kind: PropKind::Data { value: JsValue::from_str(ns), writable: false },
                enumerable: false,
                configurable: true,
            });
        }
        if let Some(l) = len_opt {
            prop_list_define(props, PropKey::Str(wk.length), PropDesc {
                kind: PropKind::Data { value: JsValue::from_number(l as f64), writable: false },
                enumerable: false,
                configurable: true,
            });
        }
        if ctor_opt == Some(false) {
            props.retain(|k| *k != PropKey::Str(wk.prototype));
        }
    }
}
