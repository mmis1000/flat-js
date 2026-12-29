//! Property access without side effects

use super::*;

// Keep a receiver miss separate from its inherited property position.
const PROTOTYPE_SITE: usize = 0x139;

#[inline]
fn property_site(program: usize, pc: usize) -> usize {
    pc ^ program.wrapping_mul(197)
}

/// Keep the public JS functions and their portable identities. All realms
/// use the same built-in code. Only entries in that code can be intrinsic.
pub(super) struct RegExpMethods {
    exec: usize,
    test: usize,
    flags: usize,
    match_symbol: usize,
    string_match: usize,
    replace_symbol: usize,
    string_replace: usize,
}

impl RegExpMethods {
    pub(super) fn from_builtins(vm: &mut Vm) -> Option<Self> {
        let test = vm.strings.intern_str("test");
        let match_name = vm.strings.intern_str("match");
        let replace_name = vm.strings.intern_str("replace");
        let entry = |proto, key| {
            let method = match vm.heap.own_props(proto)?.get(key)?.kind {
                PropKind::Data { value, .. } => value.as_obj()?,
                PropKind::Accessor { get, .. } => get?,
            };
            vm.regexp_entry(method)
        };
        let proto = vm.realm.regexp_proto;
        Some(Self {
            exec: entry(proto, PropKey::Str(vm.wk.regexp_exec))?,
            test: entry(proto, PropKey::Str(test))?,
            flags: entry(proto, PropKey::Str(vm.wk.regexp_flags_key))?,
            match_symbol: entry(proto, PropKey::Sym(crate::heap::SYM_MATCH))?,
            string_match: entry(vm.realm.string_proto, PropKey::Str(match_name))?,
            replace_symbol: entry(proto, PropKey::Sym(crate::heap::SYM_REPLACE))?,
            string_replace: entry(vm.realm.string_proto, PropKey::Str(replace_name))?,
        })
    }
}

#[test]
fn boot_resolves_regexp_methods() {
    assert!(Vm::new().regexp_methods.is_some());
}

impl GlobalHint {
    /// Validate a cached slot by the live binding name. Deletions clear that
    /// name and new bindings are appended, even after a deletion.
    #[inline]
    fn binding(&mut self, root: GcRef, env: &JsEnv, name: StrRef) -> Option<usize> {
        if env.names().get(self.slot as usize) == Some(&name) {
            Some(self.slot as usize)
        } else if self.absent == Some((root, name, env.len())) {
            None
        } else {
            let found = env.resolve_index(name);
            match found {
                Some(i) => self.slot = i as u32,
                None => self.absent = Some((root, name, env.len())),
            }
            found
        }
    }
}

impl Vm {
    fn regexp_entry(&self, method: GcRef) -> Option<usize> {
        let HeapObj::Fn(f) = self.heap.get(method) else { return None };
        (f.is_builtin && f.prog_id == self.stdlib_prog_count && f.realm_id == self.cur_realm_id).then_some(f.entry)
    }

    fn regexp_intrinsics_allowed(&self) -> bool {
        !self.debug_enabled && !self.must_watch_pc() && self.pending_new_target.is_none()
            && self.native_depth < MAX_NATIVE_DEPTH && self.frames.len() + 4 < self.max_depth
            && self.stdlib_prog_count != 0 && self.extra_programs[self.stdlib_prog_count - 1].stops.is_empty()
    }

