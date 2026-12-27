//! What snapshots save of each heap object. See `portable`: changing this file changes the version of the format.

use super::*;
use crate::portable::code::BuiltinCode;
use crate::portable::codec::{
    damaged, load_field, portable_enum, portable_fields, portable_struct, save_field, Adapter, Native, Portable, Program, Reader, Res, Running,
    Writer, FIRST_USER_PROGRAM,
};

portable_enum! {
    HeapObj {
        0 Env(it), 1 Object(it), 2 Array(it), 3 Fn(it), 4 NativeFn(it), 5 BoundFn(it), 6 BigInt(it), 7 RegExp(it), 8 Map(it), 9 Set(it),
        10 WeakMap(it), 11 ArrayBuffer(it), 12 TypedArray(it), 13 DataView(it), 14 Iterator(it), 15 Generator(it), 16 Promise(it),
        17 PromiseResolver(it), 18 Proxy(it), 19 ProxyRevoker(it), 20 PrivateBrand(it), 21 AutoAccessorFn(it), 22 DecoratorList(it),
        23 SuperRef(it), 24 Native(it), 25 Registry(it),
    }
    JsIterKind {
        0 Keys(object, names), 1 Array(it), 2 ArrayKeys(it), 3 ArrayEntries(it), 4 String(it), 5 Map(it), 6 MapKeys(it), 7 MapValues(it),
        8 Set(it), 9 SetEntries(it), 10 Custom(it, next),
    }
    PromiseReaction {
        0 Then { target_promise, on_fulfilled, on_rejected }, 1 ResumeAsync { gen_ref }, 2 ResolveThenable { target_promise, thenable, then_fn },
        3 AsyncGenDrain { gen_ref },
    }
    ClassInitItem { 0 Field { name, storage, initializer }, 1 PrivateBrandInstall { brand }, 2 StaticBlock { block_fn } }
    TryState { 0 Try, 1 Catch, 2 Finally }
    ResolveKind { 0 Normal, 1 Throw, 2 Return, 3 Break }
    TypedArrayKind {
        0 Int8, 1 Uint8, 2 Uint8Clamped, 3 Int16, 4 Uint16, 5 Int32, 6 Uint32, 7 Float32, 8 Float64, 9 BigInt64, 10 BigUint64, 11 Float16,
    }
}

portable_struct! {
    JsObject { proto, props, extensible, is_error, cls, primitive, mapped_args, module_ns }
    SparseTail { len, elements: Sparse }
    JsArray { elements, sparse, proto, props, extensible }
    JsNativeFn { id: Native, realm_id, name, length, proto, props, fallback, fb_mode }
    JsBoundFn { target, bound_this, bound_args, proto, props }
    JsBigInt { neg, limbs }
    JsMap { entries, proto, props }
    JsSet { entries, proto, props }
    JsWeakMap { objects: ByObject, symbols: BySymbol, is_set, proto, props }
    JsArrayBuffer { data, max_byte_length, shared, detached, immutable, proto }
    JsTypedArray { buffer, kind, byte_offset, length, length_tracking, proto, props }
    JsDataView { buffer, byte_offset, byte_length, length_tracking, proto, props }
    JsIterator { kind, index, done, proto }
    TryFrame {
        saved_scope, saved_sp, state, resolve_kind, value, exit_addr, catch_addr, finally_addr, catch_var, break_addr, break_depth,
        saved_eval_result, disposables_id, awaiting_disposal, needs_await, has_awaited,
    }
    JsGenerator {
        state, prog_id: Running, pc, scope, this_val, callee, strict, saved_args, saved_stack, saved_try_frames, pending_resume_kind,
        pending_resume_val, async_promise, async_queue, delegate, delegate_next, is_async_gen, awaiting, proto,
    }
    JsPromise { state, result, reactions, proto, props, handled }
    JsPromiseResolver { promise, is_reject, partner, called, proto }
    JsProxy { target, handler, unchecked }
    JsPrivateBrand { entries: ByObject, is_method_or_accessor, method, get, set }
    JsAutoAccessorFn { storage, is_setter, proto }
    JsSuperRef { receiver, proto }
    SlotExt { non_extensible, props, class }
    ClassExt { static_inits, instance_inits, is_derived, site: Site }
}

