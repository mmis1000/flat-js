//! Property access without side effects

use super::*;

impl Vm {
    /// Value of a binding found without `with` objects, module indirection, TDZ or accessors.
    #[inline]
    pub(super) fn fast_get_name(&mut self, start: GcRef, name: StrRef) -> Option<JsValue> {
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
                let v = env.get_slot(slot);
                return if (env.get_flag(slot) & SLOT_TDZ) != 0 || v.is_empty() { None } else { Some(v) };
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
        let slot = if env.names().get(hint.slot as usize) == Some(&name) {
            Some(hint.slot as usize)
        } else if hint.absent == Some((self.root_env, name, env.len())) {
            // Bindings are only ever appended, so an unchanged length keeps the name absent.
            None
        } else {
            let found = env.resolve_index(name);
            match found {
                Some(i) => hint.slot = i as u32,
                None => hint.absent = Some((self.root_env, name, env.len())),
            }
            found
        };
        if let Some(slot) = slot {
            let flag = env.get_flag(slot);
            if (flag & SLOT_VAR) == 0 {
                let v = env.get_slot(slot);
                return if (flag & SLOT_TDZ) != 0 || v.is_empty() { None } else { Some(v) };
            }
        }
        let HeapObj::Object(global) = self.heap.get(self.realm.global_obj) else { return None };
        let key = PropKey::Str(name);
        let desc = match global.props.get(hint.prop as usize) {
            Some((k, d)) if *k == key => d,
            _ => {
                let i = global.props.iter().position(|(k, _)| *k == key)?;
                hint.prop = i as u32;
                &global.props[i].1
            }
        };
        match desc.kind {
            PropKind::Data { value, .. } => Some(value),
            PropKind::Accessor { .. } => None,
        }
    }

    /// Data property found on a chain of non-exotic objects; `None` means "take the slow path".
    #[inline]
    pub(super) fn fast_get_chain(&self, start: GcRef, key: PropKey) -> Option<JsValue> {
        let mut cur = start;
        for _ in 0..64 {
            let (props, proto) = match self.heap.get(cur) {
                HeapObj::Object(o) if o.mapped_args.is_none() && o.module_ns.is_none() && o.primitive.is_none() => {
                    (Some(&o.props), o.proto)
                }
                // The caller checked the elements and `length` of `start` itself
                HeapObj::Array(a) if cur == start => (a.props.as_deref(), a.proto),
                // Array.prototype
                HeapObj::Array(a) if a.len() == 0 && key != PropKey::Str(self.wk.length) => (a.props.as_deref(), a.proto),
                HeapObj::Fn(f) => (f.props.as_deref(), f.proto),
                _ => return None,
            };
            if let Some(d) = props.and_then(|p| prop_list_get(p, key)) {
                return match d.kind {
                    PropKind::Data { value, .. } => Some(value),
                    PropKind::Accessor { .. } => None,
                };
            }
            cur = proto?;
        }
        None
    }

    /// `target[key]` when it needs no call, conversion or error; must agree with
    /// `get_property_or_env`, which handles every `None`.
    #[inline]
    pub(super) fn fast_get(&mut self, target: JsValue, key: JsValue) -> Option<JsValue> {
        let r = target.as_obj()?;
        match self.heap.get(r) {
            HeapObj::Env(_) => self.fast_get_name(r, key.as_str()?),
            HeapObj::Array(a) => {
                if key.is_int32() {
                    return a.get_present(usize::try_from(key.as_i32_unchecked()).ok()?);
                }
                let name = key.as_str()?;
                if name == self.wk.length {
                    return Some(JsValue::from_number(a.len() as f64));
                }
                // A name starting with a digit may be an element index.
                if self.strings.get(name).code_unit_at(0).map_or(true, |c| (48..58).contains(&c)) {
                    return None;
                }
                self.fast_get_chain(r, PropKey::Str(name))
            }
            HeapObj::Object(_) | HeapObj::Fn(_) => self.fast_get_chain(r, PropKey::Str(key.as_str()?)),
            _ => None,
        }
    }

    /// Overwrite an existing, writable own data property or array element of a non-exotic object.
    /// Returns `false`, having changed nothing, when `set_property_or_env` must handle the write.
    #[inline]
    pub(super) fn fast_set(&mut self, target: JsValue, key: JsValue, val: JsValue) -> bool {
        let Some(r) = target.as_obj() else { return false };
        if r == self.realm.global_obj {
            return false;
        }
        match self.heap.get_mut(r) {
            HeapObj::Array(a) if key.is_int32() && a.props.is_none() && a.extensible => {
                // Negative indices wrap to out-of-range positions.
                match a.elements.get_mut(key.as_i32_unchecked() as usize) {
                    Some(e) if !e.is_empty() => {
                        *e = val;
                        true
                    }
                    _ => false,
                }
            }
            HeapObj::Object(o) if o.mapped_args.is_none() && o.module_ns.is_none() => {
                let Some(name) = key.as_str() else { return false };
                match prop_list_get_mut(&mut o.props, PropKey::Str(name)) {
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
}