    #[inline(never)]
    pub(super) fn regexp_call(
        &mut self, callee: JsValue, receiver: JsValue, input: JsValue, second: JsValue,
    ) -> Option<JsValue> {
        let methods = self.regexp_methods.as_ref()?;
        let entry = self.regexp_entry(callee.as_obj()?)?;
        let test = entry == methods.test;
        let string_match = entry == methods.string_match;
        let is_match = string_match || entry == methods.match_symbol;
        let string_replace = entry == methods.string_replace;
        let is_replace = string_replace || entry == methods.replace_symbol;
        if !is_match && !is_replace && !test && entry != methods.exec { return None; }
        let (receiver, input) = if string_match || string_replace { (input, receiver) } else { (receiver, input) };
        if !self.regexp_intrinsics_allowed() || !input.is_str() { return None; }
        let r = receiver.as_obj()?;
        let HeapObj::RegExp(re) = self.heap.get(r) else { return None };
        let (index, writable) = re.last_index();
        if (re.global || re.sticky) && !writable { return None; }
        if test || is_match || is_replace {
            // RegExpExec does Get(R, "exec") after converting the input.
            let key = PropKey::Str(self.wk.regexp_exec);
            if re.proto != Some(self.realm.regexp_proto) || re.props.as_ref().is_some_and(|p| p.get(key).is_some()) {
                return None;
            }
            let proto = self.heap.own_props(self.realm.regexp_proto)?;
            let PropKind::Data { value, .. } = proto.get(key)?.kind else { return None };
            if self.regexp_entry(value.as_obj()?)? != methods.exec { return None; }
            if is_match || is_replace {
                // Only lastIndex is present on R. Require the original flags
                // accessor, each individual flag and the actual dispatch method.
                if !crate::builtins::original_flags(re, &self.heap, &self.wk, &self.realm) { return None; }
                let PropKind::Accessor { get: Some(get), .. } = proto.get(PropKey::Str(self.wk.regexp_flags_key))?.kind else { return None };
                if self.regexp_entry(get)? != methods.flags { return None; }
                if string_match || string_replace {
                    let (sym, expected) = if string_match {
                        (crate::heap::SYM_MATCH, methods.match_symbol)
                    } else {
                        (crate::heap::SYM_REPLACE, methods.replace_symbol)
                    };
                    let PropKind::Data { value, .. } = proto.get(PropKey::Sym(sym))?.kind else { return None };
                    if self.regexp_entry(value.as_obj()?)? != expected { return None; }
                }
                if is_replace {
                    // Leave room for the JS dispatch, conversion and flag
                    // helpers when the program is close to its depth limit.
                    if self.frames.len() + 8 >= self.max_depth { return None; }
                    let value = crate::regexp::replace_literal(
                        r, input.as_str()?, second.as_str()?, &mut self.heap, &mut self.strings, &self.realm,
                    )?;
                    self.count_native_work(JsValue::UNDEFINED, receiver, &Ok(value));
                    return Some(value);
                }
                if re.global {
                    // Global @@match resets lastIndex before the first search.
                    let HeapObj::RegExp(re) = self.heap.get_mut(r) else { unreachable!() };
                    re.set_last_index(JsValue::ZERO, None);
                    let value = crate::regexp::regexp_scan(&[receiver, input], &mut self.heap, &mut self.strings, &self.realm);
                    self.count_native_work(JsValue::UNDEFINED, receiver, &Ok(value));
                    return Some(value);
                }
            }
        }
        if !index.is_number() { return None; }
        let args = [receiver, input, JsValue::UNDEFINED, JsValue::from_bool(test)];
        let result = crate::regexp::regexp_match(&args, &mut self.heap, &mut self.strings, &self.wk, &self.realm);
        self.count_native_work(JsValue::UNDEFINED, receiver, &result);
        let value = result.ok()?;
        Some(if test { JsValue::from_bool(!value.is_null()) } else { value })
    }

    /// An ordinary function with no own @@hasInstance inherits the fixed
    /// Function.prototype method. Only walk ordinary objects, and bound the
    /// walk so a long chain still yields through the metered JS method.
    #[inline(never)]
    pub(super) fn ordinary_instanceof(&self, left: JsValue, right: JsValue) -> Option<bool> {
        let HeapObj::Fn(f) = self.heap.get(right.as_obj()?) else { return None };
        if self.debug_enabled || f.realm_id != self.cur_realm_id || f.proto != Some(self.realm.function_proto)
            || self.frames.len() + 4 >= self.max_depth || self.native_depth >= MAX_NATIVE_DEPTH
        {
            return None;
        }
        let props = f.props.as_ref()?;
        if props.get(PropKey::Sym(SYM_HAS_INSTANCE)).is_some() { return None; }
        let PropKind::Data { value, .. } = props.get(PropKey::Str(self.wk.prototype))?.kind else { return None };
        let prototype = value.as_obj()?;
        let Some(mut cur) = left.as_obj() else { return (!left.is_host()).then_some(false) };
        for _ in 0..8 {
            let HeapObj::Object(o) = self.heap.get(cur) else { return None };
            if o.module_ns.is_some() { return None; }
            let Some(next) = o.proto else { return Some(false) };
            if next == prototype { return Some(true); }
            cur = next;
        }
        None
    }