portable_fields! {
    Heap: save_state, load_state;
    saved { received, kept_for_modules, time_zone: Zone, kept, finalized, random_state, last_matches, has_htmldda, wait_resolvers, last_wait }
    not_saved {
        // Caches and counters
        zones, live_count, gc_threshold, total_collections, mark_stack, weak, kept_limit, gc_suspended,
        // The objects themselves, and what the new VM has already
        slots, free_list, boot_groups, resolver_props, alloc_realm_id,
        // What the host decides
        agent, can_block,
    }
}

struct Sparse;

impl Adapter<BTreeMap<u32, JsValue>> for Sparse {
    fn save(value: &BTreeMap<u32, JsValue>, w: &mut Writer) {
        value.iter().map(|(&i, &v)| (i, v)).collect::<Vec<_>>().save(w);
    }
    fn load(r: &mut Reader) -> Res<BTreeMap<u32, JsValue>> {
        Ok(Vec::<(u32, JsValue)>::load(r)?.into_iter().collect())
    }
}

struct ByObject;

impl Adapter<IdTable> for ByObject {
    fn save(value: &IdTable, w: &mut Writer) {
        value.entries().iter().map(|&(id, v)| (GcRef(id), v)).collect::<Vec<_>>().save(w);
    }
    fn load(r: &mut Reader) -> Res<IdTable> {
        let mut table = IdTable::default();
        Vec::<(GcRef, JsValue)>::load(r)?.into_iter().for_each(|(key, v)| table.set(key.0, v));
        Ok(table)
    }
}

struct BySymbol;

impl Adapter<IdTable> for BySymbol {
    fn save(value: &IdTable, w: &mut Writer) {
        value.entries().iter().map(|&(id, v)| (PropKey::Sym(id), v)).collect::<Vec<_>>().save(w);
    }
    fn load(r: &mut Reader) -> Res<IdTable> {
        let mut table = IdTable::default();
        for (key, v) in Vec::<(PropKey, JsValue)>::load(r)? {
            let PropKey::Sym(id) = key else { return damaged() };
            table.set(id, v);
        }
        Ok(table)
    }
}

struct Site;

impl Adapter<Option<(usize, usize)>> for Site {
    fn save(value: &Option<(usize, usize)>, w: &mut Writer) {
        w.byte(value.is_some() as u8);
        if let Some((program, position)) = value {
            Running::save(program, w);
            position.save(w);
        }
    }
    fn load(r: &mut Reader) -> Res<Option<(usize, usize)>> {
        Ok(if bool::load(r)? { Some((Program::load(r)?, usize::load(r)?)) } else { None })
    }
}

/// A time zone by name
struct Zone;

impl Adapter<Option<usize>> for Zone {
    fn save(value: &Option<usize>, w: &mut Writer) {
        value.map(|index| crate::time_data::ZONE_NAMES[index].0.to_string()).save(w);
    }
    fn load(r: &mut Reader) -> Res<Option<usize>> {
        let Some(name) = Option::<String>::load(r)? else { return Ok(None) };
        let index = crate::time_data::ZONE_NAMES.iter().position(|zone| zone.0 == name);
        index.map(Some).ok_or_else(|| format!("The snapshot needs the time zone {name}, which this version does not know"))
    }
}

impl Portable for JsEnv {
    fn save(&self, w: &mut Writer) {
        let JsEnv { parent, with_obj, env_kind, indirect, len, inline_names: _, inline_slots: _, inline_flags: _, spill_names: _, spill_slots: _, spill_flags: _ } = self;
        parent.save(w);
        with_obj.save(w);
        env_kind.save(w);
        indirect.save(w);
        w.number(*len as u64);
        for i in 0..*len {
            self.names()[i].save(w);
            self.slots()[i].save(w);
            self.flags()[i].save(w);
        }
    }

    fn load(r: &mut Reader) -> Res<Self> {
        let parent = Portable::load(r)?;
        let with_obj = Portable::load(r)?;
        let env_kind = Portable::load(r)?;
        let indirect = Portable::load(r)?;
        let (mut names, mut slots, mut flags) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..r.length()? {
            names.push(StrRef::load(r)?);
            slots.push(JsValue::load(r)?);
            flags.push(u8::load(r)?);
        }
        let mut env = JsEnv::new_with_flags(parent, &names, &flags);
        for (i, v) in slots.into_iter().enumerate() {
            env.set_slot(i, v);
        }
        Ok(JsEnv { with_obj, env_kind, indirect, ..env })
    }
}

