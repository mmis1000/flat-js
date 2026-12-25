//! ECMAScript modules

use super::*;
use crate::agents::Bytes;
use crate::builtins::json_parse;
use crate::bytecode::{MODULE_VALUE_BYTES, MODULE_VALUE_JSON, MODULE_VALUE_TEXT};
use crate::heap::{JsArrayBuffer, JsTypedArray};

impl Vm {
    pub fn module_alloc(&mut self, url: &str) -> u32 {
        let mut meta_obj = JsObject::new(None);
        let k_url = self.strings.intern_str("url");
        let v_url = self.strings.intern_str(url);
        prop_list_define(&mut meta_obj.props, PropKey::Str(k_url), PropDesc::data(JsValue::from_str(v_url)));
        let meta = self.heap.alloc(HeapObj::Object(meta_obj));
        let k_meta = self.strings.intern_str("[import.meta]");
        let mut env = JsEnv::new(Some(self.root_env), &[self.wk.special_this, k_meta]);
        env.set_slot(0, JsValue::UNDEFINED);
        env.set_slot(1, JsValue::from_obj(meta));
        let module_env = self.heap.alloc(HeapObj::Env(env));
        let ns_ref = self.heap.alloc(HeapObj::Object(JsObject::new(None)));
        let id = self.modules.len() as u32;
        self.modules.push(VmModuleRecord {
            module_env,
            module_scope: None,
            namespace: Some(ns_ref),
            deferred_namespace: None,
            meta,
            prog_id: 0,
            body_offset: 0,
            status: MOD_LINKED,
            eval_error: JsValue::UNDEFINED,
            has_tla: false,
            eager_deps: Vec::new(),
            async_deps: Vec::new(),
        });
        id
    }

    /// Give a module the constant `[value]`, which `VALUE_MODULE` of the embedding API exports.
    /// Returns whether the data can be read.
    pub fn module_set_value(&mut self, mod_id: u32, kind: u32, data: &[u8]) -> bool {
        let value = match kind {
            MODULE_VALUE_BYTES => {
                let buffer = self.heap.alloc(HeapObj::ArrayBuffer(JsArrayBuffer {
                    data: Bytes::new(data.to_vec(), false),
                    max_byte_length: None,
                    shared: false,
                    detached: false,
                    immutable: true,
                    proto: Some(self.realm.array_buffer_proto),
                }));
                JsValue::from_obj(self.heap.alloc(HeapObj::TypedArray(JsTypedArray {
                    buffer,
                    kind: TypedArrayKind::Uint8,
                    byte_offset: 0,
                    length: data.len(),
                    length_tracking: false,
                    proto: Some(self.realm.typed_array_protos[TypedArrayKind::Uint8 as usize]),
                    props: None,
                })))
            }
            MODULE_VALUE_TEXT | MODULE_VALUE_JSON => {
                let text = JsValue::from_str(self.strings.intern_str(&String::from_utf8_lossy(data)));
                if kind == MODULE_VALUE_TEXT {
                    text
                } else {
                    match json_parse(text, &mut self.heap, &mut self.strings, &self.wk, &self.realm) {
                        Ok(value) => value,
                        Err(_) => return false,
                    }
                }
            }
            _ => return false,
        };
        let Some(module) = self.modules.get(mod_id as usize) else { return false };
        let env = module.module_env;
        let name = self.strings.intern_str("__value__");
        self.heap.get_env_mut(env).push_binding(name, value, SLOT_FROZEN);
        true
    }

    pub fn module_prog_id(&self, mod_id: u32) -> usize {
        self.modules.get(mod_id as usize).map_or(0, |m| m.prog_id)
    }

