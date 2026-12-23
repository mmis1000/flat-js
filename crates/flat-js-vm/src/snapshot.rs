//! Deterministic binary snapshot & restore for `Vm`.
//!
//! Serializes the complete linear-memory VM state (bytecode, string pool, GC arena
//! slots, operand stack, call/try/callback frames, realm handles, and registers)
//! into a compact byte buffer that can be restored identically at any safepoint.

use crate::bigint::JsBigInt;
use crate::heap::{
    HeapObj, JsArray, JsArrayBuffer, JsBoundFn, JsEnv, JsFn, JsGenerator, JsIterKind, JsIterator,
    JsMap, JsNativeFn, JsObject, JsRegExp, JsSet, JsString, StringSlot, JsSuperRef, JsTypedArray, JsWeakMap,
    PropDesc, PropKey, PropKind, PropList, TypedArrayKind,
};
use crate::value::{GcRef, JsValue, StrRef};
use crate::vm::{ArrayCallbackFrame, CallFrame, FrameType, NativeContinuation, ResolveKind, TryFrame, TryState, Vm, VmError};

const MAGIC: [u8; 4] = *b"FJVM";
/// Bump on every layout change. Snapshots are only readable by the version that wrote them.
const VERSION: u32 = 4;

struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    fn new() -> Self {
        Self { buf: Vec::with_capacity(4096) }
    }
    fn u8(&mut self, v: u8) { self.buf.push(v); }
    fn bool(&mut self, v: bool) { self.u8(v as u8); }
    fn u16(&mut self, v: u16) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    fn u32(&mut self, v: u32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    fn i32(&mut self, v: i32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    fn u64(&mut self, v: u64) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    fn val(&mut self, v: JsValue) { self.u64(v.0); }
    fn opt_ref(&mut self, r: Option<GcRef>) {
        match r {
            Some(g) => { self.u8(1); self.u32(g.0); }
            None => self.u8(0),
        }
    }
    fn opt_str(&mut self, r: Option<StrRef>) {
        match r {
            Some(s) => { self.u8(1); self.u32(s.0); }
            None => self.u8(0),
        }
    }
    fn props(&mut self, props: &PropList) {
        self.u32(props.len() as u32);
        for (k, d) in props {
            match k {
                PropKey::Str(sr) => { self.u8(0); self.u32(sr.0); }
                PropKey::Sym(id) => { self.u8(1); self.u32(*id); }
            }
            self.bool(d.enumerable);
            self.bool(d.configurable);
            match d.kind {
                PropKind::Data { value, writable } => {
                    self.u8(0);
                    self.val(value);
                    self.bool(writable);
                }
                PropKind::Accessor { get, set } => {
                    self.u8(1);
                    self.opt_ref(get);
                    self.opt_ref(set);
                }
            }
        }
    }
    fn opt_props(&mut self, props: &Option<Box<PropList>>) {
        match props {
            Some(p) => { self.u8(1); self.props(p); }
            None => self.u8(0),
        }
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self { Self { data, pos: 0 } }
    fn take(&mut self, n: usize) -> Result<&'a [u8], VmError> {
        if self.pos + n > self.data.len() {
            return Err(VmError::SnapshotError);
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, VmError> { Ok(self.take(1)?[0]) }
    fn bool(&mut self) -> Result<bool, VmError> { Ok(self.u8()? != 0) }
    fn u16(&mut self) -> Result<u16, VmError> { Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap())) }
    fn u32(&mut self) -> Result<u32, VmError> { Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap())) }
    fn i32(&mut self) -> Result<i32, VmError> { Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap())) }
    fn u64(&mut self) -> Result<u64, VmError> { Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap())) }
    fn val(&mut self) -> Result<JsValue, VmError> { Ok(JsValue(self.u64()?)) }
    fn opt_ref(&mut self) -> Result<Option<GcRef>, VmError> {
        Ok(if self.u8()? != 0 { Some(GcRef(self.u32()?)) } else { None })
    }
    fn opt_str(&mut self) -> Result<Option<StrRef>, VmError> {
        Ok(if self.u8()? != 0 { Some(StrRef(self.u32()?)) } else { None })
    }
    fn props(&mut self) -> Result<PropList, VmError> {
        let len = self.u32()? as usize;
        let mut out = Vec::with_capacity(len);
        for _ in 0..len {
            let k = match self.u8()? {
                0 => PropKey::Str(StrRef(self.u32()?)),
                1 => PropKey::Sym(self.u32()?),
                _ => return Err(VmError::SnapshotError),
            };
            let enumerable = self.bool()?;
            let configurable = self.bool()?;
            let kind = match self.u8()? {
                0 => PropKind::Data { value: self.val()?, writable: self.bool()? },
                1 => PropKind::Accessor { get: self.opt_ref()?, set: self.opt_ref()? },
                _ => return Err(VmError::SnapshotError),
            };
            out.push((k, PropDesc { kind, enumerable, configurable }));
        }
        Ok(out)
    }
    fn opt_props(&mut self) -> Result<Option<Box<PropList>>, VmError> {
        Ok(if self.u8()? != 0 { Some(Box::new(self.props()?)) } else { None })
    }
}

