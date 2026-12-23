//! Debugger protocol introspection and non-destructive REPL evaluation for `flat-js-vm`.
//!
//! Exports JSON snapshots over the VM's `io_buf` so hosts (such as the web demo)
//! can render call stacks, inspect lexical scopes & objects lazily, and evaluate
//! expressions inside any paused frame's lexical environment without disturbing
//! the suspended execution state.

use std::collections::VecDeque;
use std::fmt::Write as _;

use crate::heap::{HeapObj, PropKey, PropKind, ENV_GLOBAL};
use crate::value::{GcRef, JsValue, StrRef};
use crate::vm::{
    CallFrame, FrameType, GenCallerFrame, Microtask, NativeContinuation, PendingHostCall,
    TryFrame, Vm, VmError, INVOKE_APPLY,
};

/// Saved live execution state while a debugger REPL expression executes.
pub(crate) struct DebugSavedState {
    pub prog_id: usize,
    pub pc: usize,
    pub scope: GcRef,
    pub sp: usize,
    pub arg_base: usize,
    pub arg_count: usize,
    pub is_top_level: bool,
    pub is_eval: bool,
    pub next_eval_is_script: bool,
    pub is_script_eval: bool,
    pub this_val: JsValue,
    pub callee: JsValue,
    pub invoke_type: u8,
    pub strict: bool,
    pub try_base: usize,
    pub eval_result: JsValue,
    pub last_result: JsValue,
    pub last_error: JsValue,
    pub frames: Vec<CallFrame>,
    pub try_frames: Vec<TryFrame>,
    pub continuations: Vec<NativeContinuation>,
    pub gen_callers: Vec<GenCallerFrame>,
    pub microtasks: VecDeque<Microtask>,
    pub pending_host_call: Option<PendingHostCall>,
    pub new_target: JsValue,
    pub pending_new_target: Option<JsValue>,
    pub cur_realm_id: u16,
    pub debug_enabled: bool,
}

