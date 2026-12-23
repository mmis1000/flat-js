//! Realm intrinsics and leaf native Rust builtins (100% non-reentrant).

use crate::bigint::JsBigInt;
use crate::heap::{
    prop_list_define, prop_list_delete, prop_list_get, prop_list_set_data, Heap, HeapObj, JsArray,
    JsArrayBuffer, JsBoundFn, JsDataView, JsIterKind, JsIterator, JsMap, JsNativeFn, JsObject,
    JsRegExp, JsSet, JsTypedArray, JsWeakMap, PropDesc, PropKey, PropKind, StringPool, SymbolTable,
    TypedArrayKind, SYM_ASYNC_DISPOSE, SYM_ASYNC_ITERATOR, SYM_DISPOSE, SYM_HAS_INSTANCE,
    SYM_IS_CONCAT_SPREADABLE, SYM_ITERATOR, SYM_MATCH, SYM_MATCH_ALL, SYM_METADATA, SYM_REPLACE, SYM_SEARCH,
    SYM_SPECIES, SYM_SPLIT, SYM_TO_PRIMITIVE, SYM_TO_STRING_TAG, SYM_UNSCOPABLES,
};
use crate::value::{
    js_number_to_string, js_string_to_number, to_int32_f64, to_uint32_f64, GcRef, JsValue, StrRef,
};

#[derive(Copy, Clone, Debug, PartialEq)]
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
    pub size: StrRef,
    pub byte_length: StrRef,
    pub byte_offset: StrRef,
    pub buffer: StrRef,
    pub arguments: StrRef,
    pub special_this: StrRef,
    pub special_new_target: StrRef,
    pub special_super: StrRef,
    pub special_super_home: StrRef,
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
    pub arguments_tag: StrRef,
    pub callee: StrRef,
}

impl WellKnownStrings {
    pub fn new(strings: &mut StringPool) -> Self {
        Self {
            empty: strings.intern_str(""),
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
            size: strings.intern_str("size"),
            byte_length: strings.intern_str("byteLength"),
            byte_offset: strings.intern_str("byteOffset"),
            buffer: strings.intern_str("buffer"),
            arguments: strings.intern_str("arguments"),
            special_this: strings.intern_str("[this]"),
            special_new_target: strings.intern_str("[newTarget]"),
            special_super: strings.intern_str("[super]"),
            special_super_home: strings.intern_str("[superHome]"),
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
            arguments_tag: strings.intern_str("Arguments"),
            callee: strings.intern_str("callee"),
        }
    }
}

#[derive(Copy, Clone, Debug)]
pub struct Realm {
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
    pub typed_array_protos: [GcRef; 11],
    pub data_view_proto: GcRef,
    pub weakref_proto: GcRef,
    pub intl_locale_proto: GcRef,
    pub intl_collator_proto: GcRef,
    pub intl_numfmt_proto: GcRef,
    pub intl_dtfmt_proto: GcRef,
    pub intl_plural_proto: GcRef,
    pub intl_list_proto: GcRef,
    pub intl_rtf_proto: GcRef,
    pub intl_dn_proto: GcRef,
    pub intl_seg_proto: GcRef,
    pub intl_dur_proto: GcRef,
    pub temp_instant_proto: GcRef,
    pub temp_duration_proto: GcRef,
    pub temp_plain_date_proto: GcRef,
    pub temp_plain_time_proto: GcRef,
    pub temp_plain_dt_proto: GcRef,
    pub temp_plain_ym_proto: GcRef,
    pub temp_plain_md_proto: GcRef,
    pub temp_zdt_proto: GcRef,
    pub iterator_proto: GcRef,
    pub array_iterator_proto: GcRef,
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
}

impl Realm {
    pub fn push_roots(&self, out: &mut Vec<GcRef>) {
        out.extend_from_slice(&[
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
            self.intl_locale_proto,
            self.intl_collator_proto,
            self.intl_numfmt_proto,
            self.intl_dtfmt_proto,
            self.intl_plural_proto,
            self.intl_list_proto,
            self.intl_rtf_proto,
            self.intl_dn_proto,
            self.intl_seg_proto,
            self.intl_dur_proto,
            self.temp_instant_proto,
            self.temp_duration_proto,
            self.temp_plain_date_proto,
            self.temp_plain_time_proto,
            self.temp_plain_dt_proto,
            self.temp_plain_ym_proto,
            self.temp_plain_md_proto,
            self.temp_zdt_proto,
            self.iterator_proto,
            self.array_iterator_proto,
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
        ]);
        out.extend_from_slice(&self.typed_array_protos);
    }

    #[inline]
    pub fn typed_array_proto_for(&self, kind: TypedArrayKind) -> GcRef {
        self.typed_array_protos[kind as usize]
    }
}

// Builtin numeric IDs (leaf native functions)
pub const B_GLOBAL_IS_NAN: u16 = 1;
pub const B_GLOBAL_IS_FINITE: u16 = 2;
pub const B_GLOBAL_PARSE_INT: u16 = 3;
pub const B_GLOBAL_PARSE_FLOAT: u16 = 4;
pub const B_GLOBAL_EVAL: u16 = 5;

pub const B_OBJECT_CTOR: u16 = 10;
pub const B_OBJECT_KEYS: u16 = 11;
pub const B_OBJECT_VALUES: u16 = 12;
pub const B_OBJECT_ENTRIES: u16 = 13;
pub const B_OBJECT_ASSIGN: u16 = 14;
pub const B_OBJECT_CREATE: u16 = 15;
pub const B_OBJECT_GET_PROTO: u16 = 16;
pub const B_OBJECT_SET_PROTO: u16 = 17;
pub const B_OBJECT_HAS_OWN: u16 = 18;
pub const B_OBJECT_IS: u16 = 19;
pub const B_OBJECT_FREEZE: u16 = 20;
pub const B_OBJECT_DEFINE_PROP: u16 = 21;
pub const B_OBJECT_PROTO_HAS_OWN: u16 = 22;
pub const B_OBJECT_PROTO_TO_STRING: u16 = 23;
pub const B_OBJECT_PROTO_VALUE_OF: u16 = 162;
pub const B_PRIMITIVE_VALUE_OF: u16 = 163;
pub const B_FN_BIND: u16 = 164;
pub const B_FN_PROTO_TO_STRING: u16 = 165;
pub const B_DATE_CTOR: u16 = 166;
pub const B_DATE_VALUE_OF: u16 = 167;
pub const B_STRING_PROTO_TO_STRING: u16 = 168;
pub const B_BOOL_PROTO_TO_STRING: u16 = 169;
pub const B_ITER_SELF: u16 = 170;
pub const B_ITER_NEXT: u16 = 171;
pub const B_ARRAY_VALUES: u16 = 172;
pub const B_ARRAY_KEYS: u16 = 173;
pub const B_ARRAY_ENTRIES: u16 = 174;
pub const B_STRING_ITER: u16 = 175;
pub const B_MAP_ITER: u16 = 176;
pub const B_SET_ITER: u16 = 177;
pub const B_GEN_NEXT: u16 = 178;
pub const B_GEN_RETURN: u16 = 179;
pub const B_GEN_THROW: u16 = 180;
pub const B_REGEXP_CTOR: u16 = 181;
pub const B_REGEXP_TEST: u16 = 182;
pub const B_REGEXP_EXEC: u16 = 183;
pub const B_REGEXP_TO_STRING: u16 = 184;
pub const B_STRING_MATCH: u16 = 185;
pub const B_STRING_SEARCH: u16 = 186;
pub const B_REFLECT_HAS: u16 = 187;
pub const B_REFLECT_DELETE: u16 = 188;
pub const B_REFLECT_OWN_KEYS: u16 = 189;
pub const B_DEFAULT_CLASS_CTOR: u16 = 190;
pub const B_OBJECT_GET_OWN_PROP_DESC: u16 = 24;
pub const B_OBJECT_GET_OWN_PROP_NAMES: u16 = 25;
pub const B_OBJECT_GET_OWN_PROP_SYMS: u16 = 26;
pub const B_OBJECT_PREVENT_EXT: u16 = 27;
pub const B_OBJECT_IS_EXTENSIBLE: u16 = 28;
pub const B_OBJECT_IS_FROZEN: u16 = 29;

pub const B_FUNCTION_CTOR: u16 = 55;
pub const B_SYMBOL_CTOR: u16 = 56;
pub const B_SYMBOL_FOR: u16 = 57;
pub const B_SYMBOL_KEY_FOR: u16 = 58;
pub const B_SYMBOL_TO_STRING: u16 = 59;
pub const B_BIGINT_CTOR: u16 = 87;
pub const B_BIGINT_TO_STRING: u16 = 88;

pub const B_ARRAY_CTOR: u16 = 30;
pub const B_ARRAY_IS_ARRAY: u16 = 31;
pub const B_ARRAY_OF: u16 = 32;
pub const B_ARRAY_PUSH: u16 = 33;
pub const B_ARRAY_POP: u16 = 34;
pub const B_ARRAY_SHIFT: u16 = 35;
pub const B_ARRAY_UNSHIFT: u16 = 36;
pub const B_ARRAY_SLICE: u16 = 37;
pub const B_ARRAY_SPLICE: u16 = 38;
pub const B_ARRAY_CONCAT: u16 = 39;
pub const B_ARRAY_JOIN: u16 = 40;
pub const B_ARRAY_INDEX_OF: u16 = 41;
pub const B_ARRAY_INCLUDES: u16 = 42;
pub const B_ARRAY_REVERSE: u16 = 43;
pub const B_ARRAY_FILL: u16 = 44;

// VM-handled callback builtins (non-reentrant continuations in `vm.rs`)
pub const B_ARRAY_MAP: u16 = 45;
pub const B_ARRAY_FILTER: u16 = 46;
pub const B_ARRAY_REDUCE: u16 = 47;
pub const B_ARRAY_FOR_EACH: u16 = 48;
pub const B_ARRAY_SOME: u16 = 49;
pub const B_ARRAY_EVERY: u16 = 50;
pub const B_ARRAY_FIND: u16 = 51;
pub const B_ARRAY_FIND_INDEX: u16 = 52;
pub const B_FN_CALL: u16 = 53;
pub const B_FN_APPLY: u16 = 54;

pub const B_STRING_CTOR: u16 = 60;
pub const B_STRING_FROM_CHAR_CODE: u16 = 61;
pub const B_STRING_CHAR_AT: u16 = 62;
pub const B_STRING_CHAR_CODE_AT: u16 = 63;
pub const B_STRING_SLICE: u16 = 64;
pub const B_STRING_SUBSTRING: u16 = 65;
pub const B_STRING_INDEX_OF: u16 = 66;
pub const B_STRING_INCLUDES: u16 = 67;
pub const B_STRING_STARTS_WITH: u16 = 68;
pub const B_STRING_ENDS_WITH: u16 = 69;
pub const B_STRING_SPLIT: u16 = 70;
pub const B_STRING_TRIM: u16 = 71;
pub const B_STRING_TO_LOWER: u16 = 72;
pub const B_STRING_TO_UPPER: u16 = 73;
pub const B_STRING_REPEAT: u16 = 74;
pub const B_STRING_REPLACE: u16 = 75;

pub const B_NUMBER_CTOR: u16 = 80;
pub const B_NUMBER_IS_NAN: u16 = 81;
pub const B_NUMBER_IS_FINITE: u16 = 82;
pub const B_NUMBER_IS_INTEGER: u16 = 83;
pub const B_NUMBER_TO_FIXED: u16 = 84;
pub const B_NUMBER_TO_STRING: u16 = 85;
pub const B_BOOLEAN_CTOR: u16 = 86;

pub const B_MATH_ABS: u16 = 90;
pub const B_MATH_FLOOR: u16 = 91;
pub const B_MATH_CEIL: u16 = 92;
pub const B_MATH_ROUND: u16 = 93;
pub const B_MATH_TRUNC: u16 = 94;
pub const B_MATH_MAX: u16 = 95;
pub const B_MATH_MIN: u16 = 96;
pub const B_MATH_SQRT: u16 = 97;
pub const B_MATH_POW: u16 = 98;
pub const B_MATH_SIN: u16 = 99;
pub const B_MATH_COS: u16 = 100;
pub const B_MATH_TAN: u16 = 101;
pub const B_MATH_LOG: u16 = 102;
pub const B_MATH_EXP: u16 = 103;
pub const B_MATH_SIGN: u16 = 104;
pub const B_MATH_CLZ32: u16 = 105;
pub const B_MATH_IMUL: u16 = 106;

pub const B_ERROR_CTOR: u16 = 110;
pub const B_TYPE_ERROR_CTOR: u16 = 111;
pub const B_REF_ERROR_CTOR: u16 = 112;
pub const B_RANGE_ERROR_CTOR: u16 = 113;
pub const B_SYNTAX_ERROR_CTOR: u16 = 114;
pub const B_EVAL_ERROR_CTOR: u16 = 115;
pub const B_URI_ERROR_CTOR: u16 = 116;
pub const B_AGGREGATE_ERROR_CTOR: u16 = 117;

pub const B_MAP_CTOR: u16 = 120;
pub const B_MAP_GET: u16 = 121;
pub const B_MAP_SET: u16 = 122;
pub const B_MAP_HAS: u16 = 123;
pub const B_MAP_DELETE: u16 = 124;
pub const B_MAP_CLEAR: u16 = 125;

pub const B_SET_CTOR: u16 = 130;
pub const B_SET_ADD: u16 = 131;
pub const B_SET_HAS: u16 = 132;
pub const B_SET_DELETE: u16 = 133;
pub const B_SET_CLEAR: u16 = 134;

pub const B_WEAKMAP_CTOR: u16 = 140;
pub const B_WEAKMAP_GET: u16 = 141;
pub const B_WEAKMAP_SET: u16 = 142;
pub const B_WEAKMAP_HAS: u16 = 143;
pub const B_WEAKMAP_DELETE: u16 = 144;

pub const B_ARRAY_BUFFER_CTOR: u16 = 150;
pub const B_INT8_ARRAY_CTOR: u16 = 151;
pub const B_UINT8_ARRAY_CTOR: u16 = 152;
pub const B_UINT8_CLAMPED_ARRAY_CTOR: u16 = 156;
pub const B_INT16_ARRAY_CTOR: u16 = 157;
pub const B_UINT16_ARRAY_CTOR: u16 = 158;
pub const B_INT32_ARRAY_CTOR: u16 = 153;
pub const B_UINT32_ARRAY_CTOR: u16 = 154;
pub const B_FLOAT32_ARRAY_CTOR: u16 = 159;
pub const B_FLOAT64_ARRAY_CTOR: u16 = 155;
pub const B_BIGINT64_ARRAY_CTOR: u16 = 191;
pub const B_BIGUINT64_ARRAY_CTOR: u16 = 192;

pub const B_PROMISE_CTOR: u16 = 193;
pub const B_PROMISE_RESOLVE: u16 = 194;
pub const B_PROMISE_REJECT: u16 = 195;
pub const B_PROMISE_THEN: u16 = 196;
pub const B_PROMISE_CATCH: u16 = 197;
pub const B_PROMISE_FINALLY: u16 = 198;
pub const B_PROMISE_WITH_RESOLVERS: u16 = 199;
pub const B_PROMISE_ALL: u16 = 200;
pub const B_PROMISE_ALL_SETTLED: u16 = 201;
pub const B_PROMISE_RACE: u16 = 202;
pub const B_PROMISE_ANY: u16 = 203;

pub const B_DATE_NOW: u16 = 204;
pub const B_DATE_UTC: u16 = 205;
pub const B_DATE_PARSE: u16 = 206;
pub const B_DATE_TO_ISO_STRING: u16 = 207;
pub const B_DATE_TO_UTC_STRING: u16 = 208;
pub const B_DATE_GET_YEAR: u16 = 209;
pub const B_DATE_GET_MONTH: u16 = 210;
pub const B_DATE_GET_DATE: u16 = 211;
pub const B_DATE_GET_DAY: u16 = 212;
pub const B_DATE_GET_HOURS: u16 = 213;
pub const B_DATE_GET_MINUTES: u16 = 214;
pub const B_DATE_GET_SECONDS: u16 = 215;
pub const B_DATE_GET_MS: u16 = 216;
pub const B_DATE_GET_TZ_OFFSET: u16 = 217;
pub const B_DATE_SET_TIME: u16 = 218;

pub const B_PROXY_CTOR: u16 = 219;
pub const B_PROXY_REVOCABLE: u16 = 220;
pub const B_REFLECT_GET: u16 = 221;
pub const B_REFLECT_SET: u16 = 222;
pub const B_REFLECT_APPLY: u16 = 223;
pub const B_REFLECT_CONSTRUCT: u16 = 224;
pub const B_REFLECT_SET_PROTO: u16 = 225;
pub const B_REFLECT_PREVENT_EXT: u16 = 226;
pub const B_REFLECT_DEFINE_PROP: u16 = 227;
pub const B_OBJECT_SEAL: u16 = 228;
pub const B_OBJECT_IS_SEALED: u16 = 229;
pub const B_OBJECT_DEFINE_PROPS: u16 = 230;
pub const B_OBJECT_GET_OWN_PROP_DESCS: u16 = 231;
pub const B_OBJECT_FROM_ENTRIES: u16 = 232;
pub const B_OBJECT_PROTO_IS_PROTO_OF: u16 = 233;
pub const B_OBJECT_PROTO_PROP_IS_ENUM: u16 = 234;
pub const B_SUPPRESSED_ERROR_CTOR: u16 = 235;
pub const B_NUMBER_IS_SAFE_INTEGER: u16 = 236;
pub const B_NUMBER_TO_EXPONENTIAL: u16 = 237;
pub const B_NUMBER_TO_PRECISION: u16 = 238;
pub const B_MATH_ACOS: u16 = 239;
pub const B_MATH_ACOSH: u16 = 240;
pub const B_MATH_ASIN: u16 = 241;
pub const B_MATH_ASINH: u16 = 242;
pub const B_MATH_ATAN: u16 = 243;
pub const B_MATH_ATANH: u16 = 244;
pub const B_MATH_ATAN2: u16 = 245;
pub const B_MATH_CBRT: u16 = 246;
pub const B_MATH_COSH: u16 = 247;
pub const B_MATH_EXPM1: u16 = 248;
pub const B_MATH_FROUND: u16 = 249;
pub const B_MATH_HYPOT: u16 = 250;
pub const B_MATH_LOG1P: u16 = 251;
pub const B_MATH_LOG10: u16 = 252;
pub const B_MATH_LOG2: u16 = 253;
pub const B_MATH_SINH: u16 = 254;
pub const B_MATH_TANH: u16 = 255;
pub const B_MATH_RANDOM: u16 = 256;
pub const B_WEAKSET_CTOR: u16 = 257;
pub const B_WEAKSET_ADD: u16 = 258;
pub const B_WEAKSET_HAS: u16 = 259;
pub const B_WEAKSET_DELETE: u16 = 260;
pub const B_SET_UNION: u16 = 261;
pub const B_SET_INTERSECTION: u16 = 262;
pub const B_SET_DIFFERENCE: u16 = 263;
pub const B_SET_SYM_DIFF: u16 = 264;
pub const B_SET_IS_SUBSET: u16 = 265;
pub const B_SET_IS_SUPERSET: u16 = 266;
pub const B_SET_IS_DISJOINT: u16 = 267;
pub const B_MATH_F16ROUND: u16 = 268;
pub const B_ARRAY_FROM: u16 = 269;
pub const B_ARRAY_AT: u16 = 270;
pub const B_ARRAY_FLAT: u16 = 271;
pub const B_ARRAY_COPY_WITHIN: u16 = 272;
pub const B_ARRAY_TO_REVERSED: u16 = 273;
pub const B_ARRAY_TO_SPLICED: u16 = 274;
pub const B_ARRAY_WITH: u16 = 275;
pub const B_ARRAY_SORT: u16 = 276;
pub const B_ARRAY_LAST_INDEX_OF: u16 = 277;
pub const B_STRING_FROM_CODE_POINT: u16 = 278;
pub const B_STRING_AT: u16 = 279;
pub const B_STRING_CODE_POINT_AT: u16 = 280;
pub const B_STRING_CONCAT: u16 = 281;
pub const B_STRING_LAST_INDEX_OF: u16 = 282;
pub const B_STRING_PAD_START: u16 = 283;
pub const B_STRING_PAD_END: u16 = 284;
pub const B_STRING_REPLACE_ALL: u16 = 285;
pub const B_STRING_TRIM_START: u16 = 286;
pub const B_STRING_TRIM_END: u16 = 287;
pub const B_STRING_LOCALE_COMPARE: u16 = 288;
pub const B_ENCODE_URI: u16 = 289;
pub const B_DECODE_URI: u16 = 290;
pub const B_ENCODE_URI_COMP: u16 = 291;
pub const B_DECODE_URI_COMP: u16 = 292;
pub const B_WEAKREF_CTOR: u16 = 293;
pub const B_WEAKREF_DEREF: u16 = 294;
pub const B_BIGINT_AS_INT_N: u16 = 295;
pub const B_BIGINT_AS_UINT_N: u16 = 296;
pub const B_MATH_SUM_PRECISE: u16 = 297;
pub const B_MAP_SIZE_GET: u16 = 298;
pub const B_SET_SIZE_GET: u16 = 299;
pub const B_AB_BYTE_LENGTH_GET: u16 = 300;
pub const B_AB_SLICE: u16 = 301;
pub const B_AB_IS_VIEW: u16 = 302;
pub const B_TA_LENGTH_GET: u16 = 303;
pub const B_TA_BYTE_LENGTH_GET: u16 = 304;
pub const B_TA_BYTE_OFFSET_GET: u16 = 305;
pub const B_TA_BUFFER_GET: u16 = 306;
pub const B_TA_SUBARRAY: u16 = 307;
pub const B_TA_SLICE: u16 = 308;
pub const B_TA_FILL: u16 = 309;
pub const B_TA_SET: u16 = 310;
pub const B_RE_SOURCE_GET: u16 = 311;
pub const B_RE_FLAGS_GET: u16 = 312;
pub const B_RE_GLOBAL_GET: u16 = 313;
pub const B_RE_ICASE_GET: u16 = 314;
pub const B_RE_MULTILINE_GET: u16 = 315;
pub const B_RE_DOTALL_GET: u16 = 316;
pub const B_RE_UNICODE_GET: u16 = 317;
pub const B_RE_STICKY_GET: u16 = 318;
pub const B_DV_CTOR: u16 = 319;
pub const B_DV_BYTE_LENGTH_GET: u16 = 320;
pub const B_DV_BYTE_OFFSET_GET: u16 = 321;
pub const B_DV_BUFFER_GET: u16 = 322;
pub const B_DV_GET_I8: u16 = 323;
pub const B_DV_GET_U8: u16 = 324;
pub const B_DV_GET_I16: u16 = 325;
pub const B_DV_GET_U16: u16 = 326;
pub const B_DV_GET_I32: u16 = 327;
pub const B_DV_GET_U32: u16 = 328;
pub const B_DV_GET_F32: u16 = 329;
pub const B_DV_GET_F64: u16 = 330;
pub const B_DV_SET_I8: u16 = 331;
pub const B_DV_SET_U8: u16 = 332;
pub const B_DV_SET_I16: u16 = 333;
pub const B_DV_SET_U16: u16 = 334;
pub const B_DV_SET_I32: u16 = 335;
pub const B_DV_SET_U32: u16 = 336;
pub const B_DV_SET_F32: u16 = 337;
pub const B_DV_SET_F64: u16 = 338;
pub const B_AB_DETACHED_GET: u16 = 339;
pub const B_AB_TRANSFER: u16 = 340;
pub const B_ITERATOR_CTOR: u16 = 341;
pub const B_ITERATOR_FROM: u16 = 342;
pub const B_ITERATOR_TO_ARRAY: u16 = 343;
pub const B_DISP_STACK_CTOR: u16 = 344;
pub const B_DISP_STACK_USE: u16 = 345;
pub const B_DISP_STACK_DISPOSE: u16 = 346;
pub const B_DISP_STACK_MOVE: u16 = 347;
pub const B_DISP_STACK_DISPOSED_GET: u16 = 348;
pub const B_SAB_CTOR: u16 = 349;
pub const B_ATOMICS_LOAD: u16 = 350;
pub const B_ATOMICS_STORE: u16 = 351;
pub const B_ATOMICS_ADD: u16 = 352;
pub const B_ATOMICS_SUB: u16 = 353;
pub const B_ATOMICS_AND: u16 = 354;
pub const B_ATOMICS_OR: u16 = 355;
pub const B_ATOMICS_XOR: u16 = 356;
pub const B_ATOMICS_EXCHANGE: u16 = 357;
pub const B_ATOMICS_CMP_EXCHANGE: u16 = 358;
pub const B_ATOMICS_IS_LOCK_FREE: u16 = 359;
pub const B_ATOMICS_WAIT: u16 = 360;
pub const B_ATOMICS_NOTIFY: u16 = 361;
pub const B_FIN_REG_CTOR: u16 = 362;
pub const B_FIN_REG_NOOP: u16 = 363;
pub const B_INTL_GET_CANON_LOCALES: u16 = 364;
pub const B_INTL_SUPPORTED_VALUES_OF: u16 = 365;
pub const B_INTL_SUPPORTED_LOCALES_OF: u16 = 366;
pub const B_INTL_LOCALE_CTOR: u16 = 367;
pub const B_INTL_LOCALE_TO_STRING: u16 = 368;
pub const B_INTL_COLLATOR_CTOR: u16 = 369;
pub const B_INTL_COLLATOR_COMPARE: u16 = 370;
pub const B_INTL_NUMFMT_CTOR: u16 = 371;
pub const B_INTL_NUMFMT_FORMAT: u16 = 372;
pub const B_INTL_DTFMT_CTOR: u16 = 373;
pub const B_INTL_DTFMT_FORMAT: u16 = 374;
pub const B_INTL_PLURAL_CTOR: u16 = 375;
pub const B_INTL_PLURAL_SELECT: u16 = 376;
pub const B_INTL_LIST_CTOR: u16 = 377;
pub const B_INTL_LIST_FORMAT: u16 = 378;
pub const B_INTL_RTF_CTOR: u16 = 379;
pub const B_INTL_RTF_FORMAT: u16 = 380;
pub const B_INTL_DN_CTOR: u16 = 381;
pub const B_INTL_DN_OF: u16 = 382;
pub const B_INTL_SEG_CTOR: u16 = 383;
pub const B_INTL_SEG_SEGMENT: u16 = 384;
pub const B_INTL_DUR_CTOR: u16 = 385;
pub const B_INTL_DUR_FORMAT: u16 = 386;
pub const B_INTL_RESOLVED_OPTIONS: u16 = 387;
pub const B_TEMP_NOW_INSTANT: u16 = 388;
pub const B_TEMP_NOW_TZ: u16 = 389;
pub const B_TEMP_NOW_PLAIN_DATE: u16 = 390;
pub const B_TEMP_NOW_PLAIN_TIME: u16 = 391;
pub const B_TEMP_INSTANT_CTOR: u16 = 392;
pub const B_TEMP_INSTANT_FROM_MS: u16 = 393;
pub const B_TEMP_DURATION_CTOR: u16 = 394;
pub const B_TEMP_PLAIN_DATE_CTOR: u16 = 395;
pub const B_TEMP_PLAIN_DATE_FROM: u16 = 396;
pub const B_TEMP_PLAIN_DATE_TO_STR: u16 = 397;
pub const B_TEMP_PLAIN_TIME_CTOR: u16 = 398;
pub const B_TEMP_PLAIN_TIME_TO_STR: u16 = 399;
pub const B_TEMP_PLAIN_DT_CTOR: u16 = 400;
pub const B_TEMP_PLAIN_YM_CTOR: u16 = 401;
pub const B_TEMP_PLAIN_MD_CTOR: u16 = 402;
pub const B_TEMP_ZDT_CTOR: u16 = 403;
pub const B_TEMP_VALUE_OF: u16 = 404;
pub const B_TEMP_PLAIN_DATE_COMPARE: u16 = 405;
pub const B_TEMP_PLAIN_DATE_EQUALS: u16 = 406;
pub const B_TEMP_PLAIN_DT_TO_STR: u16 = 407;
pub const B_TEMP_DURATION_TO_STR: u16 = 408;
pub const B_TEMP_PLAIN_YM_TO_STR: u16 = 409;
pub const B_TEMP_PLAIN_MD_TO_STR: u16 = 410;
pub const B_THROW_TYPE_ERROR: u16 = 411;
// Internal stdlib-only VM bridge builtins (never exposed to user land / globalThis)
pub const B_VM_SET_BUILTIN_META: u16 = 412;
pub const B_VM_DEFINE_BUILTIN: u16 = 413;
pub const B_VM_DEFINE_ACCESSOR: u16 = 414;
pub const B_VM_DEFINE_ROOT_HOOK: u16 = 415;
pub const B_TYPED_ARRAY_BASE_CTOR: u16 = 416;
pub const B_TA_TO_STRING_TAG_GET: u16 = 417;
pub const B_AB_RESIZABLE_GET: u16 = 418;
pub const B_AB_MAX_BYTE_LENGTH_GET: u16 = 419;
pub const B_AB_RESIZE: u16 = 420;
pub const B_STRING_NORMALIZE: u16 = 421;
pub const B_DV_GET_BI64: u16 = 422;
pub const B_DV_GET_BU64: u16 = 423;
pub const B_DV_SET_BI64: u16 = 424;
pub const B_DV_SET_BU64: u16 = 425;
pub const B_ATOMICS_PAUSE: u16 = 426;
pub const B_GENERATOR_FUNCTION_CTOR: u16 = 427;
pub const B_ASYNC_FUNCTION_CTOR: u16 = 428;
pub const B_ASYNC_GENERATOR_FUNCTION_CTOR: u16 = 429;
pub const B_REFLECT_GET_PROTO: u16 = 430;
pub const B_SYMBOL_VALUE_OF: u16 = 431;
pub const B_SYMBOL_DESC_GET: u16 = 432;
pub const B_BIGINT_VALUE_OF: u16 = 433;
pub const B_VM_VALIDATE_TA: u16 = 434;
pub const B_FN_HAS_INSTANCE: u16 = 435;
pub const B_DV_GET_F16: u16 = 436;
pub const B_DV_SET_F16: u16 = 437;
pub const B_RE_HAS_INDICES_GET: u16 = 438;
pub const B_RE_UNICODE_SETS_GET: u16 = 439;
pub const B_VM_EVAL_DEFERRED_MOD: u16 = 440;
pub const B_VM_PROXY_INFO: u16 = 441;
pub const B_VM_IS_ERROR: u16 = 442;
pub const B_VM_MARK_ERROR: u16 = 443;
pub const B_VM_NEXT_PRESENT_INDEX: u16 = 444;
pub const B_VM_PREV_PRESENT_INDEX: u16 = 445;
pub const B_FUNCTION_PROTO: u16 = 446;
pub const B_VM_BOUND_TARGET: u16 = 447;
pub const B_SAB_BYTE_LENGTH_GET: u16 = 448;
pub const B_SAB_SLICE: u16 = 449;
pub const B_SAB_GROW: u16 = 450;
pub const B_MAP_KEYS: u16 = 451;
pub const B_MAP_VALUES: u16 = 452;
pub const B_ERROR_PROTO_TO_STRING: u16 = 453;
pub const B_VM_IS_MODULE_NS: u16 = 454;
pub const B_VM_MOD_INFO: u16 = 455;
pub const B_VM_MOD_SET_STATUS: u16 = 456;
pub const B_VM_EXEC_MOD_BODY: u16 = 457;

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
            | B_INTL_LOCALE_CTOR
            | B_INTL_COLLATOR_CTOR
            | B_INTL_NUMFMT_CTOR
            | B_INTL_DTFMT_CTOR
            | B_INTL_PLURAL_CTOR
            | B_INTL_LIST_CTOR
            | B_INTL_RTF_CTOR
            | B_INTL_DN_CTOR
            | B_INTL_SEG_CTOR
            | B_INTL_DUR_CTOR
            | B_TEMP_INSTANT_CTOR
            | B_TEMP_DURATION_CTOR
            | B_TEMP_PLAIN_DATE_CTOR
            | B_TEMP_PLAIN_TIME_CTOR
            | B_TEMP_PLAIN_DT_CTOR
            | B_TEMP_PLAIN_YM_CTOR
            | B_TEMP_PLAIN_MD_CTOR
            | B_TEMP_ZDT_CTOR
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
            | B_PROMISE_CTOR
            | B_PROXY_CTOR
            | B_DEFAULT_CLASS_CTOR
    )
}

pub const B_JSON_STRINGIFY: u16 = 160;
pub const B_JSON_PARSE: u16 = 161;

fn make_native_fn(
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
    let props = vec![
        (PropKey::Str(k_len), PropDesc::readonly(JsValue::from_i32(length as i32), false, true)),
        (PropKey::Str(k_name), PropDesc::readonly(JsValue::from_str(n), false, true)),
    ];
    heap.alloc(HeapObj::NativeFn(JsNativeFn {
        id,
        realm_id: 0,
        name: n,
        length,
        proto: Some(function_proto),
        props: Some(Box::new(props)),
    }))
}

fn def_method(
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

fn def_getter(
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

fn wire_ctor(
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
    let object_proto = heap.alloc(HeapObj::Object(JsObject::new(None)));
    let function_proto = make_native_fn(heap, strings, object_proto, B_FUNCTION_PROTO, "", 0);
    let array_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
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
    def_method(heap, strings, function_proto, promise_ctor, "resolve", B_PROMISE_RESOLVE, 1);
    def_method(heap, strings, function_proto, promise_ctor, "reject", B_PROMISE_REJECT, 1);
    def_method(heap, strings, function_proto, promise_ctor, "withResolvers", B_PROMISE_WITH_RESOLVERS, 0);
    def_method(heap, strings, function_proto, promise_ctor, "all", B_PROMISE_ALL, 1);
    def_method(heap, strings, function_proto, promise_ctor, "allSettled", B_PROMISE_ALL_SETTLED, 1);
    def_method(heap, strings, function_proto, promise_ctor, "race", B_PROMISE_RACE, 1);
    def_method(heap, strings, function_proto, promise_ctor, "any", B_PROMISE_ANY, 1);
    def_method(heap, strings, function_proto, promise_proto, "then", B_PROMISE_THEN, 2);
    def_method(heap, strings, function_proto, promise_proto, "catch", B_PROMISE_CATCH, 1);
    def_method(heap, strings, function_proto, promise_proto, "finally", B_PROMISE_FINALLY, 1);
    let s_promise_tag = strings.intern_str("Promise");
    heap.define_own_prop(promise_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_promise_tag), false, true));

    // RegExp & RegExp.prototype
    let regexp_ctor = make_native_fn(heap, strings, function_proto, B_REGEXP_CTOR, "RegExp", 2);
    wire_ctor(heap, wk, regexp_ctor, regexp_proto);
    def_method(heap, strings, function_proto, regexp_proto, "test", B_REGEXP_TEST, 1);
    def_method(heap, strings, function_proto, regexp_proto, "exec", B_REGEXP_EXEC, 1);
    def_method(heap, strings, function_proto, regexp_proto, "toString", B_REGEXP_TO_STRING, 0);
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
    heap.define_own_prop(iterator_proto, PropKey::Sym(SYM_ASYNC_ITERATOR), PropDesc::method(JsValue::from_obj(iter_self_fn), false));
    def_method(heap, strings, function_proto, array_iterator_proto, "next", B_ITER_NEXT, 0);
    let arr_iter_tag = strings.intern_str("Array Iterator");
    heap.define_own_prop(array_iterator_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(arr_iter_tag), false, true));
    def_method(heap, strings, function_proto, iterator_proto, "next", B_ITER_NEXT, 0);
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
    // Function.prototype[Symbol.hasInstance] is defined non-writable/non-configurable in stdlib.js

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
    def_method(heap, strings, function_proto, async_generator_proto, "next", B_GEN_NEXT, 1);
    def_method(heap, strings, function_proto, async_generator_proto, "return", B_GEN_RETURN, 1);
    def_method(heap, strings, function_proto, async_generator_proto, "throw", B_GEN_THROW, 1);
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
    let arr_iter_fn = make_native_fn(heap, strings, function_proto, B_ARRAY_VALUES, "values", 0);
    heap.define_own_prop(array_proto, PropKey::Sym(SYM_ITERATOR), PropDesc::method(JsValue::from_obj(arr_iter_fn), false));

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
        ("replace", B_STRING_REPLACE, 2),
        ("replaceAll", B_STRING_REPLACE_ALL, 2),
        ("match", B_STRING_MATCH, 1),
        ("search", B_STRING_SEARCH, 1),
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
    def_method(heap, strings, function_proto, number_proto, "valueOf", B_PRIMITIVE_VALUE_OF, 0);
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
    def_method(heap, strings, function_proto, boolean_proto, "valueOf", B_PRIMITIVE_VALUE_OF, 0);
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
    def_method(heap, strings, function_proto, date_proto, "toString", B_DATE_TO_UTC_STRING, 0);
    def_method(heap, strings, function_proto, date_proto, "toLocaleString", B_DATE_TO_UTC_STRING, 0);
    def_method(heap, strings, function_proto, date_proto, "getUTCFullYear", B_DATE_GET_YEAR, 0);
    def_method(heap, strings, function_proto, date_proto, "getFullYear", B_DATE_GET_YEAR, 0);
    def_method(heap, strings, function_proto, date_proto, "getUTCMonth", B_DATE_GET_MONTH, 0);
    def_method(heap, strings, function_proto, date_proto, "getMonth", B_DATE_GET_MONTH, 0);
    def_method(heap, strings, function_proto, date_proto, "getUTCDate", B_DATE_GET_DATE, 0);
    def_method(heap, strings, function_proto, date_proto, "getDate", B_DATE_GET_DATE, 0);
    def_method(heap, strings, function_proto, date_proto, "getUTCDay", B_DATE_GET_DAY, 0);
    def_method(heap, strings, function_proto, date_proto, "getDay", B_DATE_GET_DAY, 0);
    def_method(heap, strings, function_proto, date_proto, "getUTCHours", B_DATE_GET_HOURS, 0);
    def_method(heap, strings, function_proto, date_proto, "getHours", B_DATE_GET_HOURS, 0);
    def_method(heap, strings, function_proto, date_proto, "getUTCMinutes", B_DATE_GET_MINUTES, 0);
    def_method(heap, strings, function_proto, date_proto, "getMinutes", B_DATE_GET_MINUTES, 0);
    def_method(heap, strings, function_proto, date_proto, "getUTCSeconds", B_DATE_GET_SECONDS, 0);
    def_method(heap, strings, function_proto, date_proto, "getSeconds", B_DATE_GET_SECONDS, 0);
    def_method(heap, strings, function_proto, date_proto, "getUTCMilliseconds", B_DATE_GET_MS, 0);
    def_method(heap, strings, function_proto, date_proto, "getMilliseconds", B_DATE_GET_MS, 0);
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
    def_method(heap, strings, function_proto, array_buffer_proto, "transferToFixedLength", B_AB_TRANSFER, 0);
    let s_ab_tag = strings.intern_str("ArrayBuffer");
    heap.define_own_prop(array_buffer_proto, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(s_ab_tag), false, true));

    let sab_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let sab_ctor = make_native_fn(heap, strings, function_proto, B_SAB_CTOR, "SharedArrayBuffer", 1);
    wire_ctor(heap, wk, sab_ctor, sab_proto);
    def_getter(heap, strings, function_proto, sab_proto, "byteLength", B_SAB_BYTE_LENGTH_GET);
    def_getter(heap, strings, function_proto, sab_proto, "growable", B_AB_RESIZABLE_GET);
    def_getter(heap, strings, function_proto, sab_proto, "maxByteLength", B_AB_MAX_BYTE_LENGTH_GET);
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
    wire_ctor(heap, wk, adisp_stack_ctor, disp_stack_proto);
    heap.define_own_prop(disp_stack_proto, PropKey::Sym(SYM_ASYNC_DISPOSE), PropDesc::method(JsValue::from_obj(disp_fn), false));

    let fin_reg_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let fin_reg_ctor = make_native_fn(heap, strings, function_proto, B_FIN_REG_CTOR, "FinalizationRegistry", 1);
    wire_ctor(heap, wk, fin_reg_ctor, fin_reg_proto);
    def_method(heap, strings, function_proto, fin_reg_proto, "register", B_FIN_REG_NOOP, 2);
    def_method(heap, strings, function_proto, fin_reg_proto, "unregister", B_FIN_REG_NOOP, 1);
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
    let k_bpe = strings.intern_str("BYTES_PER_ELEMENT");
    let mut typed_array_protos = [typed_array_proto; 11];
    for (idx, (c, bpe)) in [
        (i8_ctor, 1), (u8_ctor, 1), (u8c_ctor, 1),
        (i16_ctor, 2), (u16_ctor, 2),
        (i32_ctor, 4), (u32_ctor, 4), (f32_ctor, 4),
        (f64_ctor, 8), (bi64_ctor, 8), (bu64_ctor, 8),
    ].into_iter().enumerate() {
        let sub_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(typed_array_proto))));
        typed_array_protos[idx] = sub_proto;
        wire_ctor(heap, wk, c, sub_proto);
        heap.define_own_str_prop(c, k_bpe, PropDesc::readonly(JsValue::from_i32(bpe), false, false));
        heap.define_own_str_prop(sub_proto, k_bpe, PropDesc::readonly(JsValue::from_i32(bpe), false, false));
    }

    // Symbol.species accessors (`get [Symbol.species]() { return this }`)
    for c in [map_ctor, set_ctor, array_ctor, promise_ctor, regexp_ctor, ab_ctor, typed_array_ctor] {
        let getter = make_native_fn(heap, strings, function_proto, B_ITER_SELF, "get [Symbol.species]", 0);
        heap.define_own_prop(
            c,
            PropKey::Sym(SYM_SPECIES),
            PropDesc { kind: PropKind::Accessor { get: Some(getter), set: None }, enumerable: false, configurable: true },
        );
    }

    // Intl (ECMA-402)
    let intl_obj = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let intl_tag = strings.intern_str("Intl");
    heap.define_own_prop(intl_obj, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(intl_tag), false, true));
    def_method(heap, strings, function_proto, intl_obj, "getCanonicalLocales", B_INTL_GET_CANON_LOCALES, 1);
    def_method(heap, strings, function_proto, intl_obj, "supportedValuesOf", B_INTL_SUPPORTED_VALUES_OF, 1);

    let intl_locale_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let intl_locale_ctor = make_native_fn(heap, strings, function_proto, B_INTL_LOCALE_CTOR, "Locale", 1);
    wire_ctor(heap, wk, intl_locale_ctor, intl_locale_proto);
    def_method(heap, strings, function_proto, intl_locale_proto, "toString", B_INTL_LOCALE_TO_STRING, 0);
    def_method(heap, strings, function_proto, intl_locale_proto, "maximize", B_ITER_SELF, 0);
    def_method(heap, strings, function_proto, intl_locale_proto, "minimize", B_ITER_SELF, 0);
    let k_loc = strings.intern_str("Locale");
    heap.define_own_str_prop(intl_obj, k_loc, PropDesc::method(JsValue::from_obj(intl_locale_ctor), false));

    let intl_collator_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let intl_numfmt_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let intl_dtfmt_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let intl_plural_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let intl_list_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let intl_rtf_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let intl_dn_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let intl_seg_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let intl_dur_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    for (name, ctor_id, proto, main_method, main_id, main_len) in [
        ("Collator", B_INTL_COLLATOR_CTOR, intl_collator_proto, "compare", B_INTL_COLLATOR_COMPARE, 2),
        ("NumberFormat", B_INTL_NUMFMT_CTOR, intl_numfmt_proto, "format", B_INTL_NUMFMT_FORMAT, 1),
        ("DateTimeFormat", B_INTL_DTFMT_CTOR, intl_dtfmt_proto, "format", B_INTL_DTFMT_FORMAT, 1),
        ("PluralRules", B_INTL_PLURAL_CTOR, intl_plural_proto, "select", B_INTL_PLURAL_SELECT, 1),
        ("ListFormat", B_INTL_LIST_CTOR, intl_list_proto, "format", B_INTL_LIST_FORMAT, 1),
        ("RelativeTimeFormat", B_INTL_RTF_CTOR, intl_rtf_proto, "format", B_INTL_RTF_FORMAT, 2),
        ("DisplayNames", B_INTL_DN_CTOR, intl_dn_proto, "of", B_INTL_DN_OF, 1),
        ("Segmenter", B_INTL_SEG_CTOR, intl_seg_proto, "segment", B_INTL_SEG_SEGMENT, 1),
        ("DurationFormat", B_INTL_DUR_CTOR, intl_dur_proto, "format", B_INTL_DUR_FORMAT, 1),
    ] {
        let ctor = make_native_fn(heap, strings, function_proto, ctor_id, name, 0);
        wire_ctor(heap, wk, ctor, proto);
        def_method(heap, strings, function_proto, ctor, "supportedLocalesOf", B_INTL_SUPPORTED_LOCALES_OF, 1);
        def_method(heap, strings, function_proto, proto, "resolvedOptions", B_INTL_RESOLVED_OPTIONS, 0);
        def_method(heap, strings, function_proto, proto, main_method, main_id, main_len);
        let kn = strings.intern_str(name);
        heap.define_own_str_prop(intl_obj, kn, PropDesc::method(JsValue::from_obj(ctor), false));
    }

    // Temporal (ES2026)
    let temporal_obj = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let temp_tag = strings.intern_str("Temporal");
    heap.define_own_prop(temporal_obj, PropKey::Sym(SYM_TO_STRING_TAG), PropDesc::readonly(JsValue::from_str(temp_tag), false, true));

    let temp_now_obj = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    def_method(heap, strings, function_proto, temp_now_obj, "instant", B_TEMP_NOW_INSTANT, 0);
    def_method(heap, strings, function_proto, temp_now_obj, "timeZoneId", B_TEMP_NOW_TZ, 0);
    def_method(heap, strings, function_proto, temp_now_obj, "plainDateISO", B_TEMP_NOW_PLAIN_DATE, 0);
    def_method(heap, strings, function_proto, temp_now_obj, "plainTimeISO", B_TEMP_NOW_PLAIN_TIME, 0);
    let k_now = strings.intern_str("Now");
    heap.define_own_str_prop(temporal_obj, k_now, PropDesc::method(JsValue::from_obj(temp_now_obj), false));

    let temp_instant_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let temp_duration_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let temp_plain_date_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let temp_plain_time_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let temp_plain_dt_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let temp_plain_ym_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let temp_plain_md_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    let temp_zdt_proto = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));

    let temp_instant_ctor = make_native_fn(heap, strings, function_proto, B_TEMP_INSTANT_CTOR, "Instant", 1);
    wire_ctor(heap, wk, temp_instant_ctor, temp_instant_proto);
    def_method(heap, strings, function_proto, temp_instant_ctor, "fromEpochMilliseconds", B_TEMP_INSTANT_FROM_MS, 1);
    def_method(heap, strings, function_proto, temp_instant_proto, "valueOf", B_TEMP_VALUE_OF, 0);

    let temp_duration_ctor = make_native_fn(heap, strings, function_proto, B_TEMP_DURATION_CTOR, "Duration", 0);
    wire_ctor(heap, wk, temp_duration_ctor, temp_duration_proto);
    def_method(heap, strings, function_proto, temp_duration_proto, "toString", B_TEMP_DURATION_TO_STR, 0);
    def_method(heap, strings, function_proto, temp_duration_proto, "toJSON", B_TEMP_DURATION_TO_STR, 0);
    def_method(heap, strings, function_proto, temp_duration_proto, "valueOf", B_TEMP_VALUE_OF, 0);

    let temp_plain_date_ctor = make_native_fn(heap, strings, function_proto, B_TEMP_PLAIN_DATE_CTOR, "PlainDate", 3);
    wire_ctor(heap, wk, temp_plain_date_ctor, temp_plain_date_proto);
    def_method(heap, strings, function_proto, temp_plain_date_ctor, "from", B_TEMP_PLAIN_DATE_FROM, 1);
    def_method(heap, strings, function_proto, temp_plain_date_ctor, "compare", B_TEMP_PLAIN_DATE_COMPARE, 2);
    def_method(heap, strings, function_proto, temp_plain_date_proto, "equals", B_TEMP_PLAIN_DATE_EQUALS, 1);
    def_method(heap, strings, function_proto, temp_plain_date_proto, "toString", B_TEMP_PLAIN_DATE_TO_STR, 0);
    def_method(heap, strings, function_proto, temp_plain_date_proto, "toJSON", B_TEMP_PLAIN_DATE_TO_STR, 0);
    def_method(heap, strings, function_proto, temp_plain_date_proto, "valueOf", B_TEMP_VALUE_OF, 0);

    let temp_plain_time_ctor = make_native_fn(heap, strings, function_proto, B_TEMP_PLAIN_TIME_CTOR, "PlainTime", 0);
    wire_ctor(heap, wk, temp_plain_time_ctor, temp_plain_time_proto);
    def_method(heap, strings, function_proto, temp_plain_time_proto, "toString", B_TEMP_PLAIN_TIME_TO_STR, 0);
    def_method(heap, strings, function_proto, temp_plain_time_proto, "toJSON", B_TEMP_PLAIN_TIME_TO_STR, 0);
    def_method(heap, strings, function_proto, temp_plain_time_proto, "valueOf", B_TEMP_VALUE_OF, 0);

    let temp_plain_dt_ctor = make_native_fn(heap, strings, function_proto, B_TEMP_PLAIN_DT_CTOR, "PlainDateTime", 3);
    wire_ctor(heap, wk, temp_plain_dt_ctor, temp_plain_dt_proto);
    def_method(heap, strings, function_proto, temp_plain_dt_proto, "toString", B_TEMP_PLAIN_DT_TO_STR, 0);
    def_method(heap, strings, function_proto, temp_plain_dt_proto, "toJSON", B_TEMP_PLAIN_DT_TO_STR, 0);
    def_method(heap, strings, function_proto, temp_plain_dt_proto, "valueOf", B_TEMP_VALUE_OF, 0);

    let temp_plain_ym_ctor = make_native_fn(heap, strings, function_proto, B_TEMP_PLAIN_YM_CTOR, "PlainYearMonth", 2);
    wire_ctor(heap, wk, temp_plain_ym_ctor, temp_plain_ym_proto);
    def_method(heap, strings, function_proto, temp_plain_ym_proto, "toString", B_TEMP_PLAIN_YM_TO_STR, 0);
    def_method(heap, strings, function_proto, temp_plain_ym_proto, "toJSON", B_TEMP_PLAIN_YM_TO_STR, 0);
    def_method(heap, strings, function_proto, temp_plain_ym_proto, "valueOf", B_TEMP_VALUE_OF, 0);

    let temp_plain_md_ctor = make_native_fn(heap, strings, function_proto, B_TEMP_PLAIN_MD_CTOR, "PlainMonthDay", 2);
    wire_ctor(heap, wk, temp_plain_md_ctor, temp_plain_md_proto);
    def_method(heap, strings, function_proto, temp_plain_md_proto, "toString", B_TEMP_PLAIN_MD_TO_STR, 0);
    def_method(heap, strings, function_proto, temp_plain_md_proto, "toJSON", B_TEMP_PLAIN_MD_TO_STR, 0);
    def_method(heap, strings, function_proto, temp_plain_md_proto, "valueOf", B_TEMP_VALUE_OF, 0);

    let temp_zdt_ctor = make_native_fn(heap, strings, function_proto, B_TEMP_ZDT_CTOR, "ZonedDateTime", 2);
    wire_ctor(heap, wk, temp_zdt_ctor, temp_zdt_proto);
    def_method(heap, strings, function_proto, temp_zdt_proto, "valueOf", B_TEMP_VALUE_OF, 0);

    for (name, c) in [
        ("Instant", temp_instant_ctor),
        ("Duration", temp_duration_ctor),
        ("PlainDate", temp_plain_date_ctor),
        ("PlainTime", temp_plain_time_ctor),
        ("PlainDateTime", temp_plain_dt_ctor),
        ("PlainYearMonth", temp_plain_ym_ctor),
        ("PlainMonthDay", temp_plain_md_ctor),
        ("ZonedDateTime", temp_zdt_ctor),
    ] {
        let kn = strings.intern_str(name);
        heap.define_own_str_prop(temporal_obj, kn, PropDesc::method(JsValue::from_obj(c), false));
    }

    // %ThrowTypeError% + Function.prototype.{caller, arguments}
    let throw_type_error = make_native_fn(heap, strings, function_proto, B_THROW_TYPE_ERROR, "", 0);
    heap.define_own_str_prop(throw_type_error, wk.length, PropDesc::readonly(JsValue::from_i32(0), false, false));
    heap.define_own_str_prop(throw_type_error, wk.name, PropDesc::readonly(JsValue::from_str(wk.empty), false, false));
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
        ("Intl", JsValue::from_obj(intl_obj)),
        ("Temporal", JsValue::from_obj(temporal_obj)),
        ("encodeURI", JsValue::from_obj(encode_uri_fn)),
        ("decodeURI", JsValue::from_obj(decode_uri_fn)),
        ("encodeURIComponent", JsValue::from_obj(encode_uric_fn)),
        ("decodeURIComponent", JsValue::from_obj(decode_uric_fn)),
    ] {
        let k = strings.intern_str(name);
        heap.define_own_str_prop(global_obj, k, PropDesc::method(val, false));
    }
    Realm {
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
        intl_locale_proto,
        intl_collator_proto,
        intl_numfmt_proto,
        intl_dtfmt_proto,
        intl_plural_proto,
        intl_list_proto,
        intl_rtf_proto,
        intl_dn_proto,
        intl_seg_proto,
        intl_dur_proto,
        temp_instant_proto,
        temp_duration_proto,
        temp_plain_date_proto,
        temp_plain_time_proto,
        temp_plain_dt_proto,
        temp_plain_ym_proto,
        temp_plain_md_proto,
        temp_zdt_proto,
        iterator_proto,
        array_iterator_proto,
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
    }
}

fn lookup_data_prop_chain(heap: &Heap, start: GcRef, key: PropKey) -> Option<JsValue> {
    let mut cur = Some(start);
    let mut guard = 0;
    while let Some(r) = cur {
        if guard > 32 { break; }
        guard += 1;
        if let Some(props) = heap.own_props(r) {
            if let Some(d) = prop_list_get(props, key) {
                if let PropKind::Data { value, .. } = d.kind {
                    return Some(value);
                }
            }
        }
        cur = heap.proto_of(r);
    }
    None
}

/// Convert any `JsValue` to its ES262 `String` representation (leaf, non-reentrant).
pub fn value_to_string(
    v: JsValue,
    heap: &Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
) -> StrRef {
    if v.is_str() {
        return v.as_str_unchecked();
    }
    if v.is_int32() {
        let s = v.as_i32_unchecked().to_string();
        return strings.intern_str(&s);
    }
    if v.is_f64() {
        let s = js_number_to_string(v.as_f64_unchecked());
        return strings.intern_str(&s);
    }
    if v.is_bool() {
        return if v.as_bool_unchecked() { wk.str_true } else { wk.str_false };
    }
    if v.is_null() {
        return wk.str_null;
    }
    if v.is_undefined() || v.is_empty() {
        return wk.str_undefined;
    }
    if let Some(br) = v.as_bigint() {
        if let HeapObj::BigInt(bi) = heap.get(br) {
            let s = bi.to_decimal_string();
            return strings.intern_str(&s);
        }
    }
    if v.is_sym() {
        return strings.intern_str("Symbol()");
    }
    if let Some(r) = v.as_obj() {
        match heap.get(r) {
            HeapObj::Array(arr) => {
                let elems = arr.elements.clone();
                let mut out = String::new();
                for (i, elem) in elems.into_iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    if !elem.is_nullish() {
                        let s = value_to_string(elem, heap, strings, wk);
                        out.push_str(&strings.get(s).to_rust_string());
                    }
                }
                return strings.intern_str(&out);
            }
            HeapObj::Object(o) => {
                if let Some(pv) = o.primitive {
                    return value_to_string(pv, heap, strings, wk);
                }
                // Error objects (including Test262Error which only defines `.message`)
                if let Some(mv) = lookup_data_prop_chain(heap, r, PropKey::Str(wk.message)) {
                    let nstr = if let Some(nv) = lookup_data_prop_chain(heap, r, PropKey::Str(wk.name)) {
                        let ns = value_to_string(nv, heap, strings, wk);
                        strings.get(ns).to_rust_string()
                    } else if let Some(cv) = lookup_data_prop_chain(heap, r, PropKey::Str(wk.constructor)) {
                        if let Some(cr) = cv.as_obj() {
                            match heap.get(cr) {
                                HeapObj::Fn(f) if !strings.get(f.name).is_empty() => strings.get(f.name).to_rust_string(),
                                HeapObj::NativeFn(nf) if !strings.get(nf.name).is_empty() => strings.get(nf.name).to_rust_string(),
                                _ => "Error".to_string(),
                            }
                        } else {
                            "Error".to_string()
                        }
                    } else {
                        "Error".to_string()
                    };
                    let ms = value_to_string(mv, heap, strings, wk);
                    let mstr = strings.get(ms).to_rust_string();
                    let full = if mstr.is_empty() { nstr } else { format!("{nstr}: {mstr}") };
                    return strings.intern_str(&full);
                }
                return wk.str_object_object;
            }
            _ => return wk.str_object_object,
        }
    }
    wk.str_undefined
}

pub fn value_to_f64(v: JsValue, strings: &StringPool) -> f64 {
    if v.is_int32() {
        v.as_i32_unchecked() as f64
    } else if v.is_f64() {
        v.as_f64_unchecked()
    } else if v.is_bool() {
        if v.as_bool_unchecked() { 1.0 } else { 0.0 }
    } else if v.is_null() {
        0.0
    } else if v.is_str() {
        let s = strings.get(v.as_str_unchecked()).to_rust_string();
        js_string_to_number(&s)
    } else {
        f64::NAN
    }
}

pub fn make_error_obj(
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    proto: GcRef,
    name: &str,
    msg: &str,
) -> JsValue {
    let mut obj = JsObject::new(Some(proto));
    obj.is_error = true;
    let ns = strings.intern_str(name);
    let ms = strings.intern_str(msg);
    prop_list_define(&mut obj.props, PropKey::Str(wk.name), PropDesc::method(JsValue::from_str(ns), false));
    prop_list_define(&mut obj.props, PropKey::Str(wk.message), PropDesc::method(JsValue::from_str(ms), false));
    JsValue::from_obj(heap.alloc(HeapObj::Object(obj)))
}

fn same_value_zero(a: JsValue, b: JsValue) -> bool {
    if a.is_number() && b.is_number() {
        let af = a.to_f64();
        let bf = b.to_f64();
        (af.is_nan() && bf.is_nan()) || af == bf
    } else {
        a.0 == b.0
    }
}

fn resolve_slice_index(idx: i64, len: usize) -> usize {
    if idx < 0 {
        (len as i64 + idx).max(0) as usize
    } else {
        (idx as usize).min(len)
    }
}

/// Execute a leaf native builtin. Returns `Ok(return_value)` or `Err(thrown_js_error)`.
pub fn call_leaf_builtin(
    id: u16,
    this_val: JsValue,
    args: &[JsValue],
    heap: &mut Heap,
    strings: &mut StringPool,
    symbols: &mut SymbolTable,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let arg = |i: usize| args.get(i).copied().unwrap_or(JsValue::UNDEFINED);
    if matches!(
        id,
        B_STRING_CHAR_AT
            | B_STRING_CHAR_CODE_AT
            | B_STRING_SLICE
            | B_STRING_SUBSTRING
            | B_STRING_INDEX_OF
            | B_STRING_LAST_INDEX_OF
            | B_STRING_INCLUDES
            | B_STRING_STARTS_WITH
            | B_STRING_ENDS_WITH
            | B_STRING_SPLIT
            | B_STRING_TRIM
            | B_STRING_TRIM_START
            | B_STRING_TRIM_END
            | B_STRING_TO_LOWER
            | B_STRING_TO_UPPER
            | B_STRING_REPEAT
            | B_STRING_REPLACE
            | B_STRING_REPLACE_ALL
            | B_STRING_PAD_START
            | B_STRING_PAD_END
            | B_STRING_CODE_POINT_AT
            | B_STRING_AT
            | B_STRING_CONCAT
            | B_STRING_MATCH
            | B_STRING_SEARCH
            | B_STRING_NORMALIZE
            | B_STRING_LOCALE_COMPARE
    ) && this_val.is_nullish()
    {
        return Err(make_error_obj(
            heap,
            strings,
            wk,
            realm.type_error_proto,
            "TypeError",
            "String.prototype method called on null or undefined",
        ));
    }

    match id {
        B_GLOBAL_IS_NAN => Ok(JsValue::from_bool(value_to_f64(arg(0), strings).is_nan())),
        B_GLOBAL_IS_FINITE => Ok(JsValue::from_bool(value_to_f64(arg(0), strings).is_finite())),
        B_GLOBAL_PARSE_FLOAT => {
            let sr = value_to_string(arg(0), heap, strings, wk);
            let s = strings.get(sr).to_rust_string();
            let t = s.trim_start();
            // Parse longest valid numeric prefix
            let mut end = 0;
            let bytes = t.as_bytes();
            if end < bytes.len() && (bytes[end] == b'+' || bytes[end] == b'-') {
                end += 1;
            }
            if t[end..].starts_with("Infinity") {
                return Ok(JsValue::from_f64(if t.starts_with('-') { f64::NEG_INFINITY } else { f64::INFINITY }));
            }
            let mut has_digit = false;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                has_digit = true;
                end += 1;
            }
            if end < bytes.len() && bytes[end] == b'.' {
                end += 1;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    has_digit = true;
                    end += 1;
                }
            }
            if has_digit && end < bytes.len() && (bytes[end] == b'e' || bytes[end] == b'E') {
                let exp_start = end;
                end += 1;
                if end < bytes.len() && (bytes[end] == b'+' || bytes[end] == b'-') {
                    end += 1;
                }
                let mut exp_digits = false;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    exp_digits = true;
                    end += 1;
                }
                if !exp_digits {
                    end = exp_start;
                }
            }
            if !has_digit {
                Ok(JsValue::NAN)
            } else {
                Ok(JsValue::from_number(t[..end].parse::<f64>().unwrap_or(f64::NAN)))
            }
        }
        B_GLOBAL_PARSE_INT => {
            let sr = value_to_string(arg(0), heap, strings, wk);
            let s = strings.get(sr).to_rust_string();
            let mut t = s.trim_start();
            let mut sign = 1.0f64;
            if let Some(rest) = t.strip_prefix('-') {
                sign = -1.0;
                t = rest;
            } else if let Some(rest) = t.strip_prefix('+') {
                t = rest;
            }
            let mut radix = if args.len() >= 2 && !arg(1).is_undefined() {
                to_int32_f64(value_to_f64(arg(1), strings))
            } else {
                0
            };
            if radix == 0 {
                if t.starts_with("0x") || t.starts_with("0X") {
                    radix = 16;
                    t = &t[2..];
                } else {
                    radix = 10;
                }
            } else if radix == 16 && (t.starts_with("0x") || t.starts_with("0X")) {
                t = &t[2..];
            }
            if !(2..=36).contains(&radix) {
                return Ok(JsValue::NAN);
            }
            let r = radix as u32;
            let mut acc = 0.0f64;
            let mut any = false;
            for ch in t.chars() {
                if let Some(d) = ch.to_digit(r) {
                    acc = acc * (r as f64) + (d as f64);
                    any = true;
                } else {
                    break;
                }
            }
            if !any {
                Ok(JsValue::NAN)
            } else {
                Ok(JsValue::from_number(sign * acc))
            }
        }

        // --- Object ---
        B_OBJECT_CTOR => {
            let v = arg(0);
            if v.is_obj() {
                Ok(v)
            } else if v.is_nullish() {
                Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(JsObject::new(Some(realm.object_proto))))))
            } else {
                let proto = if v.is_number() {
                    realm.number_proto
                } else if v.is_str() {
                    realm.string_proto
                } else if v.is_bool() {
                    realm.boolean_proto
                } else if v.is_sym() {
                    realm.symbol_proto
                } else if v.is_bigint() {
                    realm.bigint_proto
                } else {
                    realm.object_proto
                };
                let mut obj = JsObject::new_boxed(Some(proto), v);
                if v.is_str() {
                    let sr = v.as_str_unchecked();
                    let units = strings.get(sr).to_utf16();
                    let len = units.len();
                    for (i, &u) in units.iter().enumerate() {
                        let k = PropKey::Str(strings.intern_str(&i.to_string()));
                        let ch = strings.intern_utf16(&[u]);
                        prop_list_define(&mut obj.props, k, PropDesc {
                            kind: PropKind::Data { value: JsValue::from_str(ch), writable: false },
                            enumerable: true,
                            configurable: false,
                        });
                    }
                    prop_list_define(&mut obj.props, PropKey::Str(wk.length), PropDesc {
                        kind: PropKind::Data { value: JsValue::from_number(len as f64), writable: false },
                        enumerable: false,
                        configurable: false,
                    });
                }
                Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
            }
        }
        B_OBJECT_PROTO_VALUE_OF => Ok(this_val),
        B_PRIMITIVE_VALUE_OF => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    if let Some(pv) = o.primitive {
                        return Ok(pv);
                    }
                }
            }
            Ok(this_val)
        }
        B_STRING_PROTO_TO_STRING => {
            let pv = if let Some(r) = this_val.as_obj() {
                match heap.get(r) {
                    HeapObj::Object(o) => o.primitive.unwrap_or(this_val),
                    _ => this_val,
                }
            } else {
                this_val
            };
            Ok(JsValue::from_str(value_to_string(pv, heap, strings, wk)))
        }
        B_BOOL_PROTO_TO_STRING => {
            let pv = if let Some(r) = this_val.as_obj() {
                match heap.get(r) {
                    HeapObj::Object(o) => o.primitive.unwrap_or(this_val),
                    _ => this_val,
                }
            } else {
                this_val
            };
            Ok(JsValue::from_str(value_to_string(pv, heap, strings, wk)))
        }
        B_FN_PROTO_TO_STRING => {
            let s = if let Some(r) = this_val.as_obj() {
                match heap.get(r) {
                    HeapObj::Fn(f) => {
                        format!("function {}() {{ [native code] }}", strings.get(f.name).to_rust_string())
                    }
                    HeapObj::NativeFn(nf) => {
                        format!("function {}() {{ [native code] }}", strings.get(nf.name).to_rust_string())
                    }
                    HeapObj::BoundFn(_) | HeapObj::PromiseResolver(_) | HeapObj::AutoAccessorFn(_) => {
                        "function () { [native code] }".to_string()
                    }
                    HeapObj::Proxy(_) => {
                        let mut cur = r;
                        let mut callable = false;
                        for _ in 0..64 {
                            match heap.get(cur) {
                                HeapObj::Proxy(px) => cur = px.target,
                                HeapObj::Fn(_) | HeapObj::NativeFn(_) | HeapObj::BoundFn(_) | HeapObj::PromiseResolver(_) | HeapObj::AutoAccessorFn(_) => {
                                    callable = true;
                                    break;
                                }
                                _ => break,
                            }
                        }
                        if callable {
                            "function () { [native code] }".to_string()
                        } else {
                            return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Function.prototype.toString requires a function"));
                        }
                    }
                    _ => return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Function.prototype.toString requires a function")),
                }
            } else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Function.prototype.toString requires a function"));
            };
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_FN_BIND => {
            let Some(tr) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Bind must be called on a function"));
            };
            let bound_this = arg(0);
            let bound_args = if args.len() > 1 { args[1..].to_vec() } else { Vec::new() };
            let target_proto = heap.proto_of(tr).or(Some(realm.function_proto));
            let target_len = match heap.get(tr) {
                HeapObj::Fn(f) => f.length as i64,
                HeapObj::NativeFn(nf) => nf.length as i64,
                _ => lookup_data_prop_chain(heap, tr, PropKey::Str(wk.length))
                    .map(|v| value_to_f64(v, strings) as i64)
                    .unwrap_or(0),
            };
            let bound_len = (target_len - bound_args.len() as i64).max(0) as i32;
            let target_name = match heap.get(tr) {
                HeapObj::Fn(f) => strings.get(f.name).to_rust_string(),
                HeapObj::NativeFn(nf) => strings.get(nf.name).to_rust_string(),
                _ => lookup_data_prop_chain(heap, tr, PropKey::Str(wk.name))
                    .and_then(|v| v.as_str())
                    .map(|sr| strings.get(sr).to_rust_string())
                    .unwrap_or_default(),
            };
            let bound_name = strings.intern_str(&format!("bound {target_name}"));
            let mut bprops = Vec::with_capacity(2);
            prop_list_define(&mut bprops, PropKey::Str(wk.length), PropDesc::readonly(JsValue::from_i32(bound_len), false, true));
            prop_list_define(&mut bprops, PropKey::Str(wk.name), PropDesc::readonly(JsValue::from_str(bound_name), false, true));
            let bf = heap.alloc(HeapObj::BoundFn(JsBoundFn {
                target: tr,
                bound_this,
                bound_args,
                proto: target_proto,
                props: Some(Box::new(bprops)),
            }));
            Ok(JsValue::from_obj(bf))
        }
        B_DATE_CTOR => {
            let ms = if args.is_empty() {
                0.0
            } else if args.len() == 1 {
                if let Some(sr) = arg(0).as_str() {
                    let s = strings.get(sr).to_rust_string();
                    parse_date_string(&s)
                } else {
                    time_clip(value_to_f64(arg(0), strings))
                }
            } else {
                make_date_from_args(args, strings)
            };
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(JsObject::new_boxed(
                Some(realm.date_proto),
                JsValue::from_number(ms),
            )))))
        }
        B_DATE_NOW => Ok(JsValue::from_number(0.0)),
        B_DATE_UTC => Ok(JsValue::from_number(make_date_from_args(args, strings))),
        B_DATE_PARSE => {
            let sr = value_to_string(arg(0), heap, strings, wk);
            let s = strings.get(sr).to_rust_string();
            Ok(JsValue::from_number(parse_date_string(&s)))
        }
        B_DATE_VALUE_OF => {
            let ms = date_this_ms(this_val, heap, strings, wk, realm)?;
            Ok(JsValue::from_number(ms))
        }
        B_DATE_SET_TIME => {
            let ms = time_clip(value_to_f64(arg(0), strings));
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Object(o) = heap.get_mut(r) {
                    if o.primitive.is_some() {
                        o.primitive = Some(JsValue::from_number(ms));
                        return Ok(JsValue::from_number(ms));
                    }
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "this is not a Date object"))
        }
        B_DATE_GET_TZ_OFFSET => {
            let ms = date_this_ms(this_val, heap, strings, wk, realm)?;
            if ms.is_nan() { Ok(JsValue::NAN) } else { Ok(JsValue::from_i32(0)) }
        }
        B_DATE_GET_YEAR | B_DATE_GET_MONTH | B_DATE_GET_DATE | B_DATE_GET_DAY
        | B_DATE_GET_HOURS | B_DATE_GET_MINUTES | B_DATE_GET_SECONDS | B_DATE_GET_MS => {
            let ms = date_this_ms(this_val, heap, strings, wk, realm)?;
            if !ms.is_finite() {
                return Ok(JsValue::NAN);
            }
            let (y, m, d, dow, h, min, sec, milli) = split_utc_ms(ms);
            let out = match id {
                B_DATE_GET_YEAR => y as f64,
                B_DATE_GET_MONTH => m as f64,
                B_DATE_GET_DATE => d as f64,
                B_DATE_GET_DAY => dow as f64,
                B_DATE_GET_HOURS => h as f64,
                B_DATE_GET_MINUTES => min as f64,
                B_DATE_GET_SECONDS => sec as f64,
                _ => milli as f64,
            };
            Ok(JsValue::from_number(out))
        }
        B_DATE_TO_ISO_STRING => {
            let ms = date_this_ms(this_val, heap, strings, wk, realm)?;
            if !ms.is_finite() {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid time value"));
            }
            let (y, m, d, _, h, min, sec, milli) = split_utc_ms(ms);
            let ystr = if (0..=9999).contains(&y) {
                format!("{:04}", y)
            } else if y < 0 {
                format!("-{:06}", -y)
            } else {
                format!("+{:06}", y)
            };
            let s = format!("{}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", ystr, m + 1, d, h, min, sec, milli);
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_DATE_TO_UTC_STRING => {
            let ms = date_this_ms(this_val, heap, strings, wk, realm)?;
            if !ms.is_finite() {
                return Ok(JsValue::from_str(strings.intern_str("Invalid Date")));
            }
            let (y, m, d, dow, h, min, sec, _) = split_utc_ms(ms);
            const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
            const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            let s = format!("{}, {:02} {} {:04} {:02}:{:02}:{:02} GMT", DAYS[dow as usize], d, MONTHS[m as usize], y, h, min, sec);
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_OBJECT_KEYS | B_OBJECT_VALUES | B_OBJECT_ENTRIES => {
            let target = arg(0);
            if target.is_nullish() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object"));
            }
            let mut out = JsArray::new(Some(realm.array_proto));
            if target.is_str() {
                let units = strings.get(target.as_str_unchecked()).to_utf16();
                for (i, &u) in units.iter().enumerate() {
                    let k = strings.intern_str(&i.to_string());
                    let v = JsValue::from_str(strings.intern_utf16(&[u]));
                    match id {
                        B_OBJECT_KEYS => out.elements.push(JsValue::from_str(k)),
                        B_OBJECT_VALUES => out.elements.push(v),
                        B_OBJECT_ENTRIES => {
                            let mut pair = JsArray::new(Some(realm.array_proto));
                            pair.elements.push(JsValue::from_str(k));
                            pair.elements.push(v);
                            let pr = heap.alloc(HeapObj::Array(pair));
                            out.elements.push(JsValue::from_obj(pr));
                        }
                        _ => {}
                    }
                }
                return Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))));
            }
            if let Some(r) = target.as_obj() {
                let is_module_ns = matches!(heap.get(r), HeapObj::Object(o) if o.module_ns.is_some());
                let mut items: Vec<(StrRef, JsValue)> = if is_module_ns {
                    let (props_snap, mns_snap) = match heap.get(r) {
                        HeapObj::Object(o) => (o.props.clone(), o.module_ns.as_deref().cloned().unwrap_or_default()),
                        _ => (Vec::new(), Vec::new()),
                    };
                    let mut v = Vec::new();
                    for (k, d) in props_snap.iter().filter(|(_, d)| d.enumerable) {
                        if let (PropKey::Str(sr), PropKind::Data { value, .. }) = (k, d.kind) {
                            let mut cur_val = value;
                            if let Some(&(_, tenv, tname)) = mns_snap.iter().find(|(en, _, _)| *en == *sr) {
                                let te = heap.get_env(tenv);
                                if let Some(slot) = te.resolve_index(tname) {
                                    if (te.get_flag(slot) & crate::heap::SLOT_TDZ) != 0 {
                                        let nstr = strings.get(tname).to_rust_string();
                                        return Err(make_error_obj(heap, strings, wk, realm.reference_error_proto, "ReferenceError", &format!("Cannot access '{nstr}' before initialization")));
                                    }
                                    cur_val = te.get_slot(slot);
                                }
                            }
                            v.push((*sr, cur_val));
                        }
                    }
                    v
                } else {
                    match heap.get(r) {
                        HeapObj::Object(o) => o
                            .props
                            .iter()
                            .filter(|(_, d)| d.enumerable)
                            .filter_map(|(k, d)| match (k, d.kind) {
                                (PropKey::Str(sr), PropKind::Data { value, .. }) => Some((*sr, value)),
                                (PropKey::Str(sr), PropKind::Accessor { .. }) if id == B_OBJECT_KEYS => Some((*sr, JsValue::UNDEFINED)),
                                _ => None,
                            })
                            .collect(),
                        HeapObj::Array(a) => {
                            let mut v: Vec<(StrRef, JsValue)> = a
                                .elements
                                .iter()
                                .enumerate()
                                .filter(|(_, val)| !val.is_empty())
                                .map(|(i, &val)| (strings.intern_str(&i.to_string()), val))
                                .collect();
                            if let Some(props) = &a.props {
                                for (k, d) in props.iter().filter(|(_, d)| d.enumerable) {
                                    match (k, d.kind) {
                                        (PropKey::Str(sr), PropKind::Data { value, .. }) => v.push((*sr, value)),
                                        (PropKey::Str(sr), PropKind::Accessor { .. }) if id == B_OBJECT_KEYS => v.push((*sr, JsValue::UNDEFINED)),
                                        _ => {}
                                    }
                                }
                            }
                            v
                        }
                        HeapObj::Fn(f) => f
                            .props
                            .as_ref()
                            .map(|props| {
                                props
                                    .iter()
                                    .filter(|(_, d)| d.enumerable)
                                    .filter_map(|(k, d)| match (k, d.kind) {
                                        (PropKey::Str(sr), PropKind::Data { value, .. }) => Some((*sr, value)),
                                        (PropKey::Str(sr), PropKind::Accessor { .. }) if id == B_OBJECT_KEYS => Some((*sr, JsValue::UNDEFINED)),
                                        _ => None,
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                        _ => Vec::new(),
                    }
                };
                if is_module_ns {
                    sort_module_ns_str_keys(&mut items, strings);
                } else {
                    sort_ordinary_str_keys(&mut items, strings);
                }
                for (k, v) in items {
                    match id {
                        B_OBJECT_KEYS => out.elements.push(JsValue::from_str(k)),
                        B_OBJECT_VALUES => out.elements.push(v),
                        B_OBJECT_ENTRIES => {
                            let mut pair = JsArray::new(Some(realm.array_proto));
                            pair.elements.push(JsValue::from_str(k));
                            pair.elements.push(v);
                            let pr = heap.alloc(HeapObj::Array(pair));
                            out.elements.push(JsValue::from_obj(pr));
                        }
                        _ => unreachable!(),
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))))
        }
        B_OBJECT_ASSIGN => {
            let target = arg(0);
            let Some(tr) = target.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object"));
            };
            for &src in args.iter().skip(1) {
                if let Some(sr) = src.as_obj() {
                    let copied: Vec<(PropKey, JsValue)> = match heap.get(sr) {
                        HeapObj::Object(o) => o
                            .props
                            .iter()
                            .filter(|(_, d)| d.enumerable)
                            .filter_map(|(k, d)| match d.kind {
                                PropKind::Data { value, .. } => Some((*k, value)),
                                _ => None,
                            })
                            .collect(),
                        _ => Vec::new(),
                    };
                    if let Some(props) = heap.own_props_mut(tr) {
                        for (k, v) in copied {
                            prop_list_set_data(props, k, v);
                        }
                    }
                }
            }
            Ok(target)
        }
        B_OBJECT_CREATE => {
            let p = arg(0);
            let proto = if p.is_null() {
                None
            } else if let Some(r) = p.as_obj() {
                Some(r)
            } else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Object prototype may only be an Object or null"));
            };
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(JsObject::new(proto)))))
        }
        B_OBJECT_GET_PROTO => {
            let v = arg(0);
            if v.is_nullish() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object"));
            }
            if let Some(r) = v.as_obj() {
                Ok(heap.proto_of(r).map_or(JsValue::NULL, JsValue::from_obj))
            } else if v.is_bool() {
                Ok(JsValue::from_obj(realm.boolean_proto))
            } else if v.is_number() {
                Ok(JsValue::from_obj(realm.number_proto))
            } else if v.is_str() {
                Ok(JsValue::from_obj(realm.string_proto))
            } else if v.is_sym() {
                Ok(JsValue::from_obj(realm.symbol_proto))
            } else if v.is_bigint() {
                Ok(JsValue::from_obj(realm.bigint_proto))
            } else {
                Ok(JsValue::NULL)
            }
        }
        B_REFLECT_GET_PROTO => {
            let Some(r) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Reflect.getPrototypeOf called on non-object"));
            };
            Ok(heap.proto_of(r).map_or(JsValue::NULL, JsValue::from_obj))
        }
        B_OBJECT_SET_PROTO => {
            let target = arg(0);
            if target.is_nullish() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object"));
            }
            let p = arg(1);
            let new_proto = if p.is_null() {
                None
            } else if let Some(pr) = p.as_obj() {
                Some(pr)
            } else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Object prototype may only be an Object or null"));
            };
            if let Some(r) = target.as_obj() {
                let cur_proto = heap.proto_of(r);
                if cur_proto == new_proto {
                    return Ok(target);
                }
                let blocked = match heap.get(r) {
                    HeapObj::Object(o) => !o.extensible,
                    HeapObj::Array(a) => !a.extensible,
                    _ => false,
                };
                if blocked {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Object is not extensible"));
                }
                // Cycle check
                let mut walk = new_proto;
                let mut steps = 0;
                while let Some(w) = walk {
                    if w == r || steps > 256 {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cyclic __proto__ value"));
                    }
                    walk = heap.proto_of(w);
                    steps += 1;
                }
                heap.set_proto(r, new_proto);
            }
            Ok(target)
        }
        B_OBJECT_HAS_OWN | B_OBJECT_PROTO_HAS_OWN => {
            let (obj_v, key_v) = if id == B_OBJECT_HAS_OWN {
                (arg(0), arg(1))
            } else {
                (this_val, arg(0))
            };
            let key = if key_v.is_sym() {
                PropKey::Sym(key_v.as_sym_unchecked())
            } else {
                PropKey::Str(value_to_string(key_v, heap, strings, wk))
            };
            let has = if let Some(r) = obj_v.as_obj() {
                match heap.get(r) {
                    HeapObj::Array(a) => {
                        if key == PropKey::Str(wk.length) {
                            true
                        } else if let PropKey::Str(sr) = key {
                            if let Ok(idx) = strings.get(sr).to_rust_string().parse::<usize>() {
                                (idx < a.elements.len() && !a.elements[idx].is_empty())
                                    || a.props.as_deref().map_or(false, |p| prop_list_get(p, key).is_some())
                            } else {
                                a.props.as_deref().map_or(false, |p| prop_list_get(p, key).is_some())
                            }
                        } else {
                            a.props.as_deref().map_or(false, |p| prop_list_get(p, key).is_some())
                        }
                    }
                    HeapObj::Fn(f) => {
                        f.props.as_deref().map_or(false, |p| prop_list_get(p, key).is_some())
                    }
                    HeapObj::PromiseResolver(_) => {
                        key == PropKey::Str(wk.length) || key == PropKey::Str(wk.name)
                    }
                    _ => heap.own_props(r).map_or(false, |p| prop_list_get(p, key).is_some()),
                }
            } else {
                false
            };
            Ok(JsValue::from_bool(has))
        }
        B_OBJECT_IS => Ok(JsValue::from_bool(JsValue::same_value(arg(0), arg(1)))),
        B_OBJECT_FREEZE => {
            let target = arg(0);
            if let Some(r) = target.as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    if let Some(mns) = &o.module_ns {
                        let mut entries: Vec<(StrRef, (GcRef, StrRef))> = mns.iter().map(|&(en, te, tn)| (en, (te, tn))).collect();
                        sort_module_ns_str_keys(&mut entries, strings);
                        for (_, (tenv, tname)) in entries {
                            let te = heap.get_env(tenv);
                            if let Some(slot) = te.resolve_index(tname) {
                                if (te.get_flag(slot) & crate::heap::SLOT_TDZ) != 0 {
                                    let nstr = strings.get(tname).to_rust_string();
                                    return Err(make_error_obj(heap, strings, wk, realm.reference_error_proto, "ReferenceError", &format!("Cannot access '{nstr}' before initialization")));
                                }
                            }
                            return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot freeze module namespace object with exports"));
                        }
                        return Ok(target);
                    }
                }
                match heap.get_mut(r) {
                    HeapObj::Object(o) => {
                        o.extensible = false;
                        for (_, d) in &mut o.props {
                            d.configurable = false;
                            if let PropKind::Data { writable, .. } = &mut d.kind {
                                *writable = false;
                            }
                        }
                    }
                    HeapObj::Array(a) => {
                        a.extensible = false;
                        let elems: Vec<(usize, JsValue)> = a.elements.iter().enumerate()
                            .filter(|(_, v)| !v.is_empty())
                            .map(|(i, &v)| (i, v))
                            .collect();
                        let len = a.elements.len();
                        let props = a.props.get_or_insert_with(|| Box::new(Vec::new()));
                        for (_, d) in props.iter_mut() {
                            d.configurable = false;
                            if let PropKind::Data { writable, .. } = &mut d.kind {
                                *writable = false;
                            }
                        }
                        for (i, v) in elems {
                            let k = PropKey::Str(strings.intern_str(&i.to_string()));
                            if prop_list_get(props, k).is_none() {
                                prop_list_define(props, k, PropDesc::readonly(v, true, false));
                            }
                        }
                        prop_list_define(
                            props,
                            PropKey::Str(wk.length),
                            PropDesc::readonly(JsValue::from_number(len as f64), false, false),
                        );
                    }
                    _ => {}
                }
            }
            Ok(target)
        }
        B_OBJECT_DEFINE_PROP => {
            let target = arg(0);
            let key_v = arg(1);
            let key = if key_v.is_sym() {
                PropKey::Sym(key_v.as_sym_unchecked())
            } else {
                PropKey::Str(value_to_string(key_v, heap, strings, wk))
            };
            let desc_v = arg(2);
            let (Some(tr), Some(dr)) = (target.as_obj(), desc_v.as_obj()) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Object.defineProperty called on non-object"));
            };
            let (mut val, mut writable, mut enumerable, mut configurable) = (JsValue::UNDEFINED, false, false, false);
            let (mut get_fn, mut set_fn) = (None, None);
            let (mut has_val, mut has_w, mut has_e, mut has_c, mut has_g, mut has_s) = (false, false, false, false, false, false);
            let k_val = PropKey::Str(wk.value);
            let k_w = PropKey::Str(strings.intern_str("writable"));
            let k_e = PropKey::Str(strings.intern_str("enumerable"));
            let k_c = PropKey::Str(strings.intern_str("configurable"));
            let k_g = PropKey::Str(strings.intern_str("get"));
            let k_s = PropKey::Str(strings.intern_str("set"));
            let is_truthy_val = |v: JsValue, strings: &StringPool| -> bool {
                if v.is_bool() { v.as_bool_unchecked() }
                else if v.is_nullish() { false }
                else if v.is_int32() { v.as_i32_unchecked() != 0 }
                else if v.is_f64() { let f = v.as_f64_unchecked(); f != 0.0 && !f.is_nan() }
                else if v.is_str() { !strings.get(v.as_str_unchecked()).is_empty() }
                else { true }
            };
            let is_callable_obj = |r: GcRef, heap: &Heap| -> bool {
                matches!(heap.get(r), HeapObj::Fn(_) | HeapObj::NativeFn(_) | HeapObj::BoundFn(_) | HeapObj::PromiseResolver(_) | HeapObj::Proxy(_) | HeapObj::AutoAccessorFn(_))
            };
            for (k_probe, slot_id) in [(k_val, 0u8), (k_w, 1), (k_e, 2), (k_c, 3), (k_g, 4), (k_s, 5)] {
                if let Some(pv) = lookup_data_prop_chain(heap, dr, k_probe) {
                    match slot_id {
                        0 => { has_val = true; val = pv; }
                        1 => { has_w = true; writable = is_truthy_val(pv, strings); }
                        2 => { has_e = true; enumerable = is_truthy_val(pv, strings); }
                        3 => { has_c = true; configurable = is_truthy_val(pv, strings); }
                        4 => {
                            has_g = true;
                            if !pv.is_undefined() {
                                let Some(gr) = pv.as_obj().filter(|&r| is_callable_obj(r, heap)) else {
                                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Getter must be a function"));
                                };
                                get_fn = Some(gr);
                            }
                        }
                        _ => {
                            has_s = true;
                            if !pv.is_undefined() {
                                let Some(sr) = pv.as_obj().filter(|&r| is_callable_obj(r, heap)) else {
                                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Setter must be a function"));
                                };
                                set_fn = Some(sr);
                            }
                        }
                    }
                }
            }
            let is_accessor = has_g || has_s;
            let is_data = has_val || has_w;
            if is_accessor && is_data {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Invalid property descriptor. Cannot both specify accessors and a value or writable attribute"));
            }
            // ES262 10.4.6.6 ModuleNamespace.[[DefineOwnProperty]]
            if let PropKey::Str(ksr) = key {
                let mns_info = match heap.get(tr) {
                    HeapObj::Object(o) if o.module_ns.is_some() => {
                        let existing_prop = prop_list_get(&o.props, key).copied();
                        let binding = o.module_ns.as_deref().and_then(|mns| mns.iter().find(|(en, _, _)| *en == ksr).copied());
                        Some((existing_prop, binding))
                    }
                    _ => None,
                };
                if let Some((existing_prop, binding)) = mns_info {
                    let Some(cur_d) = existing_prop else {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot define property on Module Namespace"));
                    };
                    let mut cur_val = match cur_d.kind { PropKind::Data { value, .. } => value, _ => JsValue::UNDEFINED };
                    if let Some((_, tenv, tname)) = binding {
                        let te = heap.get_env(tenv);
                        if let Some(slot) = te.resolve_index(tname) {
                            if (te.get_flag(slot) & crate::heap::SLOT_TDZ) != 0 {
                                let nstr = strings.get(tname).to_rust_string();
                                return Err(make_error_obj(heap, strings, wk, realm.reference_error_proto, "ReferenceError", &format!("Cannot access '{nstr}' before initialization")));
                            }
                            cur_val = te.get_slot(slot);
                        }
                    }
                    if (has_c && configurable) || (has_e && !enumerable) || is_accessor || (has_w && !writable) || (has_val && !same_value_heap(val, cur_val, heap)) {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine property on Module Namespace"));
                    }
                    return Ok(target);
                }
            }
            if key == PropKey::Str(wk.length) && matches!(heap.get(tr), HeapObj::Array(_)) {
                let (cur_len, cur_writable) = match heap.get(tr) {
                    HeapObj::Array(a) => {
                        let cw = a.props.as_deref()
                            .and_then(|p| prop_list_get(p, PropKey::Str(wk.length)))
                            .and_then(|d| match d.kind { PropKind::Data { writable, .. } => Some(writable), _ => None })
                            .unwrap_or(true);
                        (a.elements.len(), cw)
                    }
                    _ => (0, true),
                };
                let mut final_len = cur_len;
                if has_val {
                    let f = to_number_checked(val, heap, strings, wk, realm)?;
                    if !f.is_finite() || f < 0.0 || f > 4294967295.0 || f.trunc() != f {
                        return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid array length"));
                    }
                    final_len = f as usize;
                }
                if is_accessor || (has_e && enumerable) || (has_c && configurable) {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine property: length"));
                }
                if !cur_writable && ((has_w && writable) || (has_val && final_len != cur_len)) {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine property: length"));
                }
                if has_val && final_len <= 1_000_000 {
                    if let HeapObj::Array(a) = heap.get_mut(tr) {
                        a.elements.resize(final_len, JsValue::EMPTY);
                    }
                }
                let new_w = if has_w { writable } else { cur_writable };
                if !new_w || final_len > 1_000_000 {
                    heap.define_own_prop(
                        tr,
                        PropKey::Str(wk.length),
                        PropDesc {
                            kind: PropKind::Data { value: JsValue::from_number(final_len as f64), writable: new_w },
                            enumerable: false,
                            configurable: false,
                        },
                    );
                }
                return Ok(target);
            }
            let array_idx_opt = if matches!(heap.get(tr), HeapObj::Array(_)) {
                if let PropKey::Str(sr) = key {
                    let s = strings.get(sr).to_rust_string();
                    parse_array_index_str(&s).map(|i| i as usize)
                } else {
                    None
                }
            } else {
                None
            };
            let mapped_target = match heap.get(tr) {
                HeapObj::Object(o) => o.mapped_args.as_ref().and_then(|ma| {
                    ma.1.iter().find(|(k, _)| *k == key).map(|&(_, slot)| (ma.0, slot))
                }),
                _ => None,
            };
            let existing = heap.own_props(tr).and_then(|p| prop_list_get(p, key).copied()).map(|mut d| {
                if let Some((env, slot)) = mapped_target {
                    if let PropKind::Data { ref mut value, .. } = d.kind {
                        *value = heap.get_env(env).get_slot(slot);
                    }
                }
                d
            }).or_else(|| {
                let idx = array_idx_opt?;
                match heap.get(tr) {
                    HeapObj::Array(a) if idx < a.elements.len() && !a.elements[idx].is_empty() => {
                        Some(PropDesc::data(a.elements[idx]))
                    }
                    _ => None,
                }
            });
            let desc = if let Some(cur) = existing {
                let cur_is_acc = matches!(cur.kind, PropKind::Accessor { .. });
                if !cur.configurable {
                    if has_c && configurable {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine non-configurable property"));
                    }
                    if has_e && enumerable != cur.enumerable {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine non-configurable property"));
                    }
                    if (is_accessor && !cur_is_acc) || (is_data && cur_is_acc) {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine non-configurable property"));
                    }
                    match cur.kind {
                        PropKind::Data { value: cv, writable: cw } => {
                            if !cw {
                                if has_w && writable {
                                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine non-writable property"));
                                }
                                if has_val && !same_value_heap(val, cv, heap) {
                                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine non-writable property"));
                                }
                            }
                        }
                        PropKind::Accessor { get: cg, set: cs } => {
                            if (has_g && get_fn != cg) || (has_s && set_fn != cs) {
                                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot redefine non-configurable accessor"));
                            }
                        }
                    }
                }
                let final_e = if has_e { enumerable } else { cur.enumerable };
                let final_c = if has_c { configurable } else { cur.configurable };
                if is_accessor || (!is_data && cur_is_acc) {
                    let (cg, cs) = match cur.kind { PropKind::Accessor { get, set } => (get, set), _ => (None, None) };
                    PropDesc {
                        kind: PropKind::Accessor { get: if has_g { get_fn } else { cg }, set: if has_s { set_fn } else { cs } },
                        enumerable: final_e,
                        configurable: final_c,
                    }
                } else {
                    let (cv, cw) = match cur.kind { PropKind::Data { value, writable } => (value, writable), _ => (JsValue::UNDEFINED, false) };
                    PropDesc {
                        kind: PropKind::Data { value: if has_val { val } else { cv }, writable: if has_w { writable } else { cw } },
                        enumerable: final_e,
                        configurable: final_c,
                    }
                }
            } else {
                if tr == realm.throw_type_error {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot define property, object is not extensible"));
                }
                if let HeapObj::Object(o) = heap.get(tr) {
                    if !o.extensible {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot define property, object is not extensible"));
                    }
                }
                if is_accessor {
                    PropDesc { kind: PropKind::Accessor { get: get_fn, set: set_fn }, enumerable, configurable }
                } else {
                    PropDesc { kind: PropKind::Data { value: val, writable }, enumerable, configurable }
                }
            };
            if let Some(idx) = array_idx_opt {
                if let HeapObj::Array(a) = heap.get_mut(tr) {
                    if idx >= a.elements.len() && idx < 1_000_000 {
                        a.elements.resize(idx + 1, JsValue::EMPTY);
                    }
                    match desc.kind {
                        PropKind::Data { value, writable: true } if desc.enumerable && desc.configurable && idx < a.elements.len() => {
                            a.elements[idx] = value;
                            if let Some(props) = &mut a.props {
                                prop_list_delete(props, key);
                            }
                        }
                        _ => {
                            if idx < a.elements.len() {
                                a.elements[idx] = JsValue::EMPTY;
                            }
                            heap.define_own_prop(tr, key, desc);
                        }
                    }
                }
            } else {
                heap.define_own_prop(tr, key, desc);
                if let Some((env, slot)) = mapped_target {
                    if is_accessor {
                        if let HeapObj::Object(o) = heap.get_mut(tr) {
                            if let Some(ma) = &mut o.mapped_args {
                                ma.1.retain(|(k, _)| *k != key);
                            }
                        }
                    } else {
                        if has_val {
                            heap.get_env_mut(env).set_slot(slot, val);
                        }
                        if has_w && !writable {
                            if let HeapObj::Object(o) = heap.get_mut(tr) {
                                if let Some(ma) = &mut o.mapped_args {
                                    ma.1.retain(|(k, _)| *k != key);
                                }
                            }
                        }
                    }
                }
            }
            Ok(target)
        }
        B_OBJECT_GET_OWN_PROP_DESC => {
            let target = arg(0);
            if target.is_nullish() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object"));
            }
            let key_v = arg(1);
            let key = if key_v.is_sym() {
                PropKey::Sym(key_v.as_sym_unchecked())
            } else {
                PropKey::Str(value_to_string(key_v, heap, strings, wk))
            };
            let str_prim = if target.is_str() {
                Some(target.as_str_unchecked())
            } else if let Some(r) = target.as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    o.primitive.and_then(|p| p.as_str())
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(sr) = str_prim {
                let units = strings.get(sr).to_utf16();
                let desc_opt = if key == PropKey::Str(wk.length) {
                    Some(PropDesc {
                        kind: PropKind::Data { value: JsValue::from_number(units.len() as f64), writable: false },
                        enumerable: false,
                        configurable: false,
                    })
                } else if let PropKey::Str(ksr) = key {
                    let ks = strings.get(ksr).to_rust_string();
                    parse_array_index_str(&ks).and_then(|idx| {
                        units.get(idx as usize).map(|&u| PropDesc {
                            kind: PropKind::Data { value: JsValue::from_str(strings.intern_utf16(&[u])), writable: false },
                            enumerable: true,
                            configurable: false,
                        })
                    })
                } else {
                    None
                };
                if let Some(d) = desc_opt {
                    let obj = heap.alloc(HeapObj::Object(JsObject::new(Some(realm.object_proto))));
                    let k_w = strings.intern_str("writable");
                    let k_e = strings.intern_str("enumerable");
                    let k_c = strings.intern_str("configurable");
                    if let PropKind::Data { value, writable } = d.kind {
                        heap.define_own_str_prop(obj, wk.value, PropDesc::data(value));
                        heap.define_own_str_prop(obj, k_w, PropDesc::data(JsValue::from_bool(writable)));
                    }
                    heap.define_own_str_prop(obj, k_e, PropDesc::data(JsValue::from_bool(d.enumerable)));
                    heap.define_own_str_prop(obj, k_c, PropDesc::data(JsValue::from_bool(d.configurable)));
                    return Ok(JsValue::from_obj(obj));
                }
                if target.is_str() {
                    return Ok(JsValue::UNDEFINED);
                }
            }
            let Some(mut tr) = target.as_obj() else { return Ok(JsValue::UNDEFINED); };
            if let HeapObj::Proxy(px) = heap.get(tr) {
                if px.handler.is_none() {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot perform 'getOwnPropertyDescriptor' on a proxy that has been revoked"));
                }
                tr = px.target;
            }
            let desc_opt = if let Some(mut d) = heap.own_props(tr).and_then(|p| prop_list_get(p, key).copied()) {
                if let HeapObj::Object(o) = heap.get(tr) {
                    if let Some(ma) = &o.mapped_args {
                        if let Some(&(_, slot)) = ma.1.iter().find(|(k, _)| *k == key) {
                            if let PropKind::Data { ref mut value, .. } = d.kind {
                                *value = heap.get_env(ma.0).get_slot(slot);
                            }
                        }
                    } else if let Some(mns) = &o.module_ns {
                        if let PropKey::Str(ksr) = key {
                            if let Some(&(_, tenv, tname)) = mns.iter().find(|(k, _, _)| *k == ksr) {
                                let te = heap.get_env(tenv);
                                if let Some(slot) = te.resolve_index(tname) {
                                    if (te.get_flag(slot) & crate::heap::SLOT_TDZ) != 0 {
                                        let nstr = strings.get(tname).to_rust_string();
                                        return Err(make_error_obj(heap, strings, wk, realm.reference_error_proto, "ReferenceError", &format!("Cannot access '{nstr}' before initialization")));
                                    }
                                    if let PropKind::Data { ref mut value, .. } = d.kind {
                                        *value = te.get_slot(slot);
                                    }
                                }
                            }
                        }
                    }
                }
                Some(d)
            } else {
                match heap.get(tr) {
                    HeapObj::Array(a) => {
                        if key == PropKey::Str(wk.length) {
                            Some(PropDesc {
                                kind: PropKind::Data { value: JsValue::from_i32(a.elements.len() as i32), writable: true },
                                enumerable: false,
                                configurable: false,
                            })
                        } else if let PropKey::Str(sr) = key {
                            let s = strings.get(sr).to_rust_string();
                            if let Ok(idx) = s.parse::<usize>() {
                                if idx < a.elements.len() && !a.elements[idx].is_empty() {
                                    Some(PropDesc::data(a.elements[idx]))
                                } else { None }
                            } else { None }
                        } else { None }
                    }
                    HeapObj::Fn(f) => {
                        if f.props.is_none() {
                            if key == PropKey::Str(wk.length) {
                                Some(PropDesc::readonly(JsValue::from_i32(f.length as i32), false, true))
                            } else if key == PropKey::Str(wk.name) {
                                Some(PropDesc::readonly(JsValue::from_str(f.name), false, true))
                            } else { None }
                        } else { None }
                    }
                    HeapObj::PromiseResolver(_) => {
                        if key == PropKey::Str(wk.length) {
                            Some(PropDesc::readonly(JsValue::from_i32(1), false, true))
                        } else if key == PropKey::Str(wk.name) {
                            Some(PropDesc::readonly(JsValue::from_str(wk.empty), false, true))
                        } else { None }
                    }
                    _ => None,
                }
            };
            let Some(desc) = desc_opt else { return Ok(JsValue::UNDEFINED); };
            let mut out = JsObject::new(Some(realm.object_proto));
            let k_e = PropKey::Str(strings.intern_str("enumerable"));
            let k_c = PropKey::Str(strings.intern_str("configurable"));
            match desc.kind {
                PropKind::Data { value, writable } => {
                    let k_w = PropKey::Str(strings.intern_str("writable"));
                    prop_list_set_data(&mut out.props, PropKey::Str(wk.value), value);
                    prop_list_set_data(&mut out.props, k_w, JsValue::from_bool(writable));
                }
                PropKind::Accessor { get, set } => {
                    let k_g = PropKey::Str(strings.intern_str("get"));
                    let k_s = PropKey::Str(strings.intern_str("set"));
                    prop_list_set_data(&mut out.props, k_g, get.map_or(JsValue::UNDEFINED, JsValue::from_obj));
                    prop_list_set_data(&mut out.props, k_s, set.map_or(JsValue::UNDEFINED, JsValue::from_obj));
                }
            }
            prop_list_set_data(&mut out.props, k_e, JsValue::from_bool(desc.enumerable));
            prop_list_set_data(&mut out.props, k_c, JsValue::from_bool(desc.configurable));
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(out))))
        }
        B_OBJECT_GET_OWN_PROP_NAMES => {
            if arg(0).is_nullish() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object"));
            }
            let mut out = JsArray::new(Some(realm.array_proto));
            if arg(0).is_str() {
                let len = strings.get(arg(0).as_str_unchecked()).len();
                for i in 0..len {
                    out.elements.push(JsValue::from_str(strings.intern_str(&i.to_string())));
                }
                out.elements.push(JsValue::from_str(wk.length));
                return Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))));
            }
            if let Some(r) = arg(0).as_obj() {
                let mut str_keys: Vec<(StrRef, ())> = Vec::new();
                if let HeapObj::Array(a) = heap.get(r) {
                    let len = a.elements.len();
                    for i in 0..len {
                        if !a.elements[i].is_empty() {
                            str_keys.push((strings.intern_str(&i.to_string()), ()));
                        }
                    }
                    str_keys.push((wk.length, ()));
                } else if matches!(heap.get(r), HeapObj::PromiseResolver(_)) {
                    str_keys.push((wk.length, ()));
                    str_keys.push((wk.empty, ()));
                    str_keys.pop();
                    str_keys.push((wk.name, ()));
                }
                if let Some(props) = heap.own_props(r).cloned() {
                    for (k, _) in props {
                        if let PropKey::Str(sr) = k {
                            str_keys.push((sr, ()));
                        }
                    }
                }
                if matches!(heap.get(r), HeapObj::Object(o) if o.module_ns.is_some()) {
                    sort_module_ns_str_keys(&mut str_keys, strings);
                } else {
                    sort_ordinary_str_keys(&mut str_keys, strings);
                }
                for (sr, _) in str_keys {
                    out.elements.push(JsValue::from_str(sr));
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))))
        }
        B_OBJECT_GET_OWN_PROP_SYMS => {
            if arg(0).is_nullish() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object"));
            }
            let mut out = JsArray::new(Some(realm.array_proto));
            if let Some(r) = arg(0).as_obj() {
                if let Some(props) = heap.own_props(r).cloned() {
                    for (k, _) in props {
                        if let PropKey::Sym(id) = k {
                            out.elements.push(JsValue::from_sym(id));
                        }
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))))
        }
        B_OBJECT_PREVENT_EXT => {
            let target = arg(0);
            if let Some(r) = target.as_obj() {
                match heap.get_mut(r) {
                    HeapObj::Object(o) => o.extensible = false,
                    HeapObj::Array(a) => a.extensible = false,
                    _ => {}
                }
            }
            Ok(target)
        }
        B_OBJECT_IS_EXTENSIBLE => {
            let ext = arg(0).as_obj().map_or(false, |r| {
                if r == realm.throw_type_error {
                    return false;
                }
                match heap.get(r) {
                    HeapObj::Object(o) => o.extensible,
                    HeapObj::Array(a) => a.extensible,
                    _ => true,
                }
            });
            Ok(JsValue::from_bool(ext))
        }
        B_OBJECT_IS_FROZEN => {
            if let Some(r) = arg(0).as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    if let Some(mns) = &o.module_ns {
                        let mut entries: Vec<(StrRef, (GcRef, StrRef))> = mns.iter().map(|&(en, te, tn)| (en, (te, tn))).collect();
                        sort_module_ns_str_keys(&mut entries, strings);
                        for (_, (tenv, tname)) in entries {
                            let te = heap.get_env(tenv);
                            if let Some(slot) = te.resolve_index(tname) {
                                if (te.get_flag(slot) & crate::heap::SLOT_TDZ) != 0 {
                                    let nstr = strings.get(tname).to_rust_string();
                                    return Err(make_error_obj(heap, strings, wk, realm.reference_error_proto, "ReferenceError", &format!("Cannot access '{nstr}' before initialization")));
                                }
                            }
                            return Ok(JsValue::FALSE);
                        }
                        return Ok(JsValue::TRUE);
                    }
                }
            }
            let frozen = arg(0).as_obj().map_or(true, |r| {
                if r == realm.throw_type_error {
                    return true;
                }
                match heap.get(r) {
                    HeapObj::Object(o) => !o.extensible && o.props.iter().all(|(_, d)| {
                        !d.configurable && match d.kind {
                            PropKind::Data { writable, .. } => !writable,
                            PropKind::Accessor { .. } => true,
                        }
                    }),
                    HeapObj::Array(a) => {
                        if a.extensible {
                            return false;
                        }
                        let len_frozen = a.props.as_deref()
                            .and_then(|p| prop_list_get(p, PropKey::Str(wk.length)))
                            .map_or(false, |d| matches!(d.kind, PropKind::Data { writable: false, .. }));
                        if !len_frozen {
                            return false;
                        }
                        a.props.as_deref().map_or(true, |p| p.iter().all(|(_, d)| {
                            !d.configurable && match d.kind {
                                PropKind::Data { writable, .. } => !writable,
                                PropKind::Accessor { .. } => true,
                            }
                        }))
                    }
                    _ => false,
                }
            });
            Ok(JsValue::from_bool(frozen))
        }
        B_OBJECT_SEAL => {
            let target = arg(0);
            if let Some(r) = target.as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    if let Some(mns) = &o.module_ns {
                        let mut entries: Vec<(StrRef, (GcRef, StrRef))> = mns.iter().map(|&(en, te, tn)| (en, (te, tn))).collect();
                        sort_module_ns_str_keys(&mut entries, strings);
                        for (_, (tenv, tname)) in entries {
                            let te = heap.get_env(tenv);
                            if let Some(slot) = te.resolve_index(tname) {
                                if (te.get_flag(slot) & crate::heap::SLOT_TDZ) != 0 {
                                    let nstr = strings.get(tname).to_rust_string();
                                    return Err(make_error_obj(heap, strings, wk, realm.reference_error_proto, "ReferenceError", &format!("Cannot access '{nstr}' before initialization")));
                                }
                            }
                        }
                        return Ok(target);
                    }
                }
                match heap.get_mut(r) {
                    HeapObj::Object(o) => {
                        o.extensible = false;
                        for (_, d) in o.props.iter_mut() {
                            d.configurable = false;
                        }
                    }
                    HeapObj::Array(a) => {
                        a.extensible = false;
                        let elems: Vec<(usize, JsValue)> = a.elements.iter().enumerate()
                            .filter(|(_, v)| !v.is_empty())
                            .map(|(i, &v)| (i, v))
                            .collect();
                        let props = a.props.get_or_insert_with(|| Box::new(Vec::new()));
                        for (_, d) in props.iter_mut() {
                            d.configurable = false;
                        }
                        for (i, v) in elems {
                            let k = PropKey::Str(strings.intern_str(&i.to_string()));
                            if prop_list_get(props, k).is_none() {
                                prop_list_define(props, k, PropDesc {
                                    kind: PropKind::Data { value: v, writable: true },
                                    enumerable: true,
                                    configurable: false,
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(target)
        }
        B_OBJECT_IS_SEALED => {
            if let Some(r) = arg(0).as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    if let Some(mns) = &o.module_ns {
                        let mut entries: Vec<(StrRef, (GcRef, StrRef))> = mns.iter().map(|&(en, te, tn)| (en, (te, tn))).collect();
                        sort_module_ns_str_keys(&mut entries, strings);
                        for (_, (tenv, tname)) in entries {
                            let te = heap.get_env(tenv);
                            if let Some(slot) = te.resolve_index(tname) {
                                if (te.get_flag(slot) & crate::heap::SLOT_TDZ) != 0 {
                                    let nstr = strings.get(tname).to_rust_string();
                                    return Err(make_error_obj(heap, strings, wk, realm.reference_error_proto, "ReferenceError", &format!("Cannot access '{nstr}' before initialization")));
                                }
                            }
                        }
                        return Ok(JsValue::TRUE);
                    }
                }
            }
            let sealed = arg(0).as_obj().map_or(true, |r| match heap.get(r) {
                HeapObj::Object(o) => !o.extensible && o.props.iter().all(|(_, d)| !d.configurable),
                HeapObj::Array(a) => !a.extensible && a.props.as_deref().map_or(true, |p| p.iter().all(|(_, d)| !d.configurable)),
                _ => false,
            });
            Ok(JsValue::from_bool(sealed))
        }
        B_OBJECT_DEFINE_PROPS => {
            let target = arg(0);
            let Some(tr) = target.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Object.defineProperties called on non-object"));
            };
            if let Some(pr) = arg(1).as_obj() {
                let entries: Vec<(PropKey, JsValue)> = heap.own_props(pr).map(|ps| {
                    ps.iter().filter(|(_, d)| d.enumerable).filter_map(|(k, d)| {
                        if let PropKind::Data { value, .. } = d.kind { Some((*k, value)) } else { None }
                    }).collect()
                }).unwrap_or_default();
                let k_v = PropKey::Str(wk.value);
                let k_w = PropKey::Str(strings.intern_str("writable"));
                let k_e = PropKey::Str(strings.intern_str("enumerable"));
                let k_c = PropKey::Str(strings.intern_str("configurable"));
                let k_g = PropKey::Str(strings.intern_str("get"));
                let k_s = PropKey::Str(strings.intern_str("set"));
                for (key, desc_v) in entries {
                    let mut val = JsValue::UNDEFINED;
                    let mut writable = false;
                    let mut enumerable = false;
                    let mut configurable = false;
                    let mut get_fn = None;
                    let mut set_fn = None;
                    let mut is_accessor = false;
                    if let Some(dr) = desc_v.as_obj() {
                        if let Some(ps) = heap.own_props(dr) {
                            for &(k, d) in ps {
                                if let PropKind::Data { value: pv, .. } = d.kind {
                                    if k == k_v { val = pv; }
                                    else if k == k_w { writable = pv.is_bool() && pv.as_bool_unchecked(); }
                                    else if k == k_e { enumerable = pv.is_bool() && pv.as_bool_unchecked(); }
                                    else if k == k_c { configurable = pv.is_bool() && pv.as_bool_unchecked(); }
                                    else if k == k_g { is_accessor = true; get_fn = pv.as_obj(); }
                                    else if k == k_s { is_accessor = true; set_fn = pv.as_obj(); }
                                }
                            }
                        }
                    }
                    let desc = if is_accessor {
                        PropDesc { kind: PropKind::Accessor { get: get_fn, set: set_fn }, enumerable, configurable }
                    } else {
                        PropDesc { kind: PropKind::Data { value: val, writable }, enumerable, configurable }
                    };
                    heap.define_own_prop(tr, key, desc);
                }
            }
            Ok(target)
        }
        B_OBJECT_GET_OWN_PROP_DESCS => {
            let mut out = JsObject::new(Some(realm.object_proto));
            if let Some(tr) = arg(0).as_obj() {
                if let Some(ps) = heap.own_props(tr).cloned() {
                    let k_e = PropKey::Str(strings.intern_str("enumerable"));
                    let k_c = PropKey::Str(strings.intern_str("configurable"));
                    let k_w = PropKey::Str(strings.intern_str("writable"));
                    let k_g = PropKey::Str(strings.intern_str("get"));
                    let k_s = PropKey::Str(strings.intern_str("set"));
                    for (k, desc) in ps {
                        let mut d_obj = JsObject::new(Some(realm.object_proto));
                        match desc.kind {
                            PropKind::Data { value, writable } => {
                                prop_list_set_data(&mut d_obj.props, PropKey::Str(wk.value), value);
                                prop_list_set_data(&mut d_obj.props, k_w, JsValue::from_bool(writable));
                            }
                            PropKind::Accessor { get, set } => {
                                prop_list_set_data(&mut d_obj.props, k_g, get.map_or(JsValue::UNDEFINED, JsValue::from_obj));
                                prop_list_set_data(&mut d_obj.props, k_s, set.map_or(JsValue::UNDEFINED, JsValue::from_obj));
                            }
                        }
                        prop_list_set_data(&mut d_obj.props, k_e, JsValue::from_bool(desc.enumerable));
                        prop_list_set_data(&mut d_obj.props, k_c, JsValue::from_bool(desc.configurable));
                        let dr = heap.alloc(HeapObj::Object(d_obj));
                        prop_list_define(&mut out.props, k, PropDesc::data(JsValue::from_obj(dr)));
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(out))))
        }
        B_OBJECT_FROM_ENTRIES => {
            let mut out = JsObject::new(Some(realm.object_proto));
            if let Some(r) = arg(0).as_obj() {
                let pairs: Vec<(JsValue, JsValue)> = match heap.get(r) {
                    HeapObj::Array(a) => a.elements.iter().filter_map(|&el| {
                        let er = el.as_obj()?;
                        match heap.get(er) {
                            HeapObj::Array(pa) => Some((pa.get(0), pa.get(1))),
                            _ => None,
                        }
                    }).collect(),
                    HeapObj::Map(m) => m.entries.clone(),
                    _ => Vec::new(),
                };
                for (k, v) in pairs {
                    let pk = if k.is_sym() {
                        PropKey::Sym(k.as_sym_unchecked())
                    } else {
                        PropKey::Str(value_to_string(k, heap, strings, wk))
                    };
                    prop_list_define(&mut out.props, pk, PropDesc::data(v));
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(out))))
        }
        B_OBJECT_PROTO_IS_PROTO_OF => {
            let Some(this_r) = this_val.as_obj() else { return Ok(JsValue::FALSE); };
            let Some(mut cur) = arg(0).as_obj() else { return Ok(JsValue::FALSE); };
            let mut depth = 0;
            while let Some(p) = heap.proto_of(cur) {
                if p == this_r { return Ok(JsValue::TRUE); }
                cur = p;
                depth += 1;
                if depth > 256 { break; }
            }
            Ok(JsValue::FALSE)
        }
        B_OBJECT_PROTO_PROP_IS_ENUM => {
            let Some(this_r) = this_val.as_obj() else { return Ok(JsValue::FALSE); };
            let key_v = arg(0);
            let key = if key_v.is_sym() {
                PropKey::Sym(key_v.as_sym_unchecked())
            } else {
                PropKey::Str(value_to_string(key_v, heap, strings, wk))
            };
            let en = heap.own_props(this_r).and_then(|p| prop_list_get(p, key)).map_or(false, |d| d.enumerable);
            Ok(JsValue::from_bool(en))
        }
        B_REFLECT_SET_PROTO => {
            let Some(tr) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Reflect.setPrototypeOf called on non-object"));
            };
            let pv = arg(1);
            let new_proto = if pv.is_null() {
                None
            } else if let Some(pr) = pv.as_obj() {
                Some(pr)
            } else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Object prototype may only be an Object or null"));
            };
            let cur_proto = heap.proto_of(tr);
            if cur_proto == new_proto {
                return Ok(JsValue::TRUE);
            }
            let blocked = match heap.get(tr) {
                HeapObj::Object(o) => !o.extensible,
                HeapObj::Array(a) => !a.extensible,
                _ => false,
            };
            if blocked {
                return Ok(JsValue::FALSE);
            }
            let mut walk = new_proto;
            let mut steps = 0;
            while let Some(w) = walk {
                if w == tr || steps > 256 {
                    return Ok(JsValue::FALSE);
                }
                walk = heap.proto_of(w);
                steps += 1;
            }
            heap.set_proto(tr, new_proto);
            Ok(JsValue::TRUE)
        }
        B_REFLECT_PREVENT_EXT => {
            let Some(tr) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Reflect.preventExtensions called on non-object"));
            };
            if let HeapObj::Object(o) = heap.get_mut(tr) {
                o.extensible = false;
            }
            Ok(JsValue::TRUE)
        }
        B_REFLECT_DEFINE_PROP => {
            let Some(tr) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Reflect.defineProperty called on non-object"));
            };
            let key_v = arg(1);
            let key = if key_v.is_sym() {
                PropKey::Sym(key_v.as_sym_unchecked())
            } else {
                PropKey::Str(value_to_string(key_v, heap, strings, wk))
            };
            let desc_v = arg(2);
            let Some(dr) = desc_v.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Property description must be an object"));
            };
            let mut val = JsValue::UNDEFINED;
            let mut has_val = false;
            let mut writable = false;
            let mut has_w = false;
            let mut enumerable = false;
            let mut has_e = false;
            let mut configurable = false;
            let mut has_c = false;
            let mut get_fn = None;
            let mut has_g = false;
            let mut set_fn = None;
            let mut has_s = false;
            let k_v = PropKey::Str(wk.value);
            let k_w = PropKey::Str(strings.intern_str("writable"));
            let k_e = PropKey::Str(strings.intern_str("enumerable"));
            let k_c = PropKey::Str(strings.intern_str("configurable"));
            let k_g = PropKey::Str(strings.intern_str("get"));
            let k_s = PropKey::Str(strings.intern_str("set"));
            let is_truthy_val = |v: JsValue, strings: &StringPool| -> bool {
                if v.is_bool() { v.as_bool_unchecked() }
                else if v.is_nullish() { false }
                else if v.is_int32() { v.as_i32_unchecked() != 0 }
                else if v.is_f64() { let f = v.as_f64_unchecked(); f != 0.0 && !f.is_nan() }
                else if v.is_str() { !strings.get(v.as_str_unchecked()).is_empty() }
                else { true }
            };
            let is_callable_obj = |r: GcRef, heap: &Heap| -> bool {
                matches!(heap.get(r), HeapObj::Fn(_) | HeapObj::NativeFn(_) | HeapObj::BoundFn(_) | HeapObj::PromiseResolver(_) | HeapObj::Proxy(_) | HeapObj::AutoAccessorFn(_))
            };
            if let Some(pv) = lookup_data_prop_chain(heap, dr, k_v) {
                val = pv; has_val = true;
            }
            if let Some(pv) = lookup_data_prop_chain(heap, dr, k_w) {
                writable = is_truthy_val(pv, strings); has_w = true;
            }
            if let Some(pv) = lookup_data_prop_chain(heap, dr, k_e) {
                enumerable = is_truthy_val(pv, strings); has_e = true;
            }
            if let Some(pv) = lookup_data_prop_chain(heap, dr, k_c) {
                configurable = is_truthy_val(pv, strings); has_c = true;
            }
            if let Some(pv) = lookup_data_prop_chain(heap, dr, k_g) {
                if !pv.is_undefined() {
                    let Some(gr) = pv.as_obj().filter(|&r| is_callable_obj(r, heap)) else {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Getter must be a function"));
                    };
                    get_fn = Some(gr);
                }
                has_g = true;
            }
            if let Some(pv) = lookup_data_prop_chain(heap, dr, k_s) {
                if !pv.is_undefined() {
                    let Some(sr) = pv.as_obj().filter(|&r| is_callable_obj(r, heap)) else {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Setter must be a function"));
                    };
                    set_fn = Some(sr);
                }
                has_s = true;
            }
            let is_accessor = has_g || has_s;
            let is_data = has_val || has_w;
            if is_accessor && is_data {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Invalid property descriptor"));
            }
            if let PropKey::Str(ksr) = key {
                let mns_info = match heap.get(tr) {
                    HeapObj::Object(o) if o.module_ns.is_some() => {
                        let existing_prop = prop_list_get(&o.props, key).copied();
                        let binding = o.module_ns.as_deref().and_then(|mns| mns.iter().find(|(en, _, _)| *en == ksr).copied());
                        Some((existing_prop, binding))
                    }
                    _ => None,
                };
                if let Some((existing_prop, binding)) = mns_info {
                    let Some(cur_d) = existing_prop else {
                        return Ok(JsValue::FALSE);
                    };
                    let mut cur_val = match cur_d.kind { PropKind::Data { value, .. } => value, _ => JsValue::UNDEFINED };
                    if let Some((_, tenv, tname)) = binding {
                        let te = heap.get_env(tenv);
                        if let Some(slot) = te.resolve_index(tname) {
                            if (te.get_flag(slot) & crate::heap::SLOT_TDZ) != 0 {
                                let nstr = strings.get(tname).to_rust_string();
                                return Err(make_error_obj(heap, strings, wk, realm.reference_error_proto, "ReferenceError", &format!("Cannot access '{nstr}' before initialization")));
                            }
                            cur_val = te.get_slot(slot);
                        }
                    }
                    if (has_c && configurable) || (has_e && !enumerable) || is_accessor || (has_w && !writable) || (has_val && !same_value_heap(val, cur_val, heap)) {
                        return Ok(JsValue::FALSE);
                    }
                    return Ok(JsValue::TRUE);
                }
            }
            let existing = heap.own_props(tr).and_then(|p| prop_list_get(p, key).copied());
            let desc = if let Some(cur) = existing {
                let cur_is_acc = matches!(cur.kind, PropKind::Accessor { .. });
                if !cur.configurable {
                    if (has_c && configurable) || (has_e && enumerable != cur.enumerable) || (is_accessor && !cur_is_acc) || (is_data && cur_is_acc) {
                        return Ok(JsValue::FALSE);
                    }
                    match cur.kind {
                        PropKind::Data { value: cv, writable: cw } => {
                            if !cw && ((has_w && writable) || (has_val && !same_value_heap(val, cv, heap))) {
                                return Ok(JsValue::FALSE);
                            }
                        }
                        PropKind::Accessor { get: cg, set: cs } => {
                            if (has_g && get_fn != cg) || (has_s && set_fn != cs) {
                                return Ok(JsValue::FALSE);
                            }
                        }
                    }
                }
                let final_e = if has_e { enumerable } else { cur.enumerable };
                let final_c = if has_c { configurable } else { cur.configurable };
                if is_accessor || (!is_data && cur_is_acc) {
                    let (cg, cs) = match cur.kind { PropKind::Accessor { get, set } => (get, set), _ => (None, None) };
                    PropDesc { kind: PropKind::Accessor { get: if has_g { get_fn } else { cg }, set: if has_s { set_fn } else { cs } }, enumerable: final_e, configurable: final_c }
                } else {
                    let (cv, cw) = match cur.kind { PropKind::Data { value, writable } => (value, writable), _ => (JsValue::UNDEFINED, false) };
                    PropDesc { kind: PropKind::Data { value: if has_val { val } else { cv }, writable: if has_w { writable } else { cw } }, enumerable: final_e, configurable: final_c }
                }
            } else {
                if let HeapObj::Object(o) = heap.get(tr) {
                    if !o.extensible {
                        return Ok(JsValue::FALSE);
                    }
                }
                if is_accessor {
                    PropDesc { kind: PropKind::Accessor { get: get_fn, set: set_fn }, enumerable, configurable }
                } else {
                    PropDesc { kind: PropKind::Data { value: val, writable }, enumerable, configurable }
                }
            };
            heap.define_own_prop(tr, key, desc);
            Ok(JsValue::TRUE)
        }
        B_SYMBOL_CTOR => {
            if !args.is_empty() && arg(0).is_sym() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a string"));
            }
            let desc = if args.is_empty() || arg(0).is_undefined() {
                None
            } else {
                Some(value_to_string(arg(0), heap, strings, wk))
            };
            Ok(JsValue::from_sym(symbols.create(desc)))
        }
        B_SYMBOL_FOR => {
            if arg(0).is_sym() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a string"));
            }
            let key = value_to_string(arg(0), heap, strings, wk);
            Ok(JsValue::from_sym(symbols.sym_for(key)))
        }
        B_SYMBOL_VALUE_OF => {
            if this_val.is_sym() {
                return Ok(this_val);
            }
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    if let Some(pv) = o.primitive {
                        if pv.is_sym() {
                            return Ok(pv);
                        }
                    }
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Symbol.prototype.valueOf requires that 'this' be a Symbol"))
        }
        B_SYMBOL_DESC_GET => {
            let sym_id = if this_val.is_sym() {
                Some(this_val.as_sym_unchecked())
            } else if let Some(r) = this_val.as_obj() {
                match heap.get(r) {
                    HeapObj::Object(o) => o.primitive.filter(|pv| pv.is_sym()).map(|pv| pv.as_sym_unchecked()),
                    _ => None,
                }
            } else {
                None
            };
            let Some(id) = sym_id else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Symbol.prototype.description requires that 'this' be a Symbol"));
            };
            match symbols.description(id) {
                Some(sr) => Ok(JsValue::from_str(sr)),
                None => Ok(JsValue::UNDEFINED),
            }
        }
        B_BIGINT_VALUE_OF => {
            if this_val.is_bigint() {
                return Ok(this_val);
            }
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    if let Some(pv) = o.primitive {
                        if pv.is_bigint() {
                            return Ok(pv);
                        }
                    }
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "BigInt.prototype.valueOf requires that 'this' be a BigInt"))
        }
        B_SYMBOL_KEY_FOR => {
            if !arg(0).is_sym() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Symbol.keyFor requires a symbol"));
            }
            match symbols.key_for(arg(0).as_sym_unchecked()) {
                Some(sr) => Ok(JsValue::from_str(sr)),
                None => Ok(JsValue::UNDEFINED),
            }
        }
        B_SYMBOL_TO_STRING => {
            let sym_id = if this_val.is_sym() {
                Some(this_val.as_sym_unchecked())
            } else if let Some(r) = this_val.as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    o.primitive.and_then(|pv| if pv.is_sym() { Some(pv.as_sym_unchecked()) } else { None })
                } else {
                    None
                }
            } else {
                None
            };
            let Some(sid) = sym_id else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Symbol.prototype.toString requires a symbol"));
            };
            let s = match symbols.description(sid) {
                Some(sr) => format!("Symbol({})", strings.get(sr).to_rust_string()),
                None => "Symbol()".to_string(),
            };
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_BIGINT_CTOR => {
            let v = arg(0);
            let bi = if v.is_bigint() {
                return Ok(v);
            } else if v.is_int32() {
                JsBigInt::from_i64(v.as_i32_unchecked() as i64)
            } else if v.is_f64() {
                let f = v.as_f64_unchecked();
                if !f.is_finite() || f.fract() != 0.0 {
                    return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "The number cannot be converted to a BigInt because it is not an integer"));
                }
                JsBigInt::from_i64(f as i64)
            } else if v.is_bool() {
                JsBigInt::from_i64(v.as_bool_unchecked() as i64)
            } else if v.is_str() {
                let s = strings.get(v.as_str_unchecked()).to_rust_string();
                match JsBigInt::parse_str(&s) {
                    Some(b) => b,
                    None => return Err(make_error_obj(heap, strings, wk, realm.syntax_error_proto, "SyntaxError", "Cannot convert string to a BigInt")),
                }
            } else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert value to a BigInt"));
            };
            Ok(JsValue::from_bigint(heap.alloc(HeapObj::BigInt(bi))))
        }
        B_BIGINT_TO_STRING => {
            let Some(br) = this_val.as_bigint() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "BigInt.prototype.toString requires a BigInt"));
            };
            let radix = if args.is_empty() || arg(0).is_undefined() {
                10
            } else {
                value_to_f64(arg(0), strings) as u32
            };
            if !(2..=36).contains(&radix) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "toString() radix argument must be between 2 and 36"));
            }
            let s = match heap.get(br) {
                HeapObj::BigInt(bi) => bi.to_radix_string(radix),
                _ => "0".to_string(),
            };
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_FUNCTION_CTOR => {
            // Handled via dynamic compilation trampoline when available; fallback returns no-op function.
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Function constructor requires host compiler"))
        }
        B_OBJECT_PROTO_TO_STRING => {
            let tag = if this_val.is_undefined() {
                "[object Undefined]"
            } else if this_val.is_null() {
                "[object Null]"
            } else if this_val.is_bool() {
                "[object Boolean]"
            } else if this_val.is_number() {
                "[object Number]"
            } else if this_val.is_str() {
                "[object String]"
            } else if this_val.is_sym() {
                "[object Symbol]"
            } else if this_val.is_bigint() {
                "[object BigInt]"
            } else if let Some(r) = this_val.as_obj() {
                if let Some(tag_v) = lookup_data_prop_chain(heap, r, PropKey::Sym(SYM_TO_STRING_TAG)) {
                    if tag_v.is_str() {
                        let ts = format!("[object {}]", strings.get(tag_v.as_str_unchecked()).to_rust_string());
                        return Ok(JsValue::from_str(strings.intern_str(&ts)));
                    }
                }
                match heap.get(r) {
                    HeapObj::Object(o) => {
                        if o.proto == Some(realm.date_proto) {
                            "[object Date]"
                        } else if !matches!(
                            r,
                            x if x == realm.type_error_proto
                                || x == realm.reference_error_proto
                                || x == realm.range_error_proto
                                || x == realm.syntax_error_proto
                                || x == realm.eval_error_proto
                                || x == realm.uri_error_proto
                                || x == realm.aggregate_error_proto
                                || x == realm.suppressed_error_proto
                        ) && matches!(
                            o.proto,
                            Some(p) if p == realm.error_proto
                                || p == realm.type_error_proto
                                || p == realm.reference_error_proto
                                || p == realm.range_error_proto
                                || p == realm.syntax_error_proto
                                || p == realm.eval_error_proto
                                || p == realm.uri_error_proto
                                || p == realm.aggregate_error_proto
                                || p == realm.suppressed_error_proto
                        ) {
                            "[object Error]"
                        } else if matches!(
                            o.proto,
                            Some(p) if p == realm.boolean_proto
                                || p == realm.number_proto
                                || p == realm.string_proto
                                || p == realm.symbol_proto
                                || p == realm.bigint_proto
                        ) {
                            match o.primitive {
                                Some(pv) if pv.is_bool() => "[object Boolean]",
                                Some(pv) if pv.is_number() => "[object Number]",
                                Some(pv) if pv.is_str() => "[object String]",
                                Some(pv) if pv.is_sym() => "[object Symbol]",
                                Some(pv) if pv.is_bigint() => "[object BigInt]",
                                _ => "[object Object]",
                            }
                        } else {
                            "[object Object]"
                        }
                    }
                    HeapObj::Array(_) => "[object Array]",
                    HeapObj::Fn(_) | HeapObj::NativeFn(_) | HeapObj::BoundFn(_) | HeapObj::PromiseResolver(_) => "[object Function]",
                    HeapObj::Map(_) => "[object Map]",
                    HeapObj::Set(_) => "[object Set]",
                    HeapObj::WeakMap(_) => "[object WeakMap]",
                    HeapObj::ArrayBuffer(_) => "[object ArrayBuffer]",
                    HeapObj::RegExp(_) => "[object RegExp]",
                    HeapObj::TypedArray(t) => match t.kind {
                        TypedArrayKind::Int8 => "[object Int8Array]",
                        TypedArrayKind::Uint8 => "[object Uint8Array]",
                        TypedArrayKind::Uint8Clamped => "[object Uint8ClampedArray]",
                        TypedArrayKind::Int16 => "[object Int16Array]",
                        TypedArrayKind::Uint16 => "[object Uint16Array]",
                        TypedArrayKind::Int32 => "[object Int32Array]",
                        TypedArrayKind::Uint32 => "[object Uint32Array]",
                        TypedArrayKind::Float32 => "[object Float32Array]",
                        TypedArrayKind::Float64 => "[object Float64Array]",
                        TypedArrayKind::BigInt64 => "[object BigInt64Array]",
                        TypedArrayKind::BigUint64 => "[object BigUint64Array]",
                    },
                    _ => "[object Object]",
                }
            } else {
                "[object Object]"
            };
            Ok(JsValue::from_str(strings.intern_str(tag)))
        }

        B_ERROR_PROTO_TO_STRING => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Error.prototype.toString requires that 'this' be an Object"));
            };
            let name_str = match lookup_data_prop_chain(heap, r, PropKey::Str(wk.name)) {
                None => "Error".to_string(),
                Some(v) if v.is_undefined() => "Error".to_string(),
                Some(v) => {
                    let s = value_to_string(v, heap, strings, wk);
                    strings.get(s).to_rust_string()
                }
            };
            let msg_str = match lookup_data_prop_chain(heap, r, PropKey::Str(wk.message)) {
                None => String::new(),
                Some(v) if v.is_undefined() => String::new(),
                Some(v) => {
                    let s = value_to_string(v, heap, strings, wk);
                    strings.get(s).to_rust_string()
                }
            };
            let out = if name_str.is_empty() {
                msg_str
            } else if msg_str.is_empty() {
                name_str
            } else {
                format!("{name_str}: {msg_str}")
            };
            Ok(JsValue::from_str(strings.intern_str(&out)))
        }

        // --- Array ---
        B_ARRAY_CTOR => {
            let mut arr = JsArray::new(Some(realm.array_proto));
            if args.len() == 1 && args[0].is_number() {
                let n = args[0].to_f64();
                if n >= 0.0 && n.is_finite() && n.fract() == 0.0 && n < 4294967296.0 {
                    let len = n as usize;
                    if len > 4 * 1024 * 1024 {
                        return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Array length exceeds VM memory limit"));
                    }
                    arr.elements.resize(len, JsValue::EMPTY);
                } else {
                    return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid array length"));
                }
            } else {
                arr.elements.extend_from_slice(args);
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(arr))))
        }
        B_ARRAY_IS_ARRAY => {
            let is_arr = arg(0).as_obj().map_or(false, |r| matches!(heap.get(r), HeapObj::Array(_)));
            Ok(JsValue::from_bool(is_arr))
        }
        B_ARRAY_OF => {
            let mut arr = JsArray::new(Some(realm.array_proto));
            arr.elements.extend_from_slice(args);
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(arr))))
        }
        B_ARRAY_PUSH => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get_mut(r) {
                    arr.elements.extend_from_slice(args);
                    return Ok(JsValue::from_i32(arr.elements.len() as i32));
                }
            }
            Ok(JsValue::ZERO)
        }
        B_ARRAY_POP => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get_mut(r) {
                    return Ok(arr.elements.pop().unwrap_or(JsValue::UNDEFINED));
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_ARRAY_SHIFT => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get_mut(r) {
                    if arr.elements.is_empty() {
                        return Ok(JsValue::UNDEFINED);
                    }
                    return Ok(arr.elements.remove(0));
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_ARRAY_UNSHIFT => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get_mut(r) {
                    arr.elements.splice(0..0, args.iter().copied());
                    return Ok(JsValue::from_i32(arr.elements.len() as i32));
                }
            }
            Ok(JsValue::ZERO)
        }
        B_ARRAY_SLICE => {
            let mut out = JsArray::new(Some(realm.array_proto));
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get(r) {
                    let len = arr.elements.len();
                    let start = if args.is_empty() || arg(0).is_undefined() {
                        0
                    } else {
                        resolve_slice_index(value_to_f64(arg(0), strings) as i64, len)
                    };
                    let end = if args.len() < 2 || arg(1).is_undefined() {
                        len
                    } else {
                        resolve_slice_index(value_to_f64(arg(1), strings) as i64, len)
                    };
                    if start < end {
                        out.elements.extend_from_slice(&arr.elements[start..end]);
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))))
        }
        B_ARRAY_SPLICE => {
            let mut removed = JsArray::new(Some(realm.array_proto));
            if let Some(r) = this_val.as_obj() {
                let start_f = if args.is_empty() { 0.0 } else { value_to_f64(arg(0), strings) };
                let del_opt = if args.len() >= 2 { Some(value_to_f64(arg(1), strings)) } else { None };
                if let HeapObj::Array(arr) = heap.get_mut(r) {
                    let len = arr.elements.len();
                    let start = resolve_slice_index(start_f as i64, len);
                    let del_count = match del_opt {
                        Some(d) => (d.max(0.0) as usize).min(len - start),
                        None => if args.is_empty() { 0 } else { len - start },
                    };
                    let insert = if args.len() > 2 { &args[2..] } else { &[] };
                    let drained: Vec<JsValue> = arr.elements.splice(start..start + del_count, insert.iter().copied()).collect();
                    removed.elements = drained;
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(removed))))
        }
        B_ARRAY_CONCAT => {
            let mut out = JsArray::new(Some(realm.array_proto));
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get(r) {
                    out.elements.extend_from_slice(&arr.elements);
                } else {
                    out.elements.push(this_val);
                }
            }
            for &a in args {
                if let Some(ar) = a.as_obj() {
                    if let HeapObj::Array(arr) = heap.get(ar) {
                        out.elements.extend_from_slice(&arr.elements);
                        continue;
                    }
                }
                out.elements.push(a);
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))))
        }
        B_ARRAY_JOIN => {
            let sep_sr = if args.is_empty() || arg(0).is_undefined() {
                wk.str_comma
            } else {
                value_to_string(arg(0), heap, strings, wk)
            };
            let sep = strings.get(sep_sr).to_rust_string();
            let mut out = String::new();
            if let Some(r) = this_val.as_obj() {
                let elems = match heap.get(r) {
                    HeapObj::Array(arr) => arr.elements.clone(),
                    _ => Vec::new(),
                };
                for (i, el) in elems.into_iter().enumerate() {
                    if i > 0 {
                        out.push_str(&sep);
                    }
                    if !el.is_nullish() {
                        let s = value_to_string(el, heap, strings, wk);
                        out.push_str(&strings.get(s).to_rust_string());
                    }
                }
            }
            Ok(JsValue::from_str(strings.intern_str(&out)))
        }
        B_ARRAY_INDEX_OF => {
            let search = arg(0);
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get(r) {
                    if arr.props.is_some() {
                        return Ok(JsValue::from_i32(-2));
                    }
                    let from = if args.len() >= 2 {
                        resolve_slice_index(value_to_f64(arg(1), strings) as i64, arr.elements.len())
                    } else {
                        0
                    };
                    let mut saw_empty = false;
                    for i in from..arr.elements.len() {
                        let el = arr.elements[i];
                        if el.is_empty() {
                            saw_empty = true;
                        } else if strict_eq_heap(el, search, heap) {
                            return Ok(JsValue::from_i32(i as i32));
                        }
                    }
                    if saw_empty {
                        return Ok(JsValue::from_i32(-2));
                    }
                    return Ok(JsValue::from_i32(-1));
                }
            }
            Ok(JsValue::from_i32(-2))
        }
        B_ARRAY_INCLUDES => {
            let search = arg(0);
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get(r) {
                    let from = if args.len() >= 2 {
                        resolve_slice_index(value_to_f64(arg(1), strings) as i64, arr.elements.len())
                    } else {
                        0
                    };
                    for i in from..arr.elements.len() {
                        let el = arr.elements[i];
                        let v = if el.is_empty() { JsValue::UNDEFINED } else { el };
                        if same_value_zero_heap(v, search, heap) {
                            return Ok(JsValue::TRUE);
                        }
                    }
                }
            }
            Ok(JsValue::FALSE)
        }
        B_ARRAY_REVERSE => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get_mut(r) {
                    arr.elements.reverse();
                }
            }
            Ok(this_val)
        }
        B_ARRAY_FILL => {
            let val = arg(0);
            let start_opt = if args.len() >= 2 && !arg(1).is_undefined() { Some(value_to_f64(arg(1), strings) as i64) } else { None };
            let end_opt = if args.len() >= 3 && !arg(2).is_undefined() { Some(value_to_f64(arg(2), strings) as i64) } else { None };
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(arr) = heap.get_mut(r) {
                    let len = arr.elements.len();
                    let s = start_opt.map_or(0, |i| resolve_slice_index(i, len));
                    let e = end_opt.map_or(len, |i| resolve_slice_index(i, len));
                    for i in s..e {
                        arr.elements[i] = val;
                    }
                }
            }
            Ok(this_val)
        }

        // --- String ---
        B_STRING_CTOR => {
            if args.is_empty() {
                Ok(JsValue::from_str(wk.empty))
            } else if arg(0).is_sym() {
                let s = match symbols.description(arg(0).as_sym_unchecked()) {
                    Some(sr) => format!("Symbol({})", strings.get(sr).to_rust_string()),
                    None => "Symbol()".to_string(),
                };
                Ok(JsValue::from_str(strings.intern_str(&s)))
            } else {
                Ok(JsValue::from_str(value_to_string(arg(0), heap, strings, wk)))
            }
        }
        B_STRING_FROM_CHAR_CODE => {
            let units: Vec<u16> = args
                .iter()
                .map(|&a| (to_int32_f64(value_to_f64(a, strings)) & 0xFFFF) as u16)
                .collect();
            Ok(JsValue::from_str(strings.intern_utf16(&units)))
        }
        B_STRING_CHAR_AT => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let idx = value_to_f64(arg(0), strings) as isize;
            let unit = if idx >= 0 { strings.get(sr).code_unit_at(idx as usize) } else { None };
            match unit {
                Some(u) => Ok(JsValue::from_str(strings.intern_utf16(&[u]))),
                None => Ok(JsValue::from_str(wk.empty)),
            }
        }
        B_STRING_CHAR_CODE_AT => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let idx = value_to_f64(arg(0), strings) as isize;
            let unit = if idx >= 0 { strings.get(sr).code_unit_at(idx as usize) } else { None };
            match unit {
                Some(u) => Ok(JsValue::from_i32(u as i32)),
                None => Ok(JsValue::NAN),
            }
        }
        B_STRING_SLICE => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let units = strings.get(sr).to_utf16();
            let len = units.len();
            let s = if args.is_empty() || arg(0).is_undefined() { 0 } else { resolve_slice_index(value_to_f64(arg(0), strings) as i64, len) };
            let e = if args.len() < 2 || arg(1).is_undefined() { len } else { resolve_slice_index(value_to_f64(arg(1), strings) as i64, len) };
            let slice = if s < e { &units[s..e] } else { &[] };
            Ok(JsValue::from_str(strings.intern_utf16(slice)))
        }
        B_STRING_SUBSTRING => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let units = strings.get(sr).to_utf16();
            let len = units.len();
            let clamp = |v: JsValue, def: usize| {
                if v.is_undefined() { def } else {
                    let f = value_to_f64(v, strings);
                    if f.is_nan() || f < 0.0 { 0 } else { (f as usize).min(len) }
                }
            };
            let mut s = clamp(arg(0), 0);
            let mut e = clamp(arg(1), len);
            if s > e { core::mem::swap(&mut s, &mut e); }
            Ok(JsValue::from_str(strings.intern_utf16(&units[s..e])))
        }
        B_STRING_INDEX_OF => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let needle_sr = value_to_string(arg(0), heap, strings, wk);
            let hay = strings.get(sr).to_rust_string();
            let needle = strings.get(needle_sr).to_rust_string();
            let from = if args.len() >= 2 {
                (value_to_f64(arg(1), strings).max(0.0) as usize).min(hay.len())
            } else { 0 };
            let res = hay.get(from..).and_then(|sub| sub.find(&needle)).map_or(-1, |p| (from + p) as i32);
            Ok(JsValue::from_i32(res))
        }
        B_STRING_INCLUDES => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let needle_sr = value_to_string(arg(0), heap, strings, wk);
            let hay = strings.get(sr).to_rust_string();
            let needle = strings.get(needle_sr).to_rust_string();
            Ok(JsValue::from_bool(hay.contains(&needle)))
        }
        B_STRING_STARTS_WITH => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let needle_sr = value_to_string(arg(0), heap, strings, wk);
            let hay = strings.get(sr).to_rust_string();
            let needle = strings.get(needle_sr).to_rust_string();
            Ok(JsValue::from_bool(hay.starts_with(&needle)))
        }
        B_STRING_ENDS_WITH => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let needle_sr = value_to_string(arg(0), heap, strings, wk);
            let hay = strings.get(sr).to_rust_string();
            let needle = strings.get(needle_sr).to_rust_string();
            Ok(JsValue::from_bool(hay.ends_with(&needle)))
        }
        B_STRING_SPLIT => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let hay = strings.get(sr).to_rust_string();
            let limit = if args.len() >= 2 && !arg(1).is_undefined() {
                (to_int32_f64(value_to_f64(arg(1), strings)) as u32) as usize
            } else {
                usize::MAX
            };
            let mut arr = JsArray::new(Some(realm.array_proto));
            if limit == 0 {
                return Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(arr))));
            }
            if args.is_empty() || arg(0).is_undefined() {
                arr.elements.push(JsValue::from_str(sr));
            } else if let Some(rr) = arg(0).as_obj() {
                if matches!(heap.get(rr), HeapObj::RegExp(_)) {
                    let parts: Vec<Option<String>> = match heap.get(rr) {
                        HeapObj::RegExp(re) => {
                            let mut out = Vec::new();
                            let mut last = 0usize;
                            for m in re.regex.find_iter(&hay) {
                                let r = m.range();
                                if r.start == r.end && r.end == last && !out.is_empty() {
                                    continue;
                                }
                                out.push(Some(hay[last..r.start].to_string()));
                                for cap in m.captures.iter() {
                                    out.push(cap.as_ref().map(|cr| hay[cr.clone()].to_string()));
                                }
                                last = r.end;
                                if out.len() >= limit { break; }
                            }
                            if out.len() < limit {
                                out.push(Some(hay[last..].to_string()));
                            }
                            out.truncate(limit);
                            out
                        }
                        _ => Vec::new(),
                    };
                    for p in parts {
                        match p {
                            Some(s) => arr.elements.push(JsValue::from_str(strings.intern_str(&s))),
                            None => arr.elements.push(JsValue::UNDEFINED),
                        }
                    }
                    return Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(arr))));
                }
                let sep_sr = value_to_string(arg(0), heap, strings, wk);
                let sep = strings.get(sep_sr).to_rust_string();
                if sep.is_empty() {
                    for ch in hay.chars().take(limit) {
                        let mut buf = [0u8; 4];
                        arr.elements.push(JsValue::from_str(strings.intern_str(ch.encode_utf8(&mut buf))));
                    }
                } else {
                    for part in hay.split(&sep).take(limit) {
                        arr.elements.push(JsValue::from_str(strings.intern_str(part)));
                    }
                }
            } else {
                let sep_sr = value_to_string(arg(0), heap, strings, wk);
                let sep = strings.get(sep_sr).to_rust_string();
                if sep.is_empty() {
                    for ch in hay.chars().take(limit) {
                        let mut buf = [0u8; 4];
                        arr.elements.push(JsValue::from_str(strings.intern_str(ch.encode_utf8(&mut buf))));
                    }
                } else {
                    for part in hay.split(&sep).take(limit) {
                        arr.elements.push(JsValue::from_str(strings.intern_str(part)));
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(arr))))
        }
        B_STRING_TRIM => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let trimmed = strings.get(sr).to_rust_string().trim().to_string();
            Ok(JsValue::from_str(strings.intern_str(&trimmed)))
        }
        B_STRING_TO_LOWER => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let s = strings.get(sr).to_rust_string().to_lowercase();
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_STRING_TO_UPPER => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let s = strings.get(sr).to_rust_string().to_uppercase();
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_STRING_REPEAT => {
            if this_val.is_sym() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a string"));
            }
            let sr = value_to_string(this_val, heap, strings, wk);
            let n = to_number_checked(arg(0), heap, strings, wk, realm)?;
            let count = if n.is_nan() { 0.0 } else { n.trunc() };
            if count < 0.0 || !count.is_finite() {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid count value"));
            }
            let base = strings.get(sr).to_rust_string();
            if base.is_empty() || count == 0.0 {
                return Ok(JsValue::from_str(wk.empty));
            }
            if count * (base.len() as f64) > 32.0 * 1024.0 * 1024.0 {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid string length"));
            }
            let s = base.repeat(count as usize);
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_STRING_REPLACE => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let hay = strings.get(sr).to_rust_string();
            let repl_sr = value_to_string(arg(1), heap, strings, wk);
            let repl = strings.get(repl_sr).to_rust_string();
            if let Some(rr) = arg(0).as_obj() {
                if let HeapObj::RegExp(re) = heap.get(rr) {
                    let is_global = re.global;
                    let mut out = String::new();
                    let mut last_end = 0;
                    if is_global {
                        for m in re.regex.find_iter(&hay) {
                            out.push_str(&hay[last_end..m.range().start]);
                            out.push_str(&repl);
                            last_end = m.range().end;
                        }
                        out.push_str(&hay[last_end..]);
                    } else if let Some(m) = re.regex.find(&hay) {
                        out.push_str(&hay[..m.range().start]);
                        out.push_str(&repl);
                        out.push_str(&hay[m.range().end..]);
                    } else {
                        out = hay;
                    }
                    if is_global {
                        if let HeapObj::RegExp(re_mut) = heap.get_mut(rr) {
                            re_mut.last_index = 0;
                        }
                    }
                    return Ok(JsValue::from_str(strings.intern_str(&out)));
                }
            }
            let find_sr = value_to_string(arg(0), heap, strings, wk);
            let find = strings.get(find_sr).to_rust_string();
            let out = hay.replacen(&find, &repl, 1);
            Ok(JsValue::from_str(strings.intern_str(&out)))
        }
        B_STRING_MATCH => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let hay = strings.get(sr).to_rust_string();
            let re_ref = if let Some(rr) = arg(0).as_obj() {
                if matches!(heap.get(rr), HeapObj::RegExp(_)) {
                    rr
                } else {
                    let pat_sr = value_to_string(arg(0), heap, strings, wk);
                    let pat = strings.get(pat_sr).to_rust_string();
                    let re = JsRegExp::compile(&pat, "", strings, Some(realm.regexp_proto))
                        .map_err(|e| make_error_obj(heap, strings, wk, realm.syntax_error_proto, "SyntaxError", &e))?;
                    heap.alloc(HeapObj::RegExp(re))
                }
            } else {
                let pat = if arg(0).is_undefined() { String::new() } else {
                    let pat_sr = value_to_string(arg(0), heap, strings, wk);
                    strings.get(pat_sr).to_rust_string()
                };
                let re = JsRegExp::compile(&pat, "", strings, Some(realm.regexp_proto))
                    .map_err(|e| make_error_obj(heap, strings, wk, realm.syntax_error_proto, "SyntaxError", &e))?;
                heap.alloc(HeapObj::RegExp(re))
            };
            let is_global = match heap.get(re_ref) {
                HeapObj::RegExp(re) => re.global,
                _ => false,
            };
            if is_global {
                let matches: Vec<String> = match heap.get(re_ref) {
                    HeapObj::RegExp(re) => re.regex.find_iter(&hay).map(|m| hay[m.range()].to_string()).collect(),
                    _ => Vec::new(),
                };
                if matches.is_empty() {
                    Ok(JsValue::NULL)
                } else {
                    let mut arr = JsArray::new(Some(realm.array_proto));
                    for m in matches {
                        arr.elements.push(JsValue::from_str(strings.intern_str(&m)));
                    }
                    Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(arr))))
                }
            } else {
                regexp_exec_impl(re_ref, &hay, heap, strings, wk, realm)
            }
        }
        B_STRING_SEARCH => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let hay = strings.get(sr).to_rust_string();
            let pos = if let Some(rr) = arg(0).as_obj() {
                if let HeapObj::RegExp(re) = heap.get(rr) {
                    re.regex.find(&hay).map_or(-1, |m| m.range().start as i32)
                } else { -1 }
            } else {
                let pat = if arg(0).is_undefined() { String::new() } else {
                    let pat_sr = value_to_string(arg(0), heap, strings, wk);
                    strings.get(pat_sr).to_rust_string()
                };
                let re = JsRegExp::compile(&pat, "", strings, Some(realm.regexp_proto))
                    .map_err(|e| make_error_obj(heap, strings, wk, realm.syntax_error_proto, "SyntaxError", &e))?;
                re.regex.find(&hay).map_or(-1, |m| m.range().start as i32)
            };
            Ok(JsValue::from_i32(pos))
        }
        B_REGEXP_CTOR => {
            let pat = if arg(0).is_undefined() {
                String::new()
            } else if let Some(rr) = arg(0).as_obj() {
                if let HeapObj::RegExp(re) = heap.get(rr) {
                    strings.get(re.source).to_rust_string()
                } else {
                    let sr = value_to_string(arg(0), heap, strings, wk);
                    strings.get(sr).to_rust_string()
                }
            } else {
                let sr = value_to_string(arg(0), heap, strings, wk);
                strings.get(sr).to_rust_string()
            };
            let flg = if args.len() < 2 || arg(1).is_undefined() {
                if let Some(rr) = arg(0).as_obj() {
                    if let HeapObj::RegExp(re) = heap.get(rr) {
                        strings.get(re.flags).to_rust_string()
                    } else { String::new() }
                } else { String::new() }
            } else {
                let sr = value_to_string(arg(1), heap, strings, wk);
                strings.get(sr).to_rust_string()
            };
            let re = JsRegExp::compile(&pat, &flg, strings, Some(realm.regexp_proto))
                .map_err(|e| make_error_obj(heap, strings, wk, realm.syntax_error_proto, "SyntaxError", &e))?;
            Ok(JsValue::from_obj(heap.alloc(HeapObj::RegExp(re))))
        }
        B_REGEXP_TEST => {
            let Some(rr) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "RegExp.prototype.test requires a RegExp"));
            };
            let sr = value_to_string(arg(0), heap, strings, wk);
            let hay = strings.get(sr).to_rust_string();
            let res = regexp_exec_impl(rr, &hay, heap, strings, wk, realm)?;
            Ok(JsValue::from_bool(!res.is_null()))
        }
        B_REGEXP_EXEC => {
            let Some(rr) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "RegExp.prototype.exec requires a RegExp"));
            };
            let sr = value_to_string(arg(0), heap, strings, wk);
            let hay = strings.get(sr).to_rust_string();
            regexp_exec_impl(rr, &hay, heap, strings, wk, realm)
        }
        B_REGEXP_TO_STRING => {
            if let Some(rr) = this_val.as_obj() {
                if let HeapObj::RegExp(re) = heap.get(rr) {
                    let s = format!("/{}/{}", strings.get(re.source).to_rust_string(), strings.get(re.flags).to_rust_string());
                    return Ok(JsValue::from_str(strings.intern_str(&s)));
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "RegExp.prototype.toString requires a RegExp"))
        }
        B_REFLECT_HAS => {
            let Some(r) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Reflect.has called on non-object"));
            };
            let key = if arg(1).is_sym() {
                PropKey::Sym(arg(1).as_sym_unchecked())
            } else {
                PropKey::Str(value_to_string(arg(1), heap, strings, wk))
            };
            if let HeapObj::Object(o) = heap.get(r) {
                if let Some(mns) = &o.module_ns {
                    if let PropKey::Str(ksr) = key {
                        if mns.iter().any(|(en, _, _)| *en == ksr) {
                            return Ok(JsValue::TRUE);
                        }
                    }
                }
            }
            Ok(JsValue::from_bool(lookup_data_prop_chain(heap, r, key).is_some()))
        }
        B_REFLECT_DELETE => {
            let Some(r) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Reflect.deleteProperty called on non-object"));
            };
            let key = if arg(1).is_sym() {
                PropKey::Sym(arg(1).as_sym_unchecked())
            } else {
                PropKey::Str(value_to_string(arg(1), heap, strings, wk))
            };
            if let HeapObj::Object(o) = heap.get(r) {
                if let Some(mns) = &o.module_ns {
                    if let PropKey::Str(ksr) = key {
                        return Ok(JsValue::from_bool(!mns.iter().any(|(en, _, _)| *en == ksr)));
                    }
                }
            }
            let ok = heap.own_props_mut(r).map_or(true, |p| prop_list_delete(p, key));
            if ok {
                if let HeapObj::Object(o) = heap.get_mut(r) {
                    if let Some(ma) = &mut o.mapped_args {
                        ma.1.retain(|(k, _)| *k != key);
                    }
                }
            }
            Ok(JsValue::from_bool(ok))
        }
        B_REFLECT_OWN_KEYS => {
            let Some(r) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Reflect.ownKeys called on non-object"));
            };
            let mut out = JsArray::new(Some(realm.array_proto));
            let mut str_keys: Vec<(StrRef, ())> = Vec::new();
            let mut sym_keys: Vec<u32> = Vec::new();
            match heap.get(r) {
                HeapObj::Array(a) => {
                    let len = a.elements.len();
                    for i in 0..len {
                        if !a.elements[i].is_empty() {
                            str_keys.push((strings.intern_str(&i.to_string()), ()));
                        }
                    }
                    str_keys.push((wk.length, ()));
                }
                HeapObj::TypedArray(t) => {
                    if let Some(len) = t.effective_length(heap) {
                        for i in 0..len {
                            str_keys.push((strings.intern_str(&i.to_string()), ()));
                        }
                    }
                }
                HeapObj::Object(o) => {
                    if let Some(bp) = o.primitive {
                        if let Some(sr) = bp.as_str() {
                            let len = strings.get(sr).len();
                            for i in 0..len {
                                str_keys.push((strings.intern_str(&i.to_string()), ()));
                            }
                            str_keys.push((wk.length, ()));
                        }
                    }
                }
                _ => {}
            }
            if let Some(props) = heap.own_props(r).cloned() {
                for (k, _) in props {
                    match k {
                        PropKey::Str(sr) => {
                            if !str_keys.iter().any(|(existing, _)| *existing == sr) {
                                str_keys.push((sr, ()));
                            }
                        }
                        PropKey::Sym(id) => {
                            if !sym_keys.contains(&id) {
                                sym_keys.push(id);
                            }
                        }
                    }
                }
            }
            if matches!(heap.get(r), HeapObj::Object(o) if o.module_ns.is_some()) {
                sort_module_ns_str_keys(&mut str_keys, strings);
            } else {
                sort_ordinary_str_keys(&mut str_keys, strings);
            }
            for (sr, _) in str_keys {
                out.elements.push(JsValue::from_str(sr));
            }
            for id in sym_keys {
                out.elements.push(JsValue::from_sym(id));
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))))
        }

        // --- Number & Boolean ---
        B_NUMBER_CTOR => {
            if args.is_empty() {
                Ok(JsValue::ZERO)
            } else {
                let v = arg(0);
                if v.is_sym() {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a number"));
                }
                if let Some(br) = v.as_bigint() {
                    if let HeapObj::BigInt(bi) = heap.get(br) {
                        return Ok(JsValue::from_number(bi.to_f64()));
                    }
                }
                Ok(JsValue::from_number(value_to_f64(v, strings)))
            }
        }
        B_NUMBER_IS_NAN => Ok(JsValue::from_bool(arg(0).is_f64() && arg(0).as_f64_unchecked().is_nan())),
        B_NUMBER_IS_FINITE => Ok(JsValue::from_bool(arg(0).is_int32() || (arg(0).is_f64() && arg(0).as_f64_unchecked().is_finite()))),
        B_NUMBER_IS_INTEGER => {
            let v = arg(0);
            let ok = if v.is_int32() {
                true
            } else if v.is_f64() {
                let f = v.as_f64_unchecked();
                f.is_finite() && f.trunc() == f
            } else {
                false
            };
            Ok(JsValue::from_bool(ok))
        }
        B_NUMBER_IS_SAFE_INTEGER => {
            let v = arg(0);
            let ok = if v.is_int32() {
                true
            } else if v.is_f64() {
                let f = v.as_f64_unchecked();
                f.is_finite() && f.trunc() == f && f.abs() <= 9007199254740991.0
            } else {
                false
            };
            Ok(JsValue::from_bool(ok))
        }
        B_NUMBER_TO_FIXED => {
            let n = this_number_value(this_val, heap, strings, wk, realm)?;
            let df = if args.is_empty() || arg(0).is_undefined() { 0.0 } else { to_number_checked(arg(0), heap, strings, wk, realm)? };
            let di = if df.is_nan() { 0.0 } else { df.trunc() };
            if !(0.0..=100.0).contains(&di) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "toFixed() digits argument must be between 0 and 100"));
            }
            if !n.is_finite() {
                return Ok(JsValue::from_str(strings.intern_str(&js_number_to_string(n))));
            }
            let s = format!("{:.*}", di as usize, n);
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_NUMBER_TO_EXPONENTIAL => {
            let n = this_number_value(this_val, heap, strings, wk, realm)?;
            if args.is_empty() || arg(0).is_undefined() {
                if !n.is_finite() {
                    return Ok(JsValue::from_str(strings.intern_str(&js_number_to_string(n))));
                }
                let s = format!("{:e}", n).replace("e", "e+").replace("e+-", "e-");
                return Ok(JsValue::from_str(strings.intern_str(&s)));
            }
            let df = to_number_checked(arg(0), heap, strings, wk, realm)?;
            if !n.is_finite() {
                return Ok(JsValue::from_str(strings.intern_str(&js_number_to_string(n))));
            }
            let di = if df.is_nan() { 0.0 } else { df.trunc() };
            if !(0.0..=100.0).contains(&di) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "toExponential() argument must be between 0 and 100"));
            }
            let s = format!("{:.*e}", di as usize, n).replace("e", "e+").replace("e+-", "e-");
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_NUMBER_TO_PRECISION => {
            let n = this_number_value(this_val, heap, strings, wk, realm)?;
            if args.is_empty() || arg(0).is_undefined() {
                return Ok(JsValue::from_str(strings.intern_str(&js_number_to_string(n))));
            }
            let pf = to_number_checked(arg(0), heap, strings, wk, realm)?;
            if !n.is_finite() {
                return Ok(JsValue::from_str(strings.intern_str(&js_number_to_string(n))));
            }
            let pi = if pf.is_nan() { 0.0 } else { pf.trunc() };
            if !(1.0..=100.0).contains(&pi) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "toPrecision() argument must be between 1 and 100"));
            }
            let s = format!("{:.*}", (pi as usize).saturating_sub(1), n);
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_NUMBER_TO_STRING => {
            let n = this_number_value(this_val, heap, strings, wk, realm)?;
            let radix_f = if args.is_empty() || arg(0).is_undefined() {
                10.0
            } else {
                let f = to_number_checked(arg(0), heap, strings, wk, realm)?;
                if f.is_nan() { 0.0 } else { f.trunc() }
            };
            if !(2.0..=36.0).contains(&radix_f) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "toString() radix argument must be between 2 and 36"));
            }
            let radix = radix_f as u32;
            if !n.is_finite() || n == 0.0 || radix == 10 {
                return Ok(JsValue::from_str(strings.intern_str(&js_number_to_string(n))));
            }
            const DIGITS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
            let neg = n < 0.0;
            let abs = n.abs();
            let mut int_part = abs.trunc();
            let mut frac = abs - int_part;
            let mut buf = Vec::new();
            if int_part == 0.0 {
                buf.push(b'0');
            } else {
                while int_part >= 1.0 {
                    let rem = (int_part % (radix as f64)) as usize;
                    buf.push(DIGITS[rem]);
                    int_part = (int_part / (radix as f64)).floor();
                }
                if neg { buf.push(b'-'); }
                buf.reverse();
            }
            if neg && buf[0] != b'-' { buf.insert(0, b'-'); }
            if frac > 0.0 {
                buf.push(b'.');
                for _ in 0..20 {
                    if frac == 0.0 { break; }
                    frac *= radix as f64;
                    let d = frac.floor() as usize;
                    buf.push(DIGITS[d.min(35)]);
                    frac -= d as f64;
                }
            }
            let s = String::from_utf8(buf).unwrap();
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_BOOLEAN_CTOR => {
            let v = arg(0);
            let b = if v.is_bool() { v.as_bool_unchecked() }
                else if v.is_int32() { v.as_i32_unchecked() != 0 }
                else if v.is_f64() { let d = v.as_f64_unchecked(); d != 0.0 && !d.is_nan() }
                else if v.is_nullish() { false }
                else if v.is_str() { !strings.is_empty(v.as_str_unchecked()) }
                else { true };
            Ok(JsValue::from_bool(b))
        }

        // --- Math ---
        B_MATH_ABS => Ok(JsValue::from_number(value_to_f64(arg(0), strings).abs())),
        B_MATH_FLOOR => Ok(JsValue::from_number(value_to_f64(arg(0), strings).floor())),
        B_MATH_CEIL => Ok(JsValue::from_number(value_to_f64(arg(0), strings).ceil())),
        B_MATH_ROUND => {
            let x = value_to_f64(arg(0), strings);
            let r = if x.is_nan() || x.is_infinite() || x == 0.0 { x } else { (x + 0.5).floor() };
            Ok(JsValue::from_number(r))
        }
        B_MATH_TRUNC => Ok(JsValue::from_number(value_to_f64(arg(0), strings).trunc())),
        B_MATH_SQRT => Ok(JsValue::from_number(value_to_f64(arg(0), strings).sqrt())),
        B_MATH_POW => Ok(JsValue::from_number(value_to_f64(arg(0), strings).powf(value_to_f64(arg(1), strings)))),
        B_MATH_SIN => Ok(JsValue::from_number(value_to_f64(arg(0), strings).sin())),
        B_MATH_COS => Ok(JsValue::from_number(value_to_f64(arg(0), strings).cos())),
        B_MATH_TAN => Ok(JsValue::from_number(value_to_f64(arg(0), strings).tan())),
        B_MATH_ACOS => Ok(JsValue::from_number(value_to_f64(arg(0), strings).acos())),
        B_MATH_SUM_PRECISE => {
            let Some(r) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Math.sumPrecise requires an iterable"));
            };
            let items: Vec<JsValue> = match heap.get(r) {
                HeapObj::Array(a) => a.elements.clone(),
                HeapObj::Set(s) => s.entries.clone(),
                _ => return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Math.sumPrecise requires an iterable")),
            };
            let mut nan = false;
            let mut pinf = false;
            let mut ninf = false;
            let mut all_neg_zero = true;
            let mut partials: Vec<f64> = Vec::new();
            for v in items {
                if !v.is_number() {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Math.sumPrecise: element is not a number"));
                }
                let x = v.to_f64();
                if x.is_nan() { nan = true; continue; }
                if x == f64::INFINITY { pinf = true; continue; }
                if x == f64::NEG_INFINITY { ninf = true; continue; }
                if !(x == 0.0 && x.is_sign_negative()) { all_neg_zero = false; }
                let mut x = x;
                let mut i = 0;
                for j in 0..partials.len() {
                    let mut y = partials[j];
                    if x.abs() < y.abs() { core::mem::swap(&mut x, &mut y); }
                    let hi = x + y;
                    let lo = y - (hi - x);
                    if lo != 0.0 { partials[i] = lo; i += 1; }
                    x = hi;
                }
                partials.truncate(i);
                partials.push(x);
            }
            if nan || (pinf && ninf) { return Ok(JsValue::NAN); }
            if pinf { return Ok(JsValue::from_f64(f64::INFINITY)); }
            if ninf { return Ok(JsValue::from_f64(f64::NEG_INFINITY)); }
            if partials.is_empty() {
                return Ok(JsValue::from_f64(if all_neg_zero { -0.0 } else { 0.0 }));
            }
            let mut total = 0.0;
            for p in partials.iter().rev() { total += *p; }
            Ok(JsValue::from_number(total))
        }
        B_MATH_ACOSH => Ok(JsValue::from_number(value_to_f64(arg(0), strings).acosh())),
        B_MATH_ASIN => Ok(JsValue::from_number(value_to_f64(arg(0), strings).asin())),
        B_MATH_ASINH => Ok(JsValue::from_number(value_to_f64(arg(0), strings).asinh())),
        B_MATH_ATAN => Ok(JsValue::from_number(value_to_f64(arg(0), strings).atan())),
        B_MATH_ATANH => Ok(JsValue::from_number(value_to_f64(arg(0), strings).atanh())),
        B_MATH_ATAN2 => Ok(JsValue::from_number(value_to_f64(arg(0), strings).atan2(value_to_f64(arg(1), strings)))),
        B_MATH_CBRT => Ok(JsValue::from_number(value_to_f64(arg(0), strings).cbrt())),
        B_MATH_COSH => Ok(JsValue::from_number(value_to_f64(arg(0), strings).cosh())),
        B_MATH_EXPM1 => Ok(JsValue::from_number(value_to_f64(arg(0), strings).exp_m1())),
        B_MATH_FROUND => Ok(JsValue::from_number((value_to_f64(arg(0), strings) as f32) as f64)),
        B_MATH_HYPOT => {
            let mut sum_sq = 0.0_f64;
            let mut has_inf = false;
            let mut has_nan = false;
            for &a in args {
                let x = value_to_f64(a, strings);
                if x.is_infinite() { has_inf = true; }
                else if x.is_nan() { has_nan = true; }
                else { sum_sq += x * x; }
            }
            let res = if has_inf { f64::INFINITY } else if has_nan { f64::NAN } else { sum_sq.sqrt() };
            Ok(JsValue::from_number(res))
        }
        B_MATH_LOG => Ok(JsValue::from_number(value_to_f64(arg(0), strings).ln())),
        B_MATH_LOG1P => Ok(JsValue::from_number(value_to_f64(arg(0), strings).ln_1p())),
        B_MATH_LOG10 => Ok(JsValue::from_number(value_to_f64(arg(0), strings).log10())),
        B_MATH_LOG2 => Ok(JsValue::from_number(value_to_f64(arg(0), strings).log2())),
        B_MATH_SINH => Ok(JsValue::from_number(value_to_f64(arg(0), strings).sinh())),
        B_MATH_TANH => Ok(JsValue::from_number(value_to_f64(arg(0), strings).tanh())),
        B_MATH_EXP => Ok(JsValue::from_number(value_to_f64(arg(0), strings).exp())),
        B_MATH_RANDOM => Ok(JsValue::from_f64(0.5)),
        B_MATH_SIGN => {
            let x = value_to_f64(arg(0), strings);
            let r = if x.is_nan() || x == 0.0 { x } else if x > 0.0 { 1.0 } else { -1.0 };
            Ok(JsValue::from_number(r))
        }
        B_MATH_CLZ32 => {
            let u = to_int32_f64(value_to_f64(arg(0), strings)) as u32;
            Ok(JsValue::from_i32(u.leading_zeros() as i32))
        }
        B_MATH_IMUL => {
            let a = to_int32_f64(value_to_f64(arg(0), strings));
            let b = to_int32_f64(value_to_f64(arg(1), strings));
            Ok(JsValue::from_i32(a.wrapping_mul(b)))
        }
        B_MATH_MAX => {
            let mut best = f64::NEG_INFINITY;
            for &a in args {
                let x = value_to_f64(a, strings);
                if x.is_nan() { return Ok(JsValue::NAN); }
                if x > best || (x == 0.0 && best == 0.0 && !x.is_sign_negative()) { best = x; }
            }
            Ok(JsValue::from_number(best))
        }
        B_MATH_MIN => {
            let mut best = f64::INFINITY;
            for &a in args {
                let x = value_to_f64(a, strings);
                if x.is_nan() { return Ok(JsValue::NAN); }
                if x < best || (x == 0.0 && best == 0.0 && x.is_sign_negative()) { best = x; }
            }
            Ok(JsValue::from_number(best))
        }
        B_MATH_F16ROUND => {
            let x = value_to_f64(arg(0), strings);
            Ok(JsValue::from_number(f64_to_f16_f64(x)))
        }
        B_ARRAY_FROM => {
            let src = arg(0);
            let mut elems = Vec::new();
            if let Some(sr) = src.as_str() {
                let s = strings.get(sr).to_rust_string();
                for ch in s.chars() {
                    let mut buf = [0u8; 4];
                    elems.push(JsValue::from_str(strings.intern_str(ch.encode_utf8(&mut buf))));
                }
            } else if let Some(r) = src.as_obj() {
                match heap.get(r) {
                    HeapObj::Array(a) => elems = a.elements.clone(),
                    HeapObj::Set(s) => elems = s.entries.clone(),
                    HeapObj::Map(m) => {
                        let pairs = m.entries.clone();
                        for (k, v) in pairs {
                            let pair = heap.alloc(HeapObj::Array(JsArray::from_vec(vec![k, v], Some(realm.array_proto))));
                            elems.push(JsValue::from_obj(pair));
                        }
                    }
                    _ => {
                        if let Some(lv) = lookup_data_prop_chain(heap, r, PropKey::Str(wk.length)) {
                            let len = value_to_f64(lv, strings).max(0.0).min(1_000_000.0) as usize;
                            for i in 0..len {
                                let k = PropKey::Str(strings.intern_str(&i.to_string()));
                                elems.push(lookup_data_prop_chain(heap, r, k).unwrap_or(JsValue::UNDEFINED));
                            }
                        }
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(elems, Some(realm.array_proto))))))
        }
        B_ARRAY_AT => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(a) = heap.get(r) {
                    let len = a.elements.len() as i64;
                    let idx_f = value_to_f64(arg(0), strings);
                    let mut k = if idx_f.is_nan() { 0 } else { idx_f.trunc() as i64 };
                    if k < 0 { k += len; }
                    if k >= 0 && k < len {
                        return Ok(a.elements[k as usize]);
                    }
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_ARRAY_FLAT => {
            let depth = if args.is_empty() || arg(0).is_undefined() {
                1usize
            } else {
                let d = value_to_f64(arg(0), strings);
                if d.is_nan() || d <= 0.0 { 0 } else if d.is_infinite() { usize::MAX } else { d.trunc() as usize }
            };
            let mut out = Vec::new();
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(a) = heap.get(r) {
                    let elems = a.elements.clone();
                    flatten_array_into(&elems, depth, heap, &mut out);
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(out, Some(realm.array_proto))))))
        }
        B_ARRAY_COPY_WITHIN => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(a) = heap.get_mut(r) {
                    let len = a.elements.len() as i64;
                    let norm = |v: JsValue, def: i64| -> usize {
                        if v.is_undefined() { return def.clamp(0, len) as usize; }
                        let f = value_to_f64(v, strings);
                        let i = if f.is_nan() { 0 } else { f.trunc() as i64 };
                        (if i < 0 { (len + i).max(0) } else { i.min(len) }) as usize
                    };
                    let to = norm(arg(0), 0);
                    let from = norm(arg(1), 0);
                    let end = norm(arg(2), len);
                    let count = (end.saturating_sub(from)).min((len as usize).saturating_sub(to));
                    if count > 0 {
                        let slice = a.elements[from..from + count].to_vec();
                        for (i, v) in slice.into_iter().enumerate() {
                            a.elements[to + i] = v;
                        }
                    }
                }
            }
            Ok(this_val)
        }
        B_ARRAY_TO_REVERSED => {
            let mut elems = if let Some(r) = this_val.as_obj() {
                match heap.get(r) { HeapObj::Array(a) => a.elements.clone(), _ => Vec::new() }
            } else { Vec::new() };
            elems.reverse();
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(elems, Some(realm.array_proto))))))
        }
        B_ARRAY_TO_SPLICED => {
            let mut elems = if let Some(r) = this_val.as_obj() {
                match heap.get(r) { HeapObj::Array(a) => a.elements.clone(), _ => Vec::new() }
            } else { Vec::new() };
            let len = elems.len() as i64;
            let sf = value_to_f64(arg(0), strings);
            let si = if sf.is_nan() { 0 } else { sf.trunc() as i64 };
            let start = (if si < 0 { (len + si).max(0) } else { si.min(len) }) as usize;
            let del = if args.len() < 2 {
                elems.len().saturating_sub(start)
            } else {
                let df = value_to_f64(arg(1), strings);
                if df.is_nan() || df <= 0.0 { 0 } else { (df.trunc() as usize).min(elems.len().saturating_sub(start)) }
            };
            let insert = if args.len() > 2 { &args[2..] } else { &[] };
            elems.splice(start..start + del, insert.iter().copied());
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(elems, Some(realm.array_proto))))))
        }
        B_ARRAY_WITH => {
            let mut elems = if let Some(r) = this_val.as_obj() {
                match heap.get(r) { HeapObj::Array(a) => a.elements.clone(), _ => Vec::new() }
            } else { Vec::new() };
            let len = elems.len() as i64;
            let idx_f = value_to_f64(arg(0), strings);
            let mut k = if idx_f.is_nan() { 0 } else { idx_f.trunc() as i64 };
            if k < 0 { k += len; }
            if k < 0 || k >= len {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid index"));
            }
            elems[k as usize] = arg(1);
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(JsArray::from_vec(elems, Some(realm.array_proto))))))
        }
        B_ARRAY_SORT => {
            if let Some(r) = this_val.as_obj() {
                let elems = match heap.get(r) { HeapObj::Array(a) => a.elements.clone(), _ => return Ok(this_val) };
                let mut keyed: Vec<(bool, String, JsValue)> = elems.into_iter().map(|v| {
                    if v.is_undefined() {
                        (true, String::new(), v)
                    } else {
                        let sr = value_to_string(v, heap, strings, wk);
                        (false, strings.get(sr).to_rust_string(), v)
                    }
                }).collect();
                keyed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                let sorted: Vec<JsValue> = keyed.into_iter().map(|(_, _, v)| v).collect();
                if let HeapObj::Array(a) = heap.get_mut(r) {
                    a.elements = sorted;
                }
            }
            Ok(this_val)
        }
        B_ARRAY_LAST_INDEX_OF => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Array(a) = heap.get(r) {
                    if a.elements.is_empty() { return Ok(JsValue::from_i32(-1)); }
                    let len = a.elements.len() as i64;
                    let from = if args.len() >= 2 {
                        let f = value_to_f64(arg(1), strings);
                        let i = if f.is_nan() { 0 } else { f.trunc() as i64 };
                        if i < 0 { len + i } else { i.min(len - 1) }
                    } else { len - 1 };
                    let needle = arg(0);
                    let mut idx = from;
                    while idx >= 0 {
                        let el = a.elements[idx as usize];
                        if !el.is_empty() && strict_eq_heap(el, needle, heap) {
                            return Ok(JsValue::from_i32(idx as i32));
                        }
                        idx -= 1;
                    }
                }
            }
            Ok(JsValue::from_i32(-1))
        }
        B_STRING_FROM_CODE_POINT => {
            let mut units: Vec<u16> = Vec::with_capacity(args.len());
            for &a in args {
                let f = to_number_checked(a, heap, strings, wk, realm)?;
                if !f.is_finite() || f < 0.0 || f > 0x10FFFF as f64 || f.trunc() != f {
                    return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid code point"));
                }
                let cp = f as u32;
                if cp <= 0xFFFF {
                    units.push(cp as u16);
                } else {
                    let v = cp - 0x10000;
                    units.push((0xD800 + (v >> 10)) as u16);
                    units.push((0xDC00 + (v & 0x3FF)) as u16);
                }
            }
            Ok(JsValue::from_str(strings.intern_utf16(&units)))
        }
        B_STRING_AT => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let units = strings.get(sr).to_utf16();
            let len = units.len() as i64;
            let idx_f = value_to_f64(arg(0), strings);
            let mut k = if idx_f.is_nan() { 0 } else { idx_f.trunc() as i64 };
            if k < 0 { k += len; }
            if k >= 0 && k < len {
                Ok(JsValue::from_str(strings.intern_utf16(&[units[k as usize]])))
            } else {
                Ok(JsValue::UNDEFINED)
            }
        }
        B_STRING_CODE_POINT_AT => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let units = strings.get(sr).to_utf16();
            let pf = value_to_f64(arg(0), strings);
            let pos = if pf.is_nan() { 0 } else { pf.trunc() as i64 };
            if pos < 0 || pos as usize >= units.len() {
                return Ok(JsValue::UNDEFINED);
            }
            let p = pos as usize;
            let first = units[p] as u32;
            if (0xD800..=0xDBFF).contains(&first) && p + 1 < units.len() {
                let second = units[p + 1] as u32;
                if (0xDC00..=0xDFFF).contains(&second) {
                    let cp = ((first - 0xD800) << 10) + (second - 0xDC00) + 0x10000;
                    return Ok(JsValue::from_i32(cp as i32));
                }
            }
            Ok(JsValue::from_i32(first as i32))
        }
        B_STRING_CONCAT => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let mut out = strings.get(sr).to_rust_string();
            for &a in args {
                let asr = value_to_string(a, heap, strings, wk);
                out.push_str(&strings.get(asr).to_rust_string());
            }
            Ok(JsValue::from_str(strings.intern_str(&out)))
        }
        B_STRING_LAST_INDEX_OF => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let hay = strings.get(sr).to_rust_string();
            let nsr = value_to_string(arg(0), heap, strings, wk);
            let needle = strings.get(nsr).to_rust_string();
            let pos = if args.len() >= 2 && !arg(1).is_undefined() {
                let f = value_to_f64(arg(1), strings);
                if f.is_nan() { hay.len() } else { f.max(0.0).min(hay.len() as f64) as usize }
            } else { hay.len() };
            let limit = (pos + needle.len()).min(hay.len());
            let mut bound = limit;
            while bound > 0 && !hay.is_char_boundary(bound) { bound -= 1; }
            let idx = hay[..bound].rfind(&needle).map_or(-1, |i| i as i32);
            Ok(JsValue::from_i32(idx))
        }
        B_STRING_NORMALIZE => {
            use unicode_normalization::UnicodeNormalization;
            if this_val.is_sym() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a string"));
            }
            let sr = value_to_string(this_val, heap, strings, wk);
            let form_str = if args.is_empty() || arg(0).is_undefined() {
                "NFC".to_string()
            } else {
                if arg(0).is_sym() {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a string"));
                }
                let fsr = value_to_string(arg(0), heap, strings, wk);
                strings.get(fsr).to_rust_string()
            };
            let s = strings.get(sr).to_rust_string();
            let norm: String = match form_str.as_str() {
                "NFC" => s.nfc().collect(),
                "NFD" => s.nfd().collect(),
                "NFKC" => s.nfkc().collect(),
                "NFKD" => s.nfkd().collect(),
                _ => return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "The normalization form should be one of NFC, NFD, NFKC, NFKD.")),
            };
            Ok(JsValue::from_str(strings.intern_str(&norm)))
        }
        B_STRING_PAD_START | B_STRING_PAD_END => {
            if this_val.is_sym() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a string"));
            }
            let sr = value_to_string(this_val, heap, strings, wk);
            let s_units = strings.get(sr).to_utf16();
            let target_f = to_number_checked(arg(0), heap, strings, wk, realm)?;
            let target_len = if target_f.is_nan() || target_f <= 0.0 {
                0usize
            } else {
                target_f.trunc().min(1_000_000.0) as usize
            };
            if target_len <= s_units.len() {
                return Ok(JsValue::from_str(sr));
            }
            let fill_units = if args.len() < 2 || arg(1).is_undefined() {
                vec![b' ' as u16]
            } else {
                if arg(1).is_sym() {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a string"));
                }
                let fsr = value_to_string(arg(1), heap, strings, wk);
                strings.get(fsr).to_utf16()
            };
            if fill_units.is_empty() {
                return Ok(JsValue::from_str(sr));
            }
            let pad_needed = target_len - s_units.len();
            let mut pad: Vec<u16> = Vec::with_capacity(pad_needed);
            while pad.len() < pad_needed {
                let rem = pad_needed - pad.len();
                let take = rem.min(fill_units.len());
                pad.extend_from_slice(&fill_units[..take]);
            }
            let mut out: Vec<u16> = Vec::with_capacity(target_len);
            if id == B_STRING_PAD_START {
                out.extend_from_slice(&pad);
                out.extend_from_slice(&s_units);
            } else {
                out.extend_from_slice(&s_units);
                out.extend_from_slice(&pad);
            }
            Ok(JsValue::from_str(strings.intern_utf16(&out)))
        }
        B_STRING_REPLACE_ALL => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let hay = strings.get(sr).to_rust_string();
            let nsr = value_to_string(arg(0), heap, strings, wk);
            let needle = strings.get(nsr).to_rust_string();
            let rsr = value_to_string(arg(1), heap, strings, wk);
            let rep = strings.get(rsr).to_rust_string();
            let out = hay.replace(&needle, &rep);
            Ok(JsValue::from_str(strings.intern_str(&out)))
        }
        B_STRING_TRIM_START => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let s = strings.get(sr).to_rust_string();
            Ok(JsValue::from_str(strings.intern_str(s.trim_start())))
        }
        B_STRING_TRIM_END => {
            let sr = value_to_string(this_val, heap, strings, wk);
            let s = strings.get(sr).to_rust_string();
            Ok(JsValue::from_str(strings.intern_str(s.trim_end())))
        }
        B_STRING_LOCALE_COMPARE => {
            let a = value_to_string(this_val, heap, strings, wk);
            let b = value_to_string(arg(0), heap, strings, wk);
            let ord = strings.get(a).cmp_utf16(strings.get(b));
            let res = match ord { core::cmp::Ordering::Less => -1, core::cmp::Ordering::Equal => 0, core::cmp::Ordering::Greater => 1 };
            Ok(JsValue::from_i32(res))
        }
        B_ENCODE_URI | B_ENCODE_URI_COMP => {
            let sr = value_to_string(arg(0), heap, strings, wk);
            let units = strings.get(sr).to_utf16();
            let comp = id == B_ENCODE_URI_COMP;
            let mut out = String::with_capacity(units.len());
            let mut i = 0;
            while i < units.len() {
                let u = units[i];
                if (0xDC00..=0xDFFF).contains(&u) {
                    return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed"));
                }
                let ch = if (0xD800..=0xDBFF).contains(&u) {
                    if i + 1 >= units.len() {
                        return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed"));
                    }
                    let u2 = units[i + 1];
                    if !(0xDC00..=0xDFFF).contains(&u2) {
                        return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed"));
                    }
                    i += 2;
                    let cp = 0x10000 + (((u as u32) - 0xD800) << 10) + ((u2 as u32) - 0xDC00);
                    char::from_u32(cp).unwrap()
                } else {
                    i += 1;
                    char::from_u32(u as u32).unwrap()
                };
                if ch.is_ascii() {
                    let b = ch as u8;
                    let keep = b.is_ascii_alphanumeric()
                        || matches!(b, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')')
                        || (!comp && matches!(b, b';' | b'/' | b'?' | b':' | b'@' | b'&' | b'=' | b'+' | b'$' | b',' | b'#'));
                    if keep {
                        out.push(ch);
                    } else {
                        out.push_str(&format!("%{:02X}", b));
                    }
                } else {
                    let mut buf = [0u8; 4];
                    for &b in ch.encode_utf8(&mut buf).as_bytes() {
                        out.push_str(&format!("%{:02X}", b));
                    }
                }
            }
            Ok(JsValue::from_str(strings.intern_str(&out)))
        }
        B_DECODE_URI | B_DECODE_URI_COMP => {
            let sr = value_to_string(arg(0), heap, strings, wk);
            let units = strings.get(sr).to_utf16();
            let comp = id == B_DECODE_URI_COMP;
            let mut out: Vec<u16> = Vec::with_capacity(units.len());
            let mut i = 0;
            while i < units.len() {
                let u = units[i];
                if u == b'%' as u16 {
                    let start = i;
                    if i + 2 >= units.len() {
                        return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed"));
                    }
                    let parse_hex_byte = |pos: usize| -> Option<u8> {
                        if pos + 2 >= units.len() || units[pos] != b'%' as u16 {
                            return None;
                        }
                        let (h1, h2) = (units[pos + 1], units[pos + 2]);
                        if h1 > 127 || h2 > 127 {
                            return None;
                        }
                        let s2 = [h1 as u8, h2 as u8];
                        let hex = core::str::from_utf8(&s2).ok()?;
                        u8::from_str_radix(hex, 16).ok()
                    };
                    let Some(b0) = parse_hex_byte(i) else {
                        return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed"));
                    };
                    i += 3;
                    if b0 < 0x80 {
                        if !comp && matches!(b0, b';' | b'/' | b'?' | b':' | b'@' | b'&' | b'=' | b'+' | b'$' | b',' | b'#') {
                            out.extend_from_slice(&units[start..i]);
                        } else {
                            out.push(b0 as u16);
                        }
                    } else {
                        let n = if b0 & 0xE0 == 0xC0 { 2 }
                            else if b0 & 0xF0 == 0xE0 { 3 }
                            else if b0 & 0xF8 == 0xF0 { 4 }
                            else { return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed")); };
                        let mut utf8_bytes = [0u8; 4];
                        utf8_bytes[0] = b0;
                        for j in 1..n {
                            let Some(bj) = parse_hex_byte(i) else {
                                return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed"));
                            };
                            if bj & 0xC0 != 0x80 {
                                return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed"));
                            }
                            utf8_bytes[j] = bj;
                            i += 3;
                        }
                        match core::str::from_utf8(&utf8_bytes[..n]) {
                            Ok(decoded_str) => {
                                let mut ubuf = [0u16; 2];
                                for ch in decoded_str.chars() {
                                    out.extend_from_slice(ch.encode_utf16(&mut ubuf));
                                }
                            }
                            Err(_) => return Err(make_error_obj(heap, strings, wk, realm.uri_error_proto, "URIError", "URI malformed")),
                        }
                    }
                } else {
                    out.push(u);
                    i += 1;
                }
            }
            Ok(JsValue::from_str(strings.intern_utf16(&out)))
        }
        B_WEAKREF_CTOR => {
            let target = arg(0);
            let valid = target.is_obj() || target.as_sym().map_or(false, |sid| symbols.key_for(sid).is_none());
            if !valid {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Invalid value used as weak ref target"));
            }
            let obj = JsObject::new_boxed(Some(realm.weakref_proto), target);
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
        }
        B_WEAKREF_DEREF => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Object(o) = heap.get(r) {
                    if let Some(pv) = o.primitive {
                        return Ok(pv);
                    }
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_BIGINT_AS_INT_N | B_BIGINT_AS_UINT_N => {
            let bits_f = value_to_f64(arg(0), strings);
            if !bits_f.is_finite() || bits_f < 0.0 {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid bits argument"));
            }
            let bits = bits_f.trunc() as u64;
            let Some(br) = arg(1).as_bigint() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert to BigInt"));
            };
            let val_i128 = match heap.get(br) {
                HeapObj::BigInt(bi) => bi.to_f64() as i128,
                _ => 0,
            };
            let res = if bits == 0 {
                JsBigInt::zero()
            } else if bits < 128 {
                let mask = (1u128 << bits) - 1;
                let u = (val_i128 as u128) & mask;
                if id == B_BIGINT_AS_INT_N && (u & (1u128 << (bits - 1))) != 0 {
                    let signed = (u as i128) - (1i128 << bits);
                    JsBigInt::from_i64(signed as i64)
                } else {
                    JsBigInt::from_u64(u as u64)
                }
            } else {
                match heap.get(br) { HeapObj::BigInt(bi) => bi.clone(), _ => JsBigInt::zero() }
            };
            Ok(JsValue::from_bigint(heap.alloc(HeapObj::BigInt(res))))
        }

        // --- Errors ---
        B_SUPPRESSED_ERROR_CTOR => {
            let mut obj = JsObject::new(Some(realm.suppressed_error_proto));
            obj.is_error = true;
            let k_err = PropKey::Str(strings.intern_str("error"));
            let k_sup = PropKey::Str(strings.intern_str("suppressed"));
            prop_list_define(&mut obj.props, k_err, PropDesc::data(arg(0)));
            prop_list_define(&mut obj.props, k_sup, PropDesc::data(arg(1)));
            if args.len() >= 3 && !arg(2).is_undefined() {
                let ms = value_to_string(arg(2), heap, strings, wk);
                prop_list_define(&mut obj.props, PropKey::Str(wk.message), PropDesc::data(JsValue::from_str(ms)));
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
        }
        B_ERROR_CTOR
        | B_TYPE_ERROR_CTOR
        | B_REF_ERROR_CTOR
        | B_RANGE_ERROR_CTOR
        | B_SYNTAX_ERROR_CTOR
        | B_EVAL_ERROR_CTOR
        | B_URI_ERROR_CTOR
        | B_AGGREGATE_ERROR_CTOR => {
            let proto = match id {
                B_ERROR_CTOR => realm.error_proto,
                B_TYPE_ERROR_CTOR => realm.type_error_proto,
                B_REF_ERROR_CTOR => realm.reference_error_proto,
                B_RANGE_ERROR_CTOR => realm.range_error_proto,
                B_SYNTAX_ERROR_CTOR => realm.syntax_error_proto,
                B_EVAL_ERROR_CTOR => realm.eval_error_proto,
                B_URI_ERROR_CTOR => realm.uri_error_proto,
                _ => realm.aggregate_error_proto,
            };
            let msg_idx = if id == B_AGGREGATE_ERROR_CTOR { 1 } else { 0 };
            let mut obj = JsObject::new(Some(proto));
            obj.is_error = true;
            if args.len() > msg_idx && !arg(msg_idx).is_undefined() {
                if arg(msg_idx).is_sym() {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a string"));
                }
                let sr = value_to_string(arg(msg_idx), heap, strings, wk);
                prop_list_define(&mut obj.props, PropKey::Str(wk.message), PropDesc::method(JsValue::from_str(sr), false));
            }
            let opts_idx = msg_idx + 1;
            if args.len() > opts_idx {
                if let Some(or) = arg(opts_idx).as_obj() {
                    let k_cause = PropKey::Str(strings.intern_str("cause"));
                    if let Some(cv) = lookup_data_prop_chain(heap, or, k_cause) {
                        prop_list_define(&mut obj.props, k_cause, PropDesc::method(cv, false));
                    }
                }
            }
            let err_ref = heap.alloc(HeapObj::Object(obj));
            if id == B_AGGREGATE_ERROR_CTOR {
                let k_errs = strings.intern_str("errors");
                heap.define_own_str_prop(err_ref, k_errs, PropDesc::method(arg(0), false));
            }
            Ok(JsValue::from_obj(err_ref))
        }

        // --- Map ---
        B_MAP_CTOR => {
            let mut entries = Vec::new();
            if args.len() >= 1 && !arg(0).is_nullish() {
                if let Some(ir) = arg(0).as_obj() {
                    let k0 = PropKey::Str(strings.intern_str("0"));
                    let k1 = PropKey::Str(strings.intern_str("1"));
                    let pairs: Vec<(JsValue, JsValue)> = match heap.get(ir) {
                        HeapObj::Array(a) => {
                            let elems = a.elements.clone();
                            let mut out = Vec::with_capacity(elems.len());
                            for el in elems {
                                let Some(er) = el.as_obj() else {
                                    return Err(make_error_obj(
                                        heap, strings, wk, realm.type_error_proto,
                                        "TypeError", "Iterator value is not an entry object",
                                    ));
                                };
                                let pair = match heap.get(er) {
                                    HeapObj::Array(pa) => (pa.get(0), pa.get(1)),
                                    _ => {
                                        let v0 = lookup_data_prop_chain(heap, er, k0).unwrap_or(JsValue::UNDEFINED);
                                        let v1 = lookup_data_prop_chain(heap, er, k1).unwrap_or(JsValue::UNDEFINED);
                                        (v0, v1)
                                    }
                                };
                                out.push(pair);
                            }
                            out
                        }
                        HeapObj::Map(m) => m.entries.clone(),
                        HeapObj::Iterator(_) => {
                            let mut out = Vec::new();
                            let k0 = PropKey::Str(strings.intern_str("0"));
                            let k1 = PropKey::Str(strings.intern_str("1"));
                            while let Some((done, el)) = advance_builtin_iterator(ir, heap, strings, realm) {
                                if done { break; }
                                let Some(er) = el.as_obj() else {
                                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Iterator value is not an entry object"));
                                };
                                let pair = match heap.get(er) {
                                    HeapObj::Array(pa) => (pa.get(0), pa.get(1)),
                                    _ => {
                                        let v0 = lookup_data_prop_chain(heap, er, k0).unwrap_or(JsValue::UNDEFINED);
                                        let v1 = lookup_data_prop_chain(heap, er, k1).unwrap_or(JsValue::UNDEFINED);
                                        (v0, v1)
                                    }
                                };
                                out.push(pair);
                            }
                            out
                        }
                        _ => Vec::new(),
                    };
                    for (k, v) in pairs {
                        if let Some(e) = entries.iter_mut().find(|(ek, _)| same_value_zero_heap(*ek, k, heap)) {
                            e.1 = v;
                        } else {
                            entries.push((k, v));
                        }
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Map(JsMap { entries, proto: Some(realm.map_proto), props: None }))))
        }
        B_MAP_GET => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.get called on incompatible receiver"));
            };
            let HeapObj::Map(m) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.get called on incompatible receiver"));
            };
            let k = arg(0);
            for &(ek, ev) in &m.entries {
                if same_value_zero_heap(ek, k, heap) { return Ok(ev); }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_MAP_SET => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.set called on incompatible receiver"));
            };
            if !matches!(heap.get(r), HeapObj::Map(_)) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.set called on incompatible receiver"));
            }
            let k = arg(0);
            let v = arg(1);
            let pos = if let HeapObj::Map(m) = heap.get(r) {
                m.entries.iter().position(|&(ek, _)| same_value_zero_heap(ek, k, heap))
            } else { None };
            if let HeapObj::Map(m) = heap.get_mut(r) {
                if let Some(idx) = pos {
                    m.entries[idx].1 = v;
                } else {
                    m.entries.push((k, v));
                }
            }
            Ok(this_val)
        }
        B_MAP_HAS => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.has called on incompatible receiver"));
            };
            let HeapObj::Map(m) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.has called on incompatible receiver"));
            };
            let k = arg(0);
            Ok(JsValue::from_bool(m.entries.iter().any(|&(ek, _)| same_value_zero_heap(ek, k, heap))))
        }
        B_MAP_DELETE => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.delete called on incompatible receiver"));
            };
            if !matches!(heap.get(r), HeapObj::Map(_)) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.delete called on incompatible receiver"));
            }
            let k = arg(0);
            let pos = if let HeapObj::Map(m) = heap.get(r) {
                m.entries.iter().position(|&(ek, _)| same_value_zero_heap(ek, k, heap))
            } else { None };
            if let Some(idx) = pos {
                if let HeapObj::Map(m) = heap.get_mut(r) { m.entries.remove(idx); }
                return Ok(JsValue::TRUE);
            }
            Ok(JsValue::FALSE)
        }
        B_MAP_CLEAR => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.clear called on incompatible receiver"));
            };
            let HeapObj::Map(m) = heap.get_mut(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Map.prototype.clear called on incompatible receiver"));
            };
            m.entries.clear();
            Ok(JsValue::UNDEFINED)
        }

        // --- Set ---
        B_SET_CTOR => {
            let mut entries = Vec::new();
            if args.len() >= 1 && !arg(0).is_nullish() {
                if let Some(sr) = arg(0).as_str() {
                    let s = strings.get(sr).to_rust_string();
                    for ch in s.chars() {
                        let mut buf = [0u8; 4];
                        let cs = ch.encode_utf8(&mut buf);
                        let v = JsValue::from_str(strings.intern_str(cs));
                        if !entries.iter().any(|&ev| same_value_zero_heap(ev, v, heap)) {
                            entries.push(v);
                        }
                    }
                } else if let Some(ir) = arg(0).as_obj() {
                    let vals: Vec<JsValue> = match heap.get(ir) {
                        HeapObj::Array(a) => a.elements.clone(),
                        HeapObj::Set(s) => s.entries.clone(),
                        HeapObj::Iterator(_) => {
                            let mut out = Vec::new();
                            while let Some((done, v)) = advance_builtin_iterator(ir, heap, strings, realm) {
                                if done { break; }
                                out.push(v);
                            }
                            out
                        }
                        _ => Vec::new(),
                    };
                    for v in vals {
                        if !entries.iter().any(|&ev| same_value_zero_heap(ev, v, heap)) {
                            entries.push(v);
                        }
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Set(JsSet { entries, proto: Some(realm.set_proto), props: None }))))
        }
        B_SET_ADD => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.add called on incompatible receiver"));
            };
            if !matches!(heap.get(r), HeapObj::Set(_)) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.add called on incompatible receiver"));
            }
            let v = arg(0);
            let exists = if let HeapObj::Set(s) = heap.get(r) {
                s.entries.iter().any(|&ev| same_value_zero_heap(ev, v, heap))
            } else { false };
            if !exists {
                if let HeapObj::Set(s) = heap.get_mut(r) { s.entries.push(v); }
            }
            Ok(this_val)
        }
        B_SET_HAS => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.has called on incompatible receiver"));
            };
            let HeapObj::Set(s) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.has called on incompatible receiver"));
            };
            let v = arg(0);
            Ok(JsValue::from_bool(s.entries.iter().any(|&ev| same_value_zero_heap(ev, v, heap))))
        }
        B_SET_DELETE => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.delete called on incompatible receiver"));
            };
            if !matches!(heap.get(r), HeapObj::Set(_)) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype.delete called on incompatible receiver"));
            }
            let v = arg(0);
            let pos = if let HeapObj::Set(s) = heap.get(r) {
                s.entries.iter().position(|&ev| same_value_zero_heap(ev, v, heap))
            } else { None };
            if let Some(idx) = pos {
                if let HeapObj::Set(s) = heap.get_mut(r) { s.entries.remove(idx); }
                return Ok(JsValue::TRUE);
            }
            Ok(JsValue::FALSE)
        }
        B_SET_UNION | B_SET_INTERSECTION | B_SET_DIFFERENCE | B_SET_SYM_DIFF
        | B_SET_IS_SUBSET | B_SET_IS_SUPERSET | B_SET_IS_DISJOINT => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype called on incompatible receiver"));
            };
            let lhs: Vec<JsValue> = match heap.get(r) {
                HeapObj::Set(s) => s.entries.clone(),
                _ => return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method Set.prototype called on incompatible receiver")),
            };
            let Some(or) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Set method argument must be an object"));
            };
            let rhs: Vec<JsValue> = match heap.get(or) {
                HeapObj::Set(s) => s.entries.clone(),
                _ => return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Set method argument must be a Set-like object")),
            };
            match id {
                B_SET_UNION => {
                    let mut out = lhs;
                    for v in rhs {
                        if !out.iter().any(|&ev| same_value_zero_heap(ev, v, heap)) { out.push(v); }
                    }
                    Ok(JsValue::from_obj(heap.alloc(HeapObj::Set(JsSet { entries: out, proto: Some(realm.set_proto), props: None }))))
                }
                B_SET_INTERSECTION => {
                    let out: Vec<JsValue> = lhs.into_iter().filter(|&v| rhs.iter().any(|&rv| same_value_zero_heap(v, rv, heap))).collect();
                    Ok(JsValue::from_obj(heap.alloc(HeapObj::Set(JsSet { entries: out, proto: Some(realm.set_proto), props: None }))))
                }
                B_SET_DIFFERENCE => {
                    let out: Vec<JsValue> = lhs.into_iter().filter(|&v| !rhs.iter().any(|&rv| same_value_zero_heap(v, rv, heap))).collect();
                    Ok(JsValue::from_obj(heap.alloc(HeapObj::Set(JsSet { entries: out, proto: Some(realm.set_proto), props: None }))))
                }
                B_SET_SYM_DIFF => {
                    let mut out: Vec<JsValue> = lhs.iter().copied().filter(|&v| !rhs.iter().any(|&rv| same_value_zero_heap(v, rv, heap))).collect();
                    for v in rhs {
                        if !lhs.iter().any(|&lv| same_value_zero_heap(v, lv, heap)) { out.push(v); }
                    }
                    Ok(JsValue::from_obj(heap.alloc(HeapObj::Set(JsSet { entries: out, proto: Some(realm.set_proto), props: None }))))
                }
                B_SET_IS_SUBSET => {
                    Ok(JsValue::from_bool(lhs.iter().all(|&v| rhs.iter().any(|&rv| same_value_zero_heap(v, rv, heap)))))
                }
                B_SET_IS_SUPERSET => {
                    Ok(JsValue::from_bool(rhs.iter().all(|&v| lhs.iter().any(|&lv| same_value_zero_heap(v, lv, heap)))))
                }
                _ => {
                    Ok(JsValue::from_bool(!lhs.iter().any(|&v| rhs.iter().any(|&rv| same_value_zero_heap(v, rv, heap)))))
                }
            }
        }
        B_WEAKSET_CTOR => {
            Ok(JsValue::from_obj(heap.alloc(HeapObj::WeakMap(JsWeakMap::new(Some(realm.weakset_proto))))))
        }
        B_WEAKSET_ADD => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakSet.prototype.add called on incompatible receiver"));
            };
            if let Some(kr) = arg(0).as_obj() {
                if let HeapObj::WeakMap(w) = heap.get_mut(r) {
                    w.set(kr, JsValue::TRUE);
                    return Ok(this_val);
                }
            } else if let Some(sid) = arg(0).as_sym() {
                if symbols.key_for(sid).is_none() {
                    if let HeapObj::WeakMap(w) = heap.get_mut(r) {
                        w.set_sym(sid, JsValue::TRUE);
                        return Ok(this_val);
                    }
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Invalid value used in weak set"))
        }
        B_WEAKSET_HAS => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakSet.prototype.has called on incompatible receiver"));
            };
            let HeapObj::WeakMap(w) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakSet.prototype.has called on incompatible receiver"));
            };
            if let Some(kr) = arg(0).as_obj() {
                return Ok(JsValue::from_bool(w.has(kr)));
            } else if let Some(sid) = arg(0).as_sym() {
                if symbols.key_for(sid).is_none() {
                    return Ok(JsValue::from_bool(w.has_sym(sid)));
                }
            }
            Ok(JsValue::FALSE)
        }
        B_WEAKSET_DELETE => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakSet.prototype.delete called on incompatible receiver"));
            };
            if !matches!(heap.get(r), HeapObj::WeakMap(_)) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakSet.prototype.delete called on incompatible receiver"));
            }
            if let Some(kr) = arg(0).as_obj() {
                if let HeapObj::WeakMap(w) = heap.get_mut(r) {
                    return Ok(JsValue::from_bool(w.delete(kr)));
                }
            } else if let Some(sid) = arg(0).as_sym() {
                if symbols.key_for(sid).is_none() {
                    if let HeapObj::WeakMap(w) = heap.get_mut(r) {
                        return Ok(JsValue::from_bool(w.delete_sym(sid)));
                    }
                }
            }
            Ok(JsValue::FALSE)
        }
        B_SET_CLEAR => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Set(s) = heap.get_mut(r) {
                    s.entries.clear();
                }
            }
            Ok(JsValue::UNDEFINED)
        }

        // --- WeakMap ---
        B_WEAKMAP_CTOR => Ok(JsValue::from_obj(heap.alloc(HeapObj::WeakMap(JsWeakMap::new(Some(realm.weakmap_proto)))))),
        B_WEAKMAP_GET => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakMap.prototype.get called on incompatible receiver"));
            };
            let HeapObj::WeakMap(wm) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakMap.prototype.get called on incompatible receiver"));
            };
            if let Some(kr) = arg(0).as_obj() {
                return Ok(wm.get(kr));
            } else if let Some(sid) = arg(0).as_sym() {
                if symbols.key_for(sid).is_none() {
                    return Ok(wm.get_sym(sid));
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_WEAKMAP_SET => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakMap.prototype.set called on incompatible receiver"));
            };
            if !matches!(heap.get(r), HeapObj::WeakMap(_)) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakMap.prototype.set called on incompatible receiver"));
            }
            if let Some(kr) = arg(0).as_obj() {
                if let HeapObj::WeakMap(wm) = heap.get_mut(r) {
                    wm.set(kr, arg(1));
                }
                return Ok(this_val);
            } else if let Some(sid) = arg(0).as_sym() {
                if symbols.key_for(sid).is_none() {
                    if let HeapObj::WeakMap(wm) = heap.get_mut(r) {
                        wm.set_sym(sid, arg(1));
                    }
                    return Ok(this_val);
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Invalid value used as weak map key"))
        }
        B_WEAKMAP_HAS => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakMap.prototype.has called on incompatible receiver"));
            };
            let HeapObj::WeakMap(wm) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakMap.prototype.has called on incompatible receiver"));
            };
            if let Some(kr) = arg(0).as_obj() {
                return Ok(JsValue::from_bool(wm.has(kr)));
            } else if let Some(sid) = arg(0).as_sym() {
                if symbols.key_for(sid).is_none() {
                    return Ok(JsValue::from_bool(wm.has_sym(sid)));
                }
            }
            Ok(JsValue::FALSE)
        }
        B_WEAKMAP_DELETE => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakMap.prototype.delete called on incompatible receiver"));
            };
            if !matches!(heap.get(r), HeapObj::WeakMap(_)) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method WeakMap.prototype.delete called on incompatible receiver"));
            }
            if let Some(kr) = arg(0).as_obj() {
                if let HeapObj::WeakMap(wm) = heap.get_mut(r) {
                    return Ok(JsValue::from_bool(wm.delete(kr)));
                }
            } else if let Some(sid) = arg(0).as_sym() {
                if symbols.key_for(sid).is_none() {
                    if let HeapObj::WeakMap(wm) = heap.get_mut(r) {
                        return Ok(JsValue::from_bool(wm.delete_sym(sid)));
                    }
                }
            }
            Ok(JsValue::FALSE)
        }
        B_FN_HAS_INSTANCE => {
            let Some(mut target_ref) = this_val.as_obj() else {
                return Ok(JsValue::FALSE);
            };
            // Unwrap BoundFn chain
            for _ in 0..64 {
                if let HeapObj::BoundFn(bf) = heap.get(target_ref) {
                    target_ref = bf.target;
                } else {
                    break;
                }
            }
            let is_callable = matches!(
                heap.get(target_ref),
                HeapObj::Fn(_) | HeapObj::NativeFn(_) | HeapObj::BoundFn(_) | HeapObj::PromiseResolver(_) | HeapObj::Proxy(_)
            );
            if !is_callable {
                return Ok(JsValue::FALSE);
            }
            let Some(mut cur_obj) = arg(0).as_obj() else {
                return Ok(JsValue::FALSE);
            };
            let proto_val = lookup_data_prop_chain(heap, target_ref, PropKey::Str(wk.prototype))
                .unwrap_or(JsValue::UNDEFINED);
            let Some(proto_ref) = proto_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Function has non-object prototype in instanceof check"));
            };
            for _ in 0..256 {
                let Some(next) = heap.proto_of(cur_obj) else {
                    return Ok(JsValue::FALSE);
                };
                if next == proto_ref {
                    return Ok(JsValue::TRUE);
                }
                cur_obj = next;
            }
            Ok(JsValue::FALSE)
        }

        // --- ArrayBuffer & TypedArrays ---
        B_ARRAY_BUFFER_CTOR | B_SAB_CTOR => {
            let f = if args.is_empty() || arg(0).is_undefined() {
                0.0
            } else {
                let n = to_number_checked(arg(0), heap, strings, wk, realm)?;
                if n.is_nan() { 0.0 } else { n.trunc() }
            };
            if !f.is_finite() || f < 0.0 || f > 64.0 * 1024.0 * 1024.0 {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid array buffer length"));
            }
            let len = f as usize;
            let mut max_byte_length: Option<usize> = None;
            if args.len() >= 2 {
                if let Some(or) = arg(1).as_obj() {
                    let k_mbl = PropKey::Str(strings.intern_str("maxByteLength"));
                    if let Some(mv) = lookup_data_prop_chain(heap, or, k_mbl) {
                        if !mv.is_undefined() {
                            let mn = to_number_checked(mv, heap, strings, wk, realm)?;
                            let mf = if mn.is_nan() { 0.0 } else { mn.trunc() };
                            if !mf.is_finite() || mf < 0.0 || mf > 64.0 * 1024.0 * 1024.0 || (mf as usize) < len {
                                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid maxByteLength"));
                            }
                            max_byte_length = Some(mf as usize);
                        }
                    }
                }
            }
            let proto = if id == B_SAB_CTOR { realm.sab_proto } else { realm.array_buffer_proto };
            Ok(JsValue::from_obj(heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer {
                data: vec![0u8; len],
                max_byte_length,
                detached: false,
                proto: Some(proto),
            }))))
        }
        B_AB_RESIZABLE_GET => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::ArrayBuffer(ab) = heap.get(r) {
                    return Ok(JsValue::from_bool(ab.max_byte_length.is_some()));
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "ArrayBuffer.prototype.resizable called on incompatible receiver"))
        }
        B_AB_MAX_BYTE_LENGTH_GET => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::ArrayBuffer(ab) = heap.get(r) {
                    let v = if ab.detached { 0 } else { ab.max_byte_length.unwrap_or(ab.data.len()) };
                    return Ok(JsValue::from_number(v as f64));
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "ArrayBuffer.prototype.maxByteLength called on incompatible receiver"))
        }
        B_AB_RESIZE | B_SAB_GROW => {
            let is_sab_method = id == B_SAB_GROW;
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "ArrayBuffer.prototype.resize called on incompatible receiver"));
            };
            let (detached, max_opt) = match heap.get(r) {
                HeapObj::ArrayBuffer(ab) if (ab.proto == Some(realm.sab_proto)) == is_sab_method => (ab.detached, ab.max_byte_length),
                _ => return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "ArrayBuffer.prototype.resize called on incompatible receiver")),
            };
            let Some(max_len) = max_opt else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "ArrayBuffer is not resizable"));
            };
            let n = if args.is_empty() || arg(0).is_undefined() {
                0.0
            } else {
                let x = to_number_checked(arg(0), heap, strings, wk, realm)?;
                if x.is_nan() { 0.0 } else { x.trunc() }
            };
            if !n.is_finite() || n < 0.0 || (n as usize) > max_len {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid resize length"));
            }
            if detached {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot resize a detached ArrayBuffer"));
            }
            let new_len = n as usize;
            if let HeapObj::ArrayBuffer(ab) = heap.get_mut(r) {
                ab.data.resize(new_len, 0);
            }
            Ok(JsValue::UNDEFINED)
        }
        B_AB_DETACHED_GET => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::ArrayBuffer(ab) = heap.get(r) {
                    return Ok(JsValue::from_bool(ab.detached));
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "get ArrayBuffer.prototype.detached called on incompatible receiver"))
        }
        B_AB_TRANSFER => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "ArrayBuffer.prototype.transfer called on incompatible receiver"));
            };
            let new_len_opt = if !args.is_empty() && !arg(0).is_undefined() {
                Some(value_to_f64(arg(0), strings).max(0.0) as usize)
            } else { None };
            let mut data = match heap.get_mut(r) {
                HeapObj::ArrayBuffer(ab) => {
                    if ab.detached {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot transfer a detached ArrayBuffer"));
                    }
                    ab.detached = true;
                    core::mem::take(&mut ab.data)
                }
                _ => return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "ArrayBuffer.prototype.transfer called on incompatible receiver")),
            };
            if let Some(nl) = new_len_opt {
                data.resize(nl, 0);
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer {
                data,
                max_byte_length: None,
                detached: false,
                proto: Some(realm.array_buffer_proto),
            }))))
        }
        B_AB_IS_VIEW => {
            let ok = arg(0).as_obj().map_or(false, |r| {
                matches!(heap.get(r), HeapObj::TypedArray(_) | HeapObj::DataView(_))
            });
            Ok(JsValue::from_bool(ok))
        }
        B_AB_BYTE_LENGTH_GET | B_SAB_BYTE_LENGTH_GET => {
            let is_sab = id == B_SAB_BYTE_LENGTH_GET;
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::ArrayBuffer(ab) = heap.get(r) {
                    if (ab.proto == Some(realm.sab_proto)) == is_sab {
                        return Ok(JsValue::from_i32(ab.data.len() as i32));
                    }
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "get byteLength called on incompatible receiver"))
        }
        B_AB_SLICE | B_SAB_SLICE => {
            let is_sab = id == B_SAB_SLICE;
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "slice called on incompatible receiver"));
            };
            let HeapObj::ArrayBuffer(ab) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "slice called on incompatible receiver"));
            };
            if (ab.proto == Some(realm.sab_proto)) != is_sab {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "slice called on incompatible receiver"));
            }
            let len = ab.data.len() as i64;
            let s_raw = value_to_f64(arg(0), strings).trunc() as i64;
            let start = (if s_raw < 0 { (len + s_raw).max(0) } else { s_raw.min(len) }) as usize;
            let e_raw = if args.len() < 2 || arg(1).is_undefined() { len } else { value_to_f64(arg(1), strings).trunc() as i64 };
            let end = (if e_raw < 0 { (len + e_raw).max(0) } else { e_raw.min(len) }) as usize;
            let data = if end > start { ab.data[start..end].to_vec() } else { Vec::new() };
            let default_proto = if is_sab { realm.sab_proto } else { realm.array_buffer_proto };
            let out_proto = lookup_data_prop_chain(heap, r, PropKey::Str(wk.constructor))
                .and_then(|c| c.as_obj())
                .and_then(|cr| {
                    let sp = lookup_data_prop_chain(heap, cr, PropKey::Sym(SYM_SPECIES))
                        .and_then(|s| s.as_obj())
                        .unwrap_or(cr);
                    lookup_data_prop_chain(heap, sp, PropKey::Str(wk.prototype)).and_then(|p| p.as_obj())
                })
                .unwrap_or(default_proto);
            Ok(JsValue::from_obj(heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer { data, max_byte_length: None, detached: false, proto: Some(out_proto) }))))
        }
        B_MAP_SIZE_GET => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Map(m) = heap.get(r) {
                    return Ok(JsValue::from_i32(m.entries.len() as i32));
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method get Map.prototype.size called on incompatible receiver"))
        }
        B_SET_SIZE_GET => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Set(s) = heap.get(r) {
                    return Ok(JsValue::from_i32(s.entries.len() as i32));
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method get Set.prototype.size called on incompatible receiver"))
        }
        B_RE_SOURCE_GET | B_RE_FLAGS_GET | B_RE_HAS_INDICES_GET | B_RE_GLOBAL_GET | B_RE_ICASE_GET
        | B_RE_MULTILINE_GET | B_RE_DOTALL_GET | B_RE_UNICODE_GET | B_RE_UNICODE_SETS_GET | B_RE_STICKY_GET => {
            if let Some(r) = this_val.as_obj() {
                if r == realm.regexp_proto {
                    return Ok(match id {
                        B_RE_SOURCE_GET => JsValue::from_str(strings.intern_str("(?:)")),
                        B_RE_FLAGS_GET => JsValue::from_str(wk.empty),
                        _ => JsValue::UNDEFINED,
                    });
                }
                if let HeapObj::RegExp(re) = heap.get(r) {
                    let flags_str = strings.get(re.flags).to_rust_string();
                    return Ok(match id {
                        B_RE_SOURCE_GET => JsValue::from_str(re.source),
                        B_RE_FLAGS_GET => JsValue::from_str(re.flags),
                        B_RE_HAS_INDICES_GET => JsValue::from_bool(flags_str.contains('d')),
                        B_RE_GLOBAL_GET => JsValue::from_bool(re.global),
                        B_RE_ICASE_GET => JsValue::from_bool(re.ignore_case),
                        B_RE_MULTILINE_GET => JsValue::from_bool(re.multiline),
                        B_RE_DOTALL_GET => JsValue::from_bool(re.dot_all),
                        B_RE_UNICODE_GET => JsValue::from_bool(re.unicode),
                        B_RE_UNICODE_SETS_GET => JsValue::from_bool(flags_str.contains('v')),
                        _ => JsValue::from_bool(re.sticky),
                    });
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "RegExp.prototype getter called on incompatible receiver"))
        }
        B_TA_LENGTH_GET | B_TA_BYTE_LENGTH_GET | B_TA_BYTE_OFFSET_GET | B_TA_BUFFER_GET => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::TypedArray(t) = heap.get(r) {
                    let (buf, kind, bo) = (t.buffer, t.kind, t.byte_offset);
                    let eff_len = t.effective_length(heap);
                    return Ok(match id {
                        B_TA_LENGTH_GET => JsValue::from_i32(eff_len.unwrap_or(0) as i32),
                        B_TA_BYTE_LENGTH_GET => JsValue::from_i32((eff_len.unwrap_or(0) * kind.elem_size()) as i32),
                        B_TA_BYTE_OFFSET_GET => JsValue::from_i32(if eff_len.is_none() { 0 } else { bo as i32 }),
                        _ => JsValue::from_obj(buf),
                    });
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "TypedArray.prototype getter called on incompatible receiver"))
        }
        B_VM_VALIDATE_TA => {
            if let Some(r) = arg(0).as_obj() {
                if let HeapObj::TypedArray(t) = heap.get(r) {
                    if let Some(len) = t.effective_length(heap) {
                        return Ok(JsValue::from_i32(len as i32));
                    }
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "TypedArray buffer is detached or out of bounds"));
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Method requires a TypedArray receiver"))
        }
        B_VM_PROXY_INFO => {
            if let Some(r) = arg(0).as_obj() {
                if let HeapObj::Proxy(px) = heap.get(r) {
                    let (t, h) = (px.target, px.handler);
                    if let Some(hr) = h {
                        let mut arr = JsArray::new(Some(realm.array_proto));
                        arr.elements.push(JsValue::from_obj(t));
                        arr.elements.push(JsValue::from_obj(hr));
                        return Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(arr))));
                    }
                    return Ok(JsValue::NULL);
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_VM_IS_ERROR => {
            let is_err = arg(0).as_obj().map_or(false, |r| match heap.get(r) {
                HeapObj::Object(o) => o.is_error,
                _ => false,
            });
            Ok(JsValue::from_bool(is_err))
        }
        B_VM_IS_MODULE_NS => {
            let is_mns = arg(0).as_obj().map_or(false, |r| match heap.get(r) {
                HeapObj::Object(o) => o.module_ns.is_some(),
                _ => false,
            });
            Ok(JsValue::from_bool(is_mns))
        }
        B_FUNCTION_PROTO => Ok(JsValue::UNDEFINED),
        B_VM_BOUND_TARGET => {
            if let Some(r) = arg(0).as_obj() {
                if let HeapObj::BoundFn(bf) = heap.get(r) {
                    return Ok(JsValue::from_obj(bf.target));
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_VM_MARK_ERROR => {
            if let Some(r) = arg(0).as_obj() {
                if let HeapObj::Object(o) = heap.get_mut(r) {
                    o.is_error = true;
                }
            }
            Ok(arg(0))
        }
        B_VM_NEXT_PRESENT_INDEX => {
            let start = value_to_f64(arg(1), strings);
            let len_f = value_to_f64(arg(2), strings);
            if let Some(r) = arg(0).as_obj() {
                if let HeapObj::Array(arr) = heap.get(r) {
                    if arr.props.is_none() && start >= 0.0 {
                        // Verify prototype chain has no Proxy and no digit-prefixed properties
                        let mut safe = true;
                        let mut cur = arr.proto;
                        let mut depth = 0;
                        while let Some(pr) = cur {
                            depth += 1;
                            if depth > 64 { safe = false; break; }
                            match heap.get(pr) {
                                HeapObj::Object(po) => {
                                    if po.props.iter().any(|(k, _)| matches!(k, PropKey::Str(sr) if match strings.get(*sr) {
                                        crate::heap::JsString::Latin1(b) => b.first().map_or(false, |c| c.is_ascii_digit()),
                                        crate::heap::JsString::Utf16(u) => u.first().map_or(false, |&c| c >= b'0' as u16 && c <= b'9' as u16),
                                    })) {
                                        safe = false;
                                        break;
                                    }
                                    cur = po.proto;
                                }
                                _ => { safe = false; break; }
                            }
                        }
                        if safe {
                            let start_u = start as usize;
                            let end_u = (len_f as usize).min(arr.elements.len());
                            if start_u >= end_u {
                                return Ok(JsValue::from_f64(len_f));
                            }
                            for i in start_u..end_u {
                                if !arr.elements[i].is_empty() {
                                    return Ok(JsValue::from_f64(i as f64));
                                }
                            }
                            return Ok(JsValue::from_f64(len_f));
                        }
                    }
                }
            }
            Ok(arg(1))
        }
        B_VM_PREV_PRESENT_INDEX => {
            let start = value_to_f64(arg(1), strings);
            if let Some(r) = arg(0).as_obj() {
                if let HeapObj::Array(arr) = heap.get(r) {
                    if arr.props.is_none() && start >= 0.0 {
                        let mut safe = true;
                        let mut cur = arr.proto;
                        let mut depth = 0;
                        while let Some(pr) = cur {
                            depth += 1;
                            if depth > 64 { safe = false; break; }
                            match heap.get(pr) {
                                HeapObj::Object(po) => {
                                    if po.props.iter().any(|(k, _)| matches!(k, PropKey::Str(sr) if match strings.get(*sr) {
                                        crate::heap::JsString::Latin1(b) => b.first().map_or(false, |c| c.is_ascii_digit()),
                                        crate::heap::JsString::Utf16(u) => u.first().map_or(false, |&c| c >= b'0' as u16 && c <= b'9' as u16),
                                    })) {
                                        safe = false;
                                        break;
                                    }
                                    cur = po.proto;
                                }
                                _ => { safe = false; break; }
                            }
                        }
                        if safe {
                            if arr.elements.is_empty() {
                                return Ok(JsValue::from_i32(-1));
                            }
                            let mut i = (start as usize).min(arr.elements.len() - 1);
                            loop {
                                if !arr.elements[i].is_empty() {
                                    return Ok(JsValue::from_f64(i as f64));
                                }
                                if i == 0 {
                                    return Ok(JsValue::from_i32(-1));
                                }
                                i -= 1;
                            }
                        }
                    }
                }
            }
            Ok(arg(1))
        }
        B_TA_SUBARRAY | B_TA_SLICE => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "TypedArray method called on incompatible receiver"));
            };
            let HeapObj::TypedArray(t) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "TypedArray method called on incompatible receiver"));
            };
            let (buf, kind, bo, len) = (t.buffer, t.kind, t.byte_offset, t.length);
            let esize = kind.elem_size();
            let li = len as i64;
            let s_raw = if args.is_empty() || arg(0).is_undefined() { 0 } else { value_to_f64(arg(0), strings).trunc() as i64 };
            let start = (if s_raw < 0 { (li + s_raw).max(0) } else { s_raw.min(li) }) as usize;
            let e_raw = if args.len() < 2 || arg(1).is_undefined() { li } else { value_to_f64(arg(1), strings).trunc() as i64 };
            let end = (if e_raw < 0 { (li + e_raw).max(0) } else { e_raw.min(li) }) as usize;
            let new_len = end.saturating_sub(start);
            if id == B_TA_SUBARRAY {
                Ok(JsValue::from_obj(heap.alloc(HeapObj::TypedArray(JsTypedArray {
                    buffer: buf,
                    kind,
                    byte_offset: bo + start * esize,
                    length: new_len,
                    length_tracking: false,
                    proto: Some(realm.typed_array_proto_for(kind)),
                    props: None,
                }))))
            } else {
                let bytes = match heap.get(buf) {
                    HeapObj::ArrayBuffer(ab) => {
                        let b0 = bo + start * esize;
                        let b1 = (b0 + new_len * esize).min(ab.data.len());
                        ab.data[b0..b1].to_vec()
                    }
                    _ => vec![0u8; new_len * esize],
                };
                let new_buf = heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer { data: bytes, max_byte_length: None, detached: false, proto: Some(realm.array_buffer_proto) }));
                Ok(JsValue::from_obj(heap.alloc(HeapObj::TypedArray(JsTypedArray {
                    buffer: new_buf,
                    kind,
                    byte_offset: 0,
                    length: new_len,
                    length_tracking: false,
                    proto: Some(realm.typed_array_proto_for(kind)),
                    props: None,
                }))))
            }
        }
        B_TA_FILL => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::TypedArray(t) = heap.get(r) {
                    let (buf, kind, bo, len) = (t.buffer, t.kind, t.byte_offset, t.length);
                    let f = value_to_f64(arg(0), strings);
                    let li = len as i64;
                    let s_raw = if args.len() < 2 || arg(1).is_undefined() { 0 } else { value_to_f64(arg(1), strings).trunc() as i64 };
                    let start = (if s_raw < 0 { (li + s_raw).max(0) } else { s_raw.min(li) }) as usize;
                    let e_raw = if args.len() < 3 || arg(2).is_undefined() { li } else { value_to_f64(arg(2), strings).trunc() as i64 };
                    let end = (if e_raw < 0 { (li + e_raw).max(0) } else { e_raw.min(li) }) as usize;
                    let esize = kind.elem_size();
                    if let HeapObj::ArrayBuffer(ab) = heap.get_mut(buf) {
                        for i in start..end {
                            let off = bo + i * esize;
                            if off + esize <= ab.data.len() {
                                write_ta_elem_f64(&mut ab.data, off, kind, f);
                            }
                        }
                    }
                    return Ok(this_val);
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "TypedArray.prototype.fill called on incompatible receiver"))
        }
        B_TA_SET => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::TypedArray(t) = heap.get(r) {
                    let (buf, kind, bo, len) = (t.buffer, t.kind, t.byte_offset, t.length);
                    let offset = if args.len() >= 2 { value_to_f64(arg(1), strings).max(0.0) as usize } else { 0 };
                    let src_vals: Vec<f64> = if let Some(sr) = arg(0).as_obj() {
                        match heap.get(sr) {
                            HeapObj::Array(a) => a.elements.iter().map(|&v| value_to_f64(v, strings)).collect(),
                            _ => Vec::new(),
                        }
                    } else { Vec::new() };
                    if offset + src_vals.len() > len {
                        return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "offset is out of bounds"));
                    }
                    let esize = kind.elem_size();
                    if let HeapObj::ArrayBuffer(ab) = heap.get_mut(buf) {
                        for (i, f) in src_vals.into_iter().enumerate() {
                            let off = bo + (offset + i) * esize;
                            if off + esize <= ab.data.len() {
                                write_ta_elem_f64(&mut ab.data, off, kind, f);
                            }
                        }
                    }
                    return Ok(JsValue::UNDEFINED);
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "TypedArray.prototype.set called on incompatible receiver"))
        }
        B_DV_CTOR => {
            let Some(br) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "First argument to DataView constructor must be an ArrayBuffer"));
            };
            let HeapObj::ArrayBuffer(ab) = heap.get(br) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "First argument to DataView constructor must be an ArrayBuffer"));
            };
            if ab.detached {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot construct DataView on detached ArrayBuffer"));
            }
            let ab_len = ab.data.len();
            let is_resizable = ab.max_byte_length.is_some();
            let byte_offset = if args.len() >= 2 && !arg(1).is_undefined() {
                let f = value_to_f64(arg(1), strings);
                if f < 0.0 || f as usize > ab_len {
                    return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Start offset is outside the bounds of the buffer"));
                }
                f as usize
            } else { 0 };
            let (byte_length, length_tracking) = if args.len() >= 3 && !arg(2).is_undefined() {
                let f = value_to_f64(arg(2), strings);
                if f < 0.0 || byte_offset + (f as usize) > ab_len {
                    return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Invalid DataView length"));
                }
                (f as usize, false)
            } else {
                (ab_len - byte_offset, is_resizable)
            };
            Ok(JsValue::from_obj(heap.alloc(HeapObj::DataView(JsDataView {
                buffer: br,
                byte_offset,
                byte_length,
                length_tracking,
                proto: Some(realm.data_view_proto),
                props: None,
            }))))
        }
        B_DV_BYTE_LENGTH_GET | B_DV_BYTE_OFFSET_GET | B_DV_BUFFER_GET => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::DataView(dv) = heap.get(r) {
                    let (buf, bo) = (dv.buffer, dv.byte_offset);
                    if id == B_DV_BUFFER_GET {
                        return Ok(JsValue::from_obj(buf));
                    }
                    let Some(eff_blen) = dv.effective_byte_length(heap) else {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot access detached or out-of-bounds DataView"));
                    };
                    return Ok(match id {
                        B_DV_BYTE_LENGTH_GET => JsValue::from_number(eff_blen as f64),
                        _ => JsValue::from_number(bo as f64),
                    });
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "DataView.prototype getter called on incompatible receiver"))
        }
        B_DV_GET_I8 | B_DV_GET_U8 | B_DV_GET_I16 | B_DV_GET_U16
        | B_DV_GET_I32 | B_DV_GET_U32 | B_DV_GET_F16 | B_DV_GET_F32 | B_DV_GET_F64
        | B_DV_GET_BI64 | B_DV_GET_BU64 => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "DataView method called on incompatible receiver"));
            };
            let HeapObj::DataView(dv) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "DataView method called on incompatible receiver"));
            };
            let (buf, bo) = (dv.buffer, dv.byte_offset);
            let eff_blen = dv.effective_byte_length(heap);
            let off_f = if args.is_empty() || arg(0).is_undefined() {
                0.0
            } else {
                let n = to_number_checked(arg(0), heap, strings, wk, realm)?;
                if n.is_nan() { 0.0 } else { n.trunc() }
            };
            if !off_f.is_finite() || off_f < 0.0 || off_f > 9007199254740991.0 {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Offset is outside the bounds of the DataView"));
            }
            let esize = match id {
                B_DV_GET_I8 | B_DV_GET_U8 => 1,
                B_DV_GET_I16 | B_DV_GET_U16 | B_DV_GET_F16 => 2,
                B_DV_GET_I32 | B_DV_GET_U32 | B_DV_GET_F32 => 4,
                _ => 8,
            };
            let Some(blen) = eff_blen else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot perform DataView operation on a detached or out-of-bounds ArrayBuffer"));
            };
            let ab_len = match heap.get(buf) {
                HeapObj::ArrayBuffer(ab) => ab.data.len(),
                _ => 0,
            };
            let off_u = off_f as usize;
            if off_u.checked_add(esize).map_or(true, |end| end > blen) || bo.checked_add(off_u).and_then(|s| s.checked_add(esize)).map_or(true, |end| end > ab_len) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Offset is outside the bounds of the DataView"));
            }
            let le = args.len() >= 2 && arg(1).is_bool() && arg(1).as_bool_unchecked();
            let off = bo + off_u;
            let bytes: [u8; 8] = {
                let HeapObj::ArrayBuffer(ab) = heap.get(buf) else { return Ok(JsValue::UNDEFINED); };
                let mut tmp = [0u8; 8];
                tmp[..esize].copy_from_slice(&ab.data[off..off + esize]);
                tmp
            };
            let v = match id {
                B_DV_GET_I8 => JsValue::from_i32(bytes[0] as i8 as i32),
                B_DV_GET_U8 => JsValue::from_i32(bytes[0] as i32),
                B_DV_GET_I16 => {
                    let b: [u8; 2] = [bytes[0], bytes[1]];
                    JsValue::from_i32((if le { i16::from_le_bytes(b) } else { i16::from_be_bytes(b) }) as i32)
                }
                B_DV_GET_U16 => {
                    let b: [u8; 2] = [bytes[0], bytes[1]];
                    JsValue::from_i32((if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) }) as i32)
                }
                B_DV_GET_F16 => {
                    let b: [u8; 2] = [bytes[0], bytes[1]];
                    let bits = if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) };
                    JsValue::from_f64(f16_bits_to_f64(bits))
                }
                B_DV_GET_I32 => {
                    let b: [u8; 4] = [bytes[0], bytes[1], bytes[2], bytes[3]];
                    JsValue::from_i32(if le { i32::from_le_bytes(b) } else { i32::from_be_bytes(b) })
                }
                B_DV_GET_U32 => {
                    let b: [u8; 4] = [bytes[0], bytes[1], bytes[2], bytes[3]];
                    JsValue::from_number((if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) }) as f64)
                }
                B_DV_GET_F32 => {
                    let b: [u8; 4] = [bytes[0], bytes[1], bytes[2], bytes[3]];
                    JsValue::from_f64((if le { f32::from_le_bytes(b) } else { f32::from_be_bytes(b) }) as f64)
                }
                B_DV_GET_BI64 => {
                    let n = if le { i64::from_le_bytes(bytes) } else { i64::from_be_bytes(bytes) };
                    JsValue::from_bigint(heap.alloc(HeapObj::BigInt(JsBigInt::from_i64(n))))
                }
                B_DV_GET_BU64 => {
                    let n = if le { u64::from_le_bytes(bytes) } else { u64::from_be_bytes(bytes) };
                    JsValue::from_bigint(heap.alloc(HeapObj::BigInt(JsBigInt::from_u64(n))))
                }
                _ => JsValue::from_f64(if le { f64::from_le_bytes(bytes) } else { f64::from_be_bytes(bytes) }),
            };
            Ok(v)
        }
        B_DV_SET_I8 | B_DV_SET_U8 | B_DV_SET_I16 | B_DV_SET_U16
        | B_DV_SET_I32 | B_DV_SET_U32 | B_DV_SET_F16 | B_DV_SET_F32 | B_DV_SET_F64
        | B_DV_SET_BI64 | B_DV_SET_BU64 => {
            let Some(r) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "DataView method called on incompatible receiver"));
            };
            let HeapObj::DataView(dv) = heap.get(r) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "DataView method called on incompatible receiver"));
            };
            let (buf, bo) = (dv.buffer, dv.byte_offset);
            let eff_blen = dv.effective_byte_length(heap);
            let off_f = if args.is_empty() || arg(0).is_undefined() {
                0.0
            } else {
                let n = to_number_checked(arg(0), heap, strings, wk, realm)?;
                if n.is_nan() { 0.0 } else { n.trunc() }
            };
            if !off_f.is_finite() || off_f < 0.0 || off_f > 9007199254740991.0 {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Offset is outside the bounds of the DataView"));
            }
            let is_bi = id == B_DV_SET_BI64 || id == B_DV_SET_BU64;
            let (f, bi_i64, bi_u64) = if is_bi {
                if let Some(br) = arg(1).as_bigint() {
                    if let HeapObj::BigInt(bi) = heap.get(br) {
                        let v64 = bi.to_i64_wrapping();
                        (0.0, v64, v64 as u64)
                    } else {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert value to BigInt"));
                    }
                } else {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert value to BigInt"));
                }
            } else {
                (to_number_checked(arg(1), heap, strings, wk, realm)?, 0i64, 0u64)
            };
            let le = args.len() >= 3 && arg(2).is_bool() && arg(2).as_bool_unchecked();
            let esize = match id {
                B_DV_SET_I8 | B_DV_SET_U8 => 1,
                B_DV_SET_I16 | B_DV_SET_U16 | B_DV_SET_F16 => 2,
                B_DV_SET_I32 | B_DV_SET_U32 | B_DV_SET_F32 => 4,
                _ => 8,
            };
            let Some(blen) = eff_blen else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot perform DataView operation on a detached or out-of-bounds ArrayBuffer"));
            };
            let ab_len = match heap.get(buf) {
                HeapObj::ArrayBuffer(ab) => ab.data.len(),
                _ => 0,
            };
            let off_u = off_f as usize;
            if off_u.checked_add(esize).map_or(true, |end| end > blen) || bo.checked_add(off_u).and_then(|s| s.checked_add(esize)).map_or(true, |end| end > ab_len) {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Offset is outside the bounds of the DataView"));
            }
            let off = bo + off_u;
            if let HeapObj::ArrayBuffer(ab) = heap.get_mut(buf) {
                match id {
                    B_DV_SET_I8 => ab.data[off] = to_int32_f64(f) as i8 as u8,
                    B_DV_SET_U8 => ab.data[off] = to_int32_f64(f) as u8,
                    B_DV_SET_I16 => {
                        let v = to_int32_f64(f) as i16;
                        ab.data[off..off + 2].copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
                    }
                    B_DV_SET_U16 => {
                        let v = to_int32_f64(f) as u16;
                        ab.data[off..off + 2].copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
                    }
                    B_DV_SET_F16 => {
                        let v = f64_to_f16_bits(f);
                        ab.data[off..off + 2].copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
                    }
                    B_DV_SET_I32 => {
                        let v = to_int32_f64(f);
                        ab.data[off..off + 4].copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
                    }
                    B_DV_SET_U32 => {
                        let v = to_int32_f64(f) as u32;
                        ab.data[off..off + 4].copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
                    }
                    B_DV_SET_F32 => {
                        let v = f as f32;
                        ab.data[off..off + 4].copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
                    }
                    B_DV_SET_BI64 => {
                        ab.data[off..off + 8].copy_from_slice(&if le { bi_i64.to_le_bytes() } else { bi_i64.to_be_bytes() });
                    }
                    B_DV_SET_BU64 => {
                        ab.data[off..off + 8].copy_from_slice(&if le { bi_u64.to_le_bytes() } else { bi_u64.to_be_bytes() });
                    }
                    _ => {
                        ab.data[off..off + 8].copy_from_slice(&if le { f.to_le_bytes() } else { f.to_be_bytes() });
                    }
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_INT8_ARRAY_CTOR
        | B_UINT8_ARRAY_CTOR
        | B_UINT8_CLAMPED_ARRAY_CTOR
        | B_INT16_ARRAY_CTOR
        | B_UINT16_ARRAY_CTOR
        | B_INT32_ARRAY_CTOR
        | B_UINT32_ARRAY_CTOR
        | B_FLOAT32_ARRAY_CTOR
        | B_FLOAT64_ARRAY_CTOR
        | B_BIGINT64_ARRAY_CTOR
        | B_BIGUINT64_ARRAY_CTOR => {
            let kind = match id {
                B_INT8_ARRAY_CTOR => TypedArrayKind::Int8,
                B_UINT8_ARRAY_CTOR => TypedArrayKind::Uint8,
                B_UINT8_CLAMPED_ARRAY_CTOR => TypedArrayKind::Uint8Clamped,
                B_INT16_ARRAY_CTOR => TypedArrayKind::Int16,
                B_UINT16_ARRAY_CTOR => TypedArrayKind::Uint16,
                B_INT32_ARRAY_CTOR => TypedArrayKind::Int32,
                B_UINT32_ARRAY_CTOR => TypedArrayKind::Uint32,
                B_FLOAT32_ARRAY_CTOR => TypedArrayKind::Float32,
                B_FLOAT64_ARRAY_CTOR => TypedArrayKind::Float64,
                B_BIGINT64_ARRAY_CTOR => TypedArrayKind::BigInt64,
                _ => TypedArrayKind::BigUint64,
            };
            let esize = kind.elem_size();
            if let Some(br) = arg(0).as_obj() {
                match heap.get(br) {
                    HeapObj::ArrayBuffer(ab) => {
                        let byte_offset = if args.len() >= 2 && !arg(1).is_undefined() { value_to_f64(arg(1), strings) as usize } else { 0 };
                        let explicit_len = args.len() >= 3 && !arg(2).is_undefined();
                        let length_tracking = !explicit_len && ab.max_byte_length.is_some();
                        let length = if explicit_len {
                            value_to_f64(arg(2), strings) as usize
                        } else {
                            (ab.data.len().saturating_sub(byte_offset)) / esize
                        };
                        return Ok(JsValue::from_obj(heap.alloc(HeapObj::TypedArray(JsTypedArray {
                            buffer: br,
                            kind,
                            byte_offset,
                            length,
                            length_tracking,
                            proto: Some(realm.typed_array_proto_for(kind)),
                            props: None,
                        }))));
                    }
                    HeapObj::Array(a) => {
                        let elems = a.elements.clone();
                        let length = elems.len();
                        let mut data = vec![0u8; length * esize];
                        for (i, v) in elems.into_iter().enumerate() {
                            let off = i * esize;
                            let bi_i64 = v.as_bigint().and_then(|r| match heap.get(r) {
                                HeapObj::BigInt(bi) => Some(bi.to_i64_wrapping()),
                                _ => None,
                            });
                            let f = value_to_f64(v, strings);
                            match kind {
                                TypedArrayKind::Int8 => data[off] = to_int32_f64(f) as i8 as u8,
                                TypedArrayKind::Uint8 => data[off] = to_int32_f64(f) as u8,
                                TypedArrayKind::Uint8Clamped => {
                                    data[off] = if f.is_nan() || f <= 0.0 { 0 } else if f >= 255.0 { 255 } else { f.round_ties_even() as u8 };
                                }
                                TypedArrayKind::Int16 => data[off..off + 2].copy_from_slice(&(to_int32_f64(f) as i16).to_le_bytes()),
                                TypedArrayKind::Uint16 => data[off..off + 2].copy_from_slice(&(to_int32_f64(f) as u16).to_le_bytes()),
                                TypedArrayKind::Int32 => data[off..off + 4].copy_from_slice(&to_int32_f64(f).to_le_bytes()),
                                TypedArrayKind::Uint32 => data[off..off + 4].copy_from_slice(&to_uint32_f64(f).to_le_bytes()),
                                TypedArrayKind::Float32 => data[off..off + 4].copy_from_slice(&(f as f32).to_le_bytes()),
                                TypedArrayKind::Float64 => data[off..off + 8].copy_from_slice(&f.to_le_bytes()),
                                TypedArrayKind::BigInt64 => data[off..off + 8].copy_from_slice(&bi_i64.unwrap_or(f as i64).to_le_bytes()),
                                TypedArrayKind::BigUint64 => data[off..off + 8].copy_from_slice(&bi_i64.map_or(f as u64, |x| x as u64).to_le_bytes()),
                            }
                        }
                        let buf = heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer {
                            data,
                            max_byte_length: None,
                            detached: false,
                            proto: Some(realm.array_buffer_proto),
                        }));
                        return Ok(JsValue::from_obj(heap.alloc(HeapObj::TypedArray(JsTypedArray {
                            buffer: buf,
                            kind,
                            byte_offset: 0,
                            length,
                            length_tracking: false,
                            proto: Some(realm.typed_array_proto_for(kind)),
                            props: None,
                        }))));
                    }
                    HeapObj::TypedArray(src) => {
                        let (sbuf, skind, sbo, slen) = (src.buffer, src.kind, src.byte_offset, src.length);
                        let sesize = skind.elem_size();
                        let sdata = match heap.get(sbuf) {
                            HeapObj::ArrayBuffer(ab) if !ab.detached => ab.data.clone(),
                            _ => Vec::new(),
                        };
                        let mut data = vec![0u8; slen * esize];
                        for i in 0..slen {
                            let soff = sbo + i * sesize;
                            if soff + sesize > sdata.len() { break; }
                            let f: f64 = match skind {
                                TypedArrayKind::Int8 => (sdata[soff] as i8) as f64,
                                TypedArrayKind::Uint8 | TypedArrayKind::Uint8Clamped => sdata[soff] as f64,
                                TypedArrayKind::Int16 => i16::from_le_bytes([sdata[soff], sdata[soff + 1]]) as f64,
                                TypedArrayKind::Uint16 => u16::from_le_bytes([sdata[soff], sdata[soff + 1]]) as f64,
                                TypedArrayKind::Int32 => i32::from_le_bytes(sdata[soff..soff + 4].try_into().unwrap()) as f64,
                                TypedArrayKind::Uint32 => u32::from_le_bytes(sdata[soff..soff + 4].try_into().unwrap()) as f64,
                                TypedArrayKind::Float32 => f32::from_le_bytes(sdata[soff..soff + 4].try_into().unwrap()) as f64,
                                TypedArrayKind::Float64 => f64::from_le_bytes(sdata[soff..soff + 8].try_into().unwrap()),
                                TypedArrayKind::BigInt64 => i64::from_le_bytes(sdata[soff..soff + 8].try_into().unwrap()) as f64,
                                TypedArrayKind::BigUint64 => u64::from_le_bytes(sdata[soff..soff + 8].try_into().unwrap()) as f64,
                            };
                            let off = i * esize;
                            match kind {
                                TypedArrayKind::Int8 => data[off] = to_int32_f64(f) as i8 as u8,
                                TypedArrayKind::Uint8 => data[off] = to_int32_f64(f) as u8,
                                TypedArrayKind::Uint8Clamped => {
                                    data[off] = if f.is_nan() || f <= 0.0 { 0 } else if f >= 255.0 { 255 } else { f.round_ties_even() as u8 };
                                }
                                TypedArrayKind::Int16 => data[off..off + 2].copy_from_slice(&(to_int32_f64(f) as i16).to_le_bytes()),
                                TypedArrayKind::Uint16 => data[off..off + 2].copy_from_slice(&(to_int32_f64(f) as u16).to_le_bytes()),
                                TypedArrayKind::Int32 => data[off..off + 4].copy_from_slice(&to_int32_f64(f).to_le_bytes()),
                                TypedArrayKind::Uint32 => data[off..off + 4].copy_from_slice(&to_uint32_f64(f).to_le_bytes()),
                                TypedArrayKind::Float32 => data[off..off + 4].copy_from_slice(&(f as f32).to_le_bytes()),
                                TypedArrayKind::Float64 => data[off..off + 8].copy_from_slice(&f.to_le_bytes()),
                                TypedArrayKind::BigInt64 => data[off..off + 8].copy_from_slice(&(f as i64).to_le_bytes()),
                                TypedArrayKind::BigUint64 => data[off..off + 8].copy_from_slice(&(f as u64).to_le_bytes()),
                            }
                        }
                        let buf = heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer {
                            data,
                            max_byte_length: None,
                            detached: false,
                            proto: Some(realm.array_buffer_proto),
                        }));
                        return Ok(JsValue::from_obj(heap.alloc(HeapObj::TypedArray(JsTypedArray {
                            buffer: buf,
                            kind,
                            byte_offset: 0,
                            length: slen,
                            length_tracking: false,
                            proto: Some(realm.typed_array_proto_for(kind)),
                            props: None,
                        }))));
                    }
                    _ => {}
                }
            }
            let length = value_to_f64(arg(0), strings).max(0.0) as usize;
            let buf = heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer {
                data: vec![0u8; length * esize],
                max_byte_length: None,
                detached: false,
                proto: Some(realm.array_buffer_proto),
            }));
            Ok(JsValue::from_obj(heap.alloc(HeapObj::TypedArray(JsTypedArray {
                buffer: buf,
                kind,
                byte_offset: 0,
                length,
                length_tracking: false,
                proto: Some(realm.typed_array_proto_for(kind)),
                props: None,
            }))))
        }
        B_TYPED_ARRAY_BASE_CTOR => Err(make_error_obj(
            heap,
            strings,
            wk,
            realm.type_error_proto,
            "TypeError",
            "Abstract class TypedArray not directly constructable",
        )),
        B_TA_TO_STRING_TAG_GET => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::TypedArray(t) = heap.get(r) {
                    let tag = match t.kind {
                        TypedArrayKind::Int8 => "Int8Array",
                        TypedArrayKind::Uint8 => "Uint8Array",
                        TypedArrayKind::Uint8Clamped => "Uint8ClampedArray",
                        TypedArrayKind::Int16 => "Int16Array",
                        TypedArrayKind::Uint16 => "Uint16Array",
                        TypedArrayKind::Int32 => "Int32Array",
                        TypedArrayKind::Uint32 => "Uint32Array",
                        TypedArrayKind::Float32 => "Float32Array",
                        TypedArrayKind::Float64 => "Float64Array",
                        TypedArrayKind::BigInt64 => "BigInt64Array",
                        TypedArrayKind::BigUint64 => "BigUint64Array",
                    };
                    return Ok(JsValue::from_str(strings.intern_str(tag)));
                }
            }
            Ok(JsValue::UNDEFINED)
        }

        B_ITERATOR_CTOR => {
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(JsObject::new(Some(realm.iterator_proto))))))
        }
        B_ITERATOR_FROM => {
            let v = arg(0);
            if let Some(sr) = v.as_str() {
                return Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator {
                    kind: JsIterKind::String(sr),
                    index: 0,
                    done: false,
                    proto: Some(realm.iterator_proto),
                }))));
            }
            if let Some(r) = v.as_obj() {
                match heap.get(r) {
                    HeapObj::Iterator(_) | HeapObj::Generator(_) => return Ok(v),
                    HeapObj::Array(_) => return Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator {
                        kind: JsIterKind::Array(r),
                        index: 0,
                        done: false,
                        proto: Some(realm.iterator_proto),
                    })))),
                    HeapObj::Set(_) => return Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator {
                        kind: JsIterKind::Set(r),
                        index: 0,
                        done: false,
                        proto: Some(realm.iterator_proto),
                    })))),
                    HeapObj::Map(_) => return Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator {
                        kind: JsIterKind::Map(r),
                        index: 0,
                        done: false,
                        proto: Some(realm.iterator_proto),
                    })))),
                    _ => return Ok(v),
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Iterator.from requires an object or string"))
        }
        B_ITERATOR_TO_ARRAY => {
            let mut out = JsArray::new(Some(realm.array_proto));
            if let Some(r) = this_val.as_obj() {
                if matches!(heap.get(r), HeapObj::Iterator(_)) {
                    loop {
                        let (done, v) = advance_builtin_iterator(r, heap, strings, realm).unwrap_or((true, JsValue::UNDEFINED));
                        if done { break; }
                        out.elements.push(v);
                    }
                }
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(out))))
        }
        B_DISP_STACK_CTOR => {
            let obj = JsObject::new_boxed(Some(realm.object_proto), JsValue::FALSE);
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
        }
        B_DISP_STACK_DISPOSED_GET => {
            let d = this_val
                .as_obj()
                .and_then(|r| match heap.get(r) {
                    HeapObj::Object(o) => o.primitive,
                    _ => None,
                })
                .unwrap_or(JsValue::FALSE);
            Ok(d)
        }
        B_DISP_STACK_USE => Ok(arg(0)),
        B_DISP_STACK_DISPOSE => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Object(o) = heap.get_mut(r) {
                    o.primitive = Some(JsValue::TRUE);
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_DISP_STACK_MOVE => {
            if let Some(r) = this_val.as_obj() {
                if let HeapObj::Object(o) = heap.get_mut(r) {
                    o.primitive = Some(JsValue::TRUE);
                }
            }
            let obj = JsObject::new_boxed(Some(realm.object_proto), JsValue::FALSE);
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
        }
        B_ATOMICS_IS_LOCK_FREE => {
            let n = to_int32_f64(value_to_f64(arg(0), strings));
            Ok(JsValue::from_bool(matches!(n, 1 | 2 | 4 | 8)))
        }
        B_ATOMICS_PAUSE => {
            if !args.is_empty() && !arg(0).is_undefined() {
                let v = arg(0);
                let ok = if v.is_int32() {
                    true
                } else if v.is_f64() {
                    let f = v.as_f64_unchecked();
                    f.is_finite() && f.trunc() == f
                } else {
                    false
                };
                if !ok {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Atomics.pause argument must be an integral number or undefined"));
                }
            }
            Ok(JsValue::UNDEFINED)
        }
        B_ATOMICS_WAIT | B_ATOMICS_NOTIFY => {
            let Some(tr) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Atomics requires an Int32Array or BigInt64Array"));
            };
            let HeapObj::TypedArray(t) = heap.get(tr) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Atomics requires an Int32Array or BigInt64Array"));
            };
            let (buf, kind, len) = (t.buffer, t.kind, t.length);
            if !matches!(kind, TypedArrayKind::Int32 | TypedArrayKind::BigInt64) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Atomics.wait/notify requires an Int32Array or BigInt64Array"));
            }
            if matches!(heap.get(buf), HeapObj::ArrayBuffer(ab) if ab.detached) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "TypedArray buffer is detached"));
            }
            let idx_raw = if args.len() < 2 || arg(1).is_undefined() {
                0.0
            } else {
                let n = to_number_checked(arg(1), heap, strings, wk, realm)?;
                if n.is_nan() { 0.0 } else { n.trunc() }
            };
            if !idx_raw.is_finite() || idx_raw < 0.0 || (idx_raw as usize) >= len {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Index out of bounds"));
            }
            if id == B_ATOMICS_NOTIFY {
                if args.len() >= 3 && !arg(2).is_undefined() {
                    let _ = to_number_checked(arg(2), heap, strings, wk, realm)?;
                }
                Ok(JsValue::ZERO)
            } else {
                if kind == TypedArrayKind::BigInt64 {
                    if !arg(2).is_bigint() {
                        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert value to BigInt"));
                    }
                } else {
                    let _ = to_number_checked(arg(2), heap, strings, wk, realm)?;
                }
                if args.len() >= 4 && !arg(3).is_undefined() {
                    let _ = to_number_checked(arg(3), heap, strings, wk, realm)?;
                }
                Ok(JsValue::from_str(strings.intern_str("not-equal")))
            }
        }
        B_ATOMICS_LOAD | B_ATOMICS_STORE | B_ATOMICS_ADD | B_ATOMICS_SUB
        | B_ATOMICS_AND | B_ATOMICS_OR | B_ATOMICS_XOR | B_ATOMICS_EXCHANGE
        | B_ATOMICS_CMP_EXCHANGE => {
            let Some(tr) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Atomics requires an integer TypedArray"));
            };
            let HeapObj::TypedArray(t) = heap.get(tr) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Atomics requires an integer TypedArray"));
            };
            let (buf, kind, bo, len) = (t.buffer, t.kind, t.byte_offset, t.length);
            if matches!(kind, TypedArrayKind::Float32 | TypedArrayKind::Float64 | TypedArrayKind::Uint8Clamped) {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Atomics requires an integer TypedArray"));
            }
            if let HeapObj::ArrayBuffer(ab) = heap.get(buf) {
                if ab.detached {
                    return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "TypedArray buffer is detached"));
                }
            }
            let idx_f = value_to_f64(arg(1), strings);
            if idx_f < 0.0 || idx_f as usize >= len {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Index out of bounds"));
            }
            let idx = idx_f as usize;
            let esize = kind.elem_size();
            let off = bo + idx * esize;
            let old_i32 = match heap.get(buf) {
                HeapObj::ArrayBuffer(ab) => match kind {
                    TypedArrayKind::Int8 => ab.data[off] as i8 as i32,
                    TypedArrayKind::Uint8 => ab.data[off] as i32,
                    TypedArrayKind::Int16 => i16::from_le_bytes(ab.data[off..off + 2].try_into().unwrap()) as i32,
                    TypedArrayKind::Uint16 => u16::from_le_bytes(ab.data[off..off + 2].try_into().unwrap()) as i32,
                    TypedArrayKind::Int32 => i32::from_le_bytes(ab.data[off..off + 4].try_into().unwrap()),
                    TypedArrayKind::Uint32 => u32::from_le_bytes(ab.data[off..off + 4].try_into().unwrap()) as i32,
                    _ => 0,
                },
                _ => 0,
            };
            if id == B_ATOMICS_LOAD {
                return Ok(JsValue::from_i32(old_i32));
            }
            let v = to_int32_f64(value_to_f64(arg(2), strings));
            let new_val = match id {
                B_ATOMICS_STORE | B_ATOMICS_EXCHANGE => v,
                B_ATOMICS_ADD => old_i32.wrapping_add(v),
                B_ATOMICS_SUB => old_i32.wrapping_sub(v),
                B_ATOMICS_AND => old_i32 & v,
                B_ATOMICS_OR => old_i32 | v,
                B_ATOMICS_XOR => old_i32 ^ v,
                B_ATOMICS_CMP_EXCHANGE => {
                    let rep = to_int32_f64(value_to_f64(arg(3), strings));
                    if old_i32 == v { rep } else { old_i32 }
                }
                _ => old_i32,
            };
            if let HeapObj::ArrayBuffer(ab) = heap.get_mut(buf) {
                write_ta_elem_f64(&mut ab.data, off, kind, new_val as f64);
            }
            Ok(JsValue::from_i32(if id == B_ATOMICS_STORE { v } else { old_i32 }))
        }
        B_FIN_REG_CTOR => {
            if !arg(0).is_obj() {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "FinalizationRegistry cleanup callback must be callable"));
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(JsObject::new(Some(realm.object_proto))))))
        }
        B_FIN_REG_NOOP => Ok(JsValue::UNDEFINED),

        // --- Intl (ECMA-402) ---
        B_INTL_GET_CANON_LOCALES | B_INTL_SUPPORTED_LOCALES_OF => {
            crate::intl::intl_get_canonical_locales(arg(0), heap, strings, wk, realm)
        }
        B_INTL_SUPPORTED_VALUES_OF => {
            crate::intl::intl_supported_values_of(arg(0), heap, strings, wk, realm)
        }
        B_INTL_LOCALE_CTOR => {
            crate::intl::intl_locale_ctor(arg(0), realm.intl_locale_proto, heap, strings, wk, realm)
        }
        B_INTL_LOCALE_TO_STRING => {
            let v = this_val
                .as_obj()
                .and_then(|r| match heap.get(r) {
                    HeapObj::Object(o) => o.primitive,
                    _ => None,
                })
                .unwrap_or(JsValue::from_str(wk.empty));
            Ok(v)
        }
        B_INTL_COLLATOR_CTOR => crate::intl::intl_make_service_instance(arg(0), realm.intl_collator_proto, heap, strings, wk, realm),
        B_INTL_NUMFMT_CTOR => crate::intl::intl_make_service_instance(arg(0), realm.intl_numfmt_proto, heap, strings, wk, realm),
        B_INTL_DTFMT_CTOR => crate::intl::intl_make_service_instance(arg(0), realm.intl_dtfmt_proto, heap, strings, wk, realm),
        B_INTL_PLURAL_CTOR => crate::intl::intl_make_service_instance(arg(0), realm.intl_plural_proto, heap, strings, wk, realm),
        B_INTL_LIST_CTOR => crate::intl::intl_make_service_instance(arg(0), realm.intl_list_proto, heap, strings, wk, realm),
        B_INTL_RTF_CTOR => crate::intl::intl_make_service_instance(arg(0), realm.intl_rtf_proto, heap, strings, wk, realm),
        B_INTL_DN_CTOR => crate::intl::intl_make_service_instance(arg(0), realm.intl_dn_proto, heap, strings, wk, realm),
        B_INTL_SEG_CTOR => crate::intl::intl_make_service_instance(arg(0), realm.intl_seg_proto, heap, strings, wk, realm),
        B_INTL_DUR_CTOR => crate::intl::intl_make_service_instance(arg(0), realm.intl_dur_proto, heap, strings, wk, realm),
        B_INTL_RESOLVED_OPTIONS => {
            let loc = this_val
                .as_obj()
                .and_then(|r| match heap.get(r) {
                    HeapObj::Object(o) => o.primitive,
                    _ => None,
                })
                .unwrap_or_else(|| JsValue::from_str(strings.intern_str("en")));
            let mut out = JsObject::new(Some(realm.object_proto));
            let k = PropKey::Str(strings.intern_str("locale"));
            prop_list_define(&mut out.props, k, PropDesc::data(loc));
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(out))))
        }
        B_INTL_COLLATOR_COMPARE => {
            let a = value_to_string(arg(0), heap, strings, wk);
            let b = value_to_string(arg(1), heap, strings, wk);
            let ord = strings.get(a).cmp_utf16(strings.get(b));
            Ok(JsValue::from_i32(match ord { core::cmp::Ordering::Less => -1, core::cmp::Ordering::Equal => 0, core::cmp::Ordering::Greater => 1 }))
        }
        B_INTL_NUMFMT_FORMAT => Ok(crate::intl::intl_format_number(arg(0), strings)),
        B_INTL_DTFMT_FORMAT => {
            let sr = value_to_string(arg(0), heap, strings, wk);
            Ok(JsValue::from_str(sr))
        }
        B_INTL_PLURAL_SELECT => Ok(crate::intl::intl_plural_select(arg(0), strings)),
        B_INTL_LIST_FORMAT => {
            let mut parts = Vec::new();
            if let Some(r) = arg(0).as_obj() {
                if let HeapObj::Array(a) = heap.get(r) {
                    let elems = a.elements.clone();
                    for el in elems {
                        let sr = value_to_string(el, heap, strings, wk);
                        parts.push(strings.get(sr).to_rust_string());
                    }
                }
            }
            let s = match parts.len() {
                0 => String::new(),
                1 => parts[0].clone(),
                2 => format!("{} and {}", parts[0], parts[1]),
                n => format!("{}, and {}", parts[..n - 1].join(", "), parts[n - 1]),
            };
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_INTL_RTF_FORMAT => {
            let n = value_to_f64(arg(0), strings);
            let unit_sr = value_to_string(arg(1), heap, strings, wk);
            let unit = strings.get(unit_sr).to_rust_string();
            let s = if n < 0.0 { format!("{} {} ago", -n, unit) } else { format!("in {} {}", n, unit) };
            Ok(JsValue::from_str(strings.intern_str(&s)))
        }
        B_INTL_DN_OF => {
            let sr = value_to_string(arg(0), heap, strings, wk);
            Ok(JsValue::from_str(sr))
        }
        B_INTL_SEG_SEGMENT => {
            let sr = value_to_string(arg(0), heap, strings, wk);
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator {
                kind: JsIterKind::String(sr),
                index: 0,
                done: false,
                proto: Some(realm.array_iterator_proto),
            }))))
        }
        B_INTL_DUR_FORMAT => Ok(JsValue::from_str(wk.empty)),

        // --- Temporal (ES2026) ---
        B_TEMP_VALUE_OF => crate::temporal::temporal_value_of_err(heap, strings, wk, realm),
        B_TEMP_NOW_INSTANT => Ok(crate::temporal::temporal_instant_from_ms(0.0, realm.temp_instant_proto, heap, strings)),
        B_TEMP_NOW_TZ => Ok(JsValue::from_str(strings.intern_str("UTC"))),
        B_TEMP_NOW_PLAIN_DATE => crate::temporal::make_plain_date(1970, 1, 1, "iso8601", realm.temp_plain_date_proto, heap, strings, wk, realm),
        B_TEMP_NOW_PLAIN_TIME => crate::temporal::make_plain_time(0, 0, 0, 0, 0, 0, realm.temp_plain_time_proto, heap, strings, wk, realm),
        B_TEMP_INSTANT_CTOR => {
            let Some(br) = arg(0).as_bigint() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Temporal.Instant requires a BigInt epochNanoseconds"));
            };
            let (in_range, ms) = match heap.get(br) {
                HeapObj::BigInt(bi) => {
                    let limit = JsBigInt::parse_str("8640000000000000000000").unwrap();
                    let neg_limit = limit.neg();
                    if bi < &neg_limit || bi > &limit {
                        (false, 0.0)
                    } else {
                        let million = JsBigInt::from_i64(1_000_000);
                        let (mut q, r) = bi.div_rem(&million).unwrap_or((JsBigInt::zero(), JsBigInt::zero()));
                        if bi < &JsBigInt::zero() && !r.is_zero() {
                            q = q.sub(&JsBigInt::from_i64(1));
                        }
                        (true, q.to_f64())
                    }
                }
                _ => return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Temporal.Instant requires a BigInt")),
            };
            if !in_range {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Instant epochNanoseconds out of range"));
            }
            Ok(crate::temporal::temporal_instant_from_ms(ms, realm.temp_instant_proto, heap, strings))
        }
        B_TEMP_INSTANT_FROM_MS => {
            let ms = to_number_checked(arg(0), heap, strings, wk, realm)?;
            if !ms.is_finite() || ms.fract() != 0.0 || ms.abs() > 8_640_000_000_000_000.0 {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Instant epochMilliseconds out of range"));
            }
            Ok(crate::temporal::temporal_instant_from_ms(ms, realm.temp_instant_proto, heap, strings))
        }
        B_TEMP_DURATION_CTOR => {
            let mut vals = [0.0_f64; 10];
            let mut sign: i8 = 0;
            for i in 0..10 {
                if i < args.len() && !arg(i).is_undefined() {
                    let v = to_number_checked(arg(i), heap, strings, wk, realm)?;
                    if !v.is_finite() || v.fract() != 0.0 {
                        return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Duration fields must be finite integers"));
                    }
                    let clean = if v == 0.0 { 0.0 } else { v };
                    if clean > 0.0 {
                        if sign < 0 {
                            return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Duration fields must have the same sign"));
                        }
                        sign = 1;
                    } else if clean < 0.0 {
                        if sign > 0 {
                            return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Duration fields must have the same sign"));
                        }
                        sign = -1;
                    }
                    vals[i] = clean;
                }
            }
            // ES262 IsValidDuration: |years|, |months|, |weeks| < 2**32;
            // |total_time_ns| < 2**53 * 10**9 (computed in exact i128!)
            const MAX_YMW: f64 = 4294967296.0; // 2**32
            if vals[0].abs() >= MAX_YMW || vals[1].abs() >= MAX_YMW || vals[2].abs() >= MAX_YMW {
                return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Duration calendar field out of range"));
            }
            const MAX_TIME_NS: i128 = 9_007_199_254_740_992_i128 * 1_000_000_000_i128;
            let mut total_ns: i128 = 0;
            let weights: [i128; 7] = [
                86_400_000_000_000,
                3_600_000_000_000,
                60_000_000_000,
                1_000_000_000,
                1_000_000,
                1_000,
                1,
            ];
            for (idx, &w) in weights.iter().enumerate() {
                let a = vals[3 + idx].abs();
                if a >= (MAX_TIME_NS as f64) / (w as f64) {
                    return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Duration time field out of range"));
                }
                let term = (a as i128).saturating_mul(w);
                total_ns = total_ns.saturating_add(term);
                if total_ns >= MAX_TIME_NS {
                    return Err(make_error_obj(heap, strings, wk, realm.range_error_proto, "RangeError", "Duration time field out of range"));
                }
            }
            Ok(crate::temporal::make_duration(vals, realm.temp_duration_proto, heap, strings))
        }
        B_TEMP_PLAIN_DATE_CTOR => {
            let y = value_to_f64(arg(0), strings) as i64;
            let m = value_to_f64(arg(1), strings) as i64;
            let d = value_to_f64(arg(2), strings) as i64;
            let cal = if args.len() >= 4 && !arg(3).is_undefined() {
                crate::temporal::temporal_str_or_empty(arg(3), heap, strings, wk)
            } else { "iso8601".to_string() };
            crate::temporal::make_plain_date(y, m, d, &cal, realm.temp_plain_date_proto, heap, strings, wk, realm)
        }
        B_TEMP_PLAIN_DATE_FROM => {
            crate::temporal::temporal_plain_date_from(arg(0), realm.temp_plain_date_proto, heap, strings, wk, realm)
        }
        B_TEMP_PLAIN_DATE_TO_STR => Ok(crate::temporal::temporal_plain_date_to_string(this_val, heap, strings)),
        B_TEMP_PLAIN_TIME_CTOR => {
            let g = |i: usize| if i < args.len() && !arg(i).is_undefined() { value_to_f64(arg(i), strings) as i64 } else { 0 };
            crate::temporal::make_plain_time(g(0), g(1), g(2), g(3), g(4), g(5), realm.temp_plain_time_proto, heap, strings, wk, realm)
        }
        B_TEMP_PLAIN_TIME_TO_STR => Ok(crate::temporal::temporal_plain_time_to_string(this_val, heap, strings)),
        B_TEMP_PLAIN_DT_CTOR => {
            let mut vals = [0i64; 9];
            for i in 0..9 {
                if i < args.len() && !arg(i).is_undefined() {
                    vals[i] = value_to_f64(arg(i), strings) as i64;
                }
            }
            let cal = if args.len() >= 10 && !arg(9).is_undefined() {
                crate::temporal::temporal_str_or_empty(arg(9), heap, strings, wk)
            } else { "iso8601".to_string() };
            crate::temporal::make_plain_datetime(vals[0], vals[1], vals[2], vals[3], vals[4], vals[5], vals[6], vals[7], vals[8], &cal, realm.temp_plain_dt_proto, heap, strings, wk, realm)
        }
        B_TEMP_PLAIN_YM_CTOR => {
            let y = value_to_f64(arg(0), strings) as i64;
            let m = value_to_f64(arg(1), strings) as i64;
            crate::temporal::make_plain_date(y, m, 1, "iso8601", realm.temp_plain_ym_proto, heap, strings, wk, realm)
        }
        B_TEMP_PLAIN_MD_CTOR => {
            let m = value_to_f64(arg(0), strings) as i64;
            let d = value_to_f64(arg(1), strings) as i64;
            crate::temporal::make_plain_date(1972, m, d, "iso8601", realm.temp_plain_md_proto, heap, strings, wk, realm)
        }
        B_TEMP_ZDT_CTOR => {
            let ms = if let Some(br) = arg(0).as_bigint() {
                match heap.get(br) { HeapObj::BigInt(bi) => (bi.to_f64() / 1_000_000.0).trunc(), _ => 0.0 }
            } else { 0.0 };
            let tz = if args.len() >= 2 && !arg(1).is_undefined() {
                crate::temporal::temporal_str_or_empty(arg(1), heap, strings, wk)
            } else { "UTC".to_string() };
            let cal = if args.len() >= 3 && !arg(2).is_undefined() {
                crate::temporal::temporal_str_or_empty(arg(2), heap, strings, wk)
            } else { "iso8601".to_string() };
            Ok(crate::temporal::make_zoned_datetime(ms, &tz, &cal, realm.temp_zdt_proto, heap, strings))
        }
        B_TEMP_PLAIN_DATE_COMPARE => {
            crate::temporal::temporal_plain_date_compare(arg(0), arg(1), realm.temp_plain_date_proto, heap, strings, wk, realm)
        }
        B_TEMP_PLAIN_DATE_EQUALS => {
            crate::temporal::temporal_plain_date_equals(this_val, arg(0), realm.temp_plain_date_proto, heap, strings, wk, realm)
        }
        B_TEMP_PLAIN_DT_TO_STR => Ok(crate::temporal::temporal_plain_dt_to_string(this_val, heap, strings)),
        B_TEMP_DURATION_TO_STR => Ok(crate::temporal::temporal_duration_to_string(this_val, heap, strings)),
        B_TEMP_PLAIN_YM_TO_STR => Ok(crate::temporal::temporal_plain_ym_to_string(this_val, heap, strings)),
        B_TEMP_PLAIN_MD_TO_STR => Ok(crate::temporal::temporal_plain_md_to_string(this_val, heap, strings)),
        B_THROW_TYPE_ERROR => Err(make_error_obj(
            heap,
            strings,
            wk,
            realm.type_error_proto,
            "TypeError",
            "'caller', 'callee', and 'arguments' properties may not be accessed on strict mode functions or the arguments objects for calls to them",
        )),
        B_VM_SET_BUILTIN_META => {
            // __vm__.setMeta(fn, name?, length?, constructible?)
            let fn_val = arg(0);
            if let Some(fr) = fn_val.as_obj() {
                let name_arg = arg(1);
                let len_arg = arg(2);
                let ctor_arg = arg(3);
                let name_sr = if !name_arg.is_undefined() {
                    Some(format_function_name(name_arg, "", heap, strings, symbols, wk))
                } else {
                    None
                };
                let len_opt = if !len_arg.is_undefined() {
                    Some(value_to_f64(len_arg, strings).max(0.0) as u32)
                } else {
                    None
                };
                let ctor_opt = if !ctor_arg.is_undefined() {
                    Some(ctor_arg.is_bool() && ctor_arg.as_bool_unchecked())
                } else {
                    None
                };
                apply_builtin_fn_meta(heap, wk, fr, name_sr, len_opt, ctor_opt);
            }
            Ok(fn_val)
        }
        B_VM_DEFINE_BUILTIN => {
            // __vm__.defineBuiltin(obj, key, fn, length?, constructible?)
            let obj_val = arg(0);
            let key_val = arg(1);
            let fn_val = arg(2);
            let len_arg = arg(3);
            let ctor_arg = arg(4);
            let prop_key = if key_val.is_sym() {
                PropKey::Sym(key_val.as_sym_unchecked())
            } else {
                PropKey::Str(value_to_string(key_val, heap, strings, wk))
            };
            if let Some(fr) = fn_val.as_obj() {
                let name_sr = format_function_name(key_val, "", heap, strings, symbols, wk);
                let len_opt = if !len_arg.is_undefined() {
                    Some(value_to_f64(len_arg, strings).max(0.0) as u32)
                } else {
                    None
                };
                let is_ctor = if !ctor_arg.is_undefined() {
                    ctor_arg.is_bool() && ctor_arg.as_bool_unchecked()
                } else {
                    false
                };
                apply_builtin_fn_meta(heap, wk, fr, Some(name_sr), len_opt, Some(is_ctor));
            }
            if let Some(or) = obj_val.as_obj() {
                if let Some(props) = heap.own_props_mut(or) {
                    prop_list_define(props, prop_key, PropDesc {
                        kind: PropKind::Data { value: fn_val, writable: true },
                        enumerable: false,
                        configurable: true,
                    });
                }
            }
            Ok(fn_val)
        }
        B_VM_DEFINE_ACCESSOR => {
            // __vm__.defineAccessor(obj, key, getFn, setFn)
            let obj_val = arg(0);
            let key_val = arg(1);
            let get_val = arg(2);
            let set_val = arg(3);
            let prop_key = if key_val.is_sym() {
                PropKey::Sym(key_val.as_sym_unchecked())
            } else {
                PropKey::Str(value_to_string(key_val, heap, strings, wk))
            };
            let get_ref = get_val.as_obj();
            if let Some(gr) = get_ref {
                let name_sr = format_function_name(key_val, "get ", heap, strings, symbols, wk);
                apply_builtin_fn_meta(heap, wk, gr, Some(name_sr), Some(0), Some(false));
            }
            let set_ref = set_val.as_obj();
            if let Some(sr) = set_ref {
                let name_sr = format_function_name(key_val, "set ", heap, strings, symbols, wk);
                apply_builtin_fn_meta(heap, wk, sr, Some(name_sr), Some(1), Some(false));
            }
            if let Some(or) = obj_val.as_obj() {
                if let Some(props) = heap.own_props_mut(or) {
                    prop_list_define(props, prop_key, PropDesc {
                        kind: PropKind::Accessor { get: get_ref, set: set_ref },
                        enumerable: false,
                        configurable: true,
                    });
                }
            }
            Ok(obj_val)
        }

        B_VM_DEFINE_ROOT_HOOK => {
            // __vm__.defineRootHook(name, val) -> binds directly in root_env, invisible to globalThis
            let key_sr = value_to_string(arg(0), heap, strings, wk);
            let val = arg(1);
            if let Some(fr) = val.as_obj() {
                apply_builtin_fn_meta(heap, wk, fr, Some(key_sr), None, Some(false));
            }
            if let HeapObj::Env(env) = heap.get_mut(realm.root_env) {
                env.push_binding(key_sr, val, 0);
            }
            Ok(val)
        }
        B_JSON_STRINGIFY => {
            let mut out = String::new();
            if json_stringify_val(arg(0), heap, strings, &mut out) {
                Ok(JsValue::from_str(strings.intern_str(&out)))
            } else {
                Ok(JsValue::UNDEFINED)
            }
        }
        B_JSON_PARSE => {
            let sr = value_to_string(arg(0), heap, strings, wk);
            let s = strings.get(sr).to_rust_string();
            let mut parser = JsonParser { bytes: s.as_bytes(), pos: 0 };
            match parser.parse_value(heap, strings, realm) {
                Ok(v) => {
                    parser.skip_ws();
                    if parser.pos != parser.bytes.len() {
                        Err(make_error_obj(heap, strings, wk, realm.syntax_error_proto, "SyntaxError", "Unexpected token in JSON"))
                    } else {
                        Ok(v)
                    }
                }
                Err(msg) => Err(make_error_obj(heap, strings, wk, realm.syntax_error_proto, "SyntaxError", msg)),
            }
        }

        B_ITER_SELF => Ok(this_val),
        B_ARRAY_VALUES | B_ARRAY_KEYS | B_ARRAY_ENTRIES => {
            let Some(ar) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Array iterator requires an object"));
            };
            let kind = match id {
                B_ARRAY_KEYS => JsIterKind::ArrayKeys(ar),
                B_ARRAY_ENTRIES => JsIterKind::ArrayEntries(ar),
                _ => JsIterKind::Array(ar),
            };
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator {
                kind,
                index: 0,
                done: false,
                proto: Some(realm.array_iterator_proto),
            }))))
        }
        B_STRING_ITER => {
            let sr = value_to_string(this_val, heap, strings, wk);
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator {
                kind: JsIterKind::String(sr),
                index: 0,
                done: false,
                proto: Some(realm.array_iterator_proto),
            }))))
        }
        B_MAP_ITER | B_MAP_KEYS | B_MAP_VALUES => {
            let Some(mr) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Map iterator requires a Map"));
            };
            let kind = match id {
                B_MAP_KEYS => JsIterKind::MapKeys(mr),
                B_MAP_VALUES => JsIterKind::MapValues(mr),
                _ => JsIterKind::Map(mr),
            };
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator {
                kind,
                index: 0,
                done: false,
                proto: Some(realm.array_iterator_proto),
            }))))
        }
        B_SET_ITER => {
            let Some(sr) = this_val.as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Set iterator requires a Set"));
            };
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator {
                kind: JsIterKind::Set(sr),
                index: 0,
                done: false,
                proto: Some(realm.array_iterator_proto),
            }))))
        }
        B_ITER_NEXT => {
            let (done, val) = if let Some(ir) = this_val.as_obj() {
                advance_builtin_iterator(ir, heap, strings, realm).unwrap_or((true, JsValue::UNDEFINED))
            } else {
                (true, JsValue::UNDEFINED)
            };
            let mut entry = JsObject::new(Some(realm.object_proto));
            prop_list_define(&mut entry.props, PropKey::Str(wk.value), PropDesc::data(val));
            prop_list_define(&mut entry.props, PropKey::Str(wk.done), PropDesc::data(JsValue::from_bool(done)));
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(entry))))
        }

        B_DEFAULT_CLASS_CTOR => Ok(this_val),

        _ => Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Unknown native builtin")),
    }
}

pub fn advance_builtin_iterator(
    ir: GcRef,
    heap: &mut Heap,
    strings: &mut StringPool,
    realm: &Realm,
) -> Option<(bool, JsValue)> {
    let idx = match heap.get_mut(ir) {
        HeapObj::Iterator(it) => {
            if it.done {
                return Some((true, JsValue::UNDEFINED));
            }
            let cur = it.index;
            it.index += 1;
            cur
        }
        _ => return Some((true, JsValue::UNDEFINED)),
    };
    enum Action {
        Done,
        KeyAt(usize, StrRef),
        Str(StrRef),
        Array(GcRef),
        ArrayKeys(GcRef),
        ArrayEntries(GcRef),
        Set(GcRef),
        Map(GcRef),
        MapKeys(GcRef),
        MapValues(GcRef),
    }
    let action = match heap.get(ir) {
        HeapObj::Iterator(it) => match &it.kind {
            JsIterKind::Keys(target_opt, ks) => {
                let mut cur_i = idx;
                let mut found = None;
                while cur_i < ks.len() {
                    let k = ks[cur_i];
                    let still_enum = if let Some(mut tr) = *target_opt {
                        let pk = PropKey::Str(k);
                        let k_idx = strings.get(k).to_rust_string().parse::<usize>().ok();
                        let mut exists = false;
                        for _ in 0..64 {
                            match heap.get(tr) {
                                HeapObj::Array(arr) => {
                                    if let Some(ai) = k_idx {
                                        if ai < arr.elements.len() && !arr.elements[ai].is_empty() {
                                            exists = true;
                                            break;
                                        }
                                    }
                                }
                                HeapObj::TypedArray(ta) => {
                                    if let Some(ai) = k_idx {
                                        if ai < ta.effective_length(heap).unwrap_or(0) {
                                            exists = true;
                                            break;
                                        }
                                    }
                                }
                                HeapObj::Object(o) => {
                                    if let (Some(ai), Some(pv)) = (k_idx, o.primitive) {
                                        if pv.is_str() && ai < strings.get(pv.as_str_unchecked()).len() {
                                            exists = true;
                                            break;
                                        }
                                    }
                                }
                                _ => {}
                            }
                            if let Some(d) = heap.own_props(tr).and_then(|ps| ps.iter().find(|(k, _)| *k == pk).map(|(_, d)| d)) {
                                exists = d.enumerable;
                                break;
                            }
                            match heap.proto_of(tr) {
                                Some(next) => tr = next,
                                None => break,
                            }
                        }
                        exists
                    } else {
                        true
                    };
                    if still_enum {
                        found = Some((cur_i, k));
                        break;
                    }
                    cur_i += 1;
                }
                match found {
                    Some((fi, k)) => Action::KeyAt(fi, k),
                    None => Action::Done,
                }
            }
            JsIterKind::String(sr) => Action::Str(*sr),
            JsIterKind::Array(ar) => Action::Array(*ar),
            JsIterKind::ArrayKeys(ar) => Action::ArrayKeys(*ar),
            JsIterKind::ArrayEntries(ar) => Action::ArrayEntries(*ar),
            JsIterKind::Set(sr) => Action::Set(*sr),
            JsIterKind::Map(mr) => Action::Map(*mr),
            JsIterKind::MapKeys(mr) => Action::MapKeys(*mr),
            JsIterKind::MapValues(mr) => Action::MapValues(*mr),
            JsIterKind::Custom(_, _) | JsIterKind::AsyncFromSync(_) => return None,
        },
        _ => Action::Done,
    };
    let res = match action {
        Action::Done => (true, JsValue::UNDEFINED),
        Action::KeyAt(fi, k) => {
            if let HeapObj::Iterator(it) = heap.get_mut(ir) {
                it.index = fi + 1;
            }
            return Some((false, JsValue::from_str(k)));
        }
        Action::Str(sr) => {
            if let Some(u) = strings.get(sr).code_unit_at(idx) {
                if (0xD800..=0xDBFF).contains(&u) {
                    if let Some(u2) = strings.get(sr).code_unit_at(idx + 1) {
                        if (0xDC00..=0xDFFF).contains(&u2) {
                            if let HeapObj::Iterator(it) = heap.get_mut(ir) {
                                it.index = idx + 2;
                            }
                            return Some((false, JsValue::from_str(strings.intern_utf16(&[u, u2]))));
                        }
                    }
                }
                (false, JsValue::from_str(strings.intern_utf16(&[u])))
            } else {
                (true, JsValue::UNDEFINED)
            }
        }
        Action::Array(ar) => match heap.get(ar) {
            HeapObj::Array(a) => {
                if idx < a.elements.len() {
                    let v = a.elements[idx];
                    if !v.is_empty() {
                        (false, v)
                    } else {
                        // Sparse hole or accessor property in a.props / prototype: fall back to slow path
                        if let HeapObj::Iterator(it) = heap.get_mut(ir) {
                            it.index = idx;
                        }
                        return None;
                    }
                } else {
                    (true, JsValue::UNDEFINED)
                }
            }
            _ => {
                // Array-like object or Proxy: fall back to slow path
                if let HeapObj::Iterator(it) = heap.get_mut(ir) {
                    it.index = idx;
                }
                return None;
            }
        },
        Action::ArrayKeys(ar) => match heap.get(ar) {
            HeapObj::Array(a) if idx < a.elements.len() => (false, JsValue::from_i32(idx as i32)),
            HeapObj::Array(_) => (true, JsValue::UNDEFINED),
            _ => {
                if let HeapObj::Iterator(it) = heap.get_mut(ir) {
                    it.index = idx;
                }
                return None;
            }
        },
        Action::ArrayEntries(ar) => {
            enum EntryRes {
                Val(JsValue),
                Done,
                Slow,
            }
            let elem = match heap.get(ar) {
                HeapObj::Array(a) => {
                    if idx < a.elements.len() {
                        let v = a.elements[idx];
                        if !v.is_empty() { EntryRes::Val(v) } else { EntryRes::Slow }
                    } else {
                        EntryRes::Done
                    }
                }
                _ => EntryRes::Slow,
            };
            match elem {
                EntryRes::Val(v) => {
                    let mut pair = JsArray::new(Some(realm.array_proto));
                    pair.elements.push(JsValue::from_i32(idx as i32));
                    pair.elements.push(v);
                    (false, JsValue::from_obj(heap.alloc(HeapObj::Array(pair))))
                }
                EntryRes::Done => (true, JsValue::UNDEFINED),
                EntryRes::Slow => {
                    if let HeapObj::Iterator(it) = heap.get_mut(ir) {
                        it.index = idx;
                    }
                    return None;
                }
            }
        }
        Action::Set(sr) => match heap.get(sr) {
            HeapObj::Set(s) if idx < s.entries.len() => (false, s.entries[idx]),
            _ => (true, JsValue::UNDEFINED),
        },
        Action::Map(mr) => {
            let pair = match heap.get(mr) {
                HeapObj::Map(m) => m.entries.get(idx).copied(),
                _ => None,
            };
            if let Some((k, v)) = pair {
                let mut arr = JsArray::new(Some(realm.array_proto));
                arr.elements.push(k);
                arr.elements.push(v);
                (false, JsValue::from_obj(heap.alloc(HeapObj::Array(arr))))
            } else {
                (true, JsValue::UNDEFINED)
            }
        }
        Action::MapKeys(mr) => match heap.get(mr) {
            HeapObj::Map(m) => match m.entries.get(idx) {
                Some(&(k, _)) => (false, k),
                None => (true, JsValue::UNDEFINED),
            },
            _ => (true, JsValue::UNDEFINED),
        },
        Action::MapValues(mr) => match heap.get(mr) {
            HeapObj::Map(m) => match m.entries.get(idx) {
                Some(&(_, v)) => (false, v),
                None => (true, JsValue::UNDEFINED),
            },
            _ => (true, JsValue::UNDEFINED),
        }
    };
    if res.0 {
        if let HeapObj::Iterator(it) = heap.get_mut(ir) {
            it.done = true;
        }
    }
    Some(res)
}

fn regexp_exec_impl(
    re_ref: GcRef,
    hay: &str,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let (global, sticky, last_idx, has_indices, unicode) = match heap.get(re_ref) {
        HeapObj::RegExp(re) => {
            let fs = strings.get(re.flags).to_rust_string();
            (re.global, re.sticky, re.last_index, fs.contains('d'), re.unicode || fs.contains('v'))
        }
        _ => return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Expected RegExp")),
    };
    let start_pos = if global || sticky { last_idx } else { 0 };
    type FoundMatch = (usize, usize, Vec<Option<(String, usize, usize)>>, Vec<(String, Option<(String, usize, usize)>)>);
    let found: Option<FoundMatch> = if !unicode && !hay.is_ascii() {
        let u16_units: Vec<u16> = hay.encode_utf16().collect();
        if start_pos > u16_units.len() {
            if global || sticky {
                sync_regexp_last_index(heap, strings, re_ref, 0);
            }
            return Ok(JsValue::NULL);
        }
        let slice_to_str = |r: core::ops::Range<usize>| String::from_utf16_lossy(&u16_units[r]);
        match heap.get(re_ref) {
            HeapObj::RegExp(re) => re.regex.find_from_ucs2(&u16_units, start_pos).next().and_then(|m| {
                let r = m.range();
                if sticky && r.start != start_pos {
                    return None;
                }
                let mut groups = Vec::with_capacity(1 + m.captures.len());
                groups.push(Some((slice_to_str(r.clone()), r.start, r.end)));
                for g in &m.captures {
                    groups.push(g.as_ref().map(|gr| (slice_to_str(gr.clone()), gr.start, gr.end)));
                }
                let mut named = Vec::new();
                for (n, gr_opt) in m.named_groups() {
                    named.push((
                        n.to_string(),
                        gr_opt.map(|gr| (slice_to_str(gr.clone()), gr.start, gr.end)),
                    ));
                }
                Some((r.start, r.end, groups, named))
            }),
            _ => None,
        }
    } else {
        if start_pos > hay.len() {
            if global || sticky {
                sync_regexp_last_index(heap, strings, re_ref, 0);
            }
            return Ok(JsValue::NULL);
        }
        let byte_to_u16 = |b: usize| -> usize {
            if hay.is_ascii() { b } else { hay[..b].encode_utf16().count() }
        };
        match heap.get(re_ref) {
            HeapObj::RegExp(re) => re.regex.find_from(hay, start_pos).next().and_then(|m| {
                let r = m.range();
                if sticky && r.start != start_pos {
                    return None;
                }
                let mut groups = Vec::with_capacity(1 + m.captures.len());
                groups.push(Some((hay[r.clone()].to_string(), byte_to_u16(r.start), byte_to_u16(r.end))));
                for g in &m.captures {
                    groups.push(g.as_ref().map(|gr| (hay[gr.clone()].to_string(), byte_to_u16(gr.start), byte_to_u16(gr.end))));
                }
                let mut named = Vec::new();
                for (n, gr_opt) in m.named_groups() {
                    named.push((
                        n.to_string(),
                        gr_opt.map(|gr| (hay[gr.clone()].to_string(), byte_to_u16(gr.start), byte_to_u16(gr.end))),
                    ));
                }
                Some((byte_to_u16(r.start), byte_to_u16(r.end), groups, named))
            }),
            _ => None,
        }
    };
    match found {
        Some((start, end, groups, named)) => {
            if global || sticky {
                sync_regexp_last_index(heap, strings, re_ref, end);
            }
            let mut arr = JsArray::new(Some(realm.array_proto));
            let mut idx_arr_opt = if has_indices { Some(JsArray::new(Some(realm.array_proto))) } else { None };
            for g in &groups {
                match g {
                    Some((s, s16, e16)) => {
                        arr.elements.push(JsValue::from_str(strings.intern_str(s)));
                        if let Some(ia) = idx_arr_opt.as_mut() {
                            let mut pair = JsArray::new(Some(realm.array_proto));
                            pair.elements.push(JsValue::from_i32(*s16 as i32));
                            pair.elements.push(JsValue::from_i32(*e16 as i32));
                            let pr = heap.alloc(HeapObj::Array(pair));
                            ia.elements.push(JsValue::from_obj(pr));
                        }
                    }
                    None => {
                        arr.elements.push(JsValue::UNDEFINED);
                        if let Some(ia) = idx_arr_opt.as_mut() {
                            ia.elements.push(JsValue::UNDEFINED);
                        }
                    }
                }
            }
            let arr_ref = heap.alloc(HeapObj::Array(arr));
            let k_idx = strings.intern_str("index");
            let k_inp = strings.intern_str("input");
            let k_groups = strings.intern_str("groups");
            let inp_sr = strings.intern_str(hay);
            heap.define_own_str_prop(arr_ref, k_idx, PropDesc::data(JsValue::from_i32(start as i32)));
            heap.define_own_str_prop(arr_ref, k_inp, PropDesc::data(JsValue::from_str(inp_sr)));
            if !named.is_empty() {
                let mut gobj = JsObject::new(None);
                for (n, v) in &named {
                    let nk = strings.intern_str(n);
                    let nv = match v {
                        Some((s, _, _)) => JsValue::from_str(strings.intern_str(s)),
                        None => JsValue::UNDEFINED,
                    };
                    prop_list_define(&mut gobj.props, PropKey::Str(nk), PropDesc::data(nv));
                }
                let gr = heap.alloc(HeapObj::Object(gobj));
                heap.define_own_str_prop(arr_ref, k_groups, PropDesc::data(JsValue::from_obj(gr)));
            } else {
                heap.define_own_str_prop(arr_ref, k_groups, PropDesc::data(JsValue::UNDEFINED));
            }
            if let Some(ia) = idx_arr_opt {
                let ia_ref = heap.alloc(HeapObj::Array(ia));
                if !named.is_empty() {
                    let mut igobj = JsObject::new(None);
                    for (n, v) in &named {
                        let nk = strings.intern_str(n);
                        let nv = match v {
                            Some((_, s16, e16)) => {
                                let mut pair = JsArray::new(Some(realm.array_proto));
                                pair.elements.push(JsValue::from_i32(*s16 as i32));
                                pair.elements.push(JsValue::from_i32(*e16 as i32));
                                JsValue::from_obj(heap.alloc(HeapObj::Array(pair)))
                            }
                            None => JsValue::UNDEFINED,
                        };
                        prop_list_define(&mut igobj.props, PropKey::Str(nk), PropDesc::data(nv));
                    }
                    let igr = heap.alloc(HeapObj::Object(igobj));
                    heap.define_own_str_prop(ia_ref, k_groups, PropDesc::data(JsValue::from_obj(igr)));
                } else {
                    heap.define_own_str_prop(ia_ref, k_groups, PropDesc::data(JsValue::UNDEFINED));
                }
                let k_indices = strings.intern_str("indices");
                heap.define_own_str_prop(arr_ref, k_indices, PropDesc::data(JsValue::from_obj(ia_ref)));
            }
            Ok(JsValue::from_obj(arr_ref))
        }
        None => {
            if global || sticky {
                sync_regexp_last_index(heap, strings, re_ref, 0);
            }
            Ok(JsValue::NULL)
        }
    }
}

fn sync_regexp_last_index(heap: &mut Heap, strings: &mut StringPool, re_ref: GcRef, new_li: usize) {
    let li_key = PropKey::Str(strings.intern_str("lastIndex"));
    if let HeapObj::RegExp(re) = heap.get_mut(re_ref) {
        re.last_index = new_li;
        if let Some(props) = re.props.as_mut() {
            if let Some(d) = crate::heap::prop_list_get_mut(props, li_key) {
                if let PropKind::Data { ref mut value, .. } = d.kind {
                    *value = JsValue::from_i32(new_li as i32);
                }
            }
        }
    }
}

fn json_stringify_val(v: JsValue, heap: &Heap, strings: &StringPool, out: &mut String) -> bool {
    if v.is_null() {
        out.push_str("null");
        true
    } else if v.is_bool() {
        out.push_str(if v.as_bool_unchecked() { "true" } else { "false" });
        true
    } else if v.is_int32() {
        out.push_str(&v.as_i32_unchecked().to_string());
        true
    } else if v.is_f64() {
        let f = v.as_f64_unchecked();
        if f.is_finite() {
            out.push_str(&js_number_to_string(f));
        } else {
            out.push_str("null");
        }
        true
    } else if v.is_str() {
        json_escape_str(&strings.get(v.as_str_unchecked()).to_rust_string(), out);
        true
    } else if let Some(r) = v.as_obj() {
        match heap.get(r) {
            HeapObj::Array(arr) => {
                out.push('[');
                for (i, &el) in arr.elements.iter().enumerate() {
                    if i > 0 { out.push(','); }
                    if !json_stringify_val(el, heap, strings, out) {
                        out.push_str("null");
                    }
                }
                out.push(']');
                true
            }
            HeapObj::Object(o) => {
                out.push('{');
                let mut first = true;
                for (k, d) in &o.props {
                    if !d.enumerable { continue; }
                    let PropKey::Str(sr) = k else { continue; };
                    if let PropKind::Data { value, .. } = d.kind {
                        let mut tmp = String::new();
                        if json_stringify_val(value, heap, strings, &mut tmp) {
                            if !first { out.push(','); }
                            first = false;
                            json_escape_str(&strings.get(*sr).to_rust_string(), out);
                            out.push(':');
                            out.push_str(&tmp);
                        }
                    }
                }
                out.push('}');
                true
            }
            _ => false,
        }
    } else {
        false
    }
}

fn json_escape_str(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\n' | b'\r') {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self, heap: &mut Heap, strings: &mut StringPool, realm: &Realm) -> Result<JsValue, &'static str> {
        self.skip_ws();
        match self.peek() {
            Some(b'n') => {
                if self.bytes[self.pos..].starts_with(b"null") { self.pos += 4; Ok(JsValue::NULL) }
                else { Err("Unexpected token") }
            }
            Some(b't') => {
                if self.bytes[self.pos..].starts_with(b"true") { self.pos += 4; Ok(JsValue::TRUE) }
                else { Err("Unexpected token") }
            }
            Some(b'f') => {
                if self.bytes[self.pos..].starts_with(b"false") { self.pos += 5; Ok(JsValue::FALSE) }
                else { Err("Unexpected token") }
            }
            Some(b'"') => {
                let s = self.parse_string()?;
                Ok(JsValue::from_str(strings.intern_str(&s)))
            }
            Some(b'[') => {
                self.pos += 1;
                let mut elems = Vec::new();
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                } else {
                    loop {
                        elems.push(self.parse_value(heap, strings, realm)?);
                        self.skip_ws();
                        match self.peek() {
                            Some(b',') => { self.pos += 1; }
                            Some(b']') => { self.pos += 1; break; }
                            _ => return Err("Expected ',' or ']'"),
                        }
                    }
                }
                let mut arr = JsArray::new(Some(realm.array_proto));
                arr.elements = elems;
                Ok(JsValue::from_obj(heap.alloc(HeapObj::Array(arr))))
            }
            Some(b'{') => {
                self.pos += 1;
                let mut obj = JsObject::new(Some(realm.object_proto));
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                } else {
                    loop {
                        self.skip_ws();
                        if self.peek() != Some(b'"') { return Err("Expected string key"); }
                        let k = self.parse_string()?;
                        self.skip_ws();
                        if self.peek() != Some(b':') { return Err("Expected ':'"); }
                        self.pos += 1;
                        let v = self.parse_value(heap, strings, realm)?;
                        let ks = strings.intern_str(&k);
                        prop_list_set_data(&mut obj.props, PropKey::Str(ks), v);
                        self.skip_ws();
                        match self.peek() {
                            Some(b',') => { self.pos += 1; }
                            Some(b'}') => { self.pos += 1; break; }
                            _ => return Err("Expected ',' or '}'"),
                        }
                    }
                }
                Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(obj))))
            }
            Some(b'-' | b'0'..=b'9') => {
                let start = self.pos;
                if self.peek() == Some(b'-') { self.pos += 1; }
                while matches!(self.peek(), Some(b'0'..=b'9')) { self.pos += 1; }
                if self.peek() == Some(b'.') {
                    self.pos += 1;
                    while matches!(self.peek(), Some(b'0'..=b'9')) { self.pos += 1; }
                }
                if matches!(self.peek(), Some(b'e' | b'E')) {
                    self.pos += 1;
                    if matches!(self.peek(), Some(b'+' | b'-')) { self.pos += 1; }
                    while matches!(self.peek(), Some(b'0'..=b'9')) { self.pos += 1; }
                }
                let s = core::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| "Invalid UTF-8")?;
                let n = s.parse::<f64>().map_err(|_| "Invalid number")?;
                Ok(JsValue::from_number(n))
            }
            _ => Err("Unexpected end of JSON input"),
        }
    }

    fn parse_string(&mut self) -> Result<String, &'static str> {
        self.pos += 1; // skip '"'
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            self.pos += 1;
            if b == b'"' {
                return Ok(out);
            }
            if b == b'\\' {
                if self.pos >= self.bytes.len() { return Err("Unterminated escape"); }
                let esc = self.bytes[self.pos];
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        if self.pos + 4 > self.bytes.len() { return Err("Invalid unicode escape"); }
                        let hex = core::str::from_utf8(&self.bytes[self.pos..self.pos + 4]).map_err(|_| "Invalid hex")?;
                        let code = u32::from_str_radix(hex, 16).map_err(|_| "Invalid hex")?;
                        self.pos += 4;
                        if let Some(c) = char::from_u32(code) { out.push(c); }
                    }
                    _ => return Err("Invalid escape sequence"),
                }
            } else {
                let start = self.pos - 1;
                if b < 0x80 {
                    out.push(b as char);
                } else {
                    let s = core::str::from_utf8(&self.bytes[start..]).map_err(|_| "Invalid UTF-8")?;
                    let ch = s.chars().next().ok_or("Invalid UTF-8")?;
                    out.push(ch);
                    self.pos = start + ch.len_utf8();
                }
            }
        }
        Err("Unterminated string")
    }
}

fn write_ta_elem_f64(data: &mut [u8], off: usize, kind: TypedArrayKind, f: f64) {
    match kind {
        TypedArrayKind::Int8 => data[off] = to_int32_f64(f) as i8 as u8,
        TypedArrayKind::Uint8 => data[off] = to_int32_f64(f) as u8,
        TypedArrayKind::Uint8Clamped => {
            data[off] = if f.is_nan() || f <= 0.0 { 0 } else if f >= 255.0 { 255 } else { f.round() as u8 };
        }
        TypedArrayKind::Int16 => data[off..off + 2].copy_from_slice(&(to_int32_f64(f) as i16).to_le_bytes()),
        TypedArrayKind::Uint16 => data[off..off + 2].copy_from_slice(&(to_int32_f64(f) as u16).to_le_bytes()),
        TypedArrayKind::Int32 => data[off..off + 4].copy_from_slice(&to_int32_f64(f).to_le_bytes()),
        TypedArrayKind::Uint32 => data[off..off + 4].copy_from_slice(&(to_int32_f64(f) as u32).to_le_bytes()),
        TypedArrayKind::Float32 => data[off..off + 4].copy_from_slice(&(f as f32).to_le_bytes()),
        TypedArrayKind::Float64 => data[off..off + 8].copy_from_slice(&f.to_le_bytes()),
        TypedArrayKind::BigInt64 => data[off..off + 8].copy_from_slice(&(f as i64).to_le_bytes()),
        TypedArrayKind::BigUint64 => data[off..off + 8].copy_from_slice(&(f as u64).to_le_bytes()),
    }
}

fn flatten_array_into(elems: &[JsValue], depth: usize, heap: &Heap, out: &mut Vec<JsValue>) {
    for &e in elems {
        if depth > 0 {
            if let Some(r) = e.as_obj() {
                if let HeapObj::Array(a) = heap.get(r) {
                    flatten_array_into(&a.elements, depth - 1, heap, out);
                    continue;
                }
            }
        }
        out.push(e);
    }
}

/// Round an f64 to the nearest IEEE-754 binary16 value (ties-to-even) and return it as f64.
fn f64_to_f16_f64(x: f64) -> f64 {
    if x.is_nan() || x.is_infinite() || x == 0.0 {
        return x;
    }
    let ax = x.abs();
    if ax >= 65520.0 {
        return if x < 0.0 { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    // binary16: min normal 2^-14, subnormal step 2^-24, 10 mantissa bits
    let exp = ax.log2().floor().max(-14.0);
    let step = (2.0_f64).powf(exp - 10.0);
    let q = ax / step;
    let mut r = q.floor();
    let diff = q - r;
    if diff > 0.5 || (diff == 0.5 && (r as u64) % 2 == 1) {
        r += 1.0;
    }
    let res = r * step;
    if x < 0.0 { -res } else { res }
}

fn time_clip(t: f64) -> f64 {
    if !t.is_finite() || t.abs() > 8.64e15 {
        return f64::NAN;
    }
    let tr = t.trunc();
    if tr == 0.0 { 0.0 } else { tr }
}

fn date_this_ms(
    this_val: JsValue,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<f64, JsValue> {
    if let Some(r) = this_val.as_obj() {
        if let HeapObj::Object(o) = heap.get(r) {
            if let Some(pv) = o.primitive {
                return Ok(pv.to_f64());
            }
        }
    }
    Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "this is not a Date object"))
}

/// Howard Hinnant's civil-to-days algorithm (days since 1970-01-01).
fn days_from_civil(y: i64, m_1based: i64, d: i64) -> i64 {
    let y = y - if m_1based <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m_1based + if m_1based > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Split UTC epoch milliseconds into (year, month_0based, day_1based, dow_0sun, hour, min, sec, ms).
fn split_utc_ms(ms: f64) -> (i64, i64, i64, i64, i64, i64, i64, i64) {
    let total_ms = ms.trunc() as i64;
    let day = total_ms.div_euclid(86_400_000);
    let rem = total_ms.rem_euclid(86_400_000);
    let h = rem / 3_600_000;
    let rem = rem % 3_600_000;
    let min = rem / 60_000;
    let rem = rem % 60_000;
    let sec = rem / 1_000;
    let milli = rem % 1_000;
    let dow = (day + 4).rem_euclid(7);
    let z = day + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y, m - 1, d, dow, h, min, sec, milli)
}

fn make_date_from_args(args: &[JsValue], strings: &StringPool) -> f64 {
    if args.is_empty() {
        return f64::NAN;
    }
    let y_raw = value_to_f64(args[0], strings);
    let m_raw = if args.len() >= 2 { value_to_f64(args[1], strings) } else { 0.0 };
    let d_raw = if args.len() >= 3 { value_to_f64(args[2], strings) } else { 1.0 };
    let h_raw = if args.len() >= 4 { value_to_f64(args[3], strings) } else { 0.0 };
    let min_raw = if args.len() >= 5 { value_to_f64(args[4], strings) } else { 0.0 };
    let s_raw = if args.len() >= 6 { value_to_f64(args[5], strings) } else { 0.0 };
    let ms_raw = if args.len() >= 7 { value_to_f64(args[6], strings) } else { 0.0 };
    if !(y_raw.is_finite() && m_raw.is_finite() && d_raw.is_finite() && h_raw.is_finite() && min_raw.is_finite() && s_raw.is_finite() && ms_raw.is_finite()) {
        return f64::NAN;
    }
    let yi = y_raw.trunc();
    let yr = if (0.0..=99.0).contains(&yi) { 1900.0 + yi } else { yi };
    let mn = m_raw.trunc();
    let ym = yr + (mn / 12.0).floor();
    let m0 = mn.rem_euclid(12.0) as i64;
    let day = days_from_civil(ym as i64, m0 + 1, 1) as f64 + (d_raw.trunc() - 1.0);
    let time = h_raw.trunc() * 3_600_000.0 + min_raw.trunc() * 60_000.0 + s_raw.trunc() * 1_000.0 + ms_raw.trunc();
    time_clip(day * 86_400_000.0 + time)
}

fn parse_date_string(s: &str) -> f64 {
    let s = s.trim();
    if s.is_empty() { return f64::NAN; }
    // Parse ISO 8601: YYYY[-MM[-DD]][THH:mm[:ss[.sss]][Z|±HH:mm]]
    let bytes = s.as_bytes();
    let mut pos = 0usize;
    let sign = if bytes[0] == b'+' { pos = 1; 1i64 } else if bytes[0] == b'-' { pos = 1; -1i64 } else { 1i64 };
    let y_digits = if pos == 1 { 6 } else { 4 };
    if bytes.len() < pos + y_digits { return f64::NAN; }
    let Ok(y_abs) = s[pos..pos + y_digits].parse::<i64>() else { return f64::NAN; };
    let year = sign * y_abs;
    pos += y_digits;
    let mut month = 1i64;
    let mut day = 1i64;
    let mut hour = 0i64;
    let mut min = 0i64;
    let mut sec = 0i64;
    let mut ms = 0i64;
    let mut tz_offset_min = 0i64;
    if pos < bytes.len() && bytes[pos] == b'-' {
        pos += 1;
        if pos + 2 > bytes.len() { return f64::NAN; }
        let Ok(m) = s[pos..pos + 2].parse::<i64>() else { return f64::NAN; };
        if !(1..=12).contains(&m) { return f64::NAN; }
        month = m;
        pos += 2;
        if pos < bytes.len() && bytes[pos] == b'-' {
            pos += 1;
            if pos + 2 > bytes.len() { return f64::NAN; }
            let Ok(d) = s[pos..pos + 2].parse::<i64>() else { return f64::NAN; };
            if !(1..=31).contains(&d) { return f64::NAN; }
            day = d;
            pos += 2;
        }
    }
    if pos < bytes.len() && (bytes[pos] == b'T' || bytes[pos] == b' ') {
        pos += 1;
        if pos + 5 > bytes.len() || bytes[pos + 2] != b':' { return f64::NAN; }
        let Ok(h) = s[pos..pos + 2].parse::<i64>() else { return f64::NAN; };
        let Ok(mi) = s[pos + 3..pos + 5].parse::<i64>() else { return f64::NAN; };
        if h > 24 || mi > 59 { return f64::NAN; }
        hour = h; min = mi; pos += 5;
        if pos < bytes.len() && bytes[pos] == b':' {
            pos += 1;
            if pos + 2 > bytes.len() { return f64::NAN; }
            let Ok(sc) = s[pos..pos + 2].parse::<i64>() else { return f64::NAN; };
            if sc > 59 { return f64::NAN; }
            sec = sc; pos += 2;
            if pos < bytes.len() && bytes[pos] == b'.' {
                pos += 1;
                let start = pos;
                while pos < bytes.len() && bytes[pos].is_ascii_digit() { pos += 1; }
                let frac = &s[start..pos];
                if !frac.is_empty() {
                    let mut v = 0i64;
                    for (i, b) in frac.bytes().take(3).enumerate() {
                        v += ((b - b'0') as i64) * match i { 0 => 100, 1 => 10, _ => 1 };
                    }
                    ms = v;
                }
            }
        }
        if pos < bytes.len() {
            if bytes[pos] == b'Z' || bytes[pos] == b'z' {
                pos += 1;
            } else if bytes[pos] == b'+' || bytes[pos] == b'-' {
                let tz_sign = if bytes[pos] == b'-' { -1i64 } else { 1i64 };
                pos += 1;
                if pos + 5 <= bytes.len() && bytes[pos + 2] == b':' {
                    let Ok(th) = s[pos..pos + 2].parse::<i64>() else { return f64::NAN; };
                    let Ok(tm) = s[pos + 3..pos + 5].parse::<i64>() else { return f64::NAN; };
                    tz_offset_min = tz_sign * (th * 60 + tm);
                    pos += 5;
                }
            }
        }
    }
    if pos != bytes.len() { return f64::NAN; }
    let days = days_from_civil(year, month, day) as f64;
    let total_ms = days * 86_400_000.0
        + (hour * 3_600_000 + min * 60_000 + sec * 1_000 + ms - tz_offset_min * 60_000) as f64;
    time_clip(total_ms)
}

fn to_number_checked(
    v: JsValue,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<f64, JsValue> {
    if v.is_sym() || v.is_bigint() {
        return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot convert a Symbol or BigInt value to a number"));
    }
    Ok(value_to_f64(v, strings))
}

fn this_number_value(
    this_val: JsValue,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<f64, JsValue> {
    if this_val.is_number() {
        return Ok(this_val.to_f64());
    }
    if let Some(r) = this_val.as_obj() {
        if let HeapObj::Object(o) = heap.get(r) {
            if let Some(pv) = o.primitive {
                if pv.is_number() {
                    return Ok(pv.to_f64());
                }
            }
        }
    }
    Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Number.prototype method requires that 'this' be a Number"))
}

fn same_value_heap(a: JsValue, b: JsValue, heap: &Heap) -> bool {
    if a.is_number() && b.is_number() {
        let fa = a.to_f64();
        let fb = b.to_f64();
        return (fa.is_nan() && fb.is_nan()) || fa.to_bits() == fb.to_bits();
    }
    same_value_zero_heap(a, b, heap)
}

pub(crate) fn strict_eq_heap(a: JsValue, b: JsValue, heap: &Heap) -> bool {
    if JsValue::strict_eq(a, b) {
        return true;
    }
    if let (Some(ar), Some(br)) = (a.as_bigint(), b.as_bigint()) {
        if let (HeapObj::BigInt(ba), HeapObj::BigInt(bb)) = (heap.get(ar), heap.get(br)) {
            return ba == bb;
        }
    }
    false
}

pub(crate) fn same_value_zero_heap(a: JsValue, b: JsValue, heap: &Heap) -> bool {
    if same_value_zero(a, b) {
        return true;
    }
    if let (Some(ar), Some(br)) = (a.as_bigint(), b.as_bigint()) {
        if let (HeapObj::BigInt(ba), HeapObj::BigInt(bb)) = (heap.get(ar), heap.get(br)) {
            return ba == bb;
        }
    }
    false
}

fn parse_array_index_str(s: &str) -> Option<u32> {
    if s.is_empty() || (s.len() > 1 && s.starts_with('0')) {
        return None;
    }
    let v: u32 = s.parse().ok()?;
    if v == u32::MAX { None } else { Some(v) }
}

fn sort_module_ns_str_keys<T>(items: &mut Vec<(StrRef, T)>, strings: &StringPool) {
    items.sort_by(|(a, _), (b, _)| strings.get(*a).to_utf16().cmp(&strings.get(*b).to_utf16()));
}

fn sort_ordinary_str_keys<T>(items: &mut Vec<(StrRef, T)>, strings: &StringPool) {
    let mut indices: Vec<(u32, (StrRef, T))> = Vec::new();
    let mut others: Vec<(StrRef, T)> = Vec::new();
    for item in items.drain(..) {
        let s = strings.get(item.0).to_rust_string();
        if let Some(idx) = parse_array_index_str(&s) {
            indices.push((idx, item));
        } else {
            others.push(item);
        }
    }
    indices.sort_by_key(|(idx, _)| *idx);
    items.extend(indices.into_iter().map(|(_, it)| it));
    items.extend(others);
}

fn format_function_name(
    key: JsValue,
    prefix: &str,
    heap: &Heap,
    strings: &mut StringPool,
    symbols: &SymbolTable,
    wk: &WellKnownStrings,
) -> StrRef {
    let base = if key.is_sym() {
        match symbols.description(key.as_sym_unchecked()) {
            Some(desc_sr) => format!("[{}]", strings.get(desc_sr).to_rust_string()),
            None => String::new(),
        }
    } else {
        let sr = value_to_string(key, heap, strings, wk);
        strings.get(sr).to_rust_string()
    };
    if prefix.is_empty() {
        strings.intern_str(&base)
    } else {
        strings.intern_str(&format!("{}{}", prefix, base))
    }
}

fn f16_bits_to_f64(bits: u16) -> f64 {
    let sign = if (bits & 0x8000) != 0 { -1.0_f64 } else { 1.0_f64 };
    let exp = ((bits >> 10) & 0x1f) as i32;
    let frac = (bits & 0x03ff) as u32;
    if exp == 0 {
        if frac == 0 {
            return if sign < 0.0 { -0.0 } else { 0.0 };
        }
        return sign * (frac as f64) * 2.0_f64.powi(-24);
    }
    if exp == 31 {
        return if frac == 0 { sign * f64::INFINITY } else { f64::NAN };
    }
    sign * (1.0 + (frac as f64) / 1024.0) * 2.0_f64.powi(exp - 15)
}

fn f64_to_f16_bits(v: f64) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 48) & 0x8000) as u16;
    if v.is_nan() {
        return 0x7e00;
    }
    let abs = v.abs();
    if abs == 0.0 {
        return sign;
    }
    if abs >= 65520.0 {
        return sign | 0x7c00;
    }
    let exp = (((bits >> 52) & 0x7ff) as i32) - 1023;
    let frac = bits & ((1u64 << 52) - 1);
    if exp < -25 {
        return sign;
    }
    if exp < -14 {
        // Subnormal binary16: shift significand (1.frac) right by (-14 - exp) + 42 bits, round ties-to-even
        let shift = ((-14 - exp) as u32) + 42;
        let sig = (1u64 << 52) | frac;
        let q = sig >> shift;
        let rem_mask = (1u64 << shift) - 1;
        let rem = sig & rem_mask;
        let half = 1u64 << (shift - 1);
        let rounded = if rem > half || (rem == half && (q & 1) != 0) { q + 1 } else { q };
        return sign | (rounded as u16);
    }
    // Normal binary16: round 52-bit frac to 10 bits (shift = 42), ties-to-even
    let q = frac >> 42;
    let rem = frac & ((1u64 << 42) - 1);
    let half = 1u64 << 41;
    let mut mant = if rem > half || (rem == half && (q & 1) != 0) { q + 1 } else { q };
    let mut e16 = (exp + 15) as u16;
    if mant == 1024 {
        mant = 0;
        e16 += 1;
        if e16 >= 31 {
            return sign | 0x7c00;
        }
    }
    sign | (e16 << 10) | (mant as u16)
}

fn apply_builtin_fn_meta(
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
                f.fn_type = 4;
            } else if matches!(f.fn_type, 3 | 4 | 9 | 20) {
                f.fn_type = 6;
            }
        }
        let props = f.props.get_or_insert_with(|| Box::new(Vec::new()));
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
            props.retain(|(k, _)| *k != PropKey::Str(wk.prototype));
        }
    }
}

/// Internal stdlib-only VM bridge object bound exclusively inside the private
/// `boot_env` of `boot_precompiled_builtins()` — never exposed on `globalThis`.
pub fn make_stdlib_internals(
    heap: &mut Heap,
    strings: &mut StringPool,
    function_proto: GcRef,
    object_proto: GcRef,
) -> GcRef {
    let obj = heap.alloc(HeapObj::Object(JsObject::new(Some(object_proto))));
    def_method(heap, strings, function_proto, obj, "setMeta", B_VM_SET_BUILTIN_META, 4);
    def_method(heap, strings, function_proto, obj, "defineBuiltin", B_VM_DEFINE_BUILTIN, 5);
    def_method(heap, strings, function_proto, obj, "defineAccessor", B_VM_DEFINE_ACCESSOR, 4);
    def_method(heap, strings, function_proto, obj, "defineRootHook", B_VM_DEFINE_ROOT_HOOK, 2);
    def_method(heap, strings, function_proto, obj, "validateTA", B_VM_VALIDATE_TA, 1);
    def_method(heap, strings, function_proto, obj, "proxyInfo", B_VM_PROXY_INFO, 1);
    def_method(heap, strings, function_proto, obj, "isError", B_VM_IS_ERROR, 1);
    def_method(heap, strings, function_proto, obj, "isModuleNs", B_VM_IS_MODULE_NS, 1);
    def_method(heap, strings, function_proto, obj, "modInfo", B_VM_MOD_INFO, 1);
    def_method(heap, strings, function_proto, obj, "modSetStatus", B_VM_MOD_SET_STATUS, 3);
    def_method(heap, strings, function_proto, obj, "execModBody", B_VM_EXEC_MOD_BODY, 1);
    def_method(heap, strings, function_proto, obj, "markError", B_VM_MARK_ERROR, 1);
    def_method(heap, strings, function_proto, obj, "nextPresentIndex", B_VM_NEXT_PRESENT_INDEX, 3);
    def_method(heap, strings, function_proto, obj, "prevPresentIndex", B_VM_PREV_PRESENT_INDEX, 2);
    def_method(heap, strings, function_proto, obj, "boundTarget", B_VM_BOUND_TARGET, 1);
    obj
}