impl Portable for JsFn {
    fn save(&self, w: &mut Writer) {
        let JsFn { prog_id, entry, body_offset, capture, fn_type, is_builtin, in_class_init, realm_id, name, length, proto, home_object, props } = self;
        w.program(*prog_id);
        if *prog_id >= FIRST_USER_PROGRAM {
            entry.save(w);
            body_offset.save(w);
        } else {
            match (*prog_id > 0).then(|| w.code.function_name(*prog_id, *entry)).flatten() {
                Some(path) => w.text(&path.to_string()),
                None => w.refuse("A function of the built-ins has no name"),
            }
        }
        capture.save(w);
        fn_type.save(w);
        is_builtin.save(w);
        in_class_init.save(w);
        realm_id.save(w);
        name.save(w);
        length.save(w);
        proto.save(w);
        home_object.save(w);
        props.save(w);
    }

    fn load(r: &mut Reader) -> Res<Self> {
        let prog_id = r.program()?;
        let mut expected = None;
        let (entry, body_offset) = if prog_id >= FIRST_USER_PROGRAM {
            (usize::load(r)?, usize::load(r)?)
        } else {
            let path = r.text()?;
            let code = r.code;
            let info = (prog_id > 0).then(|| code.function(prog_id, &path)).flatten()
                .ok_or_else(|| format!("The snapshot needs the function {path}, which changed since then"))?;
            expected = info.scope.map(|scope| (scope, path));
            (info.entry, info.body)
        };
        let capture = r.object()?;
        if let Some((scope, path)) = expected {
            r.captured.push((capture, prog_id, scope, path));
        }
        Ok(JsFn {
            prog_id, entry, body_offset, capture,
            fn_type: Portable::load(r)?,
            is_builtin: Portable::load(r)?,
            in_class_init: Portable::load(r)?,
            realm_id: Portable::load(r)?,
            name: Portable::load(r)?,
            length: Portable::load(r)?,
            proto: Portable::load(r)?,
            home_object: Portable::load(r)?,
            props: Portable::load(r)?,
        })
    }
}

impl Portable for crate::agents::Bytes {
    fn save(&self, w: &mut Writer) {
        if self.is_used_elsewhere() {
            w.refuse("The session shares memory with others, or waits for a change of shared memory");
        }
        w.byte(matches!(self, crate::agents::Bytes::Shared(_)) as u8);
        w.bytes(self);
    }
    fn load(r: &mut Reader) -> Res<Self> {
        let is_shared = bool::load(r)?;
        Ok(crate::agents::Bytes::new(r.bytes()?.to_vec(), is_shared))
    }
}

impl Portable for NativeFinalizer {
    fn save(&self, w: &mut Writer) {
        w.refuse("The session has a resource of the host");
    }
    fn load(_: &mut Reader) -> Res<Self> {
        damaged()
    }
}

// --- Putting them into the heap ---

impl Heap {
    /// Save an object.
    pub(crate) fn save_slot(&self, r: GcRef, w: &mut Writer) {
        let HeapSlot { obj, marked: _, boot: _, htmldda, ext } = &self.slots[r.0 as usize];
        htmldda.save(w);
        ext.save(w);
        match obj {
            Some(obj @ HeapObj::Generator(g)) if g.state == GEN_COMPLETED => {
                // It never runs again
                let positions = w.positions;
                obj.save(w);
                w.positions = positions;
            }
            Some(obj) => obj.save(w),
            None => w.refuse("Something refers to an object that is gone"),
        }
    }

    pub(crate) fn load_slot(&mut self, at: GcRef, r: &mut Reader) -> Res<()> {
        let htmldda = bool::load(r)?;
        let ext = Portable::load(r)?;
        let obj = Some(HeapObj::load(r)?);
        self.slots[at.0 as usize] = HeapSlot { obj, marked: false, boot: false, htmldda, ext };
        Ok(())
    }

    /// Make a place for an object that comes later.
    pub(crate) fn reserve(&mut self) -> GcRef {
        self.alloc(HeapObj::ProxyRevoker(GcRef(0)))
    }

    /// The kinds of objects that snapshots tell apart
    pub(crate) fn kind_of(&self, r: GcRef) -> u8 {
        self.slots[r.0 as usize].obj.as_ref().map_or(u8::MAX, HeapObj::tag)
    }