    /// Same-realm built-ins which cannot call back or throw with these operands. Keep the
    /// usual fallback checks and native work accounting, and borrow the arguments in place.
    #[inline(never)]
    pub(super) fn fast_leaf_call(&mut self, callee: JsValue, receiver: JsValue, start: usize, count: usize) -> Option<JsValue> {
        use crate::builtins::*;
        let r = callee.as_obj()?;
        let HeapObj::NativeFn(f) = self.heap.get(r) else { return None };
        let id = f.id;
        let args = &self.stack[start..start + count];
        let first = args.first().copied().unwrap_or(JsValue::UNDEFINED);
        // When the type guards already satisfy a fallback check, only
        // the remaining modes need to go through native_fallback.
        use crate::heap::{FB_ARG_OBJ, FB_THIS_OBJ};
        let mut checks = f.fb_mode;
        match id {
            B_VM_NEXT_PRESENT_INDEX | B_VM_PREV_PRESENT_INDEX | B_VM_CREATE_DATA | B_VM_MERGE_NEXT
            | B_VM_REGEXP_FLAGS | B_VM_REGEXP_PATTERN | B_VM_REGEXP_SCAN | B_VM_PEEK
            | B_VM_IS_OBJ | B_VM_IS_CALLABLE | B_VM_RECORD_OF
            | B_NUMBER_IS_NAN | B_NUMBER_IS_FINITE | B_NUMBER_IS_INTEGER | B_NUMBER_IS_SAFE_INTEGER => {}
            B_VM_REGEXP_MATCH => {
                let HeapObj::RegExp(re) = self.heap.get(first.as_obj()?) else { return None };
                if (re.global || re.sticky) && !re.last_index().1 {
                    return None;
                }
            }
            B_MAP_GET..=B_MAP_CLEAR if matches!(receiver.as_obj().map(|r| self.heap.get(r)), Some(HeapObj::Map(_))) => {}
            B_SET_ADD..=B_SET_CLEAR if matches!(receiver.as_obj().map(|r| self.heap.get(r)), Some(HeapObj::Set(_))) => {}
            B_STRING_CHAR_AT | B_STRING_CHAR_CODE_AT | B_STRING_AT | B_STRING_CODE_POINT_AT | B_STRING_SLICE | B_STRING_SUBSTRING => {
                let s = receiver.as_str()?;
                if f.fb_mode & !(FB_ARG_OBJ | FB_THIS_OBJ) != 0 { return None; }
                let range = id == B_STRING_SLICE || id == B_STRING_SUBSTRING;
                if count > 1 + range as usize || !args.iter().all(|v| v.is_number() || v.is_undefined()) { return None; }
                let pos = first.to_f64() as i64;
                let value = if range {
                    let end = args.get(1).filter(|v| !v.is_undefined()).map(|v| v.to_f64() as i64);
                    string_range(id, s, pos, end, &mut self.strings)
                } else {
                    string_item(id, s, pos, &mut self.strings, &self.wk)
                };
                self.count_native_work(receiver, first, &Ok(value));
                return Some(value);
            }
            B_STRING_INDEX_OF | B_STRING_LAST_INDEX_OF | B_STRING_INCLUDES | B_STRING_STARTS_WITH | B_STRING_ENDS_WITH
                if receiver.is_str() && (1..=2).contains(&count) && first.is_str() && (count == 1 || args[1].is_number())
                => checks &= !(FB_ARG_OBJ | FB_THIS_OBJ),
            B_MATH_ABS..=B_MATH_IMUL | B_MATH_ACOS..=B_MATH_TANH if count <= 2 && args.iter().all(|v| v.is_number())
                => checks &= !FB_ARG_OBJ,
            B_ARRAY_PUSH | B_ARRAY_POP if receiver.is_obj() => {}
            _ => return None,
        }
        if checks != 0 && (f.fb_mode & crate::heap::FB_LAZY_GLOBALS != 0
            || self.native_fallback(r, id, f.fb_mode, receiver, start, count, JsValue::UNDEFINED).is_some())
        {
            return None;
        }
        let result = call_leaf_builtin(id, receiver, args, &mut self.heap, &mut self.strings, &mut self.symbols, &self.wk, &self.realm);
        self.count_native_work(receiver, first, &result);
        result.ok()
    }