fn push_json_escaped(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

struct LogicalFrameInfo {
    stack_index: usize,
    prog_id: usize,
    pc: usize,
    scope: GcRef,
    callee: JsValue,
    is_top_level: bool,
    active: bool,
}

impl Vm {
    pub fn set_debug_enabled(&mut self, enabled: bool) {
        self.debug_enabled = enabled;
    }

    pub fn debug_enabled(&self) -> bool {
        self.debug_enabled
    }

    pub fn current_prog_id(&self) -> usize {
        self.prog_id
    }

    pub fn current_pc(&self) -> usize {
        self.pc
    }

    pub fn frame_count(&self) -> usize {
        1 + self
            .frames
            .iter()
            .filter(|f| !matches!(f.kind, FrameType::NativeContinuation(_)))
            .count()
    }

    #[inline]
    fn str_utf8(&self, sr: StrRef) -> String {
        self.strings.get(sr).to_rust_string()
    }

    fn collect_logical_frames(&self) -> Vec<LogicalFrameInfo> {
        let mut out = Vec::new();
        out.push(LogicalFrameInfo {
            stack_index: self.frames.len(),
            prog_id: self.prog_id,
            pc: self.pc,
            scope: self.scope,
            callee: self.callee,
            is_top_level: self.is_top_level,
            active: true,
        });
        for (i, f) in self.frames.iter().enumerate().rev() {
            if matches!(f.kind, FrameType::NativeContinuation(_)) {
                continue;
            }
            let parked_pc = if f.pc > 0 && f.pc != usize::MAX { f.pc - 1 } else { 0 };
            out.push(LogicalFrameInfo {
                stack_index: i,
                prog_id: f.prog_id,
                pc: parked_pc,
                scope: f.scope,
                callee: f.callee,
                is_top_level: f.is_top_level,
                active: false,
            });
        }
        out
    }

    fn debug_callee_name(&self, callee: JsValue, is_top_level: bool) -> String {
        if is_top_level {
            return "entry".to_string();
        }
        if let Some(r) = callee.as_obj() {
            match self.heap.get(r) {
                HeapObj::Fn(f) => {
                    let s = self.str_utf8(f.name);
                    if !s.is_empty() {
                        return s;
                    }
                }
                HeapObj::NativeFn(nf) => {
                    let s = self.str_utf8(nf.name);
                    if !s.is_empty() {
                        return s;
                    }
                }
                HeapObj::BoundFn(_) => return "bound".to_string(),
                _ => {}
            }
        }
        "anonymous".to_string()
    }

    fn write_value_descriptor_json(&self, out: &mut String, val: JsValue) {
        if val.is_empty() {
            out.push_str("\"type\":\"uninitialized\",\"preview\":\"<uninitialized>\",\"uninitialized\":true,\"expandable\":false,\"refId\":null");
            return;
        }
        if val.is_undefined() {
            out.push_str("\"type\":\"undefined\",\"preview\":\"undefined\",\"uninitialized\":false,\"expandable\":false,\"refId\":null");
            return;
        }
        if val.is_null() {
            out.push_str("\"type\":\"object\",\"preview\":\"null\",\"uninitialized\":false,\"expandable\":false,\"refId\":null");
            return;
        }
        if val.is_bool() {
            let p = if val.as_bool_unchecked() { "true" } else { "false" };
            let _ = write!(out, "\"type\":\"boolean\",\"preview\":\"{p}\",\"uninitialized\":false,\"expandable\":false,\"refId\":null");
            return;
        }
        if val.is_int32() {
            let _ = write!(out, "\"type\":\"number\",\"preview\":\"{}\",\"uninitialized\":false,\"expandable\":false,\"refId\":null", val.as_i32_unchecked());
            return;
        }
        if val.is_f64() {
            let f = val.as_f64_unchecked();
            let p = if f.is_nan() {
                "NaN".to_string()
            } else if f.is_infinite() {
                if f.is_sign_positive() { "Infinity".to_string() } else { "-Infinity".to_string() }
            } else if f == 0.0 && f.is_sign_negative() {
                "-0".to_string()
            } else {
                format!("{f}")
            };
            out.push_str("\"type\":\"number\",\"preview\":");
            push_json_escaped(out, &p);
            out.push_str(",\"uninitialized\":false,\"expandable\":false,\"refId\":null");
            return;
        }
        if let Some(sr) = val.as_str() {
            let s = self.str_utf8(sr);
            let truncated = if s.chars().count() > 80 {
                let mut t: String = s.chars().take(80).collect();
                t.push('…');
                t
            } else {
                s
            };
            out.push_str("\"type\":\"string\",\"preview\":");
            push_json_escaped(out, &format!("\"{truncated}\""));
            out.push_str(",\"uninitialized\":false,\"expandable\":false,\"refId\":null");
            return;
        }
        if let Some(sym_id) = val.as_sym() {
            let desc = self
                .symbols
                .description(sym_id)
                .map(|sr| self.str_utf8(sr))
                .unwrap_or_default();
            out.push_str("\"type\":\"symbol\",\"preview\":");
            push_json_escaped(out, &format!("Symbol({desc})"));
            out.push_str(",\"uninitialized\":false,\"expandable\":false,\"refId\":null");
            return;
        }
        if let Some(r) = val.as_obj() {
            let (ty, preview, expandable) = match self.heap.get(r) {
                HeapObj::BigInt(bi) => ("bigint", format!("{}n", bi.to_decimal_string()), false),
                HeapObj::Fn(f) => {
                    let n = self.str_utf8(f.name);
                    let label = if n.is_empty() { "ƒ ()".to_string() } else { format!("ƒ {n}()") };
                    ("function", label, true)
                }
                HeapObj::NativeFn(nf) => {
                    let n = self.str_utf8(nf.name);
                    let label = if n.is_empty() { "ƒ [native]()".to_string() } else { format!("ƒ {n}()") };
                    ("function", label, false)
                }
                HeapObj::BoundFn(_) => ("function", "ƒ bound()".to_string(), false),
                HeapObj::Array(a) => ("object", format!("Array({})", a.elements.len()), true),
                HeapObj::Map(m) => ("object", format!("Map({})", m.entries.len()), true),
                HeapObj::Set(s) => ("object", format!("Set({})", s.entries.len()), true),
                HeapObj::RegExp(re) => ("object", format!("/{}/{}", self.str_utf8(re.source), self.str_utf8(re.flags)), true),
                HeapObj::Promise(p) => {
                    let st = match p.state {
                        0 => "pending",
                        1 => "fulfilled",
                        _ => "rejected",
                    };
                    ("object", format!("Promise {{<{st}>}}"), true)
                }
                HeapObj::TypedArray(t) => ("object", format!("TypedArray({})", t.length), true),
                HeapObj::ArrayBuffer(ab) => ("object", format!("ArrayBuffer({})", ab.data.len()), false),
                HeapObj::Proxy(_) => ("object", "Proxy".to_string(), false),
                HeapObj::Env(_) => ("object", "[Scope]".to_string(), false),
                _ => ("object", "{…}".to_string(), true),
            };
            out.push_str("\"type\":");
            push_json_escaped(out, ty);
            out.push_str(",\"preview\":");
            push_json_escaped(out, &preview);
            let _ = write!(
                out,
                ",\"uninitialized\":false,\"expandable\":{},\"refId\":{}",
                if expandable { "true" } else { "false" },
                if expandable { r.0.to_string() } else { "null".to_string() }
            );
            return;
        }
        out.push_str("\"type\":\"undefined\",\"preview\":\"undefined\",\"uninitialized\":false,\"expandable\":false,\"refId\":null");
    }

    pub fn debug_frames_json(&self) -> String {
        let frames = self.collect_logical_frames();
        let mut out = String::from("[");
        for (idx, f) in frames.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            let name = self.debug_callee_name(f.callee, f.is_top_level);
            let _ = write!(
                out,
                "{{\"index\":{idx},\"stackIndex\":{},\"progId\":{},\"pc\":{},\"scopeId\":{},\"active\":{},\"isTopLevel\":{},\"name\":",
                f.stack_index,
                f.prog_id,
                f.pc,
                f.scope.0,
                if f.active { "true" } else { "false" },
                if f.is_top_level { "true" } else { "false" },
            );
            push_json_escaped(&mut out, &name);
            out.push('}');
        }
        out.push(']');
        out
    }

    pub fn debug_scopes_json(&self, frame_index: usize) -> String {
        let frames = self.collect_logical_frames();
        let Some(frame) = frames.get(frame_index) else {
            return "[]".to_string();
        };
        let mut out = String::from("[");
        let mut cur = Some(frame.scope);
        let mut first_scope = true;
        let mut guard = 0usize;
        while let Some(env_ref) = cur {
            if guard > 64 {
                break;
            }
            guard += 1;
            let HeapObj::Env(env) = self.heap.get(env_ref) else {
                break;
            };
            let is_global = env.env_kind == ENV_GLOBAL || env_ref == self.root_env;
            let mut bindings_json = String::new();
            let mut first_b = true;
            let names = env.names();
            let slots = env.slots();
            for i in 0..env.len() {
                let sr = names[i];
                if sr == StrRef(u32::MAX) {
                    continue;
                }
                let name = self.str_utf8(sr);
                if name.is_empty() || name.starts_with('[') || name == "__vm__" || name == "__vm_this__" {
                    continue;
                }
                if !first_b {
                    bindings_json.push(',');
                }
                first_b = false;
                bindings_json.push_str("{\"name\":");
                push_json_escaped(&mut bindings_json, &name);
                bindings_json.push(',');
                self.write_value_descriptor_json(&mut bindings_json, slots[i]);
                bindings_json.push('}');
            }
            if let Some(ind) = &env.indirect {
                for &(local_name, target_env, target_name) in ind.iter() {
                    let name = self.str_utf8(local_name);
                    if name.is_empty() {
                        continue;
                    }
                    let val = match self.heap.get(target_env) {
                        HeapObj::Env(te) => te
                            .resolve_index(target_name)
                            .map(|idx| te.get_slot(idx))
                            .unwrap_or(JsValue::EMPTY),
                        _ => JsValue::EMPTY,
                    };
                    if !first_b {
                        bindings_json.push(',');
                    }
                    first_b = false;
                    bindings_json.push_str("{\"name\":");
                    push_json_escaped(&mut bindings_json, &name);
                    bindings_json.push(',');
                    self.write_value_descriptor_json(&mut bindings_json, val);
                    bindings_json.push('}');
                }
            }
            if !first_b {
                if !first_scope {
                    out.push(',');
                }
                first_scope = false;
                let _ = write!(
                    out,
                    "{{\"id\":{},\"isGlobal\":{},\"envKind\":{},\"bindings\":[{bindings_json}]}}",
                    env_ref.0,
                    if is_global { "true" } else { "false" },
                    env.env_kind,
                );
            }
            cur = env.parent;
        }
        out.push(']');
        out
    }

    pub fn debug_object_props_json(&self, obj_id: u32) -> String {
        let r = GcRef(obj_id);
        let Some(slot_ok) = self.heap.slots.get(r.0 as usize) else {
            return "[]".to_string();
        };
        if slot_ok.obj_is_none() {
            return "[]".to_string();
        }
        let mut out = String::from("[");
        let mut first = true;
        let max_items = 64usize;
        let mut count = 0usize;
        match self.heap.get(r) {
            HeapObj::Array(a) => {
                for (i, &v) in a.elements.iter().enumerate() {
                    if count >= max_items { break; }
                    if !first { out.push(','); }
                    first = false;
                    let _ = write!(out, "{{\"name\":\"{i}\",");
                    self.write_value_descriptor_json(&mut out, v);
                    out.push('}');
                    count += 1;
                }
                if count < max_items {
                    if !first { out.push(','); }
                    first = false;
                    let _ = write!(out, "{{\"name\":\"length\",");
                    self.write_value_descriptor_json(&mut out, JsValue::from_i32(a.elements.len() as i32));
                    out.push('}');
                }
            }
            HeapObj::Map(m) => {
                for (i, &(k, v)) in m.entries.iter().enumerate() {
                    if count >= max_items { break; }
                    if !first { out.push(','); }
                    first = false;
                    let kstr = if let Some(sr) = k.as_str() {
                        self.str_utf8(sr)
                    } else if k.is_int32() {
                        k.as_i32_unchecked().to_string()
                    } else if k.is_f64() {
                        format!("{}", k.as_f64_unchecked())
                    } else if k.is_bool() {
                        if k.as_bool_unchecked() { "true".to_string() } else { "false".to_string() }
                    } else if k.is_null() {
                        "null".to_string()
                    } else if k.is_undefined() {
                        "undefined".to_string()
                    } else {
                        "[object]".to_string()
                    };
                    out.push_str("{\"name\":");
                    push_json_escaped(&mut out, &format!("{i}: {kstr}"));
                    out.push(',');
                    self.write_value_descriptor_json(&mut out, v);
                    out.push('}');
                    count += 1;
                }
            }
            HeapObj::Set(s) => {
                for (i, &v) in s.entries.iter().enumerate() {
                    if count >= max_items { break; }
                    if !first { out.push(','); }
                    first = false;
                    let _ = write!(out, "{{\"name\":\"{i}\",");
                    self.write_value_descriptor_json(&mut out, v);
                    out.push('}');
                    count += 1;
                }
            }
            _ => {}
        }
        if let Some(props) = self.heap.own_props(r) {
            for (k, desc) in props {
                if count >= max_items { break; }
                let key_name = match *k {
                    PropKey::Str(sr) => self.str_utf8(sr),
                    PropKey::Sym(sid) => {
                        let d = self.symbols.description(sid).map(|sr| self.str_utf8(sr)).unwrap_or_default();
                        format!("[Symbol({d})]")
                    }
                };
                let val = match desc.kind {
                    PropKind::Data { value, .. } => value,
                    PropKind::Accessor { .. } => {
                        if !first { out.push(','); }
                        first = false;
                        out.push_str("{\"name\":");
                        push_json_escaped(&mut out, &key_name);
                        out.push_str(",\"type\":\"accessor\",\"preview\":\"[Getter/Setter]\",\"uninitialized\":false,\"expandable\":false,\"refId\":null}");
                        count += 1;
                        continue;
                    }
                };
                if !first { out.push(','); }
                first = false;
                out.push_str("{\"name\":");
                push_json_escaped(&mut out, &key_name);
                out.push(',');
                self.write_value_descriptor_json(&mut out, val);
                out.push('}');
                count += 1;
            }
        }
        out.push(']');
        out
    }

    pub fn debug_eval_enter(&mut self, frame_index: usize, end: usize) -> Result<(), VmError> {
        if self.debug_saved_state.is_some() {
            return Err(VmError::InvalidProgram);
        }
        let target_scope = self
            .collect_logical_frames()
            .get(frame_index)
            .map(|f| f.scope)
            .unwrap_or(self.scope);

        let saved = DebugSavedState {
            prog_id: self.prog_id,
            pc: self.pc,
            scope: self.scope,
            sp: self.sp,
            arg_base: self.arg_base,
            arg_count: self.arg_count,
            is_top_level: self.is_top_level,
            is_eval: self.is_eval,
            next_eval_is_script: self.next_eval_is_script,
            is_script_eval: self.is_script_eval,
            this_val: self.this_val,
            callee: self.callee,
            invoke_type: self.invoke_type,
            strict: self.strict,
            try_base: self.try_base,
            eval_result: self.eval_result,
            last_result: self.last_result,
            last_error: self.last_error,
            frames: core::mem::take(&mut self.frames),
            try_frames: core::mem::take(&mut self.try_frames),
            continuations: core::mem::take(&mut self.continuations),
            gen_callers: core::mem::take(&mut self.gen_callers),
            microtasks: core::mem::take(&mut self.microtasks),
            pending_host_call: self.pending_host_call.take(),
            new_target: self.new_target,
            pending_new_target: self.pending_new_target.take(),
            cur_realm_id: self.cur_realm_id,
            debug_enabled: self.debug_enabled,
        };
        if let Err(e) = self.compile_staged_extra_program(end) {
            self.restore_debug_saved_state(saved);
            return Err(e);
        }
        self.debug_saved_state = Some(Box::new(saved));
        self.scope = target_scope;
        self.is_top_level = true;
        self.is_eval = true;
        self.next_eval_is_script = false;
        self.is_script_eval = false;
        self.strict = false;
        self.try_base = 0;
        self.this_val = JsValue::from_obj(self.realm.global_obj);
        self.callee = JsValue::UNDEFINED;
        self.invoke_type = INVOKE_APPLY;
        self.eval_result = JsValue::UNDEFINED;
        self.last_result = JsValue::UNDEFINED;
        self.last_error = JsValue::UNDEFINED;
        self.debug_enabled = false;
        Ok(())
    }

    pub fn debug_eval_exit(&mut self) {
        if let Some(saved) = self.debug_saved_state.take() {
            self.restore_debug_saved_state(*saved);
        }
    }

    fn restore_debug_saved_state(&mut self, saved: DebugSavedState) {
        self.prog_id = saved.prog_id;
        self.pc = saved.pc;
        self.scope = saved.scope;
        self.sp = saved.sp;
        self.arg_base = saved.arg_base;
        self.arg_count = saved.arg_count;
        self.is_top_level = saved.is_top_level;
        self.is_eval = saved.is_eval;
        self.next_eval_is_script = saved.next_eval_is_script;
        self.is_script_eval = saved.is_script_eval;
        self.this_val = saved.this_val;
        self.callee = saved.callee;
        self.invoke_type = saved.invoke_type;
        self.strict = saved.strict;
        self.try_base = saved.try_base;
        self.eval_result = saved.eval_result;
        self.last_result = saved.last_result;
        self.last_error = saved.last_error;
        self.frames = saved.frames;
        self.try_frames = saved.try_frames;
        self.continuations = saved.continuations;
        self.gen_callers = saved.gen_callers;
        self.microtasks = saved.microtasks;
        self.pending_host_call = saved.pending_host_call;
        self.new_target = saved.new_target;
        self.pending_new_target = saved.pending_new_target;
        self.cur_realm_id = saved.cur_realm_id;
        self.debug_enabled = saved.debug_enabled;
    }

    pub(crate) fn collect_debug_saved_roots(&mut self) {
        if let Some(s) = &self.debug_saved_state {
            self.root_refs_scratch.push(s.scope);
            if let Some(r) = s.this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
            if let Some(r) = s.callee.as_gc_ref() { self.root_refs_scratch.push(r); }
            if let Some(r) = s.eval_result.as_gc_ref() { self.root_refs_scratch.push(r); }
            if let Some(r) = s.last_result.as_gc_ref() { self.root_refs_scratch.push(r); }
            if let Some(r) = s.last_error.as_gc_ref() { self.root_refs_scratch.push(r); }
            if let Some(r) = s.new_target.as_gc_ref() { self.root_refs_scratch.push(r); }
            for f in &s.frames {
                self.root_refs_scratch.push(f.scope);
                if let Some(r) = f.this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                if let Some(r) = f.callee.as_gc_ref() { self.root_refs_scratch.push(r); }
            }
            for tf in &s.try_frames {
                self.root_refs_scratch.push(tf.saved_scope);
                if let Some(r) = tf.value.as_gc_ref() { self.root_refs_scratch.push(r); }
                if let Some(r) = tf.saved_eval_result.as_gc_ref() { self.root_refs_scratch.push(r); }
            }
            for gc in &s.gen_callers {
                self.root_refs_scratch.push(gc.gen_ref);
                self.root_refs_scratch.push(gc.caller_scope);
            }
        }
    }
}
