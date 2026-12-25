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
            op::ENTER_WITH | op::GET_STATIC | op::GET_STATIC_KEEP_CTX | op::GET_STATIC_UNCHECKED
            | op::GET_STATIC_UNCHECKED_KEEP_CTX | op::SET_INITIALIZED | op::SET_INITIALIZED_STATIC
            | op::SET_STATIC | op::SET_STATIC_UNCHECKED | op::RESOLVE_SCOPE | op::RESOLVE_SCOPE_GET_VALUE
            | op::DE_TDZ | op::DE_TDZ_STATIC | op::FREEZE_VARIABLE | op::FREEZE_VARIABLE_STATIC | op::TYPEOF
            | op::TYPEOF_REFERENCE | op::TYPEOF_STATIC_REFERENCE | op::TYPEOF_STATIC_REFERENCE_UNCHECKED
            | op::RESOLVE_FUNCTION_VAR => self.op_variable(op),
            op::SET | op::SET_KEEP_CTX | op::SET_MULTIPLE | op::DEFINE_KEEP_CTX | op::SET_PROTOTYPE_KEEP_CTX
            | op::GET | op::GET_KEEP_CTX | op::TO_PROPERTY_KEY => self.op_property(op),
            op::INSTANCE_OF | op::B_IN | op::DELETE | op::MAKE_SUPER_REFERENCE | op::TO_STRING
            | op::REQUIRE_OBJECT_COERCIBLE | op::REQUIRE_ITERATOR_RESULT => self.op_object(op),
            op::OBJECT_REST | op::OBJECT_SPREAD | op::REGEXP_LITERAL | op::ARRAY_SPREAD | op::TEMPLATE_OBJECT => self.op_literal(op),
            op::DEFINE_FUNCTION | op::CALL | op::CALL_RESOLVED | op::CALL_AS_EVAL | op::CALL_AS_EVAL_RESOLVED
            | op::NEW | op::CALL_VALUE | op::EXPAND_ARGUMENT_ARRAY | op::SUPER_CALL => self.op_call(op),
            op::RETURN | op::RETURN_IN_TRY_CATCH_FINALLY | op::THROW | op::THROW_IN_TRY_CATCH_FINALLY
            | op::BREAK_IN_TRY_CATCH_FINALLY | op::EXIT_TRY_CATCH_FINALLY | op::INIT_TRY_CATCH
            | op::THROW_REFERENCE_ERROR | op::DEBUGGER | op::ADD_DISPOSABLE_RESOURCE | op::DISPOSE_RESOURCES
            | op::PENDING_COMPLETION => self.op_control(op),
            op::GET_PROPERTY_ITERATOR | op::GET_ITERATOR | op::GET_ASYNC_ITERATOR | op::ITERATOR_NEXT
            | op::ASYNC_ITERATOR_NEXT | op::NEXT_ENTRY | op::ASYNC_ITERATOR_RETURN => self.op_iterator(op),
            op::ITERATOR_CLOSE | op::ENTRY_IS_DONE | op::ENTRY_GET_VALUE => self.op_iterator_result(op),
            op::B_PLUS | op::B_MINUS | op::B_CARET | op::B_AMPERSAND | op::B_BAR | op::B_GREATER_THAN
            | op::B_GREATER_THAN_GREATER_THAN | op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN
            | op::B_GREATER_THAN_EQUALS | op::B_LESS_THAN | op::B_LESS_THAN_LESS_THAN | op::B_LESS_THAN_EQUALS
            | op::B_EQUALS_EQUALS | op::B_EXCLAMATION_EQUALS | op::B_ASTERISK | op::B_SLASH | op::B_PERCENT
            | op::B_ASTERISK_ASTERISK | op::PREFIX_UNARY_PLUS | op::PREFIX_UNARY_MINUS | op::PREFIX_TILDE => self.op_operator(op),
            op::B_PLUS_EQUAL | op::B_PLUS_EQUAL_STATIC | op::B_PLUS_EQUAL_STATIC_UNCHECKED | op::B_MINUS_EQUAL
            | op::B_MINUS_EQUAL_STATIC | op::B_MINUS_EQUAL_STATIC_UNCHECKED | op::B_SLASH_EQUAL
            | op::B_SLASH_EQUAL_STATIC | op::B_SLASH_EQUAL_STATIC_UNCHECKED | op::B_ASTERISK_EQUAL
            | op::B_ASTERISK_EQUAL_STATIC | op::B_ASTERISK_EQUAL_STATIC_UNCHECKED
            | op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL
            | op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL_STATIC
            | op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN_EQUAL_STATIC_UNCHECKED | op::POST_FIX_MINUS_MINUS
            | op::POST_FIX_MINUS_MINUS_STATIC | op::POST_FIX_MINUS_MINUS_STATIC_UNCHECKED
            | op::POST_FIX_PLUS_PLUS | op::POST_FIX_PLUS_PLUS_STATIC
            | op::POST_FIX_PLUS_PLUS_STATIC_UNCHECKED | op::PREFIX_PLUS_PLUS | op::PREFIX_PLUS_PLUS_STATIC
            | op::PREFIX_PLUS_PLUS_STATIC_UNCHECKED | op::PREFIX_MINUS_MINUS | op::PREFIX_MINUS_MINUS_STATIC
            | op::PREFIX_MINUS_MINUS_STATIC_UNCHECKED => self.op_update(op),
            op::CREATE_CLASS | op::DEFINE_METHOD | op::DEFINE_GETTER | op::DEFINE_SETTER
            | op::DEFINE_CLASS_FIELD | op::INITIALIZE_STATIC_ELEMENTS | op::DEFINE_STATIC_BLOCK
            | op::CREATE_PRIVATE_NAME | op::DEFINE_PRIVATE_METHOD | op::DEFINE_AUTO_ACCESSOR => self.op_class(op),
            op::COLLECT_DECORATORS | op::BEGIN_DECORATORS | op::DEFINE_DECORATED_METHOD | op::APPLY_DECORATORS
            | op::FINISH_DECORATORS => self.op_decorator(op),
            op::YIELD | op::YIELD_RESUME | op::AWAIT => self.op_suspend(op),
            op::YIELD_STAR => self.op_yield_star(op),
            other => {
                self.pc += 1;
                let err = VmError::UnsupportedOpcode(other);
                self.last_vm_error = Some(err);
                StepResult::Error(err)
            }
        }
    }
}