    /// String addition without user conversions. Let js_add create the RangeError
    /// when the result is too long.
    #[inline(never)]
    pub(super) fn fast_concat(strings: &mut StringPool, a: JsValue, b: JsValue) -> Option<JsValue> {
        let (a, b) = match (a.as_str(), b.as_str()) {
            (Some(a), Some(b)) => (a, b),
            (Some(a), None) if b.is_int32() => (a, strings.intern_int(b.as_i32_unchecked())),
            (None, Some(b)) if a.is_int32() => (strings.intern_int(a.as_i32_unchecked()), b),
            _ => return None,
        };
        (strings.len_of(a) + strings.len_of(b) <= MAX_STRING_LEN).then(|| JsValue::from_str(strings.concat(a, b)))
    }

    /// Value of a binding found without `with` objects, module indirection, TDZ or accessors.
    #[inline]
    pub(super) fn fast_get_name(&mut self, start: GcRef, name: StrRef, local: Option<&JsEnv>) -> Option<JsValue> {
        let read = |env: &JsEnv, slot| {
            let v = env.get_slot(slot);
            ((env.get_flag(slot) & SLOT_TDZ) == 0 && !v.is_empty()).then_some(v)
        };
        if let Some(env) = local {
            if let Some(slot) = env.resolve_index(name) {
                return read(env, slot);
            }
        }
        let mut cur = start;
        loop {
            let env = self.heap.get_env(cur);
            if env.with_obj.is_some() || env.indirect.is_some() {
                return None;
            }
            if cur == self.root_env {
                return self.fast_get_global(name);
            }
            if let Some(slot) = env.resolve_index(name) {
                return read(env, slot);
            }
            cur = env.parent?;
        }
    }

    /// Global lookup through `global_cache`. The cache only holds position hints: a hit is
    /// confirmed by comparing the name stored at that position, so it needs no invalidation.
    #[inline]
    pub(super) fn fast_get_global(&mut self, name: StrRef) -> Option<JsValue> {
        let hint = &mut self.global_cache[name.0 as usize % GLOBAL_CACHE_LEN];
        let env = self.heap.get_env(self.root_env);
        if let Some(slot) = hint.binding(self.root_env, env, name) {
            let flag = env.get_flag(slot);
            if (flag & SLOT_VAR) == 0 {
                let v = env.get_slot(slot);
                return if (flag & SLOT_TDZ) != 0 || v.is_empty() { None } else { Some(v) };
            }
        }
        let HeapObj::Object(global) = self.heap.get(self.realm.global_obj) else { return None };
        let desc = global.props.get_hinted(name, &mut hint.prop)?;
        match desc.kind {
            PropKind::Data { value, .. } => Some(value),
            PropKind::Accessor { .. } => None,
        }
    }

    /// Resolve the base of an assignment before evaluating its right-hand
    /// side. The slow resolver handles object environments and strict
    /// references with no lexical or variable binding.
    #[inline(never)]
    pub(super) fn fast_resolve(&mut self, target: JsValue, key: JsValue) -> Option<JsValue> {
        let mut cur = target.as_obj()?;
        let name = key.as_str()?;
        loop {
            let HeapObj::Env(env) = self.heap.get(cur) else { return None };
            if env.with_obj.is_some() || env.indirect.is_some() { return None; }
            if cur == self.root_env {
                if self.strict {
                    self.global_cache[name.0 as usize % GLOBAL_CACHE_LEN].binding(cur, env, name)?;
                }
                return Some(JsValue::from_obj(cur));
            }
            if env.resolve_index(name).is_some() { return Some(JsValue::from_obj(cur)); }
            cur = env.parent?;
        }
    }

    /// Ordinary writable globals have both a property and, for a global
    /// `var`, a binding. Resolve again after the right-hand side has run.
    #[inline(never)]
    fn fast_set_global(&mut self, binding: bool, name: StrRef, value: JsValue) -> bool {
        let hint = &mut self.global_cache[name.0 as usize % GLOBAL_CACHE_LEN];
        let env = self.heap.get_env(self.root_env);
        if env.indirect.is_some() || env.with_obj.is_some() { return false; }
        let slot = hint.binding(self.root_env, env, name);
        if binding {
            if let Some(i) = slot {
                let flags = env.get_flag(i);
                if flags & (SLOT_TDZ | SLOT_FN_NAME | SLOT_FROZEN) != 0 { return false; }
                if flags & SLOT_VAR == 0 {
                    self.heap.get_env_mut(self.root_env).set_slot(i, value);
                    return true;
                }
            } else if !self.strict && env.has_deleted() {
                return false;
            }
        }
        let mirror = slot.filter(|&i| env.get_flag(i) & SLOT_VAR != 0);
        let HeapObj::Object(global) = self.heap.get_mut(self.realm.global_obj) else { return false };
        match global.props.get_hinted_mut(name, &mut hint.prop) {
            Some(PropDesc { kind: PropKind::Data { value: v, writable: true }, .. }) => *v = value,
            _ => return false,
        }
        if let Some(i) = mirror { self.heap.get_env_mut(self.root_env).set_slot(i, value); }
        true
    }

