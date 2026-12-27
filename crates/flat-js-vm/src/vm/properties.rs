//! Reading and writing properties

use super::*;

impl Vm {
    /// Own properties that arrays and String objects do not keep in their property list.
    #[inline]
    pub(super) fn exotic_own_prop(&self, r: GcRef, key: PropKey) -> Option<PropDesc> {
        let PropKey::Str(sr) = key else { return None };
        let obj = self.heap.get(r);
        match obj {
            HeapObj::Array(_) => {}
            HeapObj::Object(o) if o.primitive.map_or(false, |p| p.is_str()) => {}
            _ => return None,
        }
        let frozen = |value: JsValue, enumerable: bool| PropDesc {
            kind: PropKind::Data { value, writable: false },
            enumerable,
            configurable: false,
        };
        let index = self.parse_array_index(JsValue::from_str(sr));
        match obj {
            HeapObj::Array(a) => match index {
                Some(i) => a.get_present(i).map(PropDesc::data),
                None if sr == self.wk.length => {
                    let mut d = frozen(JsValue::from_number(a.len() as f64), false);
                    if let PropKind::Data { writable, .. } = &mut d.kind { *writable = true; }
                    Some(d)
                }
                None => None,
            },
            HeapObj::Object(o) => {
                let s = o.primitive.and_then(|p| p.as_str())?;
                match index {
                    Some(i) => {
                        let unit = self.strings.get(s).code_unit_at(i)?;
                        Some(frozen(JsValue::from_str(self.strings.find_unit(unit)?), true))
                    }
                    None if sr == self.wk.length => Some(frozen(JsValue::from_i32(self.strings.len_of(s) as i32), false)),
                    None => None,
                }
            }
            _ => None,
        }
    }

    pub(super) fn lookup_proto_prop(&self, start: Option<GcRef>, key: PropKey) -> Option<PropDesc> {
        let mut cur = start;
        while let Some(r) = cur {
            if let Some(props) = self.heap.own_props(r) {
                if let Some(d) = prop_list_get(props, key) {
                    if let HeapObj::Object(o) = self.heap.get(r) {
                        if let Some(ma) = &o.mapped_args {
                            if let Some(&(_, slot)) = ma.1.iter().find(|(k, _)| *k == key) {
                                if let PropKind::Data { writable, .. } = d.kind {
                                    let live = self.heap.get_env(ma.0).get_slot(slot);
                                    return Some(PropDesc {
                                        kind: PropKind::Data { value: live, writable },
                                        enumerable: d.enumerable,
                                        configurable: d.configurable,
                                    });
                                }
                            }
                        }
                    }
                    return Some(*d);
                }
            }
            if cur != start {
                if let Some(d) = self.exotic_own_prop(r, key) {
                    return Some(d);
                }
            }
            cur = self.heap.proto_of(r);
        }
        None
    }

    pub(super) fn lookup_proto_prop_checked(
        &mut self,
        start: Option<GcRef>,
        key: PropKey,
    ) -> Result<Option<PropDesc>, JsValue> {
        let mut cur = start;
        while let Some(r) = cur {
            if let PropKey::Str(ksr) = key {
                if let HeapObj::Object(o) = self.heap.get(r) {
                    if let Some(mns) = &o.module_ns {
                        if let Some(&(_, tenv, tname)) = mns.iter().find(|(en, _, _)| *en == ksr) {
                            let te = self.heap.get_env(tenv);
                            if let Some(slot) = te.resolve_index(tname) {
                                if (te.get_flag(slot) & SLOT_TDZ) != 0 {
                                    let nstr = self.strings.get(tname).to_rust_string();
                                    return Err(make_error_obj(
                                        &mut self.heap,
                                        &mut self.strings,
                                        &self.wk,
                                        self.realm.reference_error_proto,
                                        "ReferenceError",
                                        &format!("Cannot access '{nstr}' before initialization"),
                                    ));
                                }
                                return Ok(Some(PropDesc {
                                    kind: PropKind::Data { value: te.get_slot(slot), writable: true },
                                    enumerable: true,
                                    configurable: false,
                                }));
                            }
                        }
                    }
                }
            }
            if let Some(props) = self.heap.own_props(r) {
                if let Some(d) = prop_list_get(props, key) {
                    if let HeapObj::Object(o) = self.heap.get(r) {
                        if let Some(ma) = &o.mapped_args {
                            if let Some(&(_, slot)) = ma.1.iter().find(|(k, _)| *k == key) {
                                if let PropKind::Data { writable, .. } = d.kind {
                                    let live = self.heap.get_env(ma.0).get_slot(slot);
                                    return Ok(Some(PropDesc {
                                        kind: PropKind::Data { value: live, writable },
                                        enumerable: d.enumerable,
                                        configurable: d.configurable,
                                    }));
                                }
                            }
                        }
                    }
                    return Ok(Some(*d));
                }
            }
            if cur != start {
                if let Some(d) = self.exotic_own_prop(r, key) {
                    return Ok(Some(d));
                }
            }
            cur = self.heap.proto_of(r);
        }
        Ok(None)
    }

    /// ToObject for a value that is not an object, null or undefined
    pub(super) fn box_primitive(&mut self, value: JsValue) -> GcRef {
        let proto = if value.is_str() {
            self.realm.string_proto
        } else if value.is_number() {
            self.realm.number_proto
        } else if value.is_bool() {
            self.realm.boolean_proto
        } else if value.is_sym() {
            self.realm.symbol_proto
        } else {
            self.realm.bigint_proto
        };
        self.heap.alloc(HeapObj::Object(JsObject::new_boxed(Some(proto), value)))
    }

    pub(super) fn has_exotic_proto(&self, start: GcRef) -> bool {
        let mut cur = self.heap.proto_of(start);
        while let Some(r) = cur {
            if self.is_exotic(r) {
                return true;
            }
            cur = self.heap.proto_of(r);
        }
        false
    }

    /// Whether an object has its own rules for writes, also for those to objects that inherit from it
    pub(super) fn is_exotic(&self, r: GcRef) -> bool {
        match self.heap.get(r) {
            HeapObj::Proxy(_) | HeapObj::TypedArray(_) => true,
            HeapObj::Object(o) => o.module_ns.is_some(),
            _ => false,
        }
    }

    /// Walks `start`'s prototype chain; returns `Some(proxy_ref)` if a `Proxy` is encountered
    /// before any own property matching `key`.
    pub(super) fn find_proto_proxy(&self, start: GcRef, key: PropKey) -> Option<GcRef> {
        self.find_inherited(start, key, |o| matches!(o, HeapObj::Proxy(_)))
    }

