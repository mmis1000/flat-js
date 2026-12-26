//! Code that the host runs while other code waits for the answer of a host call, or is paused by the debugger.

use crate::debug::DebugSavedState;
use crate::heap::Tracer;
use crate::value::{GcRef, JsValue};
use crate::vm::Vm;

/// The code that waits
pub(crate) struct OuterCall {
    state: DebugSavedState,
    stack: Vec<JsValue>,
    private_scope: Option<GcRef>,
    microtask_running: bool,
    microtask_target: Option<GcRef>,
    thenable_reject: Option<GcRef>,
    native_depth: u32,
    temp_roots: Vec<JsValue>,
    instance_proto: Option<GcRef>,
    max_depth: usize,
}

impl OuterCall {
    pub fn trace_roots(&self, t: &mut Tracer) {
        self.state.trace_roots(t);
        t.vals(&self.stack[..self.state.sp]);
        t.vals(&self.temp_roots);
        for r in [self.private_scope, self.microtask_target, self.thenable_reject, self.instance_proto] {
            t.opt(r);
        }
    }
}

impl Vm {
    /// Set the code that waits for a host call aside, so that other code can run. Promise jobs of that code stay
    /// queued until the outer code is done, as in a callback of a native function.
    pub fn enter_nested(&mut self) -> bool {
        if self.pending_host_call.is_none() {
            return false;
        }
        self.set_aside();
        self.switch_realm(0);
        true
    }

    /// Keep what runs for `leave_nested`, and be idle in the same realm.
    pub(crate) fn set_aside(&mut self) {
        let mut outer = OuterCall {
            stack: core::mem::take(&mut self.stack),
            private_scope: self.private_scope.take(),
            microtask_running: self.active_microtask_running,
            microtask_target: self.active_microtask_target.take(),
            thenable_reject: self.active_thenable_reject.take(),
            native_depth: self.native_depth,
            temp_roots: core::mem::take(&mut self.temp_roots),
            instance_proto: self.pending_instance_proto.take(),
            max_depth: self.max_depth,
            state: self.take_running_state(),
        };
        core::mem::swap(&mut self.microtasks, &mut outer.state.microtasks);
        // The limit is for all of them together
        self.max_depth -= (outer.state.frames.len() + outer.state.gen_callers.len()).min(self.max_depth);
        self.outer_calls.push(outer);
        self.enter_idle_state();
    }

    /// Go back to the code that was set aside. If it waited for an answer, it still does.
    pub fn leave_nested(&mut self) {
        self.enter_idle_state();
        let Some(mut outer) = self.outer_calls.pop() else { return };
        core::mem::swap(&mut self.microtasks, &mut outer.state.microtasks);
        self.switch_realm(outer.state.cur_realm_id);
        self.stack = outer.stack;
        self.private_scope = outer.private_scope;
        self.active_microtask_running = outer.microtask_running;
        self.active_microtask_target = outer.microtask_target;
        self.active_thenable_reject = outer.thenable_reject;
        self.native_depth = outer.native_depth;
        self.temp_roots = outer.temp_roots;
        self.pending_instance_proto = outer.instance_proto;
        self.max_depth = outer.max_depth;
        self.restore_running_state(outer.state);
    }
}