    /// Numeric updates can use the same guarded reads and writes as GET/SET.
    /// An accessor, conversion or failed write resumes at the untouched opcode.
    #[inline(never)]
    pub(super) fn fast_update(&mut self, target: JsValue, key: JsValue, op: i32, pc: usize) -> Option<JsValue> {
        let target = match self.heap.get(target.as_obj()?) {
            HeapObj::Env(_) => self.fast_resolve(target, key)?,
            HeapObj::Object(_) | HeapObj::Array(_) | HeapObj::RegExp(_) | HeapObj::TypedArray(_) => target,
            _ => return None,
        };
        let old = self.fast_get(target, key, pc)?;
        if !old.is_number() { return None; }
        let (old, next) = self.number_update(old, op::is_increment(op));
        self.fast_set(target, key, next, pc).then_some(if op::is_postfix(op) { old } else { next })
    }

    /// A negative integer can name an ordinary array property. A typed
    /// array instead treats it as an out-of-bounds index.
    #[inline(always)]
    fn indexed_value(&mut self, r: GcRef, index: i32) -> Option<JsValue> {
        match self.heap.get(r) {
            HeapObj::Array(a) => a.get_present(usize::try_from(index).ok()?),
            HeapObj::TypedArray(_) => Some(self.read_typed_array(r, index as usize)),
            _ => None,
        }
    }

    /// Recheck each live prototype and descriptor. Cache only positions,
    /// so a prototype change never needs to invalidate a saved object.
    #[inline(always)]
    pub(super) fn get_at_site(&mut self, target: JsValue, key: JsValue, pc: usize) -> Option<JsValue> {
        if key.is_int32() {
            if let Some(r) = target.as_obj() {
                return self.indexed_value(r, key.as_i32_unchecked());
            }
        }
        if let (Some(r), Some(name)) = (target.as_obj(), key.as_str()) {
            let own = property_site(self.prog_id, pc);
            let hint = self.prop_cache[name.0 as usize % PROP_CACHE_LEN];
            let mut cur = r;
            let mut site = own;
            loop {
                let o = match self.heap.get(cur) {
                    HeapObj::Object(o) if o.mapped_args.is_none() && o.module_ns.is_none() && o.primitive.is_none() => o,
                    _ if cur == r => return self.fast_get(target, key, pc),
                    _ => break,
                };
                match o.props.cached_value(&self.strings.shapes, site, name, hint) {
                    Some(Some(value)) => return Some(value),
                    Some(None) => {
                        let Some(next) = o.proto else { return Some(JsValue::UNDEFINED) };
                        cur = next;
                        site = own ^ PROTOTYPE_SITE;
                    }
                    None => break,
                }
            }
            return self.fast_get_from(r, cur, name, pc);
        }
        self.fast_get(target, key, pc)
    }

    /// Data property found on a chain of non-exotic objects; `None` means "take the slow path".
    #[inline]
    pub(super) fn fast_get_chain(&mut self, start: GcRef, name: StrRef, pc: usize) -> Option<JsValue> {
        self.fast_get_from(start, start, name, pc)
    }

