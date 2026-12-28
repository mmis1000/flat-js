//! `RegExp`

use super::*;

/// Each flag must still resolve directly to its original native accessor.
/// Otherwise the JS getter reads them in order, including any side effects.
pub(crate) fn original_flags(re: &JsRegExp, heap: &Heap, wk: &WellKnownStrings, realm: &Realm) -> bool {
    if re.proto != Some(realm.regexp_proto) || re.props.as_ref().is_none_or(|p| p.len() != 1) {
        return false;
    }
    let Some(props) = heap.own_props(realm.regexp_proto) else { return false };
    let getters = [B_RE_HAS_INDICES_GET, B_RE_GLOBAL_GET, B_RE_ICASE_GET, B_RE_MULTILINE_GET,
        B_RE_DOTALL_GET, B_RE_UNICODE_GET, B_RE_UNICODE_SETS_GET, B_RE_STICKY_GET];
    wk.regexp_flags.iter().zip(getters).all(|(&key, id)| {
        let Some(PropDesc { kind: PropKind::Accessor { get: Some(r), .. }, .. }) = props.get(PropKey::Str(key)) else {
            return false;
        };
        matches!(heap.get(*r), HeapObj::NativeFn(f) if f.id == id)
    })
}

/// `RegExp`
pub(super) fn call_regexp(
    id: u16,
    this_val: JsValue,
    args: &[JsValue],
    heap: &mut Heap,
    strings: &mut StringPool,
    _symbols: &mut SymbolTable,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let arg = |i: usize| args.get(i).copied().unwrap_or(JsValue::UNDEFINED);
    match id {
        B_REGEXP_CTOR => {
            // (pattern string, flags string, whether it is for a subclass), already converted by the JS side
            let mut re = compile_regexp(arg(0), arg(1), heap, strings, wk, realm)?;
            if arg(2) == JsValue::TRUE {
                re.legacy_home = None;
            }
            Ok(JsValue::from_obj(heap.alloc(HeapObj::RegExp(Box::new(re)))))
        }
        // (R, pattern string, flags string): make R match something else, except for `lastIndex`
        B_VM_REGEXP_INIT => {
            let re = compile_regexp(arg(1), arg(2), heap, strings, wk, realm)?;
            if let Some(HeapObj::RegExp(old)) = arg(0).as_obj().map(|r| heap.get_mut(r)) {
                old.replace_pattern(re);
            }
            Ok(JsValue::UNDEFINED)
        }
        B_VM_REGEXP_IS_LEGACY => Ok(JsValue::from_bool(matches!(
            arg(0).as_obj().map(|r| heap.get(r)),
            Some(HeapObj::RegExp(re)) if re.legacy_home == Some(realm.regexp_proto)
        ))),
        B_VM_REGEXP_LAST => Ok(crate::regexp::last_match(arg(0), heap, strings, wk, realm)),
        B_VM_REGEXP_SET_INPUT => {
            if let Some(s) = arg(0).as_str() {
                crate::regexp::set_last_input(s, heap, wk, realm);
            }
            Ok(JsValue::UNDEFINED)
        }
        B_VM_REGEXP_FLAGS => Ok(match arg(0).as_obj().map(|r| heap.get(r)) {
            Some(HeapObj::RegExp(re)) if arg(1) != JsValue::TRUE || original_flags(re, heap, wk, realm) => JsValue::from_str(re.flags),
            _ => JsValue::UNDEFINED,
        }),
        B_VM_REGEXP_PATTERN => Ok(match arg(0).as_obj().map(|r| heap.get(r)) {
            Some(HeapObj::RegExp(re)) => JsValue::from_str(re.pattern),
            _ => JsValue::UNDEFINED,
        }),
        B_VM_REGEXP_TEST => Ok(JsValue::from_bool(match (arg(0).as_obj().map(|r| heap.get(r)), arg(1).as_str()) {
            (Some(HeapObj::RegExp(re)), Some(s)) => re.is_match(strings.get(s)),
            _ => false,
        })),
        B_VM_REGEXP_MATCH => crate::regexp::regexp_match(args, heap, strings, wk, realm),
        B_VM_REGEXP_SCAN => Ok(crate::regexp::regexp_scan(args, heap, strings, realm)),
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
                    return Ok(match id {
                        B_RE_SOURCE_GET => JsValue::from_str(re.source),
                        B_RE_FLAGS_GET => JsValue::from_str(re.flags),
                        B_RE_HAS_INDICES_GET => JsValue::from_bool(re.has_indices),
                        B_RE_GLOBAL_GET => JsValue::from_bool(re.global),
                        B_RE_ICASE_GET => JsValue::from_bool(re.ignore_case),
                        B_RE_MULTILINE_GET => JsValue::from_bool(re.multiline),
                        B_RE_DOTALL_GET => JsValue::from_bool(re.dot_all),
                        B_RE_UNICODE_GET => JsValue::from_bool(re.unicode),
                        B_RE_UNICODE_SETS_GET => JsValue::from_bool(re.unicode_sets),
                        _ => JsValue::from_bool(re.sticky),
                    });
                }
            }
            Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "RegExp.prototype getter called on incompatible receiver"))
        }
        _ => unreachable!(),
    }
}

pub(super) fn compile_regexp(
    pattern: JsValue,
    flags: JsValue,
    heap: &mut Heap,
    strings: &mut StringPool,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsRegExp, JsValue> {
    JsRegExp::from_strings(pattern.as_str().unwrap_or(wk.empty), flags.as_str().unwrap_or(wk.empty), strings, realm.regexp_proto)
        .map_err(|e| make_error_obj(heap, strings, wk, realm.syntax_error_proto, "SyntaxError", &e))
}
