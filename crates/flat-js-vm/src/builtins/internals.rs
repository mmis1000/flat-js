//! `__vm__`, which only the JS built-ins see

use super::*;

/// `__vm__`, which only the JS built-ins see
pub(super) fn call_internal(
    id: u16,
    _this_val: JsValue,
    args: &[JsValue],
    heap: &mut Heap,
    strings: &mut StringPool,
    symbols: &mut SymbolTable,
    wk: &WellKnownStrings,
    realm: &Realm,
) -> Result<JsValue, JsValue> {
    let arg = |i: usize| args.get(i).copied().unwrap_or(JsValue::UNDEFINED);
    match id {
        B_VM_SORT_COPY => Ok(JsValue::from_bool(match (arg(0).as_obj(), arg(1).as_obj()) {
            (Some(list), Some(array)) => crate::sort::copy_elements(heap, list, array, arg(2).to_i32_fast()),
            _ => false,
        })),
        B_VM_MERGE_NEXT => {
            let mut merge = || crate::sort::merge_next(heap, arg(0).as_obj()?, arg(1).as_obj()?, arg(2).as_obj()?, arg(3));
            merge().map(JsValue::from_bool).ok_or_else(|| make_error_obj(
                heap, strings, wk, realm.type_error_proto, "TypeError", "Invalid merge state",
            ))
        }
        B_VM_BUILTIN_TAG => {
            let Some(r) = arg(0).as_obj() else { return Ok(JsValue::UNDEFINED) };
            let tag = if array_through_proxies(r, heap, strings, wk, realm)? {
                "Array"
            } else {
                match heap.get(r) {
                    HeapObj::Object(o) if o.is_error => "Error",
                    HeapObj::Object(o) => match (o.cls, o.primitive) {
                        (CLS_DATE, _) => "Date",
                        (CLS_ARGUMENTS, _) => "Arguments",
                        (CLS_NONE, Some(pv)) if pv.is_bool() => "Boolean",
                        (CLS_NONE, Some(pv)) if pv.is_number() => "Number",
                        (CLS_NONE, Some(pv)) if pv.is_str() => "String",
                        _ => "Object",
                    },
                    HeapObj::RegExp(_) => "RegExp",
                    _ if heap.is_callable(r) => "Function",
                    _ => "Object",
                }
            };
            Ok(JsValue::from_str(strings.intern_str(tag)))
        }
        B_VM_BIND => {
            // bind(target, arguments); the caller defines `name` and `length`
            let Some(target) = arg(0).as_obj() else { return Ok(JsValue::UNDEFINED) };
            let list = arg(1).as_obj().and_then(|r| heap.own_props(r).cloned()).unwrap_or_default();
            let n = arg(1).as_obj().and_then(|r| lookup_data_prop_chain(heap, r, PropKey::Str(wk.length)));
            let mut items = Vec::new();
            for i in 0..n.map_or(0, |v| v.to_i32_fast().max(0)) {
                let k = PropKey::Str(strings.intern_int(i));
                items.push(match prop_list_get(&list, k).map(|d| d.kind) {
                    Some(PropKind::Data { value, .. }) => value,
                    _ => JsValue::UNDEFINED,
                });
            }
            let bound_this = items.first().copied().unwrap_or(JsValue::UNDEFINED);
            let bound_args = items.get(1..).unwrap_or(&[]).to_vec();
            let proto = heap.proto_of(target);
            Ok(JsValue::from_obj(heap.alloc(HeapObj::BoundFn(JsBoundFn { target, bound_this, bound_args, proto, props: None }))))
        }
        B_VM_KEYS_ITERATOR => {
            let keys = match arg(0).as_obj().map(|r| heap.get(r)) {
                Some(HeapObj::Array(a)) => a.elements.iter().filter_map(|v| v.as_str()).collect(),
                _ => Vec::new(),
            };
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Iterator(JsIterator {
                kind: JsIterKind::Keys(None, keys),
                index: 0,
                done: false,
                proto: Some(realm.array_iterator_proto),
            }))))
        }
        B_VM_CREATE_DATA => {
            // CreateDataProperty for the common cases; false when the caller has to do it
            let Some(r) = arg(0).as_obj() else { return Ok(JsValue::FALSE) };
            let (k, v) = (arg(1), arg(2));
            let key = if k.is_str() {
                PropKey::Str(k.as_str_unchecked())
            } else if k.is_sym() {
                PropKey::Sym(k.as_sym_unchecked())
            } else if k.is_int32() {
                if let HeapObj::Array(a) = heap.get_mut(r) {
                    let i = k.as_i32_unchecked();
                    if a.extensible && a.props.is_none() && a.sparse.is_none() && i >= 0 && i as usize <= a.elements.len() {
                        if i as usize == a.elements.len() { a.elements.push(v) } else { a.elements[i as usize] = v }
                        return Ok(JsValue::TRUE);
                    }
                }
                return Ok(JsValue::FALSE);
            } else {
                return Ok(JsValue::FALSE);
            };
            if let HeapObj::Object(o) = heap.get_mut(r) {
                if o.extensible && o.module_ns.is_none() && r != realm.global_obj {
                    if let PropKey::Str(name) = key {
                        if o.props.kind(name).is_none() {
                            o.props.define(name, v, &mut strings.shapes);
                            return Ok(JsValue::TRUE);
                        }
                    } else if prop_list_get(&o.props, key).is_none() {
                        prop_list_define(&mut o.props, key, PropDesc::data(v));
                        return Ok(JsValue::TRUE);
                    }
                }
            }
            Ok(JsValue::FALSE)
        }
        B_VM_SLOT_OF => {
            let Some(r) = arg(0).as_obj() else { return Ok(JsValue::UNDEFINED) };
            let slot = match heap.get(r) {
                HeapObj::Map(_) => "Map",
                HeapObj::Set(_) => "Set",
                HeapObj::RegExp(_) => "RegExp",
                HeapObj::Promise(_) => "Promise",
                HeapObj::DataView(_) => "DataView",
                HeapObj::TypedArray(_) => "TypedArray",
                HeapObj::ArrayBuffer(ab) => if ab.shared { "SharedArrayBuffer" } else { "ArrayBuffer" },
                HeapObj::Proxy(_) => "Proxy",
                HeapObj::Array(_) => "Array",
                HeapObj::Object(o) => match (o.cls, o.primitive) {
                    (CLS_DATE, _) => "Date",
                    (CLS_WEAKREF, _) => "WeakRef",
                    (CLS_FIN_REG, _) => "FinalizationRegistry",
                    (CLS_ARGUMENTS, _) => "Arguments",
                    (_, Some(pv)) if pv.is_bool() => "Boolean",
                    (_, Some(pv)) if pv.is_number() => "Number",
                    (_, Some(pv)) if pv.is_str() => "String",
                    (_, Some(pv)) if pv.is_bigint() => "BigInt",
                    (_, Some(pv)) if pv.is_sym() => "Symbol",
                    _ => return Ok(JsValue::UNDEFINED),
                },
                _ => return Ok(JsValue::UNDEFINED),
            };
            Ok(JsValue::from_str(strings.intern_str(slot)))
        }
        B_VM_SET_FALLBACK => {
            let fb = arg(1).as_obj();
            if let Some(HeapObj::NativeFn(nf)) = arg(0).as_obj().map(|r| heap.get_mut(r)) {
                nf.fallback = fb;
                nf.fb_mode = arg(2).to_i32_fast() as u32;
            }
            Ok(JsValue::UNDEFINED)
        }
        B_VM_PROXY_INFO => {
            if let Some(r) = arg(0).as_obj() {
                if let HeapObj::Proxy(px) = heap.get(r) {
                    let (t, h, unchecked) = (px.target, px.handler, px.unchecked);
                    if let Some(hr) = h {
                        let mut arr = JsArray::new(Some(realm.array_proto));
                        arr.elements.push(JsValue::from_obj(t));
                        arr.elements.push(JsValue::from_obj(hr));
                        arr.elements.push(JsValue::from_bool(unchecked));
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
                        // Only holes can require a lookup on the prototypes.
                        if start < len_f && arg(1).is_int32() && arr.get_present(start as usize).is_some() {
                            return Ok(arg(1));
                        }
                        if no_inherited_indices(heap, strings, arr.proto) {
                            let next = arr.next_present(start as usize, (len_f as usize).min(arr.len()));
                            return Ok(JsValue::from_number(next.map_or(len_f, |i| i as f64)));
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
                        if arg(1).is_int32() && arr.get_present(start as usize).is_some() {
                            return Ok(arg(1));
                        }
                        if no_inherited_indices(heap, strings, arr.proto) {
                            return Ok(JsValue::from_number(arr.prev_present(start as usize).map_or(-1.0, |i| i as f64)));
                        }
                    }
                }
            }
            Ok(arg(1))
        }
        B_VM_MAKE_RECORD => {
            // __vm__.makeRecord(proto, record): an object whose internal slots are the properties of `record`
            let mut object = JsObject::new(arg(0).as_obj());
            object.cls = CLS_RECORD;
            object.primitive = Some(arg(1));
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Object(object))))
        }
        B_VM_RECORD_OF => Ok(match arg(0).as_obj().map(|r| heap.get(r)) {
            Some(HeapObj::Object(o)) if o.cls == CLS_RECORD => o.primitive.unwrap_or(JsValue::UNDEFINED),
            _ => JsValue::UNDEFINED,
        }),
        B_VM_ADD_BOOT_GROUP => {
            // __vm__.addBootGroup(name, load, value): see portable.rs
            let name = arg(0).as_str().map_or(String::new(), |s| strings.get(s).to_rust_string());
            heap.add_boot_group(&name, &args[1..]);
            Ok(JsValue::UNDEFINED)
        }
        B_VM_MARK_LAZY => {
            // __vm__.markLazy(native, on): see FB_LAZY_GLOBALS
            if let Some(HeapObj::NativeFn(nf)) = arg(0).as_obj().map(|r| heap.get_mut(r)) {
                nf.fb_mode = nf.fb_mode & !crate::heap::FB_LAZY_GLOBALS
                    | if arg(1) == JsValue::TRUE { crate::heap::FB_LAZY_GLOBALS } else { 0 };
            }
            Ok(JsValue::UNDEFINED)
        }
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
        B_VM_IS_OBJ => Ok(JsValue::from_bool(arg(0).is_obj() || arg(0).is_host())),
        B_VM_IS_CALLABLE => Ok(JsValue::from_bool(arg(0).is_host() || arg(0).as_obj().is_some_and(|r| heap.is_callable(r)))),
        B_MARK_HTMLDDA => {
            let Some(r) = arg(0).as_obj() else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Only an object can be marked"));
            };
            heap.mark_htmldda(r);
            Ok(arg(0))
        }
        B_CREATE_UNCHECKED_PROXY => {
            let (Some(target), Some(handler)) = (arg(0).as_obj(), arg(1).as_obj()) else {
                return Err(make_error_obj(heap, strings, wk, realm.type_error_proto, "TypeError", "Cannot create proxy with a non-object as target or handler"));
            };
            Ok(JsValue::from_obj(heap.alloc(HeapObj::Proxy(crate::heap::JsProxy { target, handler: Some(handler), unchecked: true }))))
        }
        B_VM_PEEK => {
            let Some(name) = arg(1).as_str() else { return Ok(JsValue::UNDEFINED) };
            let mut at = arg(0).as_obj();
            while let Some(r) = at {
                if matches!(heap.get(r), HeapObj::Proxy(_)) {
                    break;
                }
                if let Some(desc) = heap.own_props(r).and_then(|props| prop_list_get(props, PropKey::Str(name))) {
                    return Ok(match desc.kind {
                        PropKind::Data { value, .. } => value,
                        _ => JsValue::UNDEFINED,
                    });
                }
                at = heap.proto_of(r);
            }
            Ok(JsValue::UNDEFINED)
        }
        B_VM_MOVE_ARRAY_ITERATOR => {
            if let Some(HeapObj::Iterator(it)) = arg(0).as_obj().map(|r| heap.get_mut(r)) {
                // A negative index ends the iterator
                let index = value_to_f64(arg(1), strings);
                it.done = index < 0.0;
                it.index = index as usize;
            }
            Ok(JsValue::UNDEFINED)
        }
        _ => unreachable!(),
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
    def_method(heap, strings, function_proto, obj, "validateTA", B_VM_VALIDATE_TA, 2);
    def_method(heap, strings, function_proto, obj, "newRealm", B_VM_NEW_REALM, 0);
    def_method(heap, strings, function_proto, obj, "realmHook", B_VM_REALM_HOOK, 2);
    def_method(heap, strings, function_proto, obj, "compileInfo", B_VM_COMPILE_INFO, 1);
    def_method(heap, strings, function_proto, obj, "markLazy", B_VM_MARK_LAZY, 2);
    def_method(heap, strings, function_proto, obj, "addBootGroup", B_VM_ADD_BOOT_GROUP, 3);
    def_method(heap, strings, function_proto, obj, "makeRecord", B_VM_MAKE_RECORD, 2);
    def_method(heap, strings, function_proto, obj, "recordOf", B_VM_RECORD_OF, 2);
    def_method(heap, strings, function_proto, obj, "findZone", B_VM_FIND_ZONE, 2);
    def_method(heap, strings, function_proto, obj, "timeZone", B_VM_TIME_ZONE, 0);
    def_method(heap, strings, function_proto, obj, "localTime", B_VM_LOCAL_TIME, 7);
    def_method(heap, strings, function_proto, obj, "localeTag", B_VM_LOCALE_TAG, 1);
    def_method(heap, strings, function_proto, obj, "likelySubtags", B_VM_LIKELY_SUBTAGS, 2);
    def_method(heap, strings, function_proto, obj, "localeData", B_VM_LOCALE_DATA, 2);
    def_method(heap, strings, function_proto, obj, "intlData", B_VM_INTL_DATA, 1);
    def_method(heap, strings, function_proto, obj, "zoneOffset", B_VM_ZONE_OFFSET, 2);
    def_method(heap, strings, function_proto, obj, "zoneTransition", B_VM_ZONE_TRANSITION, 2);
    def_method(heap, strings, function_proto, obj, "calendarDate", B_VM_CALENDAR_DATE, 2);
    def_method(heap, strings, function_proto, obj, "calendarYear", B_VM_CALENDAR_YEAR, 2);
    def_method(heap, strings, function_proto, obj, "parseDate", B_VM_PARSE_DATE, 2);
    def_method(heap, strings, function_proto, obj, "parseDuration", B_VM_PARSE_DURATION, 2);
    def_method(heap, strings, function_proto, obj, "parseOffset", B_VM_PARSE_OFFSET, 2);
    def_method(heap, strings, function_proto, obj, "taInfo", B_VM_TA_INFO, 2);
    def_method(heap, strings, function_proto, obj, "call", B_VM_CALL, 2);
    def_method(heap, strings, function_proto, obj, "drainAsyncGenerator", B_VM_DRAIN_ASYNC_GEN, 1);
    def_method(heap, strings, function_proto, obj, "proxyInfo", B_VM_PROXY_INFO, 1);
    def_method(heap, strings, function_proto, obj, "isError", B_VM_IS_ERROR, 1);
    def_method(heap, strings, function_proto, obj, "isModuleNs", B_VM_IS_MODULE_NS, 1);
    def_method(heap, strings, function_proto, obj, "modInfo", B_VM_MOD_INFO, 1);
    def_method(heap, strings, function_proto, obj, "callerName", B_VM_CALLER_NAME, 0);
    // Set by `vm_install_bridge`
    let host_import = PropKey::Str(strings.intern_str("hostImport"));
    if let Some(props) = heap.own_props_mut(obj) {
        prop_list_define(props, host_import, PropDesc::data(JsValue::UNDEFINED));
        prop_list_define(props, PropKey::Str(strings.intern_str("realmId")), PropDesc::data(JsValue::ZERO));
    }
    def_method(heap, strings, function_proto, obj, "modSetStatus", B_VM_MOD_SET_STATUS, 3);
    def_method(heap, strings, function_proto, obj, "modSetDeferredNs", B_VM_MOD_SET_DEFERRED_NS, 2);
    def_method(heap, strings, function_proto, obj, "execModBody", B_VM_EXEC_MOD_BODY, 1);
    def_method(heap, strings, function_proto, obj, "markError", B_VM_MARK_ERROR, 1);
    def_method(heap, strings, function_proto, obj, "nextPresentIndex", B_VM_NEXT_PRESENT_INDEX, 3);
    def_method(heap, strings, function_proto, obj, "prevPresentIndex", B_VM_PREV_PRESENT_INDEX, 2);
    def_method(heap, strings, function_proto, obj, "sortTypedArray", B_VM_SORT_TYPED_ARRAY, 1);
    def_method(heap, strings, function_proto, obj, "sortPrimitives", B_VM_SORT_PRIMITIVES, 2);
    def_method(heap, strings, function_proto, obj, "mergeNext", B_VM_MERGE_NEXT, 4);
    def_method(heap, strings, function_proto, obj, "sortCopy", B_VM_SORT_COPY, 3);
    def_method(heap, strings, function_proto, obj, "boundTarget", B_VM_BOUND_TARGET, 1);
    def_method(heap, strings, function_proto, obj, "setFallback", B_VM_SET_FALLBACK, 3);
    def_method(heap, strings, function_proto, obj, "realmProto", B_VM_REALM_PROTO, 2);
    def_method(heap, strings, function_proto, obj, "constructWith", B_VM_CONSTRUCT_WITH, 4);
    def_method(heap, strings, function_proto, obj, "builtinTag", B_VM_BUILTIN_TAG, 1);
    def_method(heap, strings, function_proto, obj, "slotOf", B_VM_SLOT_OF, 1);
    def_method(heap, strings, function_proto, obj, "createData", B_VM_CREATE_DATA, 3);
    def_method(heap, strings, function_proto, obj, "append", B_ARRAY_PUSH, 1);
    def_method(heap, strings, function_proto, obj, "peek", B_VM_PEEK, 2);
    def_method(heap, strings, function_proto, obj, "isObj", B_VM_IS_OBJ, 1);
    def_method(heap, strings, function_proto, obj, "isCallable", B_VM_IS_CALLABLE, 1);
    def_method(heap, strings, function_proto, obj, "moveArrayIterator", B_VM_MOVE_ARRAY_ITERATOR, 2);
    def_method(heap, strings, function_proto, obj, "keysIterator", B_VM_KEYS_ITERATOR, 1);
    def_method(heap, strings, function_proto, obj, "bind", B_VM_BIND, 2);
    def_method(heap, strings, function_proto, obj, "promiseThen", B_VM_PROMISE_THEN, 3);
    def_method(heap, strings, function_proto, obj, "regexpFlags", B_VM_REGEXP_FLAGS, 1);
    def_method(heap, strings, function_proto, obj, "regexpPattern", B_VM_REGEXP_PATTERN, 1);
    def_method(heap, strings, function_proto, obj, "regexpMatch", B_VM_REGEXP_MATCH, 3);
    def_method(heap, strings, function_proto, obj, "regexpTest", B_VM_REGEXP_TEST, 2);
    def_method(heap, strings, function_proto, obj, "collate", B_VM_COLLATE, 4);
    def_method(heap, strings, function_proto, obj, "segments", B_VM_SEGMENTS, 2);
    def_method(heap, strings, function_proto, obj, "localeCase", B_VM_LOCALE_CASE, 3);
    def_method(heap, strings, function_proto, obj, "atomicsSwap", B_VM_ATOMICS_SWAP, 5);
    def_method(heap, strings, function_proto, obj, "atomicsWait", B_VM_ATOMICS_WAIT, 4);
    def_method(heap, strings, function_proto, obj, "atomicsWaitAsync", B_VM_ATOMICS_WAIT_ASYNC, 5);
    def_method(heap, strings, function_proto, obj, "atomicsNotify", B_VM_ATOMICS_NOTIFY, 3);
    def_method(heap, strings, function_proto, obj, "regexpScan", B_VM_REGEXP_SCAN, 4);
    def_method(heap, strings, function_proto, obj, "regexpLast", B_VM_REGEXP_LAST, 1);
    def_method(heap, strings, function_proto, obj, "regexpSetInput", B_VM_REGEXP_SET_INPUT, 1);
    def_method(heap, strings, function_proto, obj, "regexpInit", B_VM_REGEXP_INIT, 3);
    def_method(heap, strings, function_proto, obj, "regexpIsLegacy", B_VM_REGEXP_IS_LEGACY, 1);
    def_method(heap, strings, function_proto, obj, "jsonText", B_VM_JSON_TEXT, 2);
    def_method(heap, strings, function_proto, obj, "wellFormed", B_VM_WELL_FORMED, 1);
    def_method(heap, strings, function_proto, obj, "typedArrayCopy", B_VM_TYPED_ARRAY_COPY, 6);
    def_method(heap, strings, function_proto, obj, "typedArrayFill", B_VM_TYPED_ARRAY_FILL, 4);
    def_method(heap, strings, function_proto, obj, "typedArrayFind", B_VM_TYPED_ARRAY_FIND, 5);
    def_method(heap, strings, function_proto, obj, "typedArrayReverse", B_VM_TYPED_ARRAY_REVERSE, 1);
    def_method(heap, strings, function_proto, obj, "typedArrayJoin", B_VM_TYPED_ARRAY_JOIN, 2);
    def_method(heap, strings, function_proto, obj, "sharesMemory", B_VM_SHARES_MEMORY, 2);
    def_method(heap, strings, function_proto, obj, "replaceText", B_VM_REPLACE_TEXT, 4);
    def_method(heap, strings, function_proto, obj, "isConstructor", B_VM_IS_CONSTRUCTOR, 1);
    obj
}