    #[inline]
    fn fast_get_from(&mut self, start: GcRef, mut cur: GcRef, name: StrRef, pc: usize) -> Option<JsValue> {
        let hint = &mut self.prop_cache[name.0 as usize % PROP_CACHE_LEN];
        let site = property_site(self.prog_id, pc);
        loop {
            let read = |props: Option<&PropList>, hint: &mut u32| Some(props?.get_hinted(name, hint)?.kind);
            let (kind, proto) = match self.heap.get(cur) {
                HeapObj::Object(o) if o.mapped_args.is_none() && o.module_ns.is_none() && o.primitive.is_none() => {
                    let index = if cur == start { site } else { site ^ PROTOTYPE_SITE };
                    (o.props.read(name, &mut self.strings.shapes, index, hint), o.proto)
                }
                // The caller checked the elements and `length` of `start` itself
                HeapObj::Array(a) if cur == start => (read(a.props.as_deref(), hint), a.proto),
                // Array.prototype
                HeapObj::Array(a) if a.len() == 0 && name != self.wk.length => (read(a.props.as_deref(), hint), a.proto),
                HeapObj::Fn(f) => (read(f.props.as_ref(), hint), f.proto),
                HeapObj::NativeFn(f) => (read(f.props.as_deref(), hint), f.proto),
                HeapObj::RegExp(re) => (read(re.props.as_deref(), hint), re.proto),
                HeapObj::Map(m) => (read(m.props.as_deref(), hint), m.proto),
                HeapObj::Set(s) => (read(s.props.as_deref(), hint), s.proto),
                _ => return None,
            };
            if let Some(kind) = kind {
                return match kind {
                    PropKind::Data { value, .. } => Some(value),
                    PropKind::Accessor { get: Some(get), .. } if self.regexp_methods.as_ref().is_some_and(|m| {
                        self.regexp_entry(get) == Some(m.flags) && self.regexp_intrinsics_allowed()
                    }) => {
                        match self.heap.get(start) {
                            HeapObj::RegExp(re) if crate::builtins::original_flags(re, &self.heap, &self.wk, &self.realm) => Some(JsValue::from_str(re.flags)),
                            _ => None,
                        }
                    }
                    PropKind::Accessor { get: Some(get), .. } if name == self.wk.size => {
                        let get = JsValue::from_obj(get);
                        match self.heap.get(start) {
                            HeapObj::Map(m) if self.is_native(get, crate::builtins::B_MAP_SIZE_GET) => Some(JsValue::from_i32(m.len() as i32)),
                            HeapObj::Set(s) if self.is_native(get, crate::builtins::B_SET_SIZE_GET) => Some(JsValue::from_i32(s.len() as i32)),
                            _ => None,
                        }
                    }
                    PropKind::Accessor { .. } => None,
                };
            }
            let Some(next) = proto else { return Some(JsValue::UNDEFINED) };
            cur = next;
        }
    }

    /// `target[key]` when it needs no call, conversion or error; must agree with
    /// `get_property_or_env`, which handles every `None`.
    #[inline]
    pub(super) fn fast_get(&mut self, target: JsValue, key: JsValue, pc: usize) -> Option<JsValue> {
        let Some(r) = target.as_obj() else {
            if key.is_int32() {
                let unit = self.strings.get(target.as_str()?).code_unit_at(key.as_i32_unchecked() as usize)?;
                return Some(JsValue::from_str(self.strings.intern_utf16(&[unit])));
            }
            let name = key.as_str()?;
            if let Some(s) = target.as_str() {
                if name == self.wk.length {
                    return Some(JsValue::from_i32(self.strings.len_of(s) as i32));
                }
                if self.strings.get(name).code_unit_at(0).is_some_and(|c| (48..58).contains(&c)) {
                    return None;
                }
            }
            let proto = self.primitive_proto(target)?;
            let hint = &mut self.prop_cache[name.0 as usize % PROP_CACHE_LEN];
            return match self.heap.own_props(proto)?.get_hinted(name, hint)?.kind {
                PropKind::Data { value, .. } => Some(value),
                PropKind::Accessor { .. } => None,
            };
        };
        if key.is_int32() { return self.indexed_value(r, key.as_i32_unchecked()); }
        match self.heap.get(r) {
            HeapObj::Env(_) => self.fast_get_name(r, key.as_str()?, None),
            HeapObj::Array(a) => {
                let name = key.as_str()?;
                if name == self.wk.length {
                    return Some(JsValue::from_number(a.len() as f64));
                }
                // A name starting with a digit may be an element index.
                if self.strings.get(name).code_unit_at(0).map_or(true, |c| (48..58).contains(&c)) {
                    return None;
                }
                self.fast_get_chain(r, name, pc)
            }
            HeapObj::Object(_) | HeapObj::Fn(_) | HeapObj::NativeFn(_) | HeapObj::RegExp(_) | HeapObj::Map(_) | HeapObj::Set(_) => {
                self.fast_get_chain(r, key.as_str()?, pc)
            }
            _ => None,
        }
    }