    /// Whether a new element of an array with the prototype `proto` could meet a setter or a read-only property.
    pub(super) fn inherits_indexes(&self, proto: Option<GcRef>) -> bool {
        let has_index = |r: GcRef| {
            self.heap.own_props(r).map_or(false, |p| {
                p.iter().any(|(k, _)| matches!(k, PropKey::Str(s) if self.strings.get(*s).array_index().is_some()))
            })
        };
        let len = |r: GcRef| self.heap.own_props(r).map_or(0, |p| p.len());
        let mut cur = proto;
        while let Some(r) = cur {
            match self.heap.get(r) {
                HeapObj::Array(a) if a.len() == 0 => {}
                HeapObj::Object(o) if o.primitive.is_none() && o.module_ns.is_none() => {}
                _ => return true,
            }
            cur = self.heap.proto_of(r);
            if r == self.realm.array_proto && cur == Some(self.realm.object_proto) {
                let object_proto = self.realm.object_proto;
                let removed = crate::heap::REMOVED_PROPS.load(std::sync::atomic::Ordering::Relaxed);
                let state = (r, len(r), len(object_proto), removed);
                if self.no_index_state.get() == Some(state) {
                    return false;
                }
                if has_index(r) || has_index(object_proto) {
                    return true;
                }
                self.no_index_state.set(Some(state));
                return false;
            }
            if has_index(r) {
                return true;
            }
        }
        false
    }

    pub(super) fn find_inherited(&self, start: GcRef, key: PropKey, is_match: impl Fn(&HeapObj) -> bool) -> Option<GcRef> {
        let mut cur = self.heap.proto_of(start);
        while let Some(r) = cur {
            if is_match(self.heap.get(r)) {
                return Some(r);
            }
            if let Some(props) = self.heap.own_props(r) {
                if prop_list_get(props, key).is_some() {
                    return None;
                }
            }
            cur = self.heap.proto_of(r);
        }
        None
    }

    /// A function that the JS built-ins registered with `defineRootHook`
    pub(super) fn root_hook(&mut self, name: &str) -> Option<GcRef> {
        let name = self.strings.intern_str(name);
        let (env, slot) = self.heap.env_resolve_opt(self.root_env, name)?;
        self.heap.get_env(env).get_slot(slot).as_obj()
    }

    /// `receiver.[[Get]](key)` through a proxy, either `receiver` itself or on its prototype chain
    pub(super) fn get_proxy_prop_with_receiver(&mut self, proxy_ref: GcRef, key: JsValue, receiver: JsValue) -> Result<PropGet, JsValue> {
        let k_get = PropKey::Str(self.strings.intern_str("get"));
        let mut proxy_ref = proxy_ref;
        for _ in 0..MAX_PROXY_CHAIN {
            let HeapObj::Proxy(px) = self.heap.get(proxy_ref) else { return Ok(PropGet::Value(JsValue::UNDEFINED)) };
            let (p_target, unchecked) = (px.target, px.unchecked);
            let Some(handler) = px.handler else {
                return Err(make_error_obj(
                    &mut self.heap, &mut self.strings, &self.wk,
                    self.realm.type_error_proto, "TypeError",
                    "Cannot perform 'get' on a proxy that has been revoked",
                ));
            };
            let trap = match self.lookup_proto_prop(Some(handler), k_get) {
                Some(PropDesc { kind: PropKind::Data { value, .. }, .. }) => Some(value),
                None if self.find_proto_proxy(handler, k_get).is_none()
                    && !matches!(self.heap.get(handler), HeapObj::Proxy(_)) => Some(JsValue::UNDEFINED),
                _ => None,
            };
            if trap.is_some_and(|t| t.is_nullish()) {
                if matches!(self.heap.get(p_target), HeapObj::Proxy(_)) {
                    proxy_ref = p_target;
                    continue;
                }
                // The target may inherit from another proxy, even from one that leads back to it
                let mut next_proxy = None;
                let found = self.get_property_in(JsValue::from_obj(p_target), key, Some(&mut next_proxy))?;
                if let Some(next) = next_proxy {
                    proxy_ref = next;
                    continue;
                }
                return Ok(match found {
                    PropGet::Getter(g, _) => PropGet::Getter(g, receiver),
                    PropGet::ProxyTrap { trap, handler, target, key, direct, .. } => {
                        PropGet::ProxyTrap { trap, handler, target, key, receiver, direct }
                    }
                    other => other,
                });
            }
            let simple_trap = trap.and_then(|t| t.as_obj()).filter(|&t| self.is_callable_ref(t));
            let key = if key.is_sym() { key } else { JsValue::from_str(self.to_str_key(key)) };
            if let (Some(trap), true) = (simple_trap, unchecked) {
                return Ok(PropGet::ProxyTrap { trap, handler, target: p_target, key, receiver, direct: None });
            }
            if let Some(hook) = self.root_hook("[proxyGet]") {
                let direct = simple_trap.filter(|&t| self.enters_one_frame(t) && !matches!(self.heap.get(p_target), HeapObj::Proxy(_)));
                let direct = direct.map(|t| (t, p_target));
                return Ok(PropGet::ProxyTrap { trap: hook, handler, target: proxy_ref, key, receiver, direct });
            }
            return Ok(PropGet::Value(JsValue::UNDEFINED));
        }
        Err(self.call_depth_error())
    }

    /// Whether a call of this function pushes a frame that stays until its result is there
    fn enters_one_frame(&self, function: GcRef) -> bool {
        let HeapObj::Fn(f) = self.heap.get(function) else { return false };
        matches!(
            f.fn_type,
            fn_type::FUNCTION_DECLARATION | fn_type::FUNCTION_EXPRESSION | fn_type::ARROW_FUNCTION | fn_type::METHOD_DECLARATION
        )
    }

