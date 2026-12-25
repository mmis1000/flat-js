//! The instructions that `step` does not run itself

use super::*;

/// The macros that the instructions share. A macro can only use the local variables that it is given, so each
/// function defines them for its own: `instruction_macros!($ self, pc, sp, scope)`.
macro_rules! instruction_macros {
    ($d:tt $vm:ident, $pc:ident, $sp:ident, $scope:ident) => {
        #[allow(unused_macros)]
        macro_rules! sync_to_self {
            () => {{
                $vm.pc = $pc;
                $vm.sp = $sp;
                $vm.scope = $scope;
            }};
        }

        #[allow(unused_macros)]
        macro_rules! sync_from_self {
            () => {{
                $pc = $vm.pc;
                $sp = $vm.sp;
                $scope = $vm.scope;
            }};
        }

        // GC safepoint. Only use it where every live value is reachable from `self` (as the
        // first thing in an opcode, or once its operands are consumed): a `StrRef` or `GcRef`
        // held in a Rust local is not a root.
        #[allow(unused_macros)]
        macro_rules! maybe_gc {
            () => {
                if $vm.gc_due() {
                    sync_to_self!();
                    $vm.collect_garbage();
                    if crate::limits::exceeded() {
                        return $vm.end_slice();
                    }
                }
            };
        }

        #[allow(unused_macros)]
        macro_rules! handle_throw {
            ($d err:expr) => {{
                let err_val = $d err;
                sync_to_self!();
                if $vm.throw_value(err_val) {
                    sync_from_self!();
                    continue;
                } else {
                    $vm.last_error = err_val;
                    return StepResult::Thrown(err_val);
                }
            }};
        }

        #[allow(unused_macros)]
        macro_rules! ensure_primitive {
            ($d slot:expr, $d hint:expr, $d op_pc:expr) => {{
                if $vm.stack[$d slot].is_obj() {
                    sync_to_self!();
                    match $vm.coerce_object_at($d slot, $d hint, $d op_pc) {
                        CoerceOutcome::Ready => {
                            $sp = $vm.sp;
                            $scope = $vm.scope;
                            $pc = $d op_pc + 1;
                        }
                        CoerceOutcome::Called => {
                            sync_from_self!();
                            continue;
                        }
                        CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                        CoerceOutcome::Throw(err) => handle_throw!(err),
                    }
                }
            }};
        }
        #[allow(unused_macros)]
        macro_rules! ensure_numeric {
            ($d slot:expr, $d op_pc:expr) => {{
                ensure_primitive!($d slot, "number", $d op_pc);
                if $vm.stack[$d slot].is_sym() {
                    let err = make_error_obj(
                        &mut $vm.heap,
                        &mut $vm.strings,
                        &$vm.wk,
                        $vm.realm.type_error_proto,
                        "TypeError",
                        "Cannot convert a Symbol value to a number",
                    );
                    handle_throw!(err);
                }
            }};
        }
    };
}

mod calls;
mod classes;
mod control;
mod iteration;
mod objects;
mod operators;
mod properties;
mod suspend;
mod updates;
mod variables;

impl Vm {
    /// Execute the single instruction at `self.pc`, covering every opcode that `step` does not fully handle.
    /// Returns `Yielded` when `step` should go on with the next instruction.
    pub(super) fn step_slow(&mut self) -> StepResult {
        let op = if self.prog_id == 0 {
            self.code[self.pc]
        } else {
            self.extra_programs[self.prog_id - 1].code[self.pc]
        };
        match op {
            14 | 22 | 23 | 24 | 25 | 26 | 27 | 29 | 30 | 37 | 38 | 39 | 40 | 41 | 42 | 58 | 60 | 61 | 62 | 163 => self.op_variable(op),
            28 | 31 | 32 | 33 | 34 | 35 | 36 | 59 => self.op_property(op),
            63 | 78 | 114 | 144 | 159 | 160 | 161 => self.op_object(op),
            75 | 76 | 77 | 142 | 143 => self.op_literal(op),
            43 | 51 | 52 | 53 | 54 | 55 | 56 | 57 | 141 => self.op_call(op),
            44 | 45 | 46 | 47 | 48 | 49 | 50 | 115 | 132 | 150 | 151 | 152 => self.op_control(op),
            64 | 65 | 66 | 67 | 68 | 70 | 162 => self.op_iterator(op),
            69 | 71 | 72 => self.op_iterator_result(op),
            79 | 80 | 81 | 82 | 83 | 84 | 85 | 86 | 87 | 88 | 89 | 90 | 91 | 93 | 95 | 96 | 97 | 98 | 122 | 123 | 125 => self.op_operator(op),
            99 | 100 | 101 | 102 | 103 | 104 | 105 | 106 | 107 | 108 | 109 | 110 | 111 | 112 | 113 | 116 | 117 | 118 | 119 | 120 | 121 | 126 | 127 | 128 | 129 | 130 | 131 => self.op_update(op),
            133 | 134 | 135 | 136 | 145 | 146 | 147 | 148 | 149 | 153 => self.op_class(op),
            154 | 155 | 156 | 157 | 158 => self.op_decorator(op),
            137 | 138 | 140 => self.op_suspend(op),
            139 => self.op_yield_star(op),
            other => {
                self.pc += 1;
                let err = VmError::UnsupportedOpcode(other);
                self.last_vm_error = Some(err);
                StepResult::Error(err)
            }
        }
    }
}