    /// Write a data property, element or local binding without calling user code.
    /// Returns `false`, having changed nothing, when `set_property_or_env` must handle the write.
    #[inline]
    pub(super) fn fast_set(&mut self, target: JsValue, key: JsValue, val: JsValue, pc: usize) -> bool {
        let Some(r) = target.as_obj() else { return false };
        if r == self.realm.global_obj {
            return key.as_str().is_some_and(|name| self.fast_set_global(false, name, val));
        }
        if key.is_int32() {
            let Ok(idx) = usize::try_from(key.as_i32_unchecked()) else { return false };
            if self.heap.overwrite_dense(r, idx, val) { return true; }
            match self.heap.get(r) {
                HeapObj::TypedArray(t) if !t.is_immutable(&self.heap) => {
                    let big = matches!(t.kind, TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64);
                    if (big && !val.is_bigint()) || (!big && !val.is_number()) {
                        return false;
                    }
                    self.write_typed_array(r, idx, val);
                    return true;
                }
                HeapObj::Array(a) if a.props.is_none() => {
                    if a.get_present(idx).is_none() {
                        if !a.extensible || idx > a.elements.len() { return false; }
                        // Only the usual prototype chain has a cached check
                        // for indexed properties. Use a keyed lookup elsewhere.
                        if let Some(proto) = a.proto {
                            if proto != self.realm.array_proto || self.heap.proto_of(proto) != Some(self.realm.object_proto)
                                || self.inherits_indexes(a.proto)
                            {
                                return false;
                            }
                        }
                    }
                    if let HeapObj::Array(a) = self.heap.get_mut(r) {
                        a.set(idx, val);
                        return true;
                    }
                }
                _ => {}
            }
            return false;
        }
        let Some(name) = key.as_str() else { return false };
        match self.heap.get_mut(r) {
            HeapObj::Env(_) if r == self.root_env => self.fast_set_global(true, name, val),
            HeapObj::Env(env) if env.with_obj.is_none() && env.indirect.is_none() => {
                let Some(i) = env.resolve_index(name) else { return false };
                if env.get_flag(i) & (SLOT_TDZ | SLOT_FROZEN | SLOT_FN_NAME) != 0 {
                    return false;
                }
                env.set_slot(i, val);
                true
            }
            HeapObj::Object(o) if o.mapped_args.is_none() && o.module_ns.is_none() => {
                let hint = &mut self.prop_cache[name.0 as usize % PROP_CACHE_LEN];
                let site = property_site(self.prog_id, pc);
                if let Some(written) = o.props.write(name, val, &mut self.strings.shapes, site, hint) {
                    return written;
                }
                if !o.extensible || o.cls != crate::heap::CLS_NONE || o.primitive.is_some() || o.is_error {
                    return false;
                }
                let proto = o.proto;
                self.add_ordinary_data(r, proto, name, val)
            }
            HeapObj::RegExp(re) => {
                let hint = &mut self.prop_cache[name.0 as usize % PROP_CACHE_LEN];
                match re.props.as_mut().and_then(|p| p.get_hinted_mut(name, hint)) {
                    Some(PropDesc { kind: PropKind::Data { value, writable: true }, .. }) => {
                        *value = val;
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// OrdinarySet can add a missing key when the chain allows a new own
    /// property. Check inherited setters and non-writable data on each write.
    pub(super) fn can_add_data(&self, mut proto: Option<GcRef>, name: StrRef) -> bool {
        // Bound the speculative walk, including when a constructor
        // checks several fields before allocating its receiver.
        for _ in 0..8 {
            let Some(p) = proto else { return true };
            let HeapObj::Object(o) = self.heap.get(p) else { return false };
            if o.mapped_args.is_some() || o.module_ns.is_some() || o.primitive.is_some() { return false; }
            match o.props.kind(name) {
                None => proto = o.proto,
                Some(PropKind::Data { writable: true, .. }) => return true,
                _ => return false,
            }
        }
        proto.is_none()
    }

    fn add_ordinary_data(&mut self, r: GcRef, proto: Option<GcRef>, name: StrRef, val: JsValue) -> bool {
        if !self.can_add_data(proto, name) { return false; }
        let HeapObj::Object(o) = self.heap.get_mut(r) else { return false };
        o.props.define(name, val, &mut self.strings.shapes);
        true
    }
}