impl Vm {
    /// Capture a compact binary snapshot of the entire VM state.
    pub fn snapshot(&mut self) -> Vec<u8> {
        // Reclaim dead objects first so snapshots stay minimal.
        self.collect_garbage();
        let mut w = Writer::new();
        w.buf.extend_from_slice(&MAGIC);
        w.u32(VERSION);

        // 1. Bytecode & literal pool
        w.u32(self.code_len as u32);
        for i in 0..self.code_len {
            w.i32(self.code[i]);
            w.bool(self.negative_zero[i]);
        }
        w.u32(self.pool.len() as u32);
        for &v in &self.pool {
            w.val(v);
        }

        // 2. Interned string pool
        let slots = self.strings.slots();
        w.u32(slots.len() as u32);
        for s in slots {
            match s {
                StringSlot::Free => w.u8(2),
                StringSlot::Text(JsString::Latin1(bytes)) => {
                    w.u8(0);
                    w.u32(bytes.len() as u32);
                    w.buf.extend_from_slice(bytes);
                }
                StringSlot::Text(JsString::Utf16(units)) => {
                    w.u8(1);
                    w.u32(units.len() as u32);
                    for &u in units {
                        w.u16(u);
                    }
                }
                // Not flattened: each piece of a long rope is a rope of nearly the same length.
                StringSlot::Rope { halves: (a, b), hash, len, depth, wide } => {
                    w.u8(3);
                    w.u32(a.0);
                    w.u32(b.0);
                    w.u64(hash);
                    w.u32(len);
                    w.u32(depth);
                    w.bool(wide);
                }
            }
        }

        // 3. Heap arena slots (preserving exact GcRef indices)
        let cap = self.heap.slot_capacity();
        w.u32(cap as u32);
        for i in 0..cap {
            match self.heap.get_opt(i) {
                None => w.u8(0),
                Some(HeapObj::Env(e)) => {
                    w.u8(1);
                    w.opt_ref(e.parent);
                    w.opt_ref(e.with_obj);
                    w.u8(e.env_kind);
                    let len = e.len();
                    w.u32(len as u32);
                    for j in 0..len {
                        w.u32(e.names()[j].0);
                        w.val(e.slots()[j]);
                        w.u8(e.flags()[j]);
                    }
                }
                Some(HeapObj::Object(o)) => {
                    w.u8(2);
                    w.opt_ref(o.proto);
                    w.bool(o.extensible);
                    w.bool(o.is_error);
                    w.u8(o.cls);
                    match o.primitive {
                        Some(pv) => { w.u8(1); w.val(pv); }
                        None => w.u8(0),
                    }
                    match &o.mapped_args {
                        Some(ma) => {
                            w.u8(1);
                            w.u32(ma.0 .0);
                            w.u32(ma.1.len() as u32);
                            for &(pk, slot) in &ma.1 {
                                match pk {
                                    crate::heap::PropKey::Str(sr) => { w.u8(0); w.u32(sr.0); }
                                    crate::heap::PropKey::Sym(id) => { w.u8(1); w.u32(id); }
                                }
                                w.u32(slot as u32);
                            }
                        }
                        None => w.u8(0),
                    }
                    w.props(&o.props);
                }
                Some(HeapObj::Array(a)) => {
                    w.u8(3);
                    w.opt_ref(a.proto);
                    w.u32(a.elements.len() as u32);
                    for &el in &a.elements { w.val(el); }
                    w.opt_props(&a.props);
                }
                Some(HeapObj::Fn(f)) => {
                    w.u8(4);
                    w.u32(f.prog_id as u32);
                    w.u32(f.entry as u32);
                    w.u32(f.body_offset as u32);
                    w.u32(f.capture.0);
                    w.u8(f.fn_type);
                    w.u8(f.is_builtin as u8);
                    w.u8(f.in_class_init as u8);
                    w.u32(f.name.0);
                    w.u32(f.length);
                    w.opt_ref(f.proto);
                    w.opt_ref(f.home_object);
                    w.opt_props(&f.props);
                }
                Some(HeapObj::NativeFn(nf)) => {
                    w.u8(5);
                    w.u16(nf.id);
                    w.u32(nf.name.0);
                    w.u32(nf.length);
                    w.opt_ref(nf.proto);
                    w.opt_props(&nf.props);
                    w.opt_ref(nf.fallback);
                    w.u16(nf.fb_mode);
                }
                Some(HeapObj::Map(m)) => {
                    w.u8(6);
                    w.opt_ref(m.proto);
                    w.u32(m.entries.len() as u32);
                    for &(k, v) in &m.entries { w.val(k); w.val(v); }
                    w.opt_props(&m.props);
                    w.u32(m.dead as u32);
                    w.u32(m.iters as u32);
                }
                Some(HeapObj::Set(s)) => {
                    w.u8(7);
                    w.opt_ref(s.proto);
                    w.u32(s.entries.len() as u32);
                    for &v in &s.entries { w.val(v); }
                    w.opt_props(&s.props);
                    w.u32(s.dead as u32);
                    w.u32(s.iters as u32);
                }
                Some(HeapObj::WeakMap(wm)) => {
                    w.u8(8);
                    w.opt_ref(wm.proto);
                    w.u32(wm.entries.len() as u32);
                    for &(k, v) in &wm.entries { w.u32(k.0); w.val(v); }
                    w.u32(wm.sym_entries.len() as u32);
                    for &(k, v) in &wm.sym_entries { w.u32(k); w.val(v); }
                    w.opt_props(&wm.props);
                }
                Some(HeapObj::ArrayBuffer(ab)) => {
                    w.u8(9);
                    w.opt_ref(ab.proto);
                    w.u8(ab.detached as u8);
                    w.u8(ab.shared as u8);
                    w.u8(ab.max_byte_length.is_some() as u8);
                    if let Some(m) = ab.max_byte_length {
                        w.u32(m as u32);
                    }
                    w.u32(ab.data.len() as u32);
                    w.buf.extend_from_slice(&ab.data);
                }
                Some(HeapObj::TypedArray(ta)) => {
                    w.u8(10);
                    w.u32(ta.buffer.0);
                    w.u8(ta.kind as u8);
                    w.u32(ta.byte_offset as u32);
                    w.u32(ta.length as u32);
                    w.u8(ta.length_tracking as u8);
                    w.opt_ref(ta.proto);
                    w.opt_props(&ta.props);
                }
                Some(HeapObj::Iterator(it)) => {
                    w.u8(11);
                    w.u32(it.index as u32);
                    w.bool(it.done);
                    w.opt_ref(it.proto);
                    match &it.kind {
                        JsIterKind::Keys(target_opt, ks) => {
                            w.u8(0);
                            w.opt_ref(*target_opt);
                            w.u32(ks.len() as u32);
                            for &k in ks { w.u32(k.0); }
                        }
                        JsIterKind::Array(r) => { w.u8(1); w.u32(r.0); }
                        JsIterKind::String(s) => { w.u8(2); w.u32(s.0); }
                        JsIterKind::Map(r) => { w.u8(3); w.u32(r.0); }
                        JsIterKind::Set(r) => { w.u8(4); w.u32(r.0); }
                        JsIterKind::ArrayKeys(r) => { w.u8(5); w.u32(r.0); }
                        JsIterKind::ArrayEntries(r) => { w.u8(6); w.u32(r.0); }
                        JsIterKind::MapKeys(r) => { w.u8(7); w.u32(r.0); }
                        JsIterKind::MapValues(r) => { w.u8(8); w.u32(r.0); }
                        JsIterKind::Custom(r, nf) => { w.u8(9); w.u32(r.0); w.val(*nf); }
                        JsIterKind::SetEntries(r) => { w.u8(11); w.u32(r.0); }
                    }
                }
                Some(HeapObj::Generator(g)) => {
                    w.u8(15);
                    w.u8(g.state);
                    w.u32(g.prog_id as u32);
                    w.u32(g.pc as u32);
                    w.u32(g.scope.0);
                    w.val(g.this_val);
                    w.val(g.callee);
                    w.bool(g.strict);
                    w.u32(g.saved_args.len() as u32);
                    for &v in &g.saved_args { w.val(v); }
                    w.u32(g.saved_stack.len() as u32);
                    for &v in &g.saved_stack { w.val(v); }
                    w.u8(g.pending_resume_kind);
                    w.val(g.pending_resume_val);
                    w.opt_ref(g.proto);
                }
                Some(HeapObj::RegExp(re)) => {
                    w.u8(16);
                    w.u32(re.source.0);
                    w.u32(re.flags.0);
                    let (last_index, writable) = re.last_index();
                    w.val(last_index);
                    w.bool(writable);
                    w.opt_ref(re.proto);
                }
                Some(HeapObj::Promise(_))
                | Some(HeapObj::PromiseResolver(_))
                | Some(HeapObj::Proxy(_))
                | Some(HeapObj::ProxyRevoker(_))
                | Some(HeapObj::PrivateBrand(_))
                | Some(HeapObj::AutoAccessorFn(_))
                | Some(HeapObj::DecoratorList(_))
                | Some(HeapObj::DataView(_)) => w.u8(0),
                Some(HeapObj::SuperRef(sr)) => {
                    w.u8(12);
                    w.val(sr.receiver);
                    w.opt_ref(sr.proto);
                }
                Some(HeapObj::BigInt(bi)) => {
                    w.u8(13);
                    w.bool(bi.neg);
                    w.u32(bi.limbs.len() as u32);
                    for &l in &bi.limbs { w.u32(l); }
                }
                Some(HeapObj::BoundFn(bf)) => {
                    w.u8(14);
                    w.u32(bf.target.0);
                    w.val(bf.bound_this);
                    w.u32(bf.bound_args.len() as u32);
                    for &a in &bf.bound_args { w.val(a); }
                    w.opt_ref(bf.proto);
                    w.opt_props(&bf.props);
                }
                Some(HeapObj::Native(_)) => w.u8(0),
            }
        }

        // 4. Execution state, stack, and frames
        w.u32(self.root_env.0);
        w.u32(self.scope.0);
        w.u32(self.pc as u32);
        w.u32(self.sp as u32);
        for i in 0..self.sp { w.val(self.stack[i]); }
        w.u32(self.arg_base as u32);
        w.u32(self.arg_count as u32);
        w.bool(self.is_top_level);
        w.val(self.this_val);
        w.val(self.callee);
        w.u8(self.invoke_type);
        w.bool(self.strict);
        w.u32(self.try_base as u32);
        w.val(self.eval_result);

        w.u32(self.frames.len() as u32);
        for f in &self.frames {
            match f.kind {
                FrameType::Normal => { w.u8(0); w.u32(0); }
                FrameType::TopLevel => { w.u8(1); w.u32(0); }
                FrameType::NativeContinuation(idx) => { w.u8(2); w.u32(idx as u32); }
                FrameType::CompileSetProto(p) => { w.u8(3); w.u32(p.0); }
                FrameType::DerivedClassInit { proto, ctor, bind_this } => {
                    w.u8(4);
                    w.opt_ref(proto);
                    w.opt_ref(ctor);
                    w.u8(if bind_this { 1 } else { 0 });
                }
                FrameType::ModuleEval(mid) => { w.u8(5); w.u32(mid); }
                FrameType::ProxyConstructCheck => { w.u8(6); }
                FrameType::OverrideReturn(v) => { w.u8(7); w.val(v); }
                FrameType::TypeofResult => w.u8(8),
                FrameType::WrapCustomIter => w.u8(9),
                FrameType::PromiseExecutor(p, reject) => { w.u8(11); w.u32(p.0); w.u32(reject.0); }
            }
            w.u32(f.prog_id as u32);
            w.u32(f.pc as u32);
            w.u32(f.scope.0);
            w.u32(f.arg_base as u32);
            w.u32(f.arg_count as u32);
            w.u32(f.ret_dst as u32);
            w.bool(f.is_top_level);
            w.val(f.this_val);
            w.val(f.callee);
            w.u8(f.invoke_type);
            w.bool(f.strict);
            w.u32(f.try_base as u32);
        }

        w.u32(self.try_frames.len() as u32);
        for tf in &self.try_frames {
            w.u32(tf.saved_scope.0);
            w.u32(tf.saved_sp as u32);
            w.u8(tf.state as u8);
            w.u8(tf.resolve_kind as u8);
            w.val(tf.value);
            w.u32(tf.exit_addr as u32);
            w.i32(tf.catch_addr);
            w.i32(tf.finally_addr);
            w.opt_str(tf.catch_var);
            w.u32(tf.break_addr as u32);
            w.i32(tf.break_depth);
            w.val(tf.saved_eval_result);
        }

        w.u32(self.continuations.len() as u32);
        for cont in &self.continuations {
            match cont {
                NativeContinuation::ArrayCallback(cf) => {
                    w.u8(0);
                    w.u16(cf.builtin_id);
                    w.u32(cf.array_ref.0);
                    w.u32(cf.callback.0);
                    w.val(cf.this_arg);
                    w.u32(cf.index as u32);
                    w.u32(cf.len as u32);
                    w.opt_ref(cf.result_arr);
                    w.val(cf.acc);
                    w.u32(cf.ret_dst as u32);
                    w.u32(cf.caller_pc as u32);
                    w.u32(cf.caller_scope.0);
                    w.u32(cf.caller_arg_base as u32);
                    w.u32(cf.caller_arg_count as u32);
                    w.bool(cf.caller_is_top_level);
                    w.val(cf.caller_this_val);
                    w.val(cf.caller_callee);
                    w.u8(cf.caller_invoke_type);
                    w.bool(cf.caller_strict);
                    w.u32(cf.caller_try_base as u32);
                }
                _ => {
                    w.u8(1);
                }
            }
        }

        w.u32(self.prog_id as u32);
        w.u64(self.heap.random_state);
        let extra = self.heap.extra_state();
        w.u32(extra.len() as u32);
        for (r, extensible, props) in &extra {
            w.u32(r.0);
            w.bool(*extensible);
            w.props(props);
        }
        w.buf
    }

