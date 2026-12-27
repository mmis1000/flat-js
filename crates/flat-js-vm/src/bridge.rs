//! What an embedder needs besides running code: error stacks, unhandled rejections, and a way for the host to
//! call into the guest.

use crate::builtins::{lookup_data_prop_chain, make_error_obj, value_to_string};
use crate::heap::{prop_list_define, prop_list_get, HeapObj, JsEnv, PropDesc, PropKey, PROMISE_REJECTED, SLOT_FROZEN};
use crate::value::{GcRef, JsValue};
use crate::vm::{CallOutcome, FrameType, StepResult, Vm, INVOKE_APPLY};

const MAX_STACK_FRAMES: usize = 10;

/// Decodes UTF-8 in which lone surrogates are encoded as well, like `encodeSource` of the embedding API makes it
pub fn decode_source(bytes: &[u8]) -> Vec<u16> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut start = 0;
    for i in 0..bytes.len().saturating_sub(2) {
        if bytes[i] == 0xed && bytes[i + 1] >= 0xa0 {
            out.extend(String::from_utf8_lossy(&bytes[start..i]).encode_utf16());
            out.push(0xd000 | (bytes[i + 1] as u16 & 0x3f) << 6 | bytes[i + 2] as u16 & 0x3f);
            start = i + 3;
        }
    }
    out.extend(String::from_utf8_lossy(&bytes[start..]).encode_utf16());
    out
}

impl Vm {
    pub fn set_program_lines(&mut self, prog_id: usize, name: String, lines: Vec<(u32, u32, u32)>) {
        if let Some(p) = prog_id.checked_sub(1).and_then(|i| self.extra_programs.get_mut(i)) {
            p.name = name;
            p.lines = lines;
        }
    }

    /// GetActiveScriptOrModule: the program that runs, apart from built-in functions
    pub(crate) fn active_script(&self) -> usize {
        let has_name = |id: &usize| id.checked_sub(1).is_some_and(|i| self.extra_programs.get(i).is_some_and(|p| !p.name.is_empty()));
        core::iter::once(self.prog_id).chain(self.frames.iter().rev().map(|f| f.prog_id)).find(has_name).unwrap_or(self.job_script)
    }

    /// What `import()` of the program that runs resolves relative to
    pub(crate) fn active_referrer(&self) -> &str {
        match self.active_script().checked_sub(1).and_then(|i| self.extra_programs.get(i)) {
            Some(p) if !p.referrer.is_empty() => &p.referrer,
            Some(p) => &p.name,
            None => "",
        }
    }
    pub fn install_bridge(&mut self) -> bool {
        let Some(HeapObj::Array(pair)) = self.last_result.as_obj().map(|r| self.heap.get(r)) else { return false };
        let &[dispatcher, import] = pair.elements.as_slice() else { return false };
        self.dispatcher = dispatcher;
        let key = self.strings.intern_str("hostImport");
        self.heap.define_own_str_prop(self.internals, key, PropDesc::data(import));
        self.last_result = JsValue::UNDEFINED;
        true
    }

    /// Prepare the staged script, and let it see the constants in the last result: `[name, value, ...]`.
    pub fn prepare_private(&mut self, end: usize) -> bool {
        let Some(HeapObj::Array(list)) = self.last_result.as_obj().map(|r| self.heap.get(r)) else { return false };
        let list = list.elements.clone();
        if self.prepare_extra(end).is_err() {
            return false;
        }
        let mut env = JsEnv::new(Some(self.root_env), &[]);
        for pair in list.chunks_exact(2) {
            env.push_binding(pair[0].as_str_unchecked(), pair[1], SLOT_FROZEN);
        }
        self.private_scope = Some(self.heap.alloc(HeapObj::Env(env)));
        self.last_result = JsValue::UNDEFINED;
        true
    }

    pub fn call_dispatcher(&mut self, message: &str) -> bool {
        let last_error = self.last_error;
        self.enter_idle_state();
        self.pc = usize::MAX;
        self.ensure_stack(4);
        self.stack[0] = JsValue::from_str(self.strings.intern_str(message));
        self.stack[1] = self.last_result;
        self.stack[2] = last_error;
        self.sp = 3;
        match self.invoke_callable(self.dispatcher, JsValue::UNDEFINED, 0, 3, 0, INVOKE_APPLY, false) {
            CallOutcome::EnteredFrame => {
                if let Some(f) = self.frames.last_mut() {
                    f.is_top_level = true;
                }
                true
            }
            _ => false,
        }
    }

