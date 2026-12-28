//! Proper tail calls: a call in tail position of a strict function takes the place of that function, so that any number
//! of them needs no more than one frame. The debugger turns this off, because it shows the frames.

use super::*;

/// How many jumps can be between a call and the `return` that it is the value of
const MAX_JUMPS: usize = 16;

impl Vm {
    /// Whether all that is left to do at `pc` is to return the value on the stack
    pub(super) fn returns_next(&self, mut pc: usize) -> bool {
        let code = if self.prog_id == 0 { &self.code } else { &self.extra_programs[self.prog_id - 1].code };
        for _ in 0..MAX_JUMPS {
            pc = match code[pc..] {
                [op::RETURN | op::RETURN_IN_TRY_CATCH_FINALLY, ..] => return true,
                [op::NOP, ..] => pc + 1,
                // Other words than positive ones refer to the pool
                [op::LITERAL, address, op::JUMP, ..] if address > 0 => address as usize,
                _ => return false,
            };
        }
        false
    }

    /// Whether the call before `self.pc` is in tail position
    #[inline(always)]
    fn is_tail_call(&self) -> bool {
        self.strict && !self.debug_enabled && self.returns_next(self.pc) && self.can_leave_early()
    }

    /// Whether nothing of the running function is needed after its last call
    fn can_leave_early(&self) -> bool {
        self.invoke_type == INVOKE_APPLY
            && !self.is_top_level
            && !self.is_eval
            && !self.frames.is_empty()
            && !self.gen_callers.last().is_some_and(|gc| gc.gen_frame_base == self.frames.len())
            && self.try_frames[self.try_base..].iter().all(|tf| match tf.state {
                TryState::Try => false,
                TryState::Catch => tf.finally_addr < 0,
                TryState::Finally => true,
            })
    }

    /// Enter an ordinary function of the current realm in place of the running one, if the call is in tail position.
    /// Returns `false`, having changed nothing, otherwise.
    #[inline(always)]
    pub(super) fn try_replace_function(&mut self, callee: JsValue, this_val: JsValue, arg_start: usize, arg_count: usize) -> bool {
        if !self.is_tail_call() {
            return false;
        }
        let Some(HeapObj::Fn(f)) = callee.as_obj().map(|r| self.heap.get(r)) else { return false };
        if !matches!(f.fn_type, fn_type::FUNCTION_DECLARATION..=fn_type::SET_ACCESSOR) || f.realm_id != self.cur_realm_id || self.pending_new_target.is_some() {
            return false;
        }
        (self.prog_id, self.pc, self.scope) = (f.prog_id, f.entry, f.capture);
        self.stack.copy_within(arg_start..arg_start + arg_count, self.arg_base);
        self.arg_count = arg_count;
        self.sp = self.arg_base + arg_count;
        self.this_val = this_val;
        self.callee = callee;
        self.new_target = JsValue::UNDEFINED;
        self.try_frames.truncate(self.try_base);
        true
    }

    /// The same for what calls a function in another way: leave the running function, and call from its caller.
    pub(super) fn try_tail_call(&mut self, callee: JsValue, this_val: JsValue, arg_start: usize, arg_count: usize) -> Option<CallOutcome> {
        if self.try_replace_function(callee, this_val, arg_start, arg_count) {
            return Some(CallOutcome::EnteredFrame);
        }
        // Other built-ins have to return to something before the program can go on, so their caller may stay
        let is_indirect = match self.heap.get(callee.as_obj()?) {
            HeapObj::Fn(f) => matches!(f.fn_type, fn_type::FUNCTION_DECLARATION..=fn_type::SET_ACCESSOR),
            HeapObj::NativeFn(f) => matches!(f.id, B_FN_CALL | B_FN_APPLY | B_REFLECT_APPLY),
            HeapObj::BoundFn(_) => true,
            // The error for a revoked one belongs to the realm of the running function
            HeapObj::Proxy(p) => p.handler.is_some(),
            _ => false,
        };
        let is_plain = |f: &CallFrame| matches!(f.kind, FrameType::Normal) && f.pc != usize::MAX && f.restore_sp == 0;
        if !is_indirect || !self.is_tail_call() || !self.frames.last().is_some_and(is_plain) {
            return None;
        }
        let caller = self.frames.pop()?;
        self.try_frames.truncate(self.try_base);
        self.prog_id = caller.prog_id;
        self.pc = caller.pc;
        self.scope = caller.scope;
        self.arg_base = caller.arg_base;
        self.arg_count = caller.arg_count;
        self.is_top_level = caller.is_top_level;
        self.is_eval = caller.is_eval;
        self.this_val = caller.this_val;
        self.callee = caller.callee;
        self.invoke_type = caller.invoke_type;
        self.strict = caller.strict;
        self.try_base = caller.try_base;
        self.switch_realm(caller.realm_id);
        // Where they are when the caller itself calls something
        let start = arg_start.min(caller.ret_dst + 3);
        self.stack.copy_within(arg_start..arg_start + arg_count, start);
        self.sp = start + arg_count;
        Some(self.invoke_callable(callee, this_val, start, arg_count, caller.ret_dst, INVOKE_APPLY, false))
    }
}
