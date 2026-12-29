//! Debugger protocol introspection and non-destructive REPL evaluation for `flat-js-vm`.
//!
//! Exports JSON snapshots over the VM's `io_buf` so hosts (such as the web demo)
//! can render call stacks, inspect lexical scopes & objects lazily, and evaluate
//! expressions inside any paused frame's lexical environment without disturbing
//! the suspended execution state.

use std::collections::VecDeque;
use std::fmt::Write as _;

use crate::heap::{prop_list_get, HeapObj, PropDesc, PropKey, PropKind, Tracer, ENV_GLOBAL};
use crate::value::{GcRef, JsValue, StrRef};
use crate::vm::{
    trace_suspended_state, CallFrame, Caller, FrameType, GenCallerFrame, Microtask, NativeContinuation, PendingHostCall,
    TryFrame, Vm, VmError,
};

/// In place of the index of a frame, for the global scope alone. It is there while nothing runs too.
pub const GLOBAL_SCOPE_FRAME: usize = u32::MAX as usize;

/// How many properties of an object the debugger lists
const MAX_LISTED_PROPS: usize = 1000;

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

impl DebugSavedState {
    pub(crate) fn trace_roots(&self, t: &mut Tracer) {
        t.program(self.prog_id);
        t.obj(self.scope);
        for v in [
            self.this_val,
            self.callee,
            self.eval_result,
            self.last_result,
            self.last_error,
            self.new_target,
        ] {
            t.val(v);
        }
        if let Some(nt) = self.pending_new_target {
            t.val(nt);
        }
        trace_suspended_state(
            t,
            &self.frames,
            &self.try_frames,
            &self.continuations,
            &self.gen_callers,
            &self.microtasks,
            self.pending_host_call.as_ref(),
        );
    }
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

#[derive(Clone, Copy)]
struct LogicalFrameInfo {
    /// How many functions are under it
    stack_index: usize,
    prog_id: usize,
    /// The instruction that runs, or that called the next function
    pc: usize,
    scope: GcRef,
    callee: JsValue,
    is_top_level: bool,
    active: bool,
    /// The name of native code. It works for the function under it, and has no code or scope of its own.
    native: Option<&'static str>,
}

/// In place of an instruction: the function called a promise job or a module, and has nothing left to do
const NOTHING_LEFT: usize = usize::MAX;

/// The call before the place where a function goes on
fn call_pc(return_pc: usize) -> usize {
    if return_pc == NOTHING_LEFT { NOTHING_LEFT } else { return_pc.saturating_sub(1) }
}

/// `[proxySetStrict]`, a function that the VM calls for its own work, is "proxy set" in the debugger.
fn builtin_label(name: String) -> String {
    let Some(hook) = name.strip_prefix('[').and_then(|name| name.strip_suffix(']')).filter(|name| !name.starts_with("Symbol.")) else {
        return name;
    };
    let hook = hook.trim_end_matches("Strict").trim_end_matches("Sloppy");
    let mut label = String::new();
    for ch in hook.chars() {
        if ch.is_ascii_uppercase() {
            label.push(' ');
        }
        label.push(ch.to_ascii_lowercase());
    }
    label
}

fn push_frames(out: &mut Vec<LogicalFrameInfo>, native: Option<&'static str>, mut frame: LogicalFrameInfo) {
    // Native code counts as a part of the function under it
    frame.stack_index = out.last().map_or(0, |above| above.stack_index.saturating_sub(1));
    if native.is_some() {
        out.push(LogicalFrameInfo { native, ..frame });
    }
    out.push(frame);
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

    /// Each frame holds what a function that called another one goes on with, also if native code is between them.
    pub fn frame_count(&self) -> usize {
        1 + self.frames.len() + self.gen_callers.len()
    }

    #[inline]
    fn str_utf8(&self, sr: StrRef) -> String {
        self.strings.get(sr).to_rust_string()
    }

    fn collect_logical_frames(&self) -> Vec<LogicalFrameInfo> {
        let mut out = vec![LogicalFrameInfo {
            stack_index: self.frame_count() - 1,
            prog_id: self.prog_id,
            pc: self.pc,
            scope: self.scope,
            callee: self.callee,
            is_top_level: self.is_top_level,
            active: true,
            native: None,
        }];
        let mut generators = self.gen_callers.iter().rev().peekable();
        for position in (0..=self.frames.len()).rev() {
            while let Some(g) = generators.next_if(|g| g.gen_frame_base >= position) {
                self.push_caller(&mut out, g.cont_idx, (&g.caller, g.caller_pc));
            }
            let Some(f) = position.checked_sub(1).map(|i| &self.frames[i]) else { continue };
            let native = match f.kind {
                FrameType::NativeContinuation(cont_idx) => match self.continuations.get(cont_idx) {
                    Some(cont) => {
                        self.push_caller(&mut out, Some(cont_idx), cont.caller());
                        continue;
                    }
                    None => None,
                },
                FrameType::PromiseExecutor(..) => Some("Promise"),
                FrameType::ProxyGet(..) => Some("proxy get"),
                _ => None,
            };
            push_frames(&mut out, native, LogicalFrameInfo {
                stack_index: 0,
                prog_id: f.prog_id,
                pc: call_pc(f.pc),
                scope: f.scope,
                callee: f.callee,
                is_top_level: f.is_top_level,
                active: false,
                native: None,
            });
        }
        out.retain(|frame| frame.active || frame.pc != NOTHING_LEFT);
        out
    }

    /// A function whose state is not in a frame, and the native code that runs for it, if any
    fn push_caller(&self, out: &mut Vec<LogicalFrameInfo>, cont_idx: Option<usize>, caller: (&Caller, usize)) {
        let cont = cont_idx.and_then(|i| self.continuations.get(i));
        let (caller, return_pc) = cont.map_or(caller, |cont| cont.caller());
        push_frames(out, cont.map(|cont| cont.debug_name()), LogicalFrameInfo {
            stack_index: 0,
            prog_id: caller.prog_id,
            pc: call_pc(return_pc),
            scope: caller.scope,
            callee: caller.callee,
            is_top_level: caller.is_top_level,
            active: false,
            native: None,
        });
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
                        return if f.is_builtin { builtin_label(s) } else { s };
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
                    ("function", label, nf.props.as_deref().is_some_and(|props| props.into_iter().next().is_some()))
                }
                HeapObj::BoundFn(_) => ("function", "ƒ bound()".to_string(), false),
                HeapObj::Array(a) => ("object", format!("Array({})", a.len()), true),
                HeapObj::Map(m) => ("object", format!("Map({})", m.len()), true),
                HeapObj::Set(s) => ("object", format!("Set({})", s.len()), true),
                HeapObj::RegExp(re) => ("object", format!("/{}/{}", self.str_utf8(re.source), self.str_utf8(re.flags)), true),
                HeapObj::Promise(p) => {
                    let st = match p.state {
                        0 => "pending",
                        1 => "fulfilled",
                        _ => "rejected",
                    };
                    ("object", format!("Promise {{<{st}>}}"), true)
                }
                HeapObj::TypedArray(t) => ("object", format!("TypedArray({})", t.effective_length(&self.heap).unwrap_or(0)), true),
                HeapObj::ArrayBuffer(ab) => ("object", format!("ArrayBuffer({})", ab.data.len()), false),
                HeapObj::Proxy(_) => ("object", "Proxy".to_string(), true),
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
            let name = f.native.map_or_else(|| self.debug_callee_name(f.callee, f.is_top_level), str::to_string);
            let _ = write!(
                out,
                "{{\"index\":{idx},\"stackIndex\":{},\"progId\":{},\"pc\":{},\"scopeId\":{},\"active\":{},\"isTopLevel\":{},\"isNative\":{},\"name\":",
                f.stack_index,
                f.prog_id,
                f.pc,
                f.scope.0,
                if f.active { "true" } else { "false" },
                if f.is_top_level && f.native.is_none() { "true" } else { "false" },
                if f.native.is_some() { "true" } else { "false" },
            );
            push_json_escaped(&mut out, &name);
            out.push('}');
        }
        out.push(']');
        out
    }

    /// The global object of the realm that has this scope as its global one
    fn global_object_of(&self, env: GcRef) -> Option<GcRef> {
        if env == self.root_env {
            return Some(self.realm.global_obj);
        }
        self.realms.iter().find(|realm| realm.root_env == env).map(|realm| realm.global_obj)
    }

    fn write_props_json<'a>(&self, out: &mut String, first: &mut bool, props: impl Iterator<Item = &'a (PropKey, PropDesc)>) {
        for (key, desc) in props {
            let key_name = match *key {
                PropKey::Str(sr) => self.str_utf8(sr),
                PropKey::Sym(sid) => {
                    let d = self.symbols.description(sid).map(|sr| self.str_utf8(sr)).unwrap_or_default();
                    format!("[Symbol({d})]")
                }
            };
            if !*first {
                out.push(',');
            }
            *first = false;
            out.push_str("{\"name\":");
            push_json_escaped(out, &key_name);
            out.push(',');
            match desc.kind {
                PropKind::Data { value, .. } => self.write_value_descriptor_json(out, value),
                PropKind::Accessor { .. } => out.push_str(
                    "\"type\":\"accessor\",\"preview\":\"[Getter/Setter]\",\"uninitialized\":false,\"expandable\":false,\"refId\":null",
                ),
            }
            out.push('}');
        }
    }

    pub fn debug_scopes_json(&self, frame_index: usize) -> String {
        let mut cur = if frame_index == GLOBAL_SCOPE_FRAME {
            Some(self.root_env)
        } else {
            self.collect_logical_frames().get(frame_index).map(|frame| frame.scope)
        };
        let mut out = String::from("[");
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
            let global_props = self.global_object_of(env_ref).and_then(|global| self.heap.own_props(global));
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
                // A `var` of a script is on the global object too
                if global_props.is_some_and(|props| prop_list_get(props, PropKey::Str(sr)).is_some()) {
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
            // Global variables are properties of the global object. The ones of the program come before the built-in ones.
            if let Some(props) = global_props {
                for enumerable in [true, false] {
                    let part = props.into_iter().filter(|(_, desc)| desc.enumerable == enumerable);
                    self.write_props_json(&mut bindings_json, &mut first_b, part.take(MAX_LISTED_PROPS));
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
        let max_items = MAX_LISTED_PROPS;
        let mut count = 0usize;
        match self.heap.get(r) {
            HeapObj::Array(a) => {
                let holes = a.elements.iter().copied().enumerate();
                let tail = a.present().skip_while(|(i, _)| *i < a.elements.len());
                for (i, v) in holes.chain(tail) {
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
                    self.write_value_descriptor_json(&mut out, JsValue::from_number(a.len() as f64));
                    out.push('}');
                }
            }
            HeapObj::Map(m) => {
                for (i, (k, v)) in m.live().enumerate() {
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
                for (i, v) in s.live().enumerate() {
                    if count >= max_items { break; }
                    if !first { out.push(','); }
                    first = false;
                    let _ = write!(out, "{{\"name\":\"{i}\",");
                    self.write_value_descriptor_json(&mut out, v);
                    out.push('}');
                    count += 1;
                }
            }
            HeapObj::Proxy(proxy) => {
                let parts = [("[[Target]]", Some(proxy.target)), ("[[Handler]]", proxy.handler)];
                for (name, part) in parts {
                    if !first { out.push(','); }
                    first = false;
                    let _ = write!(out, "{{\"name\":\"{name}\",");
                    self.write_value_descriptor_json(&mut out, part.map_or(JsValue::NULL, JsValue::from_obj));
                    out.push('}');
                }
            }
            _ => {}
        }
        if let Some(props) = self.heap.own_props(r) {
            self.write_props_json(&mut out, &mut first, props.into_iter().take(max_items - count));
        }
        out.push(']');
        out
    }

    /// Take what the VM needs to go on later, except for its stack.
    pub(crate) fn take_running_state(&mut self) -> DebugSavedState {
        DebugSavedState {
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
        }
    }

    fn debug_frame_scope(&self, frame_index: usize) -> GcRef {
        self.collect_logical_frames().get(frame_index).map_or(self.scope, |frame| frame.scope)
    }

    /// `eval_flag` for code that will run in the scope of a frame
    pub fn debug_eval_flags(&self, frame_index: usize) -> u32 {
        self.eval_syntax_flags(self.debug_frame_scope(frame_index))
    }

    pub fn debug_has_private_name(&mut self, frame_index: usize, name: &str) -> bool {
        self.has_private_name(self.debug_frame_scope(frame_index), name)
    }

    /// Prepare to run a program in the scope of a frame, while the code that is paused waits. Its promise jobs come after those
    /// of that code.
    pub fn debug_eval_enter(&mut self, frame_index: usize, end: usize) -> Result<(), VmError> {
        let target_scope = self.debug_frame_scope(frame_index);
        self.set_aside();
        if let Err(e) = self.prepare_extra(end) {
            self.leave_nested();
            return Err(e);
        }
        self.scope = target_scope;
        self.is_eval = true;
        self.last_result = JsValue::UNDEFINED;
        self.debug_enabled = false;
        Ok(())
    }

    pub fn debug_eval_exit(&mut self) {
        if !self.outer_calls.is_empty() {
            self.leave_nested();
        }
    }

    pub(crate) fn restore_running_state(&mut self, saved: DebugSavedState) {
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
}