    pub fn module_load_bytecode(&mut self, mod_id: u32, body_offset: usize, end: usize) -> Result<i32, VmError> {
        let idx = mod_id as usize;
        if idx >= self.modules.len() {
            return Err(VmError::InvalidProgram);
        }
        if end < 8 || end > self.staging_extra_code.len() {
            return Err(VmError::InvalidProgram);
        }
        let code = core::mem::take(&mut self.staging_extra_code);
        let negative_zero = core::mem::take(&mut self.staging_extra_neg_zero);
        let prog_id = self.add_program(code, negative_zero);

        // Save all live VM execution state so module_load_bytecode is 100% re-entrant
        // safe when invoked from inside a HostCall (e.g. dynamic import()).
        let saved_stack = core::mem::replace(&mut self.stack, vec![JsValue::UNDEFINED; 64]);
        let saved_sp = self.sp;
        let saved_frames = core::mem::take(&mut self.frames);
        let saved_try_frames = core::mem::take(&mut self.try_frames);
        let saved_continuations = core::mem::take(&mut self.continuations);
        let saved_gen_callers = core::mem::take(&mut self.gen_callers);
        let saved_prog_id = self.prog_id;
        let saved_pc = self.pc;
        let saved_scope = self.scope;
        let saved_arg_base = self.arg_base;
        let saved_arg_count = self.arg_count;
        let saved_is_top_level = self.is_top_level;
        let saved_is_eval = self.is_eval;
        let saved_eval_result = self.eval_result;
        let saved_this_val = self.this_val;
        let saved_callee = self.callee;
        let saved_invoke_type = self.invoke_type;
        let saved_strict = self.strict;
        let saved_try_base = self.try_base;
        let saved_stop_at_pc = self.stop_at_pc;
        let saved_pending_host_call = self.pending_host_call.take();
        let saved_pending_compile = self.pending_compile.take();
        let saved_pending_new_target = self.pending_new_target.take();
        let saved_new_target = self.new_target;

        let mod_env = self.modules[idx].module_env;
        self.sp = 0;
        self.prog_id = prog_id;
        self.pc = 0;
        self.scope = mod_env;
        self.arg_base = 0;
        self.arg_count = 0;
        self.is_top_level = false;
        self.is_eval = false;
        self.eval_result = JsValue::UNDEFINED;
        self.this_val = JsValue::UNDEFINED;
        self.callee = JsValue::UNDEFINED;
        self.invoke_type = INVOKE_APPLY;
        self.strict = true;
        self.try_base = 0;
        self.stop_at_pc = body_offset;
        self.new_target = JsValue::UNDEFINED;

        // The caller's stack and frames are parked in the locals above, out of the GC's sight.
        let saved_gc_suspended = core::mem::replace(&mut self.heap.gc_suspended, true);
        let res = self.step(1_000_000);
        self.heap.gc_suspended = saved_gc_suspended;
        let new_scope = self.scope;

        // Restore live VM execution state unconditionally
        self.stack = saved_stack;
        self.sp = saved_sp;
        self.frames = saved_frames;
        self.try_frames = saved_try_frames;
        self.continuations = saved_continuations;
        self.gen_callers = saved_gen_callers;
        self.prog_id = saved_prog_id;
        self.pc = saved_pc;
        self.scope = saved_scope;
        self.arg_base = saved_arg_base;
        self.arg_count = saved_arg_count;
        self.is_top_level = saved_is_top_level;
        self.is_eval = saved_is_eval;
        self.eval_result = saved_eval_result;
        self.this_val = saved_this_val;
        self.callee = saved_callee;
        self.invoke_type = saved_invoke_type;
        self.strict = saved_strict;
        self.try_base = saved_try_base;
        self.stop_at_pc = saved_stop_at_pc;
        self.pending_host_call = saved_pending_host_call;
        self.pending_compile = saved_pending_compile;
        self.pending_new_target = saved_pending_new_target;
        self.new_target = saved_new_target;

        match res {
            StepResult::Done(_) => {
                self.modules[idx].module_scope = Some(new_scope);
                self.modules[idx].prog_id = prog_id;
                self.modules[idx].body_offset = body_offset;
                Ok(0)
            }
            StepResult::Thrown(_) => Ok(3),
            _ => Err(VmError::InvalidProgram),
        }
    }

    pub fn module_bind_import(&mut self, mod_id: u32, target_mod_id: u32, local_name: &str, export_name: Option<&str>) {
        let idx = mod_id as usize;
        let tidx = target_mod_id as usize;
        if idx >= self.modules.len() || tidx >= self.modules.len() {
            return;
        }
        let local_sr = self.strings.intern_str(local_name);
        let mod_env = self.modules[idx].module_env;
        if let Some(exp) = export_name {
            if let Some(target_scope) = self.modules[tidx].module_scope {
                let exp_sr = self.strings.intern_str(exp);
                let env = self.heap.get_env_mut(mod_env);
                env.indirect.get_or_insert_with(|| Box::new(Vec::new())).push((local_sr, target_scope, exp_sr));
            }
        } else if let Some(ns) = self.modules[tidx].namespace {
            self.heap.get_env_mut(mod_env).push_binding(local_sr, JsValue::from_obj(ns), SLOT_FROZEN);
        }
    }