    pub fn throw_into_host_call(&mut self, class: &str, message: &str) -> StepResult {
        let r = &self.realm;
        let (proto, class) = match class {
            "TypeError" => (r.type_error_proto, class),
            "RangeError" => (r.range_error_proto, class),
            "SyntaxError" => (r.syntax_error_proto, class),
            "ReferenceError" => (r.reference_error_proto, class),
            "EvalError" => (r.eval_error_proto, class),
            "URIError" => (r.uri_error_proto, class),
            _ => (r.error_proto, "Error"),
        };
        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, proto, class, message);
        self.resume_host_throw(err)
    }

    pub(crate) fn note_rejection(&mut self, promise: GcRef) {
        if self.track_errors {
            self.rejections.push_back(promise);
        }
    }

    pub fn take_rejection(&mut self) -> bool {
        while let Some(r) = self.rejections.pop_front() {
            if let HeapObj::Promise(p) = self.heap.get_mut(r) {
                if p.state == PROMISE_REJECTED && !p.handled {
                    p.handled = true;
                    self.last_error = p.result;
                    return true;
                }
            }
        }
        false
    }

    /// Give an error that is created or thrown here a `stack`, unless it has one.
    #[inline]
    pub(crate) fn note_error(&mut self, value: JsValue) {
        if self.track_errors {
            self.capture_stack(value);
        }
    }

    #[inline(never)]
    fn capture_stack(&mut self, value: JsValue) {
        let Some(r) = value.as_obj() else { return };
        let k_stack = PropKey::Str(self.strings.intern_str("stack"));
        match self.heap.get(r) {
            HeapObj::Object(o) if o.is_error && o.extensible && prop_list_get(&o.props, k_stack).is_none() => {}
            _ => return,
        }
        let part = |vm: &mut Vm, key| {
            let v = lookup_data_prop_chain(&vm.heap, r, PropKey::Str(key)).filter(|v| v.is_str())?;
            let s = value_to_string(v, &vm.heap, &mut vm.strings, &vm.wk);
            Some(vm.strings.get(s).to_rust_string()).filter(|s| !s.is_empty())
        };
        let name = part(self, self.wk.name).unwrap_or_else(|| "Error".to_string());
        let mut out = match part(self, self.wk.message) {
            Some(message) => format!("{name}: {message}"),
            None => name,
        };

        let mut shown = 0;
        let running = (self.prog_id, self.pc, self.callee, self.is_top_level);
        let callers = self.frames.iter().rev().filter(|f| !matches!(f.kind, FrameType::NativeContinuation(_)));
        for (prog_id, pc, callee, is_top_level) in
            core::iter::once(running).chain(callers.map(|f| (f.prog_id, f.pc, f.callee, f.is_top_level)))
        {
            // Built-ins and the bridge have no positions and stay out of the stack
            let Some(program) = prog_id.checked_sub(1).and_then(|i| self.extra_programs.get(i)) else { continue };
            if program.lines.is_empty() || pc == usize::MAX {
                continue;
            }
            let i = program.lines.partition_point(|l| (l.0 as usize) < pc);
            let (_, line, column) = program.lines[i.saturating_sub(1)];
            let place = format!("{}:{line}:{column}", program.name);
            let function = match callee.as_obj().filter(|_| !is_top_level).map(|c| self.heap.get(c)) {
                Some(HeapObj::Fn(f)) => self.strings.get(f.name).to_rust_string(),
                _ => String::new(),
            };
            out.push_str("\n    at ");
            if function.is_empty() { out.push_str(&place) } else { out.push_str(&format!("{function} ({place})")) }
            shown += 1;
            if shown == MAX_STACK_FRAMES {
                break;
            }
        }
        let stack = JsValue::from_str(self.strings.intern_str(&out));
        if let HeapObj::Object(o) = self.heap.get_mut(r) {
            prop_list_define(&mut o.props, k_stack, PropDesc::method(stack, false));
        }
    }
}