    /// Restore a VM from a binary snapshot produced by `Vm::snapshot`.
    pub fn restore(bytes: &[u8]) -> Result<Self, VmError> {
        let mut r = Reader::new(bytes);
        if r.take(4)? != MAGIC || r.u32()? != VERSION {
            return Err(VmError::SnapshotError);
        }

        let mut vm = Vm::new();

        // 1. Bytecode & pool
        let code_len = r.u32()? as usize;
        vm.code_len = code_len;
        if code_len > vm.code.len() {
            vm.code.resize(code_len, 0);
            vm.negative_zero.resize(code_len, false);
        }
        for i in 0..code_len {
            vm.code[i] = r.i32()?;
            vm.negative_zero[i] = r.bool()?;
        }
        let pool_len = r.u32()? as usize;
        vm.pool.clear();
        vm.pool.reserve(pool_len);
        for _ in 0..pool_len {
            vm.pool.push(r.val()?);
        }
        vm.pool_refs = vm.pool.iter().copied().filter(|v| v.is_str() || v.as_gc_ref().is_some()).collect();

        // 2. String pool (replace in exact index order)
        let str_len = r.u32()? as usize;
        vm.strings.clear();
        for _ in 0..str_len {
            match r.u8()? {
                0 => {
                    let n = r.u32()? as usize;
                    vm.strings.push_slot(StringSlot::Text(JsString::Latin1(r.take(n)?.to_vec())));
                }
                1 => {
                    let n = r.u32()? as usize;
                    let mut units = Vec::with_capacity(n);
                    for _ in 0..n { units.push(r.u16()?); }
                    vm.strings.push_slot(StringSlot::Text(JsString::Utf16(units)));
                }
                2 => vm.strings.push_slot(StringSlot::Free),
                3 => {
                    let halves = (StrRef(r.u32()?), StrRef(r.u32()?));
                    let hash = r.u64()?;
                    let (len, depth, wide) = (r.u32()?, r.u32()?, r.bool()?);
                    vm.strings.push_slot(StringSlot::Rope { halves, hash, len, depth, wide });
                }
                _ => return Err(VmError::SnapshotError),
            }
        }
        if !vm.strings.ropes_are_valid() {
            return Err(VmError::SnapshotError);
        }

        // 3. Heap arena slots
        vm.heap.reset();
        let cap = r.u32()? as usize;
        for _ in 0..cap {
            let obj = match r.u8()? {
                0 => None,
                1 => {
                    let parent = r.opt_ref()?;
                    let with_obj = r.opt_ref()?;
                    let env_kind = r.u8()?;
                    let len = r.u32()? as usize;
                    let mut names = Vec::with_capacity(len);
                    let mut vals = Vec::with_capacity(len);
                    let mut flags = Vec::with_capacity(len);
                    for _ in 0..len {
                        names.push(StrRef(r.u32()?));
                        vals.push(r.val()?);
                        flags.push(r.u8()?);
                    }
                    let mut env = JsEnv::new_with_flags(parent, &names, &flags);
                    env.with_obj = with_obj;
                    env.env_kind = env_kind;
                    for (j, v) in vals.into_iter().enumerate() {
                        env.set_slot(j, v);
                    }
                    Some(HeapObj::Env(env))
                }
                2 => {
                    let proto = r.opt_ref()?;
                    let extensible = r.bool()?;
                    let is_error = r.bool()?;
                    let cls = r.u8()?;
                    let primitive = if r.u8()? != 0 { Some(r.val()?) } else { None };
                    let mapped_args = if r.u8()? != 0 {
                        let env = GcRef(r.u32()?);
                        let n = r.u32()? as usize;
                        let mut map = Vec::with_capacity(n);
                        for _ in 0..n {
                            let pk = if r.u8()? == 0 {
                                crate::heap::PropKey::Str(StrRef(r.u32()?))
                            } else {
                                crate::heap::PropKey::Sym(r.u32()?)
                            };
                            let slot = r.u32()? as usize;
                            map.push((pk, slot));
                        }
                        Some(Box::new((env, map)))
                    } else {
                        None
                    };
                    let props = r.props()?;
                    Some(HeapObj::Object(JsObject { proto, props, extensible, is_error, cls, primitive, mapped_args, module_ns: None }))
                }
                3 => {
                    let proto = r.opt_ref()?;
                    let len = r.u32()? as usize;
                    let mut elements = Vec::with_capacity(len);
                    for _ in 0..len { elements.push(r.val()?); }
                    let props = r.opt_props()?;
                    Some(HeapObj::Array(JsArray { elements, proto, props, extensible: true }))
                }
                4 => Some(HeapObj::Fn(JsFn {
                    prog_id: r.u32()? as usize,
                    entry: r.u32()? as usize,
                    body_offset: r.u32()? as usize,
                    capture: GcRef(r.u32()?),
                    fn_type: r.u8()?,
                    is_builtin: r.u8()? != 0,
                    in_class_init: r.u8()? != 0,
                    realm_id: 0,
                    name: StrRef(r.u32()?),
                    length: r.u32()?,
                    proto: r.opt_ref()?,
                    home_object: r.opt_ref()?,
                    props: r.opt_props()?,
                })),
                5 => Some(HeapObj::NativeFn(JsNativeFn {
                    id: r.u16()?,
                    realm_id: 0,
                    name: StrRef(r.u32()?),
                    length: r.u32()?,
                    proto: r.opt_ref()?,
                    props: r.opt_props()?,
                    fallback: r.opt_ref()?,
                    fb_mode: r.u16()?,
                })),
                6 => {
                    let proto = r.opt_ref()?;
                    let len = r.u32()? as usize;
                    let mut entries = Vec::with_capacity(len);
                    for _ in 0..len { entries.push((r.val()?, r.val()?)); }
                    let props = r.opt_props()?;
                    Some(HeapObj::Map(JsMap { entries, proto, props, dead: r.u32()? as usize, iters: r.u32()? as usize }))
                }
                7 => {
                    let proto = r.opt_ref()?;
                    let len = r.u32()? as usize;
                    let mut entries = Vec::with_capacity(len);
                    for _ in 0..len { entries.push(r.val()?); }
                    let props = r.opt_props()?;
                    Some(HeapObj::Set(JsSet { entries, proto, props, dead: r.u32()? as usize, iters: r.u32()? as usize }))
                }
                8 => {
                    let proto = r.opt_ref()?;
                    let len = r.u32()? as usize;
                    let mut entries = Vec::with_capacity(len);
                    for _ in 0..len { entries.push((GcRef(r.u32()?), r.val()?)); }
                    let slen = r.u32()? as usize;
                    let mut sym_entries = Vec::with_capacity(slen);
                    for _ in 0..slen { sym_entries.push((r.u32()?, r.val()?)); }
                    let props = r.opt_props()?;
                    Some(HeapObj::WeakMap(JsWeakMap { entries, sym_entries, proto, props }))
                }
                9 => {
                    let proto = r.opt_ref()?;
                    let detached = r.u8()? != 0;
                    let shared = r.u8()? != 0;
                    let has_max = r.u8()? != 0;
                    let max_byte_length = if has_max { Some(r.u32()? as usize) } else { None };
                    let len = r.u32()? as usize;
                    let data = r.take(len)?.to_vec();
                    Some(HeapObj::ArrayBuffer(JsArrayBuffer { data, max_byte_length, shared, detached, proto }))
                }
                10 => {
                    let buffer = GcRef(r.u32()?);
                    let kind = match r.u8()? {
                        0 => TypedArrayKind::Int8,
                        1 => TypedArrayKind::Uint8,
                        2 => TypedArrayKind::Uint8Clamped,
                        3 => TypedArrayKind::Int16,
                        4 => TypedArrayKind::Uint16,
                        5 => TypedArrayKind::Int32,
                        6 => TypedArrayKind::Uint32,
                        7 => TypedArrayKind::Float32,
                        8 => TypedArrayKind::Float64,
                        9 => TypedArrayKind::BigInt64,
                        10 => TypedArrayKind::BigUint64,
                        _ => return Err(VmError::SnapshotError),
                    };
                    let byte_offset = r.u32()? as usize;
                    let length = r.u32()? as usize;
                    let length_tracking = r.u8()? != 0;
                    let proto = r.opt_ref()?;
                    let props = r.opt_props()?;
                    Some(HeapObj::TypedArray(JsTypedArray { buffer, kind, byte_offset, length, length_tracking, proto, props }))
                }
                11 => {
                    let index = r.u32()? as usize;
                    let done = r.bool()?;
                    let proto = r.opt_ref()?;
                    let kind = match r.u8()? {
                        0 => {
                            let target_opt = r.opt_ref()?;
                            let len = r.u32()? as usize;
                            let mut ks = Vec::with_capacity(len);
                            for _ in 0..len { ks.push(StrRef(r.u32()?)); }
                            JsIterKind::Keys(target_opt, ks)
                        }
                        1 => JsIterKind::Array(GcRef(r.u32()?)),
                        2 => JsIterKind::String(StrRef(r.u32()?)),
                        3 => JsIterKind::Map(GcRef(r.u32()?)),
                        4 => JsIterKind::Set(GcRef(r.u32()?)),
                        5 => JsIterKind::ArrayKeys(GcRef(r.u32()?)),
                        6 => JsIterKind::ArrayEntries(GcRef(r.u32()?)),
                        7 => JsIterKind::MapKeys(GcRef(r.u32()?)),
                        8 => JsIterKind::MapValues(GcRef(r.u32()?)),
                        9 => JsIterKind::Custom(GcRef(r.u32()?), r.val()?),
                        11 => JsIterKind::SetEntries(GcRef(r.u32()?)),
                        _ => return Err(VmError::SnapshotError),
                    };
                    Some(HeapObj::Iterator(JsIterator { kind, index, done, proto }))
                }
                15 => {
                    let state = r.u8()?;
                    let prog_id = r.u32()? as usize;
                    let pc = r.u32()? as usize;
                    let scope = GcRef(r.u32()?);
                    let this_val = r.val()?;
                    let callee = r.val()?;
                    let strict = r.bool()?;
                    let alen = r.u32()? as usize;
                    let mut saved_args = Vec::with_capacity(alen);
                    for _ in 0..alen { saved_args.push(r.val()?); }
                    let slen = r.u32()? as usize;
                    let mut saved_stack = Vec::with_capacity(slen);
                    for _ in 0..slen { saved_stack.push(r.val()?); }
                    let pending_resume_kind = r.u8()?;
                    let pending_resume_val = r.val()?;
                    let proto = r.opt_ref()?;
                    Some(HeapObj::Generator(JsGenerator {
                        state, prog_id, pc, scope, this_val, callee, strict,
                        saved_args, saved_stack, saved_try_frames: Vec::new(),
                        pending_resume_kind, pending_resume_val,
                        async_promise: None, async_queue: Vec::new(), delegate: None, delegate_next: None, is_async_gen: false, awaiting_ys_kind: 0, proto,
                    }))
                }
                16 => {
                    let src = StrRef(r.u32()?);
                    let flg = StrRef(r.u32()?);
                    let (last_index, writable) = (r.val()?, r.bool()?);
                    let proto = r.opt_ref()?;
                    let s_str = vm.strings.get(src).to_utf16();
                    let f_str = vm.strings.get(flg).to_rust_string();
                    let mut re = JsRegExp::compile(&s_str, &f_str, &mut vm.strings, proto)
                        .map_err(|_| VmError::SnapshotError)?;
                    re.set_last_index(last_index, Some(writable));
                    Some(HeapObj::RegExp(re))
                }
                12 => Some(HeapObj::SuperRef(JsSuperRef {
                    receiver: r.val()?,
                    proto: r.opt_ref()?,
                })),
                13 => {
                    let neg = r.bool()?;
                    let len = r.u32()? as usize;
                    let mut limbs = Vec::with_capacity(len);
                    for _ in 0..len { limbs.push(r.u32()?); }
                    Some(HeapObj::BigInt(JsBigInt { neg, limbs }))
                }
                14 => {
                    let target = GcRef(r.u32()?);
                    let bound_this = r.val()?;
                    let len = r.u32()? as usize;
                    let mut bound_args = Vec::with_capacity(len);
                    for _ in 0..len { bound_args.push(r.val()?); }
                    let proto = r.opt_ref()?;
                    let props = r.opt_props()?;
                    Some(HeapObj::BoundFn(JsBoundFn { target, bound_this, bound_args, proto, props }))
                }
                _ => return Err(VmError::SnapshotError),
            };
            vm.heap.alloc_at_raw(obj);
        }

        // 4. Execution state
        vm.root_env = GcRef(r.u32()?);
        vm.scope = GcRef(r.u32()?);
        vm.pc = r.u32()? as usize;
        vm.sp = r.u32()? as usize;
        if vm.sp > vm.stack.len() {
            vm.stack.resize(vm.sp.next_power_of_two(), JsValue::UNDEFINED);
        }
        for i in 0..vm.sp { vm.stack[i] = r.val()?; }
        vm.arg_base = r.u32()? as usize;
        vm.arg_count = r.u32()? as usize;
        vm.is_top_level = r.bool()?;
        vm.this_val = r.val()?;
        vm.callee = r.val()?;
        vm.invoke_type = r.u8()?;
        vm.strict = r.bool()?;
        vm.try_base = r.u32()? as usize;
        vm.eval_result = r.val()?;

        let flen = r.u32()? as usize;
        vm.frames.clear();
        for _ in 0..flen {
            let fkind_tag = r.u8()?;
            let kind = match fkind_tag {
                0 => { let _ = r.u32()?; FrameType::Normal }
                1 => { let _ = r.u32()?; FrameType::TopLevel }
                2 => FrameType::NativeContinuation(r.u32()? as usize),
                3 => FrameType::CompileSetProto(GcRef(r.u32()?)),
                4 => {
                    let proto = r.opt_ref()?;
                    let ctor = r.opt_ref()?;
                    let bind_this = r.u8()? != 0;
                    FrameType::DerivedClassInit { proto, ctor, bind_this }
                }
                5 => FrameType::ModuleEval(r.u32()?),
                6 => FrameType::ProxyConstructCheck,
                7 => FrameType::OverrideReturn(r.val()?),
                8 => FrameType::TypeofResult,
                9 => FrameType::WrapCustomIter,
                11 => FrameType::PromiseExecutor(GcRef(r.u32()?), GcRef(r.u32()?)),
                _ => return Err(VmError::SnapshotError),
            };
            vm.frames.push(CallFrame {
                kind,
                prog_id: r.u32()? as usize,
                pc: r.u32()? as usize,
                scope: GcRef(r.u32()?),
                arg_base: r.u32()? as usize,
                arg_count: r.u32()? as usize,
                ret_dst: r.u32()? as usize,
                restore_sp: 0,
                is_top_level: r.bool()?,
                is_eval: false,
                saved_eval_result: JsValue::UNDEFINED,
                this_val: r.val()?,
                callee: r.val()?,
                invoke_type: r.u8()?,
                strict: r.bool()?,
                try_base: r.u32()? as usize,
                realm_id: 0,
            });
        }

        let tlen = r.u32()? as usize;
        vm.try_frames.clear();
        for _ in 0..tlen {
            let saved_scope = GcRef(r.u32()?);
            let saved_sp = r.u32()? as usize;
            let state = match r.u8()? {
                0 => TryState::Try,
                1 => TryState::Catch,
                2 => TryState::Finally,
                _ => return Err(VmError::SnapshotError),
            };
            let resolve_kind = match r.u8()? {
                0 => ResolveKind::Normal,
                1 => ResolveKind::Throw,
                2 => ResolveKind::Return,
                3 => ResolveKind::Break,
                _ => return Err(VmError::SnapshotError),
            };
            vm.try_frames.push(TryFrame {
                saved_scope,
                saved_sp,
                state,
                resolve_kind,
                value: r.val()?,
                exit_addr: r.u32()? as usize,
                catch_addr: r.i32()?,
                finally_addr: r.i32()?,
                catch_var: r.opt_str()?,
                break_addr: r.u32()? as usize,
                break_depth: r.i32()?,
                saved_eval_result: r.val()?,
                disposables_id: 0,
                awaiting_disposal: false,
            });
        }

        let clen = r.u32()? as usize;
        vm.continuations.clear();
        for _ in 0..clen {
            let tag = r.u8()?;
            match tag {
                0 => {
                    vm.continuations.push(NativeContinuation::ArrayCallback(ArrayCallbackFrame {
                        builtin_id: r.u16()?,
                        array_ref: GcRef(r.u32()?),
                        callback: GcRef(r.u32()?),
                        this_arg: r.val()?,
                        index: r.u32()? as usize,
                        len: r.u32()? as usize,
                        result_arr: r.opt_ref()?,
                        acc: r.val()?,
                        ret_dst: r.u32()? as usize,
                        caller_pc: r.u32()? as usize,
                        caller_scope: GcRef(r.u32()?),
                        caller_arg_base: r.u32()? as usize,
                        caller_arg_count: r.u32()? as usize,
                        caller_is_top_level: r.bool()?,
                        caller_this_val: r.val()?,
                        caller_callee: r.val()?,
                        caller_invoke_type: r.u8()?,
                        caller_strict: r.bool()?,
                        caller_try_base: r.u32()? as usize,
                    }));
                }
                _ => return Err(VmError::SnapshotError),
            }
        }

        vm.prog_id = r.u32()? as usize;
        vm.heap.random_state = r.u64()?;
        for _ in 0..r.u32()? {
            let obj = GcRef(r.u32()?);
            if obj.0 as usize >= vm.heap.slots.len() || vm.heap.slots[obj.0 as usize].obj_is_none() {
                return Err(VmError::SnapshotError);
            }
            let extensible = r.bool()?;
            let props = r.props()?;
            vm.heap.restore_extra_state(obj, extensible, props);
        }
        Ok(vm)
    }
}