    /// Whatever does not only consist of properties, variables and entries. Of functions scripts can only change the prototype.
    pub(crate) fn save_changed_rest(&self, r: GcRef, w: &mut Writer) {
        self.is_extensible(r).save(w);
        self.slots[r.0 as usize].htmldda.save(w);
        self.proto_of(r).save(w);
        match self.get(r) {
            HeapObj::Env(_) => w.refuse("The surroundings of a scope of the built-ins changed"),
            HeapObj::Object(JsObject { proto: _, props: _, extensible: _, is_error, cls, primitive, mapped_args, module_ns }) => {
                is_error.save(w);
                cls.save(w);
                primitive.save(w);
                mapped_args.save(w);
                module_ns.save(w);
            }
            HeapObj::Array(JsArray { elements, sparse, proto: _, props: _, extensible: _ }) => {
                elements.save(w);
                sparse.save(w);
            }
            HeapObj::Fn(_) | HeapObj::NativeFn(_) | HeapObj::WeakMap(_) | HeapObj::PrivateBrand(_) => {}
            obj => obj.save(w),
        }
    }

    pub(crate) fn load_changed_rest(&mut self, at: GcRef, r: &mut Reader) -> Res<()> {
        if !bool::load(r)? && self.is_extensible(at) {
            self.prevent_extensions(at);
        }
        if bool::load(r)? {
            self.mark_htmldda(at);
        }
        let proto = Portable::load(r)?;
        self.set_proto(at, proto);
        match self.get_mut(at) {
            HeapObj::Env(_) => return damaged(),
            HeapObj::Object(o) => {
                o.is_error = Portable::load(r)?;
                o.cls = Portable::load(r)?;
                o.primitive = Portable::load(r)?;
                o.mapped_args = Portable::load(r)?;
                o.module_ns = Portable::load(r)?;
            }
            HeapObj::Array(a) => {
                a.elements = Portable::load(r)?;
                a.sparse = Portable::load(r)?;
            }
            HeapObj::Fn(_) | HeapObj::NativeFn(_) | HeapObj::WeakMap(_) | HeapObj::PrivateBrand(_) => {}
            _ => {
                let obj = HeapObj::load(r)?;
                let props = self.own_props(at).cloned();
                self.replace_obj(at, obj);
                if let (Some(old), Some(now)) = (props, self.own_props_mut(at)) {
                    *now = old;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn table_mut(&mut self, r: GcRef, key: JsValue) -> Option<(&mut IdTable, u32)> {
        match self.get_mut(r) {
            HeapObj::WeakMap(w) => w.place_mut(key),
            HeapObj::PrivateBrand(b) => key.as_obj().map(|k| (&mut b.entries, k.0)),
            _ => None,
        }
    }

    /// Maps find BigInts by their value, so they need all objects.
    pub(crate) fn finish_loading(&mut self) {
        for i in 0..self.slots.len() {
            let Some(obj @ (HeapObj::Map(_) | HeapObj::Set(_))) = &mut self.slots[i].obj else { continue };
            // Taken out, so that it can look at the other slots
            let mut obj = core::mem::replace(obj, HeapObj::ProxyRevoker(GcRef(0)));
            match &mut obj {
                HeapObj::Map(m) => m.entries.rebuild(|key| self.hash_value(key)),
                HeapObj::Set(s) => s.entries.rebuild(|key| self.hash_value(key)),
                _ => {}
            }
            self.slots[i].obj = Some(obj);
        }
    }

    /// Whether what a function captured has the variables that its code expects, up to the scopes from the start,
    /// or up to that of the program
    pub(crate) fn has_scopes(&self, mut at: GcRef, mut expected: Option<usize>, strings: &StringPool, code: &BuiltinCode, program: usize, check_all: bool) -> bool {
        while if check_all { expected.is_some() } else { !self.is_boot(at) } {
            let HeapObj::Env(env) = self.get(at) else { return false };
            let Some((parent, names)) = expected.and_then(|scope| code.scope(program, scope)) else { return false };
            let actual = env.names();
            // Those have no names that code refers to
            if names != ["?"] && (actual.len() < names.len() || names.iter().zip(actual).any(|(name, &s)| s.0 == u32::MAX || strings.get(s).to_rust_string() != *name)) {
                return false;
            }
            let Some(next) = env.parent else { return parent.is_none() };
            (at, expected) = (next, parent);
        }
        true
    }
}
