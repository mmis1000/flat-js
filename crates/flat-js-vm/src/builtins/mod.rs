//! Realm intrinsics and leaf native Rust builtins (100% non-reentrant).

//! Realm intrinsics and leaf native Rust builtins (100% non-reentrant).

use crate::agents::Bytes;
use crate::bytecode::fn_type;
use crate::bigint::JsBigInt;
use crate::weak::Registry;
use crate::heap::{
    CLS_ARGUMENTS, CLS_DATE, CLS_FIN_REG, CLS_NONE, CLS_RECORD, CLS_WEAKREF,
    prop_list_define, prop_list_delete, prop_list_get, prop_list_set_data, Heap, HeapObj, JsArray,
    JsArrayBuffer, JsBoundFn, JsDataView, JsIterKind, JsIterator, JsMap, JsNativeFn, JsObject,
    JsRegExp, JsSet, JsTypedArray, JsWeakMap, PropDesc, PropKey, PropKind, PropList, StringPool, SymbolTable,
    TypedArrayKind, SYM_ASYNC_DISPOSE, SYM_ASYNC_ITERATOR, SYM_DISPOSE, SYM_HAS_INSTANCE,
    SYM_IS_CONCAT_SPREADABLE, SYM_ITERATOR, SYM_MATCH, SYM_MATCH_ALL, SYM_METADATA, SYM_REPLACE, SYM_SEARCH,
    SYM_SPECIES, SYM_SPLIT, SYM_TO_PRIMITIVE, SYM_TO_STRING_TAG, SYM_UNSCOPABLES,
};
use crate::value::{
    js_number_to_string, js_pow, js_string_to_number, shortest_exponential, to_int32_f64, GcRef, JsValue, StrRef,
};

mod array;
mod buffers;
mod collections;
mod convert;
mod date;
mod encoding;
mod functions;
mod ids;
mod internals;
mod intl;
mod iterators;
mod json;
mod loops;
mod number;
mod object;
mod primitives;
mod realm;
mod reflect;
mod regexp;
mod string;
mod typed_array;

use array::*;
pub use buffers::*;
use collections::*;
pub use convert::*;
pub(crate) use date::*;
pub use encoding::*;
use functions::*;
pub use ids::*;
pub use internals::*;
use intl::*;
pub use iterators::*;
pub use json::*;
use loops::*;
use number::*;
use object::*;
pub(crate) use object::fill_string_object;
use primitives::*;
pub use realm::*;
use reflect::*;
pub(crate) use regexp::original_flags;
use regexp::call_regexp;
use string::*;
pub(crate) use string::{find_units, string_item, string_range};
use typed_array::*;
pub(crate) use typed_array::{f16_bits_to_f64, write_ta_elem_f64};

fn fill_string_objects(this_val: JsValue, args: &[JsValue], heap: &mut Heap, strings: &mut StringPool, wk: &WellKnownStrings) {
    fill_string_object(heap, strings, wk, this_val);
    args.iter().for_each(|&v| fill_string_object(heap, strings, wk, v));
}