    pub fn module_finish_namespace(&mut self, mod_id: u32, entries: &[(String, u32, String)]) {
        let deferred: Vec<Option<GcRef>> = entries
            .iter()
            .map(|(_, tmod, _)| if tmod & DEFERRED != 0 { self.deferred_namespace(tmod & !DEFERRED) } else { None })
            .collect();
        let idx = mod_id as usize;
        if idx >= self.modules.len() {
            return;
        }
        let Some(ns_ref) = self.modules[idx].namespace else {
            return;
        };
        let mut props = Vec::with_capacity(entries.len() + 1);
        let mut mns = Vec::with_capacity(entries.len());
        for ((ename, tmod, tlocal), deferred) in entries.iter().zip(deferred) {
            let esr = self.strings.intern_str(ename);
            if tlocal.is_empty() {
                // Namespace re-export (`export * as ns from ...`)
                let val = deferred
                    .or_else(|| self.modules.get((*tmod & !DEFERRED) as usize)?.namespace)
                    .map_or(JsValue::UNDEFINED, JsValue::from_obj);
                prop_list_define(
                    &mut props,
                    PropKey::Str(esr),
                    PropDesc {
                        kind: PropKind::Data { value: val, writable: true },
                        enumerable: true,
                        configurable: false,
                    },
                );
            } else {
                prop_list_define(
                    &mut props,
                    PropKey::Str(esr),
                    PropDesc {
                        kind: PropKind::Data { value: JsValue::UNDEFINED, writable: true },
                        enumerable: true,
                        configurable: false,
                    },
                );
                if let Some(trec) = self.modules.get(*tmod as usize) {
                    if let Some(tscope) = trec.module_scope {
                        let tsr = self.strings.intern_str(tlocal);
                        mns.push((esr, tscope, tsr));
                    }
                }
            }
        }
        let tag_s = self.strings.intern_str("Module");
        prop_list_define(
            &mut props,
            PropKey::Sym(crate::heap::SYM_TO_STRING_TAG),
            PropDesc::readonly(JsValue::from_str(tag_s), false, false),
        );
        if let HeapObj::Object(o) = self.heap.get_mut(ns_ref) {
            o.props = props;
            o.extensible = false;
            o.module_ns = Some(Box::new(mns));
        }
    }

    pub fn module_start_evaluate(&mut self, mod_id: u32) -> bool {
        let idx = mod_id as usize;
        if idx >= self.modules.len() {
            return false;
        }
        let Some(mscope) = self.modules[idx].module_scope else {
            return false;
        };
        self.modules[idx].status = MOD_EVALUATING;
        self.sp = 0;
        self.frames.clear();
        self.try_frames.clear();
        self.continuations.clear();
        self.gen_callers.clear();
        self.prog_id = self.modules[idx].prog_id;
        self.pc = self.modules[idx].body_offset;
        self.scope = mscope;
        self.arg_base = 0;
        self.arg_count = 0;
        self.is_top_level = true;
        self.is_eval = false;
        self.this_val = JsValue::UNDEFINED;
        self.callee = JsValue::UNDEFINED;
        self.invoke_type = INVOKE_APPLY;
        self.strict = true;
        self.try_base = 0;
        self.last_result = JsValue::UNDEFINED;
        self.last_error = JsValue::UNDEFINED;
        true
    }

    pub fn module_mark_finished(&mut self, mod_id: u32, failed: bool) {
        if let Some(m) = self.modules.get_mut(mod_id as usize) {
            if failed {
                m.status = MOD_FAILED;
                m.eval_error = self.last_error;
            } else {
                m.status = MOD_EVALUATED;
            }
        }
    }

    pub fn module_set_deps(&mut self, mod_id: u32, has_tla: bool, eager_deps: Vec<u32>, async_deps: Vec<u32>) {
        if let Some(m) = self.modules.get_mut(mod_id as usize) {
            m.has_tla = has_tla;
            m.eager_deps = eager_deps;
            m.async_deps = async_deps;
        }
    }

    /// The namespace that evaluates `target_mod_id` when it is used
    pub(super) fn deferred_namespace(&mut self, target_mod_id: u32) -> Option<GcRef> {
        if let Some(existing) = self.modules.get(target_mod_id as usize)?.deferred_namespace {
            return Some(existing);
        }
        let hook_fn = JsValue::from_obj(self.root_hook("[deferredNs]")?);
        // The hosts link modules while no code runs, unless the code waits for them
        let saved = (
            self.sp, self.pc, self.scope, self.prog_id,
            core::mem::take(&mut self.frames), core::mem::take(&mut self.try_frames),
            core::mem::take(&mut self.continuations), core::mem::take(&mut self.gen_callers),
        );
        let base = self.sp;
        self.ensure_stack(base + 4);
        self.stack[base] = JsValue::from_i32(target_mod_id as i32);
        self.sp = base + 1;
        self.pc = usize::MAX;
        let suspended = core::mem::replace(&mut self.heap.gc_suspended, true);
        if let CallOutcome::EnteredFrame = self.invoke_callable(hook_fn, JsValue::UNDEFINED, base, 1, base, INVOKE_APPLY, false) {
            let _ = self.step(200_000);
        }
        self.heap.gc_suspended = suspended;
        (
            self.sp, self.pc, self.scope, self.prog_id,
            self.frames, self.try_frames, self.continuations, self.gen_callers,
        ) = saved;
        self.modules[target_mod_id as usize].deferred_namespace
    }

    pub fn module_bind_deferred_import(&mut self, mod_id: u32, target_mod_id: u32, local_name: &str) {
        let idx = mod_id as usize;
        if idx >= self.modules.len() {
            return;
        }
        let Some(def_ns) = self.deferred_namespace(target_mod_id) else { return };
        let local_sr = self.strings.intern_str(local_name);
        let mod_env = self.modules[idx].module_env;
        self.heap.get_env_mut(mod_env).push_binding(local_sr, JsValue::from_obj(def_ns), SLOT_FROZEN);
    }
}