    /// Why the `get` trap of a proxy may not return this for a property of the target. The target is not a proxy.
    pub(super) fn proxy_get_mismatch(&mut self, target: GcRef, key: JsValue, result: JsValue) -> Option<&'static str> {
        let key = self.to_property_key(key);
        let own = self.heap.own_props(target).and_then(|props| prop_list_get(props, key))?;
        if own.configurable {
            return None;
        }
        match own.kind {
            PropKind::Data { value, writable: false } if !crate::builtins::same_value_heap(result, value, &self.heap) => {
                Some("'get' on proxy: property is read-only and non-configurable but trap did not return its actual value")
            }
            PropKind::Accessor { get: None, .. } if !result.is_undefined() => {
                Some("'get' on proxy: property is non-configurable getter-less accessor but trap did not return undefined")
            }
            _ => None,
        }
    }

    /// `receiver.[[Set]](key, val)` through a proxy
    pub(super) fn set_through_proxy(&mut self, proxy_ref: GcRef, key: JsValue, val: JsValue, receiver: JsValue) -> PropSet {
        let hook = if self.strict { "[proxySetStrict]" } else { "[proxySetSloppy]" };
        match self.root_hook(hook) {
            Some(trap) => PropSet::ProxyTrap { trap, handler: proxy_ref, target: proxy_ref, key, val, receiver },
            None => PropSet::Done,
        }
    }

    pub(super) fn parse_array_index(&self, key: JsValue) -> Option<usize> {
        if key.is_int32() {
            let i = key.as_i32_unchecked();
            if i >= 0 {
                return Some(i as usize);
            }
            return None;
        }
        if key.is_f64() {
            let f = key.as_f64_unchecked();
            if f >= 0.0 && f.fract() == 0.0 && f < (u32::MAX as f64) {
                return Some(f as usize);
            }
            return None;
        }
        if key.is_str() {
            return self.strings.get(key.as_str_unchecked()).array_index();
        }
        None
    }

    /// The element index a typed array sees in `key`: `None` for an ordinary property name,
    /// `Some(None)` for a number that is never a valid index.
    pub(super) fn typed_array_key(&self, key: JsValue) -> Option<Option<usize>> {
        if key.is_number() || self.parse_array_index(key).is_some() {
            return Some(self.parse_array_index(key));
        }
        let s = self.strings.get(key.as_str()?);
        let first = u8::try_from(s.code_unit_at(0)?).ok()?;
        if !first.is_ascii_digit() && !matches!(first, b'-' | b'I' | b'N') {
            return None;
        }
        let s = s.to_rust_string();
        (s == "-0" || crate::value::js_number_to_string(js_string_to_number(&s)) == s).then_some(None)
    }

    /// The typed array that decides about the numeric key `k` when `r` inherits from one.
    pub(super) fn inherited_typed_array(&self, r: GcRef, k: PropKey) -> Option<GcRef> {
        // There rarely is one, and searching property lists is the slow part
        let mut ta = self.heap.proto_of(r)?;
        while !matches!(self.heap.get(ta), HeapObj::TypedArray(_)) {
            ta = self.heap.proto_of(ta)?;
        }
        let mut cur = r;
        while cur != ta {
            if self.heap.own_props(cur).map_or(false, |p| prop_list_get(p, k).is_some()) || self.exotic_own_prop(cur, k).is_some() {
                return None;
            }
            cur = self.heap.proto_of(cur)?;
        }
        Some(ta)
    }

    pub(super) fn typed_array_len(&self, r: GcRef) -> usize {
        match self.heap.get(r) {
            HeapObj::TypedArray(t) => t.effective_length(&self.heap).unwrap_or(0),
            _ => 0,
        }
    }

    pub(super) fn read_typed_array(&mut self, ta_ref: GcRef, idx: usize) -> JsValue {
        let (buf_ref, kind, byte_offset, len) = match self.heap.get(ta_ref) {
            HeapObj::TypedArray(t) => {
                let Some(eff) = t.effective_length(&self.heap) else {
                    return JsValue::UNDEFINED;
                };
                (t.buffer, t.kind, t.byte_offset, eff)
            }
            _ => return JsValue::UNDEFINED,
        };
        if idx >= len {
            return JsValue::UNDEFINED;
        }
        let data = match self.heap.get(buf_ref) {
            HeapObj::ArrayBuffer(ab) if !ab.detached => &ab.data,
            _ => return JsValue::UNDEFINED,
        };
        let esize = kind.elem_size();
        let off = byte_offset + idx * esize;
        if off + esize > data.len() {
            return JsValue::UNDEFINED;
        }
        match kind {
            TypedArrayKind::Int8 => JsValue::from_i32(data[off] as i8 as i32),
            TypedArrayKind::Uint8 | TypedArrayKind::Uint8Clamped => JsValue::from_i32(data[off] as i32),
            TypedArrayKind::Int16 => {
                let bytes: [u8; 2] = data[off..off + 2].try_into().unwrap();
                JsValue::from_i32(i16::from_le_bytes(bytes) as i32)
            }
            TypedArrayKind::Uint16 => {
                let bytes: [u8; 2] = data[off..off + 2].try_into().unwrap();
                JsValue::from_i32(u16::from_le_bytes(bytes) as i32)
            }
            TypedArrayKind::Int32 => {
                let bytes: [u8; 4] = data[off..off + 4].try_into().unwrap();
                JsValue::from_i32(i32::from_le_bytes(bytes))
            }
            TypedArrayKind::Uint32 => {
                let bytes: [u8; 4] = data[off..off + 4].try_into().unwrap();
                JsValue::from_number(u32::from_le_bytes(bytes) as f64)
            }
            TypedArrayKind::Float16 => {
                let bytes: [u8; 2] = data[off..off + 2].try_into().unwrap();
                JsValue::from_f64(f16_bits_to_f64(u16::from_le_bytes(bytes)))
            }
            TypedArrayKind::Float32 => {
                let bytes: [u8; 4] = data[off..off + 4].try_into().unwrap();
                JsValue::from_f64(f32::from_le_bytes(bytes) as f64)
            }
            TypedArrayKind::Float64 => {
                let bytes: [u8; 8] = data[off..off + 8].try_into().unwrap();
                JsValue::from_f64(f64::from_le_bytes(bytes))
            }
            TypedArrayKind::BigInt64 => {
                let bytes: [u8; 8] = data[off..off + 8].try_into().unwrap();
                let v = i64::from_le_bytes(bytes);
                JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(JsBigInt::from_i64(v))))
            }
            TypedArrayKind::BigUint64 => {
                let bytes: [u8; 8] = data[off..off + 8].try_into().unwrap();
                let v = u64::from_le_bytes(bytes);
                JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(JsBigInt::from_u64(v))))
            }
        }
    }

    pub(super) fn write_typed_array(&mut self, ta_ref: GcRef, idx: usize, val: JsValue) {
        let (buf_ref, kind, byte_offset, len) = match self.heap.get(ta_ref) {
            HeapObj::TypedArray(t) => {
                let Some(eff) = t.effective_length(&self.heap) else {
                    return;
                };
                (t.buffer, t.kind, t.byte_offset, eff)
            }
            _ => return,
        };
        if idx >= len {
            return;
        }
        let bi_i64 = if let Some(br) = val.as_bigint() {
            match self.heap.get(br) {
                HeapObj::BigInt(bi) => Some(bi.to_i64_wrapping()),
                _ => None,
            }
        } else {
            None
        };
        let f = value_to_f64(val, &self.strings);
        let esize = kind.elem_size();
        let off = byte_offset + idx * esize;
        if let HeapObj::ArrayBuffer(ab) = self.heap.get_mut(buf_ref) {
            if ab.detached || ab.immutable || off + esize > ab.data.len() {
                return;
            }
            match kind {
                TypedArrayKind::Int8 => ab.data[off] = to_int32_f64(f) as i8 as u8,
                TypedArrayKind::Uint8 => ab.data[off] = to_int32_f64(f) as u8,
                TypedArrayKind::Uint8Clamped => {
                    ab.data[off] = if f.is_nan() || f <= 0.0 { 0 } else if f >= 255.0 { 255 } else { f.round_ties_even() as u8 };
                }
                TypedArrayKind::Int16 => ab.data[off..off + 2].copy_from_slice(&(to_int32_f64(f) as i16).to_le_bytes()),
                TypedArrayKind::Uint16 => ab.data[off..off + 2].copy_from_slice(&(to_int32_f64(f) as u16).to_le_bytes()),
                TypedArrayKind::Int32 => ab.data[off..off + 4].copy_from_slice(&to_int32_f64(f).to_le_bytes()),
                TypedArrayKind::Uint32 => ab.data[off..off + 4].copy_from_slice(&to_uint32_f64(f).to_le_bytes()),
                TypedArrayKind::Float16 => write_ta_elem_f64(&mut ab.data, off, kind, f),
                TypedArrayKind::Float32 => ab.data[off..off + 4].copy_from_slice(&(f as f32).to_le_bytes()),
                TypedArrayKind::Float64 => ab.data[off..off + 8].copy_from_slice(&f.to_le_bytes()),
                TypedArrayKind::BigInt64 => {
                    let v = bi_i64.unwrap_or(f as i64);
                    ab.data[off..off + 8].copy_from_slice(&v.to_le_bytes());
                }
                TypedArrayKind::BigUint64 => {
                    let v = bi_i64.map_or(f as u64, |x| x as u64);
                    ab.data[off..off + 8].copy_from_slice(&v.to_le_bytes());
                }
            }
        }
    }

    /// Read property or binding. Returns `Ok(GetPropOutcome)` where an accessor getter
    /// may need to be invoked by the dispatch loop.
    #[inline(always)]
    pub(super) fn get_property_or_env(&mut self, target: JsValue, key: JsValue) -> Result<PropGet, JsValue> {
        self.get_property_in(target, key, None)
    }

    /// Go on at a proxy, or leave it to the caller that asked for the next one
    fn get_through_proxy(
        &mut self,
        proxy: GcRef,
        key: JsValue,
        receiver: JsValue,
        next_proxy: Option<&mut Option<GcRef>>,
    ) -> Result<PropGet, JsValue> {
        match next_proxy {
            Some(next) => {
                *next = Some(proxy);
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            None => self.get_proxy_prop_with_receiver(proxy, key, receiver),
        }
    }

    /// If the lookup reaches a proxy, a caller that gives `next_proxy` gets the proxy there instead of the value of the property.
    fn get_property_in(&mut self, target: JsValue, key: JsValue, next_proxy: Option<&mut Option<GcRef>>) -> Result<PropGet, JsValue> {
        if target.is_nullish() {
            let tname = if target.is_null() { "null" } else { "undefined" };
            let kname = if let Some(sr) = key.as_str() {
                self.strings.get(sr).to_rust_string()
            } else if key.is_int32() {
                key.as_i32_unchecked().to_string()
            } else if key.is_sym() {
                let sid = key.as_sym_unchecked();
                format!("Symbol({})", self.symbols.description(sid).map(|s| self.strings.get(s).to_rust_string()).unwrap_or_default())
            } else if key.is_undefined() {
                String::from("undefined")
            } else if key.is_null() {
                String::from("null")
            } else {
                format!("bits=0x{:x}", key.0)
            };
            let msg = format!("Cannot read properties of {tname} (reading '{kname}')");
            return Err(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                &msg,
            ));
        }
        if let Some(br) = key.as_obj() {
            if let HeapObj::PrivateBrand(pb) = self.heap.get(br) {
                let Some(tr) = target.as_obj() else {
                    return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Invalid private field receiver"));
                };
                if let Some(v) = pb.entries.get(tr.0) {
                    if !pb.is_method_or_accessor {
                        return Ok(PropGet::Value(v));
                    }
                    if let Some(m) = pb.method {
                        return Ok(PropGet::Value(JsValue::from_obj(m)));
                    }
                    if let Some(g) = pb.get {
                        return Ok(PropGet::Getter(g, target));
                    }
                    return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Private accessor was defined without a getter"));
                }
                return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot read private member from an object whose class did not declare it"));
            }
        }
        if target.is_str() {
            let sr = target.as_str_unchecked();
            if let Some(idx) = self.parse_array_index(key) {
                if let Some(u) = self.strings.get(sr).code_unit_at(idx) {
                    return Ok(PropGet::Value(JsValue::from_str(self.strings.intern_utf16(&[u]))));
                }
                return Ok(PropGet::Value(JsValue::UNDEFINED));
            }
            let k = self.to_property_key(key);
            if k == PropKey::Str(self.wk.length) {
                return Ok(PropGet::Value(JsValue::from_i32(self.strings.len_of(sr) as i32)));
            }
            if let Some(d) = self.lookup_proto_prop(Some(self.realm.string_proto), k) {
                return Ok(self.desc_to_prop_get(d, target));
            }
            return Ok(PropGet::Value(JsValue::UNDEFINED));
        }
        if target.is_number() {
            let k = self.to_property_key(key);
            if let Some(d) = self.lookup_proto_prop(Some(self.realm.number_proto), k) {
                return Ok(self.desc_to_prop_get(d, target));
            }
            return Ok(PropGet::Value(JsValue::UNDEFINED));
        }
        if target.is_bool() {
            let k = self.to_property_key(key);
            if let Some(d) = self.lookup_proto_prop(Some(self.realm.boolean_proto), k) {
                return Ok(self.desc_to_prop_get(d, target));
            }
            return Ok(PropGet::Value(JsValue::UNDEFINED));
        }
        if target.is_sym() {
            let k = self.to_property_key(key);
            if k == PropKey::Str(self.strings.intern_str("description")) {
                return Ok(PropGet::Value(
                    self.symbols
                        .description(target.as_sym_unchecked())
                        .map_or(JsValue::UNDEFINED, JsValue::from_str),
                ));
            }
            if let Some(d) = self.lookup_proto_prop(Some(self.realm.symbol_proto), k) {
                return Ok(self.desc_to_prop_get(d, target));
            }
            return Ok(PropGet::Value(JsValue::UNDEFINED));
        }
        if target.is_bigint() {
            let k = self.to_property_key(key);
            if let Some(d) = self.lookup_proto_prop(Some(self.realm.bigint_proto), k) {
                return Ok(self.desc_to_prop_get(d, target));
            }
            return Ok(PropGet::Value(JsValue::UNDEFINED));
        }
        let Some(r) = target.as_obj() else {
            return Ok(PropGet::Value(JsValue::UNDEFINED));
        };

        match self.heap.get(r) {
            HeapObj::Env(_) => {
                let name = self.to_str_key(key);
                // Walk scope chain supporting `with` object environments
                let mut cur = Some(r);
                while let Some(er) = cur {
                    let env = self.heap.get_env(er);
                    if let Some(wo) = env.with_obj {
                        let env_parent = env.parent;
                        if env_parent.is_none() {
                            // Bound Object Environment Record from ResolveScope/ResolveScopeGetValue:
                            // ES262 9.1.1.2.6 GetBindingValue(N, S)
                            if let HeapObj::Proxy(px) = self.heap.get(wo) {
                                if px.handler.is_none() {
                                    return Err(make_error_obj(
                                        &mut self.heap,
                                        &mut self.strings,
                                        &self.wk,
                                        self.realm.type_error_proto,
                                        "TypeError",
                                        "Cannot perform 'has' on a proxy that has been revoked",
                                    ));
                                }
                                let hook_name = self.strings.intern_str("[proxyHas]");
                                if let Some((er_h, slot_h)) = self.heap.env_resolve_opt(self.root_env, hook_name) {
                                    if let Some(has_hook) = self.heap.get_env(er_h).get_slot(slot_h).as_obj() {
                                        return Ok(PropGet::WithUnscopables {
                                            wo,
                                            name,
                                            env_parent: None,
                                            getter: has_hook,
                                            recv: JsValue::UNDEFINED,
                                            stage: WithStage::HasBeforeGet,
                                        });
                                    }
                                }
                            }
                            if let Some(d) = self.lookup_proto_prop(Some(wo), PropKey::Str(name)) {
                                return Ok(self.desc_to_prop_get(d, JsValue::from_obj(wo)));
                            }
                            if self.strict {
                                let nstr = self.strings.get(name).to_rust_string();
                                return Err(make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.reference_error_proto,
                                    "ReferenceError",
                                    &format!("{nstr} is not defined"),
                                ));
                            }
                            return Ok(PropGet::Value(JsValue::UNDEFINED));
                        }
                        if let HeapObj::Proxy(px) = self.heap.get(wo) {
                            if px.handler.is_none() {
                                return Err(make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.type_error_proto,
                                    "TypeError",
                                    "Cannot perform 'has' on a proxy that has been revoked",
                                ));
                            }
                            let hook_name = self.strings.intern_str("[proxyHas]");
                            if let Some((er_h, slot_h)) = self.heap.env_resolve_opt(self.root_env, hook_name) {
                                if let Some(has_hook) = self.heap.get_env(er_h).get_slot(slot_h).as_obj() {
                                    return Ok(PropGet::WithUnscopables {
                                        wo,
                                        name,
                                        env_parent,
                                        getter: has_hook,
                                        recv: JsValue::UNDEFINED,
                                        stage: WithStage::HasBinding,
                                    });
                                }
                            }
                        }
                        if let Some(d) = self.lookup_proto_prop(Some(wo), PropKey::Str(name)) {
                            if let Some(ud) = self.lookup_proto_prop(Some(wo), PropKey::Sym(SYM_UNSCOPABLES)) {
                                match ud.kind {
                                    PropKind::Accessor { get: Some(getter), .. } => {
                                        return Ok(PropGet::WithUnscopables {
                                            wo,
                                            name,
                                            env_parent,
                                            getter,
                                            recv: JsValue::from_obj(wo),
                                            stage: WithStage::Unscopables,
                                        });
                                    }
                                    PropKind::Data { value, .. } => {
                                        if let Some(ur) = value.as_obj() {
                                            if let Some(nd) = self.lookup_proto_prop(Some(ur), PropKey::Str(name)) {
                                                match nd.kind {
                                                    PropKind::Accessor { get: Some(g2), .. } => {
                                                        return Ok(PropGet::WithUnscopables {
                                                            wo,
                                                            name,
                                                            env_parent,
                                                            getter: g2,
                                                            recv: value,
                                                            stage: WithStage::UnscopablesValue,
                                                        });
                                                    }
                                                    PropKind::Data { value: nv, .. } => {
                                                        if self.is_truthy(nv) {
                                                            cur = env_parent;
                                                            continue;
                                                        }
                                                    }
                                                    _ => {}
                                                }
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            return Ok(self.desc_to_prop_get(d, JsValue::from_obj(wo)));
                        }
                        cur = env.parent;
                        continue;
                    }
                    if let Some(slot) = env.resolve_index(name) {
                        if er == self.root_env && (env.get_flag(slot) & SLOT_VAR) != 0 {
                            // Unify global `var` bindings with `globalThis` (Section 12 #3)
                            break;
                        }
                        if (env.get_flag(slot) & SLOT_TDZ) != 0 {
                            let nstr = self.strings.get(name).to_rust_string();
                            return Err(make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.reference_error_proto,
                                "ReferenceError",
                                &format!("Cannot access '{nstr}' before initialization"),
                            ));
                        }
                        let slot_val = env.get_slot(slot);
                        if slot_val.is_empty() {
                            return Err(make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.reference_error_proto,
                                "ReferenceError",
                                "Must call super constructor in derived class before accessing 'this' or returning from derived constructor",
                            ));
                        }
                        return Ok(PropGet::Value(slot_val));
                    }
                    if let Some(ind) = &env.indirect {
                        if let Some(&(_, tenv, tname)) = ind.iter().find(|(ln, _, _)| *ln == name) {
                            let te = self.heap.get_env(tenv);
                            if let Some(slot) = te.resolve_index(tname) {
                                if (te.get_flag(slot) & SLOT_TDZ) != 0 {
                                    let nstr = self.strings.get(tname).to_rust_string();
                                    return Err(make_error_obj(
                                        &mut self.heap,
                                        &mut self.strings,
                                        &self.wk,
                                        self.realm.reference_error_proto,
                                        "ReferenceError",
                                        &format!("Cannot access '{nstr}' before initialization"),
                                    ));
                                }
                                return Ok(PropGet::Value(te.get_slot(slot)));
                            }
                        }
                    }
                    cur = env.parent;
                }
                // Check globalThis object properties as fallback
                if let Some(d) = self.lookup_proto_prop(Some(self.realm.global_obj), PropKey::Str(name)) {
                    return Ok(self.desc_to_prop_get(d, JsValue::from_obj(self.realm.global_obj)));
                }
                let nstr = self.strings.get(name).to_rust_string();
                Err(make_error_obj(
                    &mut self.heap,
                    &mut self.strings,
                    &self.wk,
                    self.realm.reference_error_proto,
                    "ReferenceError",
                    &format!("{nstr} is not defined"),
                ))
            }
            HeapObj::RegExp(_) => {
                let k = self.to_property_key(key);
                if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_through_proxy(pr, key, target, next_proxy);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::Array(arr) => {
                if let Some(idx) = self.parse_array_index(key) {
                    if let Some(v) = arr.get_present(idx) {
                        return Ok(PropGet::Value(v));
                    }
                    let k = self.to_property_key(key);
                    if let Some(ta) = self.inherited_typed_array(r, k) {
                        return Ok(PropGet::Value(self.read_typed_array(ta, idx)));
                    }
                    if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                        return Ok(self.desc_to_prop_get(d, target));
                    }
                    if let Some(pr) = self.find_proto_proxy(r, k) {
                        return self.get_through_proxy(pr, key, target, next_proxy);
                    }
                    return Ok(PropGet::Value(JsValue::UNDEFINED));
                }
                let len = arr.len();
                let k = self.to_property_key(key);
                if k == PropKey::Str(self.wk.length) {
                    return Ok(PropGet::Value(JsValue::from_number(len as f64)));
                }
                if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_through_proxy(pr, key, target, next_proxy);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::TypedArray(_) => {
                if let Some(idx) = self.typed_array_key(key) {
                    return Ok(PropGet::Value(idx.map_or(JsValue::UNDEFINED, |i| self.read_typed_array(r, i))));
                }
                let k = self.to_property_key(key);
                if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_through_proxy(pr, key, target, next_proxy);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::Map(m) => {
                let sz = m.len();
                let k = self.to_property_key(key);
                if k == PropKey::Str(self.wk.size) {
                    return Ok(PropGet::Value(JsValue::from_i32(sz as i32)));
                }
                if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_through_proxy(pr, key, target, next_proxy);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::Set(s) => {
                let sz = s.len();
                let k = self.to_property_key(key);
                if k == PropKey::Str(self.wk.size) {
                    return Ok(PropGet::Value(JsValue::from_i32(sz as i32)));
                }
                if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_through_proxy(pr, key, target, next_proxy);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::Fn(_) => {
                let k = self.to_property_key(key);
                if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_through_proxy(pr, key, target, next_proxy);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::NativeFn(_) => {
                let k = self.to_property_key(key);
                if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_through_proxy(pr, key, target, next_proxy);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::SuperRef(sr) => {
                let receiver = sr.receiver;
                let proto = sr.proto;
                let Some(proto_ref) = proto else {
                    return Err(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Cannot read properties of null",
                    ));
                };
                let k = self.to_property_key(key);
                if let Some(d) = self.lookup_proto_prop_checked(Some(proto_ref), k)? {
                    return Ok(self.desc_to_prop_get(d, receiver));
                }
                if matches!(self.heap.get(proto_ref), HeapObj::Proxy(_)) {
                    return self.get_through_proxy(proto_ref, key, receiver, next_proxy);
                }
                if let Some(pr) = self.find_proto_proxy(proto_ref, k) {
                    return self.get_through_proxy(pr, key, receiver, next_proxy);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::Proxy(_) => self.get_through_proxy(r, key, target, next_proxy),
            _ => {
                let k = self.to_property_key(key);
                if let Some(idx) = self.typed_array_key(key) {
                    if let Some(ta) = self.inherited_typed_array(r, k) {
                        return Ok(PropGet::Value(idx.map_or(JsValue::UNDEFINED, |i| self.read_typed_array(ta, i))));
                    }
                }
                if let Some(d) = self.lookup_proto_prop_checked(Some(r), k)? {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_through_proxy(pr, key, target, next_proxy);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
        }
    }

    pub(super) fn desc_to_prop_get(&self, desc: PropDesc, receiver: JsValue) -> PropGet {
        match desc.kind {
            PropKind::Data { value, .. } => PropGet::Value(value),
            PropKind::Accessor { get, .. } => match get {
                Some(g) => PropGet::Getter(g, receiver),
                None => PropGet::Value(JsValue::UNDEFINED),
            },
        }
    }

    pub(super) fn set_property_or_env(
        &mut self,
        target: JsValue,
        key: JsValue,
        val: JsValue,
        init_mode: bool,
    ) -> Result<PropSet, JsValue> {
        if target.is_empty() {
            let name = self.to_str_key(key);
            let nstr = self.strings.get(name).to_rust_string();
            return Err(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.reference_error_proto,
                "ReferenceError",
                &format!("{nstr} is not defined"),
            ));
        }
        if target.is_nullish() {
            return Err(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Cannot set properties of null or undefined",
            ));
        }
        let Some(r) = target.as_obj() else {
            let prim_proto = if target.is_number() {
                Some(self.realm.number_proto)
            } else if target.is_str() {
                Some(self.realm.string_proto)
            } else if target.is_bool() {
                Some(self.realm.boolean_proto)
            } else if target.is_sym() {
                Some(self.realm.symbol_proto)
            } else if target.is_bigint() {
                Some(self.realm.bigint_proto)
            } else {
                None
            };
            let Some(proto) = prim_proto else { return self.set_fails("Cannot create property on primitive") };
            return self.ordinary_set(proto, key, val, target);
        };
        if let Some(br) = key.as_obj() {
            if matches!(self.heap.get(br), HeapObj::PrivateBrand(_)) {
                let (is_ma, set_fn, found) = match self.heap.get_mut(br) {
                    HeapObj::PrivateBrand(pb) => {
                        if pb.entries.get(r.0).is_some() {
                            if !pb.is_method_or_accessor {
                                pb.entries.set(r.0, val);
                                return Ok(PropSet::Done);
                            }
                            (true, pb.set, true)
                        } else {
                            (pb.is_method_or_accessor, pb.set, false)
                        }
                    }
                    _ => unreachable!(),
                };
                if !found {
                    return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot write private member to an object whose class did not declare it"));
                }
                if is_ma {
                    if let Some(s) = set_fn {
                        return Ok(PropSet::Setter(s, target, val));
                    }
                    return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Private method or accessor is not writable"));
                }
            }
        }
        match self.heap.get(r) {
            HeapObj::Env(_) => {
                let name = self.to_str_key(key);
                // Walk scope chain supporting `with` object environments (respecting Symbol.unscopables)
                let mut cur = Some(r);
                while let Some(er) = cur {
                    let env_with = self.heap.get_env(er).with_obj;
                    let env_parent = self.heap.get_env(er).parent;
                    if let Some(wo) = env_with {
                        if env_parent.is_none() {
                            // Bound Object Environment Record from ResolveScope/ResolveScopeGetValue:
                            // ES262 9.1.1.2.5 SetMutableBinding(N, V, S)
                            if let HeapObj::Proxy(px) = self.heap.get(wo) {
                                if px.handler.is_none() {
                                    return Err(make_error_obj(
                                        &mut self.heap,
                                        &mut self.strings,
                                        &self.wk,
                                        self.realm.type_error_proto,
                                        "TypeError",
                                        "Cannot perform 'has' on a proxy that has been revoked",
                                    ));
                                }
                                let hook_name = self.strings.intern_str("[proxyHas]");
                                if let Some((er_h, slot_h)) = self.heap.env_resolve_opt(self.root_env, hook_name) {
                                    if let Some(has_hook) = self.heap.get_env(er_h).get_slot(slot_h).as_obj() {
                                        return Ok(PropSet::WithProxyHas { wo, name, has_hook, val });
                                    }
                                }
                            }
                            if self.strict && self.lookup_proto_prop(Some(wo), PropKey::Str(name)).is_none() {
                                let nstr = self.strings.get(name).to_rust_string();
                                return Err(make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.reference_error_proto,
                                    "ReferenceError",
                                    &format!("{nstr} is not defined"),
                                ));
                            }
                            return self.set_property_or_env(
                                JsValue::from_obj(wo),
                                key,
                                val,
                                false,
                            );
                        }
                        if self.lookup_proto_prop(Some(wo), PropKey::Str(name)).is_some()
                            && !self.is_unscopable(wo, name)
                        {
                            return self.set_property_or_env(
                                JsValue::from_obj(wo),
                                key,
                                val,
                                false,
                            );
                        }
                        cur = env_parent;
                        continue;
                    }
                    if let Some(ind) = &self.heap.get_env(er).indirect {
                        if ind.iter().any(|(ln, _, _)| *ln == name) {
                            return Err(make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.type_error_proto,
                                "TypeError",
                                "Assignment to constant variable.",
                            ));
                        }
                    }
                    if let Some(slot) = self.heap.get_env(er).resolve_index(name) {
                        let env = self.heap.get_env_mut(er);
                        if init_mode {
                            env.set_flag(slot, env.get_flag(slot) & !SLOT_TDZ);
                            env.set_slot(slot, val);
                            let is_gvar = er == self.root_env && (env.get_flag(slot) & SLOT_VAR) != 0;
                            if is_gvar {
                                if let Some(props) = self.heap.own_props_mut(self.realm.global_obj) {
                                    prop_list_set_data(props, PropKey::Str(name), val);
                                }
                            }
                            return Ok(PropSet::Done);
                        }
                        let flag = env.get_flag(slot);
                        if (flag & SLOT_TDZ) != 0 {
                            let nstr = self.strings.get(name).to_rust_string();
                            return Err(make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.reference_error_proto,
                                "ReferenceError",
                                &format!("Cannot access '{nstr}' before initialization"),
                            ));
                        }
                        if (flag & SLOT_FROZEN) != 0 {
                            return Err(make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.type_error_proto,
                                "TypeError",
                                "Assignment to constant variable.",
                            ));
                        }
                        if (flag & SLOT_FN_NAME) != 0 {
                            if self.strict {
                                return Err(make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.type_error_proto,
                                    "TypeError",
                                    "Assignment to constant variable.",
                                ));
                            }
                            return Ok(PropSet::Done);
                        }
                        if er == self.root_env && (flag & SLOT_VAR) != 0 {
                            // Unify global `var` assignments with `globalThis` (Section 12 #3)
                            return self.set_property_or_env(
                                JsValue::from_obj(self.realm.global_obj),
                                key,
                                val,
                                false,
                            );
                        }
                        env.set_slot(slot, val);
                        return Ok(PropSet::Done);
                    }
                    cur = self.heap.get_env(er).parent;
                }
                if self.lookup_proto_prop(Some(self.realm.global_obj), PropKey::Str(name)).is_some() {
                    return self.set_property_or_env(
                        JsValue::from_obj(self.realm.global_obj),
                        key,
                        val,
                        init_mode,
                    );
                }
                if self.strict && !init_mode {
                    let nstr = self.strings.get(name).to_rust_string();
                    return Err(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.reference_error_proto,
                        "ReferenceError",
                        &format!("{nstr} is not defined"),
                    ));
                }
                // Sloppy-mode global assignment (only on globalThis)
                self.heap.define_own_str_prop(self.realm.global_obj, name, PropDesc::data(val));
                Ok(PropSet::Done)
            }
            HeapObj::Array(_) => {
                if let Some(idx) = self.parse_array_index(key) {
                    return self.set_element(r, idx, key, val);
                }
                if self.to_property_key(key) == PropKey::Str(self.wk.length) {
                    return self.set_length(r, val);
                }
                self.ordinary_set(r, key, val, target)
            }
            HeapObj::TypedArray(ta) => {
                let is_big = matches!(ta.kind, TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64);
                let immutable = ta.is_immutable(&self.heap);
                let Some(idx) = self.typed_array_key(key) else {
                    return self.ordinary_set(r, key, val, target);
                };
                if immutable {
                    return self.set_fails("Cannot write to an immutable ArrayBuffer");
                }
                if val.is_obj() || val.is_sym() || val.is_bigint() != is_big {
                    // Converting the value takes user code or throws
                    if let Some(trap) = self.root_hook("[setElement]") {
                        return Ok(PropSet::ProxyTrap { trap, handler: r, target: r, key, val, receiver: target });
                    }
                }
                if let Some(idx) = idx {
                    self.write_typed_array(r, idx, val);
                }
                Ok(PropSet::Done)
            }
            HeapObj::SuperRef(sr) => {
                let receiver = sr.receiver;
                let Some(proto) = sr.proto else {
                    return Err(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Cannot set properties of null",
                    ));
                };
                // `Reflect.set` knows how these define a property
                if receiver.as_obj().map_or(false, |r| matches!(self.heap.get(r), HeapObj::Array(_)) || self.is_exotic(r))
                    || self.is_exotic(proto)
                    || self.has_exotic_proto(proto)
                {
                    if let Some(trap) = self.root_hook(if self.strict { "[superSetStrict]" } else { "[superSetSloppy]" }) {
                        return Ok(PropSet::ProxyTrap { trap, handler: proto, target: proto, key, val, receiver });
                    }
                }
                self.ordinary_set(proto, key, val, receiver)
            }
            HeapObj::Proxy(_) => Ok(self.set_through_proxy(r, key, val, target)),
            HeapObj::Object(o) if o.module_ns.is_some() => {
                self.set_fails("Cannot assign to read only property of Module Namespace")
            }
            _ => self.ordinary_set(r, key, val, target),
        }
    }

    /// The result of a write that is not allowed
    pub(super) fn set_fails(&mut self, message: &str) -> Result<PropSet, JsValue> {
        if !self.strict {
            return Ok(PropSet::Done);
        }
        Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", message))
    }

    /// Write a property by the rules of ordinary objects: look for it from `start` on, then define it on `receiver`.
    /// Other objects use this for the keys that are not special to them.
    pub(super) fn ordinary_set(&mut self, start: GcRef, key: JsValue, val: JsValue, receiver: JsValue) -> Result<PropSet, JsValue> {
        let k = self.to_property_key(key);
        if let Some(result) = self.set_on_chain(start, k, key, val, receiver)? {
            return Ok(result);
        }
        let Some(r) = receiver.as_obj() else { return self.set_fails("Cannot create property on primitive") };
        let own = self.heap.own_props(r).and_then(|p| prop_list_get(p, k)).map(|d| d.kind);
        match own {
            // Only `super` gets here with one of these
            Some(PropKind::Accessor { .. } | PropKind::Data { writable: false, .. }) => {
                return self.set_fails("Cannot assign to read only or accessor property");
            }
            None if !self.heap.is_extensible(r) => {
                return self.set_fails("Cannot add property, object is not extensible");
            }
            _ => {}
        }
        if let HeapObj::Object(crate::heap::JsObject { mapped_args: Some(ma), .. }) = self.heap.get(r) {
            if let Some(&(_, slot)) = ma.1.iter().find(|(pk, _)| *pk == k) {
                let env = ma.0;
                self.heap.get_env_mut(env).set_slot(slot, val);
            }
        }
        if let Some(props) = self.heap.own_props_mut(r) {
            prop_list_set_data(props, k, val);
        }
        // Sync globalThis property writes back to root_env var bindings
        if r == self.realm.global_obj {
            if let PropKey::Str(sr) = k {
                let env = self.heap.get_env_mut(self.root_env);
                if let Some(slot) = env.resolve_index(sr) {
                    if (env.get_flag(slot) & SLOT_VAR) != 0 {
                        env.set_slot(slot, val);
                    }
                }
            }
        }
        Ok(PropSet::Done)
    }

    /// What the property that an object has or inherits does with a write. None if the receiver gets the value.
    pub(super) fn set_on_chain(&mut self, start: GcRef, k: PropKey, key: JsValue, val: JsValue, receiver: JsValue) -> Result<Option<PropSet>, JsValue> {
        if self.has_exotic_proto(start) {
            if let Some(idx) = self.typed_array_key(key) {
                if let Some(ta) = self.inherited_typed_array(start, k) {
                    // The typed array ignores writes to an invalid index
                    let is_valid = idx.map_or(false, |i| i < self.typed_array_len(ta));
                    return Ok(if is_valid { None } else { Some(PropSet::Done) });
                }
            }
            let has_all_keys = |o: &HeapObj| matches!(o, HeapObj::Proxy(_)) || matches!(o, HeapObj::Object(o) if o.module_ns.is_some());
            if let Some(pr) = self.find_inherited(start, k, has_all_keys) {
                if self.heap.own_props(start).map_or(true, |p| prop_list_get(p, k).is_none()) {
                    return if matches!(self.heap.get(pr), HeapObj::Proxy(_)) {
                        Ok(Some(self.set_through_proxy(pr, key, val, receiver)))
                    } else {
                        self.set_fails("Cannot assign to read only property of Module Namespace").map(Some)
                    };
                }
            }
        }
        match self.lookup_proto_prop(Some(start), k).map(|d| d.kind) {
            Some(PropKind::Accessor { set: Some(setter), .. }) => Ok(Some(PropSet::Setter(setter, receiver, val))),
            Some(PropKind::Accessor { set: None, .. }) => self.set_fails("Cannot set property which has only a getter").map(Some),
            Some(PropKind::Data { writable: false, .. }) => self.set_fails("Cannot assign to read only property").map(Some),
            Some(PropKind::Data { writable: true, .. }) | None => Ok(None),
        }
    }

    /// `array[idx] = val`
    pub(super) fn set_element(&mut self, r: GcRef, idx: usize, key: JsValue, val: JsValue) -> Result<PropSet, JsValue> {
        let k = self.to_property_key(key);
        let has_element = matches!(self.heap.get(r), HeapObj::Array(a) if a.get_present(idx).is_some());
        let has_attributes = self.heap.own_props(r).map_or(false, |p| prop_list_get(p, k).is_some());
        // An element hides what the prototypes have, unless it is a property with attributes
        if !has_element || has_attributes {
            if let Some(result) = self.set_on_chain(r, k, key, val, JsValue::from_obj(r))? {
                return Ok(result);
            }
        }
        if has_attributes {
            if let Some(props) = self.heap.own_props_mut(r) {
                prop_list_set_data(props, k, val);
            }
            return Ok(PropSet::Done);
        }
        let can_add = match self.heap.get(r) {
            HeapObj::Array(a) => a.extensible && (idx < a.len() || self.heap.array_len_writable(a, self.wk.length)),
            _ => false,
        };
        if !has_element && !can_add {
            return self.set_fails("Cannot add property, object is not extensible");
        }
        if let HeapObj::Array(a) = self.heap.get_mut(r) {
            a.set(idx, val);
        }
        Ok(PropSet::Done)
    }

    /// `array.length = val`
    pub(super) fn set_length(&mut self, r: GcRef, val: JsValue) -> Result<PropSet, JsValue> {
        if matches!(self.heap.get(r), HeapObj::Array(a) if !self.heap.array_len_writable(a, self.wk.length)) {
            return self.set_fails("Cannot assign to read only property 'length'");
        }
        if val.is_obj() {
            if let Some(hook) = self.root_hook(if self.strict { "[setLengthStrict]" } else { "[setLengthSloppy]" }) {
                return Ok(PropSet::Setter(hook, JsValue::from_obj(r), val));
            }
        }
        let f = value_to_f64(val, &self.strings);
        if !f.is_finite() || f < 0.0 || f > 4294967295.0 || f.trunc() != f {
            return Err(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.range_error_proto,
                "RangeError",
                "Invalid array length",
            ));
        }
        if !self.heap.set_array_len(r, f as usize, &self.strings) {
            return self.set_fails("Cannot delete property of array");
        }
        Ok(PropSet::Done)
    }
}