/// Runs a native function that needs no calls back into the VM.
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
    match id {
        B_OBJECT_DEFINE_PROP | B_OBJECT_GET_OWN_PROP_DESC | B_OBJECT_DEFINE_PROPS | B_OBJECT_GET_OWN_PROP_DESCS => {
            fill_string_objects(this_val, args, heap, strings, wk);
            call_define_property(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_OBJECT_FREEZE | B_OBJECT_PREVENT_EXT | B_OBJECT_IS_EXTENSIBLE | B_OBJECT_IS_FROZEN
        | B_OBJECT_IS_SEALED | B_OBJECT_SEAL => {
            fill_string_objects(this_val, args, heap, strings, wk);
            call_integrity(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_OBJECT_CTOR | B_OBJECT_PROTO_VALUE_OF | B_OBJECT_KEYS | B_OBJECT_VALUES | B_OBJECT_ENTRIES
        | B_OBJECT_ASSIGN | B_OBJECT_CREATE | B_OBJECT_GET_PROTO | B_OBJECT_SET_PROTO | B_OBJECT_HAS_OWN
        | B_OBJECT_PROTO_HAS_OWN | B_OBJECT_IS | B_OBJECT_GET_OWN_PROP_NAMES | B_OBJECT_GET_OWN_PROP_SYMS
        | B_OBJECT_FROM_ENTRIES | B_OBJECT_PROTO_IS_PROTO_OF | B_OBJECT_PROTO_PROP_IS_ENUM
        | B_OBJECT_PROTO_TO_STRING => {
            fill_string_objects(this_val, args, heap, strings, wk);
            call_object(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_VM_JSON_TEXT | B_VM_WELL_FORMED | B_VM_REPLACE_TEXT | B_VM_TYPED_ARRAY_COPY | B_VM_TYPED_ARRAY_FILL | B_VM_TYPED_ARRAY_FIND
        | B_VM_TYPED_ARRAY_REVERSE | B_VM_TYPED_ARRAY_JOIN | B_VM_SHARES_MEMORY => call_loop(id, this_val, args, heap, strings, symbols, wk, realm),
        B_TEXT_ENCODE | B_TEXT_ENCODE_INTO | B_TEXT_DECODE | B_TEXT_TO_BASE64 | B_TEXT_FROM_BASE64
        | B_BYTES_COPY | B_BYTES_TO_TEXT | B_BYTES_RECEIVED | B_KEEP_FOR_MODULE
        | B_CLONE_PLAIN => {
            call_encoding(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_REFLECT_GET_PROTO | B_REFLECT_SET_PROTO | B_REFLECT_PREVENT_EXT | B_REFLECT_DEFINE_PROP
        | B_REFLECT_HAS | B_REFLECT_DELETE | B_REFLECT_OWN_KEYS => {
            fill_string_objects(this_val, args, heap, strings, wk);
            call_reflect(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_PRIMITIVE_VALUE_OF | B_STRING_PROTO_TO_STRING | B_NUMBER_VALUE_OF | B_BOOL_VALUE_OF
        | B_BOOL_PROTO_TO_STRING | B_SYMBOL_CTOR | B_SYMBOL_FOR | B_SYMBOL_VALUE_OF | B_SYMBOL_DESC_GET
        | B_BIGINT_VALUE_OF | B_SYMBOL_KEY_FOR | B_SYMBOL_TO_STRING | B_BIGINT_CTOR | B_BIGINT_TO_STRING
        | B_BOOLEAN_CTOR | B_BIGINT_AS_INT_N | B_BIGINT_AS_UINT_N => {
            call_primitive(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_FN_PROTO_TO_STRING | B_FN_BIND | B_FUNCTION_CTOR | B_ERROR_PROTO_TO_STRING | B_SUPPRESSED_ERROR_CTOR
        | B_ERROR_CTOR | B_TYPE_ERROR_CTOR | B_REF_ERROR_CTOR | B_RANGE_ERROR_CTOR | B_SYNTAX_ERROR_CTOR
        | B_EVAL_ERROR_CTOR | B_URI_ERROR_CTOR | B_AGGREGATE_ERROR_CTOR | B_FN_HAS_INSTANCE | B_FUNCTION_PROTO
        | B_THROW_TYPE_ERROR | B_DEFAULT_CLASS_CTOR => {
            call_function(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_DATE_GET_LOCAL_YEAR | B_DATE_GET_LOCAL_MONTH | B_DATE_GET_LOCAL_DATE | B_DATE_GET_LOCAL_DAY
        | B_DATE_GET_LOCAL_HOURS | B_DATE_GET_LOCAL_MINUTES | B_DATE_GET_LOCAL_SECONDS | B_DATE_GET_LOCAL_MS
        | B_DATE_CTOR | B_DATE_UTC | B_VM_LOCAL_TIME | B_DATE_PARSE | B_DATE_VALUE_OF | B_DATE_SET_TIME | B_DATE_GET_TZ_OFFSET
        | B_DATE_GET_YEAR | B_DATE_GET_MONTH | B_DATE_GET_DATE | B_DATE_GET_DAY | B_DATE_GET_HOURS
        | B_DATE_GET_MINUTES | B_DATE_GET_SECONDS | B_DATE_GET_MS | B_DATE_TO_ISO_STRING | B_DATE_TO_UTC_STRING
        | B_DATE_TO_STRING | B_DATE_TO_DATE_STRING | B_DATE_TO_TIME_STRING => {
            call_date(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_ITERATOR_CTOR | B_ITERATOR_FROM | B_ITERATOR_TO_ARRAY | B_ITER_SELF | B_ARRAY_VALUES | B_ARRAY_KEYS
        | B_ARRAY_ENTRIES | B_STRING_ITER | B_MAP_ITER | B_MAP_KEYS | B_MAP_VALUES | B_SET_ITER | B_SET_ENTRIES
        | B_ITER_NEXT => {
            call_iterator(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_ARRAY_BUFFER_CTOR | B_SAB_CTOR | B_AB_RESIZABLE_GET | B_SAB_GROWABLE_GET | B_AB_MAX_BYTE_LENGTH_GET
        | B_SAB_MAX_BYTE_LENGTH_GET | B_AB_RESIZE | B_SAB_GROW | B_AB_DETACHED_GET | B_AB_IMMUTABLE_GET
        | B_AB_TRANSFER | B_AB_TRANSFER_FIXED | B_AB_TRANSFER_IMMUTABLE | B_AB_IS_VIEW | B_AB_BYTE_LENGTH_GET
        | B_SAB_BYTE_LENGTH_GET | B_AB_SLICE | B_SAB_SLICE => {
            call_array_buffer(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_ARRAY_CTOR | B_ARRAY_IS_ARRAY | B_ARRAY_OF | B_ARRAY_PUSH | B_ARRAY_POP | B_ARRAY_SHIFT
        | B_ARRAY_UNSHIFT | B_ARRAY_SLICE | B_ARRAY_SPLICE | B_ARRAY_CONCAT | B_ARRAY_JOIN | B_ARRAY_INDEX_OF
        | B_ARRAY_INCLUDES | B_ARRAY_REVERSE | B_ARRAY_FILL | B_ARRAY_FROM | B_ARRAY_AT | B_ARRAY_FLAT
        | B_ARRAY_COPY_WITHIN | B_ARRAY_TO_REVERSED | B_ARRAY_TO_SPLICED | B_ARRAY_WITH | B_ARRAY_SORT
        | B_ARRAY_LAST_INDEX_OF => {
            call_array(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_ENCODE_URI | B_ENCODE_URI_COMP | B_DECODE_URI | B_DECODE_URI_COMP => {
            call_uri(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_STRING_CTOR | B_STRING_FROM_CHAR_CODE | B_STRING_CHAR_AT | B_STRING_CHAR_CODE_AT | B_STRING_SLICE
        | B_STRING_SUBSTRING | B_STRING_INDEX_OF | B_STRING_INCLUDES | B_STRING_STARTS_WITH | B_STRING_ENDS_WITH
        | B_STRING_SPLIT | B_STRING_TRIM | B_STRING_TRIM_START | B_STRING_TRIM_END | B_STRING_TO_LOWER
        | B_STRING_TO_UPPER | B_STRING_REPEAT | B_STRING_FROM_CODE_POINT | B_STRING_AT | B_STRING_CODE_POINT_AT
        | B_STRING_CONCAT | B_STRING_LAST_INDEX_OF | B_STRING_NORMALIZE | B_STRING_PAD_START | B_STRING_PAD_END
        | B_STRING_REPLACE_ALL | B_STRING_LOCALE_COMPARE => {
            call_string(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_MATH_ABS | B_MATH_FLOOR | B_MATH_CEIL | B_MATH_ROUND | B_MATH_TRUNC | B_MATH_SQRT | B_MATH_POW
        | B_MATH_SIN | B_MATH_COS | B_MATH_TAN | B_MATH_ACOS | B_MATH_SUM_PRECISE | B_MATH_ACOSH | B_MATH_ASIN
        | B_MATH_ASINH | B_MATH_ATAN | B_MATH_ATANH | B_MATH_ATAN2 | B_MATH_CBRT | B_MATH_COSH | B_MATH_EXPM1
        | B_MATH_FROUND | B_MATH_HYPOT | B_MATH_LOG | B_MATH_LOG1P | B_MATH_LOG10 | B_MATH_LOG2 | B_MATH_SINH
        | B_MATH_TANH | B_MATH_EXP | B_MATH_RANDOM | B_MATH_SIGN | B_MATH_CLZ32 | B_MATH_IMUL | B_MATH_MAX
        | B_MATH_MIN | B_MATH_F16ROUND => {
            call_math(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_GLOBAL_IS_NAN | B_GLOBAL_IS_FINITE | B_GLOBAL_PARSE_FLOAT | B_GLOBAL_PARSE_INT | B_NUMBER_CTOR
        | B_NUMBER_IS_NAN | B_NUMBER_IS_FINITE | B_NUMBER_IS_INTEGER | B_NUMBER_IS_SAFE_INTEGER
        | B_NUMBER_TO_FIXED | B_NUMBER_TO_EXPONENTIAL | B_NUMBER_TO_PRECISION | B_NUMBER_TO_STRING => {
            call_number(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_REGEXP_CTOR | B_VM_REGEXP_INIT | B_VM_REGEXP_IS_LEGACY | B_VM_REGEXP_LAST | B_VM_REGEXP_SET_INPUT
        | B_VM_REGEXP_FLAGS | B_VM_REGEXP_PATTERN | B_VM_REGEXP_TEST | B_VM_REGEXP_MATCH | B_VM_REGEXP_SCAN | B_RE_SOURCE_GET
        | B_RE_FLAGS_GET | B_RE_HAS_INDICES_GET | B_RE_GLOBAL_GET | B_RE_ICASE_GET | B_RE_MULTILINE_GET
        | B_RE_DOTALL_GET | B_RE_UNICODE_GET | B_RE_UNICODE_SETS_GET | B_RE_STICKY_GET => {
            call_regexp(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_WEAKREF_CTOR | B_WEAKREF_DEREF | B_WEAKSET_CTOR | B_WEAKSET_ADD | B_WEAKSET_HAS | B_WEAKSET_DELETE
        | B_WEAKMAP_CTOR | B_WEAKMAP_GET | B_WEAKMAP_SET | B_WEAKMAP_HAS | B_WEAKMAP_DELETE | B_DISP_STACK_CTOR
        | B_DISP_STACK_DISPOSED_GET | B_DISP_STACK_USE | B_DISP_STACK_DISPOSE | B_DISP_STACK_MOVE
        | B_FIN_REG_CTOR | B_FIN_REG_REGISTER | B_FIN_REG_UNREGISTER => {
            call_weak(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_MAP_CTOR | B_MAP_GET | B_MAP_SET | B_MAP_HAS | B_MAP_DELETE | B_MAP_CLEAR | B_SET_CTOR | B_SET_ADD
        | B_SET_HAS | B_SET_DELETE | B_SET_UNION | B_SET_INTERSECTION | B_SET_DIFFERENCE | B_SET_SYM_DIFF
        | B_SET_IS_SUBSET | B_SET_IS_SUPERSET | B_SET_IS_DISJOINT | B_SET_CLEAR | B_MAP_SIZE_GET
        | B_SET_SIZE_GET => {
            call_collection(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_VM_ATOMICS_WAIT | B_VM_ATOMICS_SWAP | B_VM_ATOMICS_WAIT_ASYNC | B_VM_ATOMICS_NOTIFY
        | B_ATOMICS_IS_LOCK_FREE | B_ATOMICS_PAUSE | B_ATOMICS_WAIT | B_ATOMICS_NOTIFY | B_ATOMICS_LOAD
        | B_ATOMICS_STORE | B_ATOMICS_ADD | B_ATOMICS_SUB | B_ATOMICS_AND | B_ATOMICS_OR | B_ATOMICS_XOR
        | B_ATOMICS_EXCHANGE | B_ATOMICS_CMP_EXCHANGE => {
            call_atomics(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_DV_CTOR | B_DV_BYTE_LENGTH_GET | B_DV_BYTE_OFFSET_GET | B_DV_BUFFER_GET | B_DV_GET_I8 | B_DV_GET_U8
        | B_DV_GET_I16 | B_DV_GET_U16 | B_DV_GET_I32 | B_DV_GET_U32 | B_DV_GET_F16 | B_DV_GET_F32 | B_DV_GET_F64
        | B_DV_GET_BI64 | B_DV_GET_BU64 | B_DV_SET_I8 | B_DV_SET_U8 | B_DV_SET_I16 | B_DV_SET_U16 | B_DV_SET_I32
        | B_DV_SET_U32 | B_DV_SET_F16 | B_DV_SET_F32 | B_DV_SET_F64 | B_DV_SET_BI64 | B_DV_SET_BU64 => {
            call_data_view(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_INT8_ARRAY_CTOR | B_UINT8_ARRAY_CTOR | B_UINT8_CLAMPED_ARRAY_CTOR | B_INT16_ARRAY_CTOR
        | B_UINT16_ARRAY_CTOR | B_INT32_ARRAY_CTOR | B_UINT32_ARRAY_CTOR | B_FLOAT32_ARRAY_CTOR
        | B_FLOAT64_ARRAY_CTOR | B_BIGINT64_ARRAY_CTOR | B_BIGUINT64_ARRAY_CTOR | B_FLOAT16_ARRAY_CTOR | B_TYPED_ARRAY_BASE_CTOR => {
            call_typed_array_constructor(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_TA_LENGTH_GET | B_TA_BYTE_LENGTH_GET | B_TA_BYTE_OFFSET_GET | B_TA_BUFFER_GET | B_VM_TA_INFO
        | B_VM_VALIDATE_TA | B_VM_SORT_TYPED_ARRAY | B_VM_SORT_PRIMITIVES | B_TA_SUBARRAY | B_TA_SLICE
        | B_TA_FILL | B_TA_SET | B_TA_TO_STRING_TAG_GET => {
            call_typed_array(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_JSON_STRINGIFY | B_JSON_PARSE => {
            call_json(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_VM_COLLATE | B_VM_SEGMENTS | B_VM_LOCALE_CASE | B_VM_LOCALE_TAG | B_VM_LIKELY_SUBTAGS | B_VM_INTL_DATA
        | B_VM_LOCALE_DATA | B_VM_FIND_ZONE | B_VM_TIME_ZONE | B_VM_ZONE_OFFSET | B_VM_ZONE_TRANSITION | B_VM_CALENDAR_DATE
        | B_VM_CALENDAR_YEAR | B_VM_PARSE_DATE | B_VM_PARSE_DURATION | B_VM_PARSE_OFFSET => {
            call_intl(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        B_VM_BUILTIN_TAG | B_VM_BIND | B_VM_KEYS_ITERATOR | B_VM_CREATE_DATA | B_VM_SLOT_OF | B_VM_SET_FALLBACK
        | B_VM_PROXY_INFO | B_VM_IS_ERROR | B_VM_IS_MODULE_NS | B_VM_BOUND_TARGET | B_VM_MARK_ERROR
        | B_VM_NEXT_PRESENT_INDEX | B_VM_PREV_PRESENT_INDEX | B_VM_MAKE_RECORD | B_VM_RECORD_OF | B_VM_MARK_LAZY | B_VM_ADD_BOOT_GROUP
        | B_VM_SET_BUILTIN_META | B_VM_DEFINE_BUILTIN | B_VM_DEFINE_ACCESSOR | B_VM_DEFINE_ROOT_HOOK
        | B_VM_IS_OBJ | B_VM_IS_CALLABLE | B_MARK_HTMLDDA | B_CREATE_UNCHECKED_PROXY | B_VM_PEEK
        | B_VM_MOVE_ARRAY_ITERATOR | B_VM_MERGE_NEXT | B_VM_SORT_COPY => {
            call_internal(id, this_val, args, heap, strings, symbols, wk, realm)
        }
        _ => Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Unknown native builtin")),
    }
}
