//! Non-reentrant flat-dispatch VM with explicit call frames, try/catch/finally
//! unwinding, callback continuations, host-call trampoline, fuel metering,
//! and precise GC safepoints.

use std::collections::VecDeque;

use crate::bigint::JsBigInt;
use crate::debug::DebugSavedState;
use crate::builtins::{
    advance_builtin_iterator, call_leaf_builtin, init_realm, is_native_constructor, make_error_obj,
    value_to_f64, value_to_string, Realm, WellKnownStrings, B_ARRAY_EVERY, B_ARRAY_FILTER, B_ARRAY_FIND,
    B_ARRAY_FIND_INDEX, B_ARRAY_FOR_EACH, B_ARRAY_MAP, B_ARRAY_REDUCE, B_ARRAY_SOME,
    B_BIGINT_CTOR, B_BOOLEAN_CTOR, B_DATE_CTOR, B_DEFAULT_CLASS_CTOR, B_FN_APPLY, B_FN_CALL, B_FN_PROTO_TO_STRING, B_FUNCTION_CTOR,
    B_ASYNC_FUNCTION_CTOR, B_ASYNC_GENERATOR_FUNCTION_CTOR, B_GENERATOR_FUNCTION_CTOR,
    B_GEN_NEXT, B_GEN_RETURN, B_GEN_THROW, B_GLOBAL_EVAL, B_ITER_NEXT, B_NUMBER_CTOR, B_OBJECT_PROTO_VALUE_OF,
    B_PROMISE_ALL, B_PROMISE_ALL_SETTLED, B_PROMISE_ANY, B_PROMISE_CATCH, B_PROMISE_CTOR,
    B_PROMISE_FINALLY, B_PROMISE_RACE, B_PROMISE_REJECT, B_PROMISE_RESOLVE, B_PROMISE_THEN,
    B_PROMISE_WITH_RESOLVERS, B_PROXY_CTOR, B_PROXY_REVOCABLE, B_REFLECT_APPLY,
    B_REFLECT_CONSTRUCT, B_REFLECT_GET, B_REFLECT_SET, B_REGEXP_CTOR, B_STRING_CTOR, B_SYMBOL_CTOR, B_SYMBOL_FOR,
    B_VM_EVAL_DEFERRED_MOD, B_VM_EXEC_MOD_BODY, B_VM_MOD_INFO, B_VM_MOD_SET_STATUS,
};
use crate::heap::{
    prop_list_define, prop_list_delete, prop_list_get, prop_list_set_data, ENV_GLOBAL,
    ENV_PARAM, ENV_VAR, Heap, HeapObj, JsArray,
    JsAutoAccessorFn, JsEnv, JsFn, JsGenerator, JsIterKind, JsIterator, JsObject, JsPrivateBrand,
    JsPromise, JsPromiseCombinator, JsPromiseResolver, JsProxy, JsRegExp, JsSuperRef,
    PromiseReaction, PropDesc, PropKey, PropKind, StringPool, SymbolTable, TypedArrayKind,
    COMB_ALL, COMB_ALL_SETTLED, COMB_ANY, COMB_RACE, GEN_COMPLETED, GEN_EXECUTING,
    GEN_RESUME_NEXT, GEN_RESUME_RETURN, GEN_RESUME_THROW, GEN_SUSPENDED_START,
    GEN_SUSPENDED_YIELD, PROMISE_FULFILLED, PROMISE_PENDING, PROMISE_REJECTED, SLOT_FN_NAME,
    SLOT_DELETABLE, SLOT_FROZEN, SLOT_FUNC_DECL, SLOT_LEXICAL, SLOT_TDZ, SLOT_VAR, SYM_ASYNC_DISPOSE, SYM_ASYNC_ITERATOR, SYM_DISPOSE, SYM_HAS_INSTANCE,
    SYM_ITERATOR, SYM_METADATA,
    SYM_TO_PRIMITIVE, SYM_TO_STRING_TAG, SYM_UNSCOPABLES,
};
pub(crate) use crate::heap::{ResolveKind, TryFrame, TryState};
use crate::value::{
    js_string_to_number, to_int32_f64, to_uint32_f64, GcRef, JsValue, StrRef,
};

const INITIAL_STACK_CAP: usize = 4096;
const INITIAL_CODE_CAP: usize = 16384;

pub(crate) const INVOKE_APPLY: u8 = 0;
const INVOKE_CONSTRUCT: u8 = 1;

const FN_TYPE_ARROW: u8 = 5;
const FN_TYPE_GETTER: u8 = 7;
const FN_TYPE_SETTER: u8 = 8;
const FN_TYPE_GEN_DECL: u8 = 10;
const FN_TYPE_GEN_EXPR: u8 = 11;
const FN_TYPE_GEN_METHOD: u8 = 12;
const FN_TYPE_ASYNC_GEN_DECL: u8 = 13;
const FN_TYPE_ASYNC_GEN_EXPR: u8 = 14;
const FN_TYPE_ASYNC_GEN_METHOD: u8 = 15;
const FN_TYPE_ASYNC_DECL: u8 = 16;
const FN_TYPE_ASYNC_EXPR: u8 = 17;
const FN_TYPE_ASYNC_ARROW: u8 = 18;
const FN_TYPE_ASYNC_METHOD: u8 = 19;
const FN_TYPE_DERIVED_CTOR: u8 = 20;

#[derive(Copy, Clone, Debug)]
pub(crate) enum ClassInitItem {
    Field {
        name: JsValue,
        storage: Option<GcRef>,
        initializer: GcRef,
    },
    PrivateBrandInstall {
        brand: GcRef,
    },
    StaticBlock {
        block_fn: GcRef,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct ClassInitFrame {
    receiver: GcRef,
    items: Vec<ClassInitItem>,
    index: usize,
    skip_finalize: bool,
    ret_dst: usize,
    restore_sp: usize,
    push_receiver: bool,
    caller_prog_id: usize,
    caller_pc: usize,
    caller_scope: GcRef,
    caller_arg_base: usize,
    caller_arg_count: usize,
    caller_is_top_level: bool,
    caller_is_eval: bool,
    caller_this_val: JsValue,
    caller_callee: JsValue,
    caller_invoke_type: u8,
    caller_strict: bool,
    caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct DecoratedElement {
    name: JsValue,
    kind: u8, // 0=method, 1=getter, 2=setter, 3=field
    is_static: bool,
    fn_ref: GcRef,
    decorators: Vec<(JsValue, GcRef)>,
}

#[derive(Clone, Debug)]
struct DecorationState {
    class_decorators: Vec<(JsValue, GcRef)>,
    pending: Vec<(JsValue, GcRef)>,
    elements: Vec<DecoratedElement>,
    metadata: GcRef,
    result_ctor: GcRef,
}

pub(crate) struct Microtask {
    reaction: PromiseReaction,
    is_rejected: bool,
    value: JsValue,
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct GenCallerFrame {
    pub(crate) gen_ref: GcRef,
    gen_sp_base: usize,
    gen_frame_base: usize,
    gen_try_base: usize,
    ret_dst: usize,
    caller_prog_id: usize,
    caller_pc: usize,
    pub(crate) caller_scope: GcRef,
    caller_arg_base: usize,
    caller_arg_count: usize,
    caller_is_top_level: bool,
    caller_is_eval: bool,
    caller_this_val: JsValue,
    caller_callee: JsValue,
    caller_invoke_type: u8,
    caller_strict: bool,
    caller_try_base: usize,
    stop_at_pc: usize,
    cont_idx: Option<usize>,
}

const VAR_TYPE_VAR: i32 = 1;
const VAR_TYPE_LET: i32 = 2;
const VAR_TYPE_CONST: i32 = 3;
const VAR_TYPE_PARAMETER: i32 = 4;
const VAR_TYPE_FUNCTION: i32 = 5;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum StepResult {
    Done(JsValue),
    Yielded,
    HostCall(u32),
    CompileRequest,
    DebuggerPause,
    Thrown(JsValue),
    Error(VmError),
}

const MOD_LINKED: u8 = 0;
const MOD_EVALUATING: u8 = 1;
const MOD_EVALUATED: u8 = 2;
const MOD_FAILED: u8 = 3;

pub struct VmModuleRecord {
    pub module_env: GcRef,
    pub module_scope: Option<GcRef>,
    pub namespace: Option<GcRef>,
    pub deferred_namespace: Option<GcRef>,
    pub meta: GcRef,
    pub prog_id: usize,
    pub body_offset: usize,
    pub status: u8,
    pub eval_error: JsValue,
    pub has_tla: bool,
    pub eager_deps: Vec<u32>,
}

pub struct CompiledProgram {
    pub code: Vec<i32>,
    pub negative_zero: Vec<bool>,
    pub pool: Vec<JsValue>,
    pub source_utf16: Vec<u16>,
    pub fn_spans: Vec<(usize, u32, u32)>,
}

#[derive(Clone, Debug)]
pub struct PendingCompile {
    pub source: String,
    pub direct: bool,
    pub compile_flags: u32,
    pub ret_dst: usize,
    pub override_proto: Option<GcRef>,
    pub caller_realm_id: u16,
    pub target_realm_id: u16,
    pub staging_code: Vec<i32>,
    pub staging_neg_zero: Vec<bool>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum VmError {
    UnsupportedOpcode(i32),
    UnsupportedLiteral(i32),
    TypeError,
    StackUnderflow,
    InvalidProgram,
    SnapshotError,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum FrameType {
    Normal,
    TopLevel,
    NativeContinuation(usize),
    CompileSetProto(GcRef),
    DerivedClassInit { proto: Option<GcRef>, ctor: Option<GcRef>, bind_this: bool },
    ModuleEval(u32),
    ProxyConstructCheck,
    OverrideReturn(JsValue),
    TypeofResult,
    WrapCustomIter,
    WrapAsyncFromSyncIter,
    PromiseExecutor(GcRef),
}

const YS_STAGE_STEP: u8 = 0;
const YS_STAGE_GET_ITER: u8 = 1;
const YS_STAGE_GET_ASYNC_ITER_GETTER: u8 = 2;
const YS_STAGE_GET_SYNC_ITER_GETTER: u8 = 3;
const YS_STAGE_GET_METHOD_GETTER: u8 = 4;
const YS_STAGE_GET_DONE_GETTER: u8 = 5;
const YS_STAGE_GET_VALUE_GETTER: u8 = 6;
const YS_STAGE_CLOSE_GET_RETURN: u8 = 7;
const YS_STAGE_CLOSE_CALL_RETURN: u8 = 8;
const YS_STAGE_AWAITED: u8 = 9;

#[derive(Clone, Debug)]
pub(crate) struct YieldStarCont {
    pub gen_ref: GcRef,
    pub stage: u8,
    pub target: JsValue,
    pub resume_kind: u8,
    pub resume_val: JsValue,
    pub has_arg: bool,
    pub done_flag: bool,
    pub op_pc: usize,
    pub next_pc: usize,
    pub slot: usize,
    pub caller_prog_id: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct ArraySpreadCont {
    pub dst_arr: GcRef,
    pub iterable: JsValue,
    pub iter_obj: JsValue,
    pub step_res: JsValue,
    /// 0 = waiting for @@iterator(), 1 = waiting for next(), 2 = waiting for done getter, 3 = waiting for value getter, 4 = waiting for @@iterator getter/proxy trap
    pub stage: u8,
    pub slot: usize,
    pub next_pc: usize,
    pub saved_sp: usize,
    pub caller_prog_id: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct DisposableMethodCont {
    pub val: JsValue,
    pub is_async: bool,
    /// 0 = waiting for @@asyncDispose getter/proxy, 1 = waiting for @@dispose getter/proxy
    pub stage: u8,
    pub disposables_id: u32,
    pub slot: usize,
    pub next_pc: usize,
    pub saved_sp: usize,
    pub caller_prog_id: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct DisposeResourceCont {
    pub is_async: bool,
    pub is_fallback: bool,
    pub op_pc: usize,
    pub saved_sp: usize,
    pub caller_prog_id: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct InstanceOfCont {
    pub left: JsValue,
    pub right: JsValue,
    /// false = waiting for @@hasInstance getter, true = waiting for @@hasInstance(left) call
    pub calling_method: bool,
    pub ret_slot: usize,
    pub next_pc: usize,
    pub caller_prog_id: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct ApplyDecoratorsCont {
    pub ctor_ref: GcRef,
    pub result_ctor: GcRef,
    pub metadata: GcRef,
    pub elements: Vec<DecoratedElement>,
    pub el_idx: usize,
    pub el_dec_idx: usize,
    pub cur_el_fn: GcRef,
    pub class_decorators: Vec<(JsValue, GcRef)>,
    pub cls_dec_idx: usize,
    pub cname: JsValue,
    pub slot: usize,
    pub next_pc: usize,
    pub saved_sp: usize,
    pub caller_prog_id: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct ObjectRestCont {
    pub src: JsValue,
    pub out: GcRef,
    pub pending: Vec<(PropKey, GcRef)>,
    pub index: usize,
    pub slot: usize,
    pub next_pc: usize,
    pub caller_prog_id: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
    /// 0 = normal getters, 1 = proxy ownKeys, 2 = proxy gopd, 3 = proxy get
    pub proxy_stage: u8,
    pub proxy_target: Option<GcRef>,
    pub proxy_handler: Option<GcRef>,
    pub excluded: Vec<PropKey>,
    pub proxy_keys: Vec<PropKey>,
    pub proxy_key_idx: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct WithUnscopablesCont {
    pub wo: GcRef,
    pub name: StrRef,
    pub env_parent: Option<GcRef>,
    /// 0 = waiting for `get [Symbol.unscopables]()`, 1 = waiting for `get unscopables[name]()`,
    /// 2 = waiting for `Proxy.has(wo, name)` (HasBinding),
    /// 3 = waiting for `Proxy.has(wo, name)` (GetBindingValue),
    /// 4 = waiting for `Proxy.has(wo, name)` (SetMutableBinding)
    pub stage: u8,
    /// 0 = normal Get/UpdateOp, 1 = ResolveScope (37), 2 = ResolveScopeGetValue (38), 3 = SetMutableBinding
    pub resolve_mode: u8,
    /// 0 = normal Get, or 116/119/126/129 for dynamic ++/--
    pub update_op: u8,
    pub set_val: JsValue,
    pub set_result_val: JsValue,
    pub ret_dst: usize,
    pub next_pc: usize,
    pub caller_prog_id: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct ReflectSetCont {
    /// 0 = waiting for Receiver.[[GetOwnProperty]](P), 1 = waiting for Receiver.[[DefineOwnProperty]](P, desc)
    pub stage: u8,
    pub receiver_proxy: GcRef,
    pub key: JsValue,
    pub val: JsValue,
    pub ret_dst: usize,
    pub caller_prog_id: usize,
    pub caller_pc: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct IterWrapCont {
    pub is_entry: bool,
    pub idx: usize,
    pub ret_dst: usize,
    pub caller_prog_id: usize,
    pub caller_pc: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct IterCloseCont {
    pub stage: u8, // 0 = waiting for `get return()`, 1 = waiting for `return()`
    pub iter_val: JsValue,
    pub suppress: bool,
    pub saved_sp: usize,
    pub next_pc: usize,
    pub caller_prog_id: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

const TP_STAGE_GET_EXOTIC: u8 = 0;
const TP_STAGE_CALL_EXOTIC: u8 = 1;
const TP_STAGE_GET_FIRST: u8 = 2;
const TP_STAGE_CALL_FIRST: u8 = 3;
const TP_STAGE_GET_SECOND: u8 = 4;
const TP_STAGE_CALL_SECOND: u8 = 5;

#[derive(Clone, Debug)]
pub(crate) struct ToPrimitiveCont {
    pub orig: JsValue,
    pub hint_kind: u8, // 0 = "default", 1 = "number", 2 = "string"
    pub stage: u8,
    pub slot: usize,
    pub op_pc: usize,
    pub saved_sp: usize,
    pub caller_prog_id: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
    pub then_update: Option<Box<UpdateOpCont>>,
}

#[derive(Clone, Debug)]
pub(crate) struct UpdateOpCont {
    pub is_static: bool,
    pub is_inc: bool,
    pub is_post: bool,
    pub checked: bool,
    pub stage: u8,
    pub target: JsValue,
    pub key: JsValue,
    pub result_val: JsValue,
    pub ret_dst: usize,
    pub next_pc: usize,
    pub caller_prog_id: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct ProxyCallTrapCont {
    pub p_target: GcRef,
    pub handler: GcRef,
    pub invoke_type: u8,
    pub this_val: JsValue,
    pub args: Vec<JsValue>,
    pub new_target: JsValue,
    pub ret_dst: usize,
    pub caller_prog_id: usize,
    pub caller_pc: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct CreateClassProtoCont {
    pub ctor_val: JsValue,
    pub super_ref: GcRef,
    pub name_val: JsValue,
    pub op_pc: usize,
    pub next_pc: usize,
    pub ret_dst: usize,
    pub caller_prog_id: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct CallAfterGetCont {
    pub receiver: JsValue,
    pub ret_dst: usize,
    pub fallback_sync_iter: bool,
    pub err_kind: u8, // 0 = sync iter, 1 = async iter, 2 = next
    pub cache_wrapper: Option<GcRef>,
    pub next_pc: usize,
    pub caller_prog_id: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct SettleThenGetterCont {
    pub promise_ref: GcRef,
    pub thenable: GcRef,
    pub saved_sp: usize,
    pub caller_prog_id: usize,
    pub caller_pc: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct PromiseResolveCtorCont {
    pub awaited: JsValue,
    pub async_from_sync: Option<(GcRef, bool, usize)>,
    pub saved_sp: usize,
    pub next_pc: usize,
    pub caller_prog_id: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_is_eval: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub(crate) enum NativeContinuation {
    ArrayCallback(ArrayCallbackFrame),
    ClassInit(ClassInitFrame),
    YieldStarNext(YieldStarCont),
    ArraySpread(ArraySpreadCont),
    ObjectRest(ObjectRestCont),
    ApplyDecorators(ApplyDecoratorsCont),
    InstanceOfCheck(InstanceOfCont),
    WithUnscopables(WithUnscopablesCont),
    ReflectSet(ReflectSetCont),
    IterWrapResult(IterWrapCont),
    IterClose(IterCloseCont),
    ToPrimitive(ToPrimitiveCont),
    ProxyCallTrap(ProxyCallTrapCont),
    CreateClassProto(CreateClassProtoCont),
    CallAfterGet(CallAfterGetCont),
    SettleThenGetter(SettleThenGetterCont),
    PromiseResolveCtor(PromiseResolveCtorCont),
    DisposableMethod(DisposableMethodCont),
    DisposeResource(DisposeResourceCont),
    UpdateOp(UpdateOpCont),
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct CallFrame {
    pub kind: FrameType,
    pub prog_id: usize,
    pub pc: usize,
    pub scope: GcRef,
    pub arg_base: usize,
    pub arg_count: usize,
    pub ret_dst: usize,
    pub restore_sp: usize,
    pub is_top_level: bool,
    pub is_eval: bool,
    pub saved_eval_result: JsValue,
    pub this_val: JsValue,
    pub callee: JsValue,
    pub invoke_type: u8,
    pub strict: bool,
    pub try_base: usize,
    pub realm_id: u16,
}

/// Non-reentrant continuation state for callback-taking array builtins
/// (`map`, `filter`, `reduce`, `forEach`, `some`, `every`, `find`, `findIndex`).
#[derive(Copy, Clone, Debug)]
pub(crate) struct ArrayCallbackFrame {
    pub builtin_id: u16,
    pub array_ref: GcRef,
    pub callback: GcRef,
    pub this_arg: JsValue,
    pub index: usize,
    pub len: usize,
    pub result_arr: Option<GcRef>,
    pub acc: JsValue,
    pub ret_dst: usize,
    pub caller_pc: usize,
    pub caller_scope: GcRef,
    pub caller_arg_base: usize,
    pub caller_arg_count: usize,
    pub caller_is_top_level: bool,
    pub caller_this_val: JsValue,
    pub caller_callee: JsValue,
    pub caller_invoke_type: u8,
    pub caller_strict: bool,
    pub caller_try_base: usize,
}

#[derive(Clone, Debug)]
pub struct PendingHostCall {
    pub host_id: u32,
    pub this_val: JsValue,
    pub args: Vec<JsValue>,
    pub ret_dst: usize,
}

pub struct Vm {
    pub(crate) code: Vec<i32>,
    pub(crate) negative_zero: Vec<bool>,
    pub(crate) code_len: usize,
    pub(crate) pool: Vec<JsValue>,
    pub(crate) main_source_utf16: Vec<u16>,
    pub(crate) main_fn_spans: Vec<(usize, u32, u32)>,
    pub(crate) default_ctor_sites: Vec<(GcRef, usize, usize)>,
    pub(crate) template_cache: Vec<(u16, usize, usize, GcRef)>,
    pub(crate) modules: Vec<VmModuleRecord>,
    pub(crate) stop_at_pc: usize,
    pub(crate) extra_programs: Vec<CompiledProgram>,
    staging_extra_code: Vec<i32>,
    staging_extra_neg_zero: Vec<bool>,
    stdlib_prog_count: usize,
    pub(crate) prog_id: usize,
    pub(crate) is_eval: bool,
    pub(crate) next_eval_is_script: bool,
    pub(crate) is_script_eval: bool,
    pub(crate) global_lex_names: Vec<StrRef>,
    pub(crate) global_var_names: Vec<StrRef>,
    pub(crate) pending_compile: Option<PendingCompile>,
    pub(crate) last_vm_error: Option<VmError>,
    pub(crate) pending_new_target: Option<JsValue>,
    pub(crate) new_target: JsValue,
    pub strings: StringPool,
    pub symbols: SymbolTable,
    pub wk: WellKnownStrings,
    pub heap: Heap,
    pub realm: Realm,
    pub realms: Vec<Realm>,
    pub cur_realm_id: u16,

    // Explicit VM execution roots
    pub(crate) stack: Vec<JsValue>,
    pub(crate) sp: usize,
    pub(crate) frames: Vec<CallFrame>,
    pub(crate) try_frames: Vec<TryFrame>,
    pub(crate) continuations: Vec<NativeContinuation>,
    pub(crate) gen_callers: Vec<GenCallerFrame>,
    pub(crate) microtasks: VecDeque<Microtask>,
    active_microtask_target: Option<GcRef>,
    active_microtask_running: bool,
    class_static_inits: Vec<(GcRef, Vec<ClassInitItem>)>,
    class_instance_inits: Vec<(GcRef, Vec<ClassInitItem>)>,
    disposables: Vec<(u32, Vec<(JsValue, Option<GcRef>, bool, bool)>)>,
    next_disposables_id: u32,
    decorations: Vec<(GcRef, DecorationState)>,
    pub(crate) root_env: GcRef,
    pub(crate) scope: GcRef,
    pub(crate) pc: usize,
    pub(crate) arg_base: usize,
    pub(crate) arg_count: usize,
    pub(crate) is_top_level: bool,
    pub(crate) this_val: JsValue,
    pub(crate) callee: JsValue,
    pub(crate) invoke_type: u8,
    pub(crate) strict: bool,
    pub(crate) try_base: usize,
    pub(crate) eval_result: JsValue,
    pub(crate) temp_roots: Vec<JsValue>,
    pub(crate) pending_host_call: Option<PendingHostCall>,
    pub(crate) last_result: JsValue,
    pub(crate) last_error: JsValue,
    pub(crate) debug_enabled: bool,
    pub(crate) debug_saved_state: Option<Box<DebugSavedState>>,

    // Reusable scratch buffers
    name_scratch: Vec<StrRef>,
    flag_scratch: Vec<u8>,
    pub(crate) root_refs_scratch: Vec<GcRef>,
    arg_scratch: Vec<JsValue>,
}

impl Vm {
    pub fn new() -> Self {
        let mut strings = StringPool::new();
        let symbols = SymbolTable::new(&mut strings);
        let wk = WellKnownStrings::new(&mut strings);
        let mut heap = Heap::new();
        let root_env = heap.alloc(HeapObj::Env(JsEnv::new(None, &[])));
        heap.get_env_mut(root_env).env_kind = ENV_GLOBAL;
        let realm = init_realm(&mut heap, &mut strings, &wk, root_env);
        let global_this = JsValue::from_obj(realm.global_obj);
        let mut vm = Self {
            code: vec![0; INITIAL_CODE_CAP],
            negative_zero: vec![false; INITIAL_CODE_CAP],
            code_len: 0,
            pool: Vec::new(),
            main_source_utf16: Vec::new(),
            main_fn_spans: Vec::new(),
            default_ctor_sites: Vec::new(),
            template_cache: Vec::new(),
            modules: Vec::new(),
            stop_at_pc: usize::MAX,
            extra_programs: Vec::new(),
            staging_extra_code: Vec::new(),
            staging_extra_neg_zero: Vec::new(),
            stdlib_prog_count: 0,
            prog_id: 0,
            is_eval: false,
            next_eval_is_script: false,
            is_script_eval: false,
            global_lex_names: Vec::new(),
            global_var_names: Vec::new(),
            pending_compile: None,
            last_vm_error: None,
            pending_new_target: None,
            new_target: JsValue::UNDEFINED,
            strings,
            symbols,
            wk,
            heap,
            realm,
            realms: vec![realm],
            cur_realm_id: 0,
            stack: vec![JsValue::UNDEFINED; INITIAL_STACK_CAP],
            sp: 0,
            frames: Vec::with_capacity(64),
            try_frames: Vec::with_capacity(16),
            continuations: Vec::new(),
            gen_callers: Vec::new(),
            microtasks: VecDeque::new(),
            active_microtask_target: None,
            active_microtask_running: false,
            class_static_inits: Vec::new(),
            class_instance_inits: Vec::new(),
            disposables: Vec::new(),
            next_disposables_id: 1,
            decorations: Vec::new(),
            root_env,
            scope: root_env,
            pc: 0,
            arg_base: 0,
            arg_count: 0,
            is_top_level: true,
            this_val: global_this,
            callee: JsValue::UNDEFINED,
            invoke_type: INVOKE_APPLY,
            strict: false,
            try_base: 0,
            eval_result: JsValue::UNDEFINED,
            temp_roots: Vec::new(),
            pending_host_call: None,
            last_result: JsValue::UNDEFINED,
            last_error: JsValue::UNDEFINED,
            debug_enabled: false,
            debug_saved_state: None,
            name_scratch: Vec::with_capacity(16),

            flag_scratch: Vec::with_capacity(16),
            root_refs_scratch: Vec::with_capacity(128),
            arg_scratch: Vec::with_capacity(16),
        };
        vm.boot_precompiled_builtins();
        vm
    }

    fn boot_precompiled_builtins(&mut self) {
        let words = crate::precompiled_builtins::STDLIB_WORDS;
        let end = words.len();
        if end < 8 { return; }
        let code = words.to_vec();
        let negative_zero = vec![false; end];
        let pool = vec![JsValue::EMPTY; end];
        let internals = crate::builtins::make_stdlib_internals(
            &mut self.heap,
            &mut self.strings,
            self.realm.function_proto,
            self.realm.object_proto,
        );
        let vm_key = self.strings.intern_str("__vm__");
        let mut boot_env_obj = JsEnv::new(Some(self.root_env), &[vm_key]);
        boot_env_obj.set_slot(0, JsValue::from_obj(internals));
        let boot_env = self.heap.alloc(HeapObj::Env(boot_env_obj));
        self.extra_programs.push(CompiledProgram { code, negative_zero, pool, source_utf16: Vec::new(), fn_spans: Vec::new() });
        let prog_id = self.extra_programs.len();
        self.stdlib_prog_count = prog_id;
        self.prog_id = prog_id;
        self.pc = 0;
        self.scope = boot_env;
        self.is_top_level = true;
        let _ = self.step(2_000_000);
        self.reset_execution();
    }

    pub fn switch_realm(&mut self, target_realm_id: u16) -> u16 {
        let prev = self.cur_realm_id;
        if target_realm_id == prev || (target_realm_id as usize) >= self.realms.len() {
            return prev;
        }
        self.realms[prev as usize] = self.realm;
        let next = self.realms[target_realm_id as usize];
        self.realm = next;
        self.root_env = next.root_env;
        self.cur_realm_id = target_realm_id;
        self.heap.alloc_realm_id = target_realm_id;
        prev
    }

    /// Create an isolated JS Realm (ES262 `InitializeHostDefinedRealm` / `$262.createRealm()`),
    /// boot precompiled JS builtins inside it (OUTSIDE `vm_step`), and return its `globalThis`.
    pub fn create_realm(&mut self) -> JsValue {
        let saved_realm = self.cur_realm_id;
        let saved_prog_id = self.prog_id;
        let saved_pc = self.pc;
        let saved_scope = self.scope;
        let saved_sp = self.sp;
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
        let saved_new_target = self.new_target;
        let saved_pending_nt = self.pending_new_target;
        let saved_frames = core::mem::take(&mut self.frames);
        let saved_try_frames = core::mem::take(&mut self.try_frames);
        let saved_conts = core::mem::take(&mut self.continuations);
        let saved_gen_callers = core::mem::take(&mut self.gen_callers);
        let saved_microtasks = core::mem::take(&mut self.microtasks);
        let saved_pending_host = self.pending_host_call.take();
        let saved_gc_threshold = self.heap.gc_threshold();
        self.heap.set_gc_threshold(usize::MAX);

        let new_realm_id = self.realms.len() as u16;
        self.realms[saved_realm as usize] = self.realm;
        self.heap.alloc_realm_id = new_realm_id;
        let mut new_root_env_obj = JsEnv::new(None, &[]);
        new_root_env_obj.env_kind = ENV_GLOBAL;
        let new_root_env = self.heap.alloc(HeapObj::Env(new_root_env_obj));
        let new_realm = init_realm(&mut self.heap, &mut self.strings, &self.wk, new_root_env);
        self.realms.push(new_realm);
        self.realm = new_realm;
        self.root_env = new_root_env;
        self.cur_realm_id = new_realm_id;

        if self.stdlib_prog_count > 0 {
            let internals = crate::builtins::make_stdlib_internals(
                &mut self.heap,
                &mut self.strings,
                self.realm.function_proto,
                self.realm.object_proto,
            );
            let vm_key = self.strings.intern_str("__vm__");
            let mut boot_env_obj = JsEnv::new(Some(self.root_env), &[vm_key]);
            boot_env_obj.set_slot(0, JsValue::from_obj(internals));
            let boot_env = self.heap.alloc(HeapObj::Env(boot_env_obj));
            self.prog_id = 1;
            self.pc = 0;
            self.scope = boot_env;
            self.is_top_level = true;
            self.is_eval = false;
            self.strict = false;
            self.try_base = 0;
            self.this_val = JsValue::from_obj(self.realm.global_obj);
            self.callee = JsValue::UNDEFINED;
            self.invoke_type = INVOKE_APPLY;
            self.ensure_stack(saved_sp + 64);
            self.sp = saved_sp + 4;
            let _ = self.step(2_000_000);
        }

        let new_global = JsValue::from_obj(self.realm.global_obj);
        self.realms[new_realm_id as usize] = self.realm;

        // Restore caller VM state
        let orig_realm = self.realms[saved_realm as usize];
        self.realm = orig_realm;
        self.root_env = orig_realm.root_env;
        self.cur_realm_id = saved_realm;
        self.heap.alloc_realm_id = saved_realm;
        self.prog_id = saved_prog_id;
        self.pc = saved_pc;
        self.scope = saved_scope;
        self.sp = saved_sp;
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
        self.new_target = saved_new_target;
        self.pending_new_target = saved_pending_nt;
        self.frames = saved_frames;
        self.try_frames = saved_try_frames;
        self.continuations = saved_conts;
        self.gen_callers = saved_gen_callers;
        self.microtasks = saved_microtasks;
        self.pending_host_call = saved_pending_host;
        self.heap.set_gc_threshold(saved_gc_threshold);

        new_global
    }

    /// Define a global variable (including host capabilities via `JsValue::from_host(id)`).
    pub fn define_global(&mut self, name: &str, value: JsValue) {
        let k = self.strings.intern_str(name);
        self.heap
            .define_own_str_prop(self.realm.global_obj, k, PropDesc::data(value));
    }

    pub fn set_program_source(&mut self, prog_id: usize, source_utf16: Vec<u16>, fn_spans: Vec<(usize, u32, u32)>) {
        if prog_id == 0 {
            self.main_source_utf16 = source_utf16;
            self.main_fn_spans = fn_spans;
        } else if let Some(ep) = self.extra_programs.get_mut(prog_id - 1) {
            ep.source_utf16 = source_utf16;
            ep.fn_spans = fn_spans;
        }
    }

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
        });
        id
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
        let pool = vec![JsValue::EMPTY; end];
        self.extra_programs.push(CompiledProgram { code, negative_zero, pool, source_utf16: Vec::new(), fn_spans: Vec::new() });
        let prog_id = self.extra_programs.len();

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

        let res = self.step(1_000_000);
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
        let idx = mod_id as usize;
        if idx >= self.modules.len() {
            return;
        }
        let Some(ns_ref) = self.modules[idx].namespace else {
            return;
        };
        let mut props = Vec::with_capacity(entries.len() + 1);
        let mut mns = Vec::with_capacity(entries.len());
        for (ename, tmod, tlocal) in entries {
            let esr = self.strings.intern_str(ename);
            if tlocal.is_empty() {
                // Namespace re-export (`export * as ns from ...`)
                let val = self
                    .modules
                    .get(*tmod as usize)
                    .and_then(|r| r.namespace)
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

    pub fn module_set_deps(&mut self, mod_id: u32, has_tla: bool, eager_deps: Vec<u32>) {
        if let Some(m) = self.modules.get_mut(mod_id as usize) {
            m.has_tla = has_tla;
            m.eager_deps = eager_deps;
        }
    }

    fn ready_for_sync_execution(&self, mod_id: u32, seen: &mut Vec<u32>) -> bool {
        if seen.contains(&mod_id) {
            return true;
        }
        seen.push(mod_id);
        let Some(m) = self.modules.get(mod_id as usize) else {
            return true;
        };
        if m.status == MOD_EVALUATED || m.status == MOD_FAILED {
            return true;
        }
        if m.status == MOD_EVALUATING || m.has_tla {
            return false;
        }
        let deps = m.eager_deps.clone();
        for d in deps {
            if !self.ready_for_sync_execution(d, seen) {
                return false;
            }
        }
        true
    }

    fn collect_deferred_eval_order(&self, mod_id: u32, visited: &mut Vec<u32>, out: &mut Vec<u32>) {
        if visited.contains(&mod_id) {
            return;
        }
        visited.push(mod_id);
        let Some(m) = self.modules.get(mod_id as usize) else {
            return;
        };
        if m.status != MOD_LINKED {
            return;
        }
        let deps = m.eager_deps.clone();
        for d in deps {
            self.collect_deferred_eval_order(d, visited, out);
        }
        out.push(mod_id);
    }

    pub fn module_bind_deferred_import(&mut self, mod_id: u32, target_mod_id: u32, local_name: &str) {
        let idx = mod_id as usize;
        let tidx = target_mod_id as usize;
        if idx >= self.modules.len() || tidx >= self.modules.len() {
            return;
        }
        let def_ns = if let Some(existing) = self.modules[tidx].deferred_namespace {
            existing
        } else {
            let Some(ns_ref) = self.modules[tidx].namespace else {
                return;
            };
            let trigger_ref = self.heap.alloc(HeapObj::NativeFn(crate::heap::JsNativeFn {
                id: B_VM_EVAL_DEFERRED_MOD,
                realm_id: 0,
                name: self.wk.empty,
                length: target_mod_id,
                proto: Some(self.realm.function_proto),
                props: None,
            }));
            let hook_name = self.strings.intern_str("[makeDeferredNs]");
            let hook_fn = self
                .heap
                .env_resolve_opt(self.root_env, hook_name)
                .map(|(er, slot)| self.heap.get_env(er).get_slot(slot))
                .unwrap_or(JsValue::UNDEFINED);
            if !hook_fn.is_obj() {
                return;
            }
            self.sp = 0;
            self.frames.clear();
            self.try_frames.clear();
            self.continuations.clear();
            self.gen_callers.clear();
            self.ensure_stack(4);
            self.stack[0] = JsValue::from_obj(ns_ref);
            self.stack[1] = JsValue::from_obj(trigger_ref);
            self.sp = 2;
            self.pc = usize::MAX;
            match self.invoke_callable(hook_fn, JsValue::UNDEFINED, 0, 2, 0, INVOKE_APPLY, false) {
                CallOutcome::EnteredFrame => {
                    let _ = self.step(200_000);
                }
                _ => {}
            }
            let Some(created) = self.stack[0].as_obj() else {
                return;
            };
            self.modules[tidx].deferred_namespace = Some(created);
            created
        };
        let local_sr = self.strings.intern_str(local_name);
        let mod_env = self.modules[idx].module_env;
        self.heap.get_env_mut(mod_env).push_binding(local_sr, JsValue::from_obj(def_ns), SLOT_FROZEN);
    }

    fn lookup_fn_source(&mut self, prog_id: usize, offset: usize) -> Option<StrRef> {
        let (src, spans) = if prog_id == 0 {
            (&self.main_source_utf16, &self.main_fn_spans)
        } else {
            let ep = self.extra_programs.get(prog_id - 1)?;
            (&ep.source_utf16, &ep.fn_spans)
        };
        let &(_, s, e) = spans.iter().find(|(pc, _, _)| *pc == offset)?;
        let start = s as usize;
        let end = e as usize;
        if end <= start || end > src.len() {
            return None;
        }
        // Normalize CR / CRLF line terminators to LF per ES262 Function.prototype.toString
        let slice = &src[start..end];
        let mut norm = Vec::with_capacity(slice.len());
        let mut i = 0;
        while i < slice.len() {
            let cu = slice[i];
            if cu == 0x0D {
                norm.push(0x0A);
                if i + 1 < slice.len() && slice[i + 1] == 0x0A {
                    i += 1;
                }
            } else {
                norm.push(cu);
            }
            i += 1;
        }
        Some(self.strings.intern_utf16(&norm))
    }

    pub fn last_result(&self) -> JsValue {
        self.last_result
    }

    pub fn last_error(&self) -> JsValue {
        self.last_error
    }

    pub fn pending_host_call(&self) -> Option<&PendingHostCall> {
        self.pending_host_call.as_ref()
    }

    /// Resume after `StepResult::HostCall` with a return value from the host.
    pub fn resume_host_return(&mut self, val: JsValue) -> Result<(), VmError> {
        let pending = self.pending_host_call.take().ok_or(VmError::TypeError)?;
        self.sp = pending.ret_dst;
        self.ensure_stack(self.sp + 1);
        self.stack[self.sp] = val;
        self.sp += 1;
        Ok(())
    }

    /// Resume after `StepResult::HostCall` by throwing a JS error value.
    pub fn resume_host_throw(&mut self, err: JsValue) -> StepResult {
        if self.pending_host_call.take().is_none() {
            return StepResult::Error(VmError::TypeError);
        }
        if self.throw_value(err) {
            StepResult::Yielded
        } else {
            self.last_error = err;
            StepResult::Thrown(err)
        }
    }

    #[inline]
    pub fn put_word(&mut self, idx: usize, word: f64) {
        if idx >= self.code.len() {
            let next = (idx + 1).next_power_of_two();
            self.code.resize(next, 0);
            self.negative_zero.resize(next, false);
        }
        self.code[idx] = word as i32;
        self.negative_zero[idx] = word.to_bits() == 0x8000_0000_0000_0000;
    }

    pub fn load_words(&mut self, words: &[f64]) -> Result<(), VmError> {
        for (i, &w) in words.iter().enumerate() {
            self.put_word(i, w);
        }
        self.prepare(words.len())
    }

    #[inline(always)]
    fn literal_pool_word_mask(i: usize) -> u32 {
        // Matches JS `(i * 0x9e3779b9 | 0) ^ (i >>> 1) ^ (i << 3)` including f64 rounding when `i * 0x9e3779b9 >= 2^53`.
        let prod_f64 = (i as f64) * (0x9e37_79b9_u32 as f64);
        let prod_u32 = (prod_f64 as i64) as u32;
        let iu = i as u32;
        let x = prod_u32 ^ (iu >> 1) ^ (iu << 3);
        x ^ (x >> 15) ^ (x << 15)
    }

    fn decode_pool_literal(&mut self, prog_id: usize, pos: usize) -> JsValue {
        let decode_word = |code: &[i32], i: usize| -> i32 {
            (code[i] as u32 ^ Self::literal_pool_word_mask(i)) as i32
        };
        let (tag, len) = if prog_id == 0 {
            (decode_word(&self.code, pos), decode_word(&self.code, pos + 1) as usize)
        } else {
            let ep = &self.extra_programs[prog_id - 1];
            (decode_word(&ep.code, pos), decode_word(&ep.code, pos + 1) as usize)
        };
        let val = match tag {
            1 => {
                let w = if prog_id == 0 {
                    decode_word(&self.code, pos + 2)
                } else {
                    decode_word(&self.extra_programs[prog_id - 1].code, pos + 2)
                };
                JsValue::from_bool(w != 0)
            }
            2 => {
                let (lo, hi) = if prog_id == 0 {
                    (decode_word(&self.code, pos + 2) as u32 as u64, decode_word(&self.code, pos + 3) as u32 as u64)
                } else {
                    let ep = &self.extra_programs[prog_id - 1];
                    (decode_word(&ep.code, pos + 2) as u32 as u64, decode_word(&ep.code, pos + 3) as u32 as u64)
                };
                JsValue::from_number(f64::from_bits((hi << 32) | lo))
            }
            3 => {
                let mut utf16_buf: Vec<u16> = Vec::with_capacity(len);
                if prog_id == 0 {
                    for j in 0..len {
                        utf16_buf.push(decode_word(&self.code, pos + 2 + j) as u16);
                    }
                } else {
                    let ep = &self.extra_programs[prog_id - 1];
                    for j in 0..len {
                        utf16_buf.push(decode_word(&ep.code, pos + 2 + j) as u16);
                    }
                }
                JsValue::from_str(self.strings.intern_utf16(&utf16_buf))
            }
            4 => {
                let mut text = String::with_capacity(len);
                if prog_id == 0 {
                    for j in 0..len {
                        text.push((decode_word(&self.code, pos + 2 + j) as u8) as char);
                    }
                } else {
                    let ep = &self.extra_programs[prog_id - 1];
                    for j in 0..len {
                        text.push((decode_word(&ep.code, pos + 2 + j) as u8) as char);
                    }
                }
                let bi = JsBigInt::parse_str(&text).unwrap_or_else(JsBigInt::zero);
                JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(bi)))
            }
            _ => JsValue::UNDEFINED,
        };
        if prog_id == 0 {
            self.pool[pos] = val;
        } else {
            self.extra_programs[prog_id - 1].pool[pos] = val;
        }
        val
    }

    pub fn prepare(&mut self, end: usize) -> Result<(), VmError> {
        if end < 8 || end > self.code.len() {
            return Err(VmError::InvalidProgram);
        }
        self.code_len = end;
        self.pool.clear();
        self.pool.resize(end, JsValue::EMPTY);
        self.reset_execution();
        Ok(())
    }

    pub fn put_extra_word(&mut self, idx: usize, word: f64) {
        if idx >= self.staging_extra_code.len() {
            self.staging_extra_code.resize(idx + 1, 0);
            self.staging_extra_neg_zero.resize(idx + 1, false);
        }
        self.staging_extra_code[idx] = word as i32;
        self.staging_extra_neg_zero[idx] = word.to_bits() == 0x8000_0000_0000_0000;
    }

    pub(crate) fn compile_staged_extra_program(&mut self, end: usize) -> Result<usize, VmError> {
        if end < 8 || end > self.staging_extra_code.len() {
            return Err(VmError::InvalidProgram);
        }
        let code = core::mem::take(&mut self.staging_extra_code);
        let negative_zero = core::mem::take(&mut self.staging_extra_neg_zero);
        let pool = vec![JsValue::EMPTY; end];
        self.extra_programs.push(CompiledProgram { code, negative_zero, pool, source_utf16: Vec::new(), fn_spans: Vec::new() });
        let new_prog_id = self.extra_programs.len();
        self.prog_id = new_prog_id;
        self.pc = 0;
        self.sp = 0;
        Ok(new_prog_id)
    }

    pub fn prepare_extra(&mut self, end: usize) -> Result<(), VmError> {
        let new_prog_id = self.compile_staged_extra_program(end)?;
        self.sp = 0;
        self.frames.clear();
        self.try_frames.clear();
        self.continuations.clear();
        self.gen_callers.clear();
        self.prog_id = new_prog_id;
        self.pc = 0;
        self.scope = self.root_env;
        self.arg_base = 0;
        self.arg_count = 0;
        self.is_top_level = true;
        self.is_eval = false;
        self.next_eval_is_script = false;
        self.is_script_eval = false;
        self.this_val = JsValue::from_obj(self.realm.global_obj);
        self.callee = JsValue::UNDEFINED;
        self.invoke_type = INVOKE_APPLY;
        self.strict = false;
        self.try_base = 0;
        self.eval_result = JsValue::UNDEFINED;
        self.temp_roots.clear();
        self.pending_host_call = None;
        self.pending_compile = None;
        self.last_vm_error = None;
        self.pending_new_target = None;
        self.new_target = JsValue::UNDEFINED;
        Ok(())
    }

    pub fn pending_compile_source(&self) -> Option<&str> {
        self.pending_compile.as_ref().map(|p| p.source.as_str())
    }

    pub fn pending_compile_flags(&self) -> u32 {
        self.pending_compile.as_ref().map_or(0, |p| p.compile_flags)
    }

    pub fn compile_put_word(&mut self, idx: usize, word: f64) {
        if let Some(p) = &mut self.pending_compile {
            if idx >= p.staging_code.len() {
                p.staging_code.resize(idx + 1, 0);
                p.staging_neg_zero.resize(idx + 1, false);
            }
            p.staging_code[idx] = word as i32;
            p.staging_neg_zero[idx] = word.to_bits() == 0x8000_0000_0000_0000;
        }
    }

    pub fn compile_finish(&mut self, end: usize) -> Result<(), VmError> {
        let pending = self.pending_compile.take().ok_or(VmError::TypeError)?;
        if end < 8 || end > pending.staging_code.len() {
            return Err(VmError::InvalidProgram);
        }
        let code = pending.staging_code;
        let negative_zero = pending.staging_neg_zero;
        let pool = vec![JsValue::EMPTY; end];
        self.extra_programs.push(CompiledProgram { code, negative_zero, pool, source_utf16: Vec::new(), fn_spans: Vec::new() });
        let new_prog_id = self.extra_programs.len();

        // Push caller frame and enter the newly compiled eval/Function program
        self.frames.push(CallFrame {
            kind: match pending.override_proto {
                Some(p) => FrameType::CompileSetProto(p),
                None => FrameType::Normal,
            },
            prog_id: self.prog_id,
            pc: self.pc,
            scope: self.scope,
            arg_base: self.arg_base,
            arg_count: self.arg_count,
            ret_dst: pending.ret_dst,
            restore_sp: 0,
            is_top_level: self.is_top_level,
            is_eval: self.is_eval,
            saved_eval_result: self.eval_result,
            this_val: self.this_val,
            callee: self.callee,
            invoke_type: self.invoke_type,
            strict: self.strict,
            try_base: self.try_base,
            realm_id: pending.caller_realm_id,
        });
        self.switch_realm(pending.target_realm_id);
        self.prog_id = new_prog_id;
        self.pc = 0;
        if !pending.direct {
            self.scope = self.root_env;
            self.this_val = JsValue::from_obj(self.realm.global_obj);
        }
        self.arg_base = pending.ret_dst;
        self.arg_count = 0;
        self.is_top_level = false;
        self.is_eval = true;
        self.is_script_eval = self.next_eval_is_script;
        self.next_eval_is_script = false;
        self.eval_result = JsValue::UNDEFINED;
        self.try_base = self.try_frames.len();
        Ok(())
    }

    pub fn compile_fail(&mut self, msg: &str) -> StepResult {
        let caller_realm = self.pending_compile.take().map_or(self.cur_realm_id, |p| p.caller_realm_id);
        let err = make_error_obj(
            &mut self.heap,
            &mut self.strings,
            &self.wk,
            self.realm.syntax_error_proto,
            "SyntaxError",
            msg,
        );
        self.switch_realm(caller_realm);
        if self.throw_value(err) {
            StepResult::Yielded
        } else {
            self.last_error = err;
            StepResult::Thrown(err)
        }
    }

    pub fn last_vm_error(&self) -> Option<VmError> {
        self.last_vm_error
    }

    pub fn reset_execution(&mut self) {
        self.sp = 0;
        self.frames.clear();
        self.try_frames.clear();
        self.continuations.clear();
        self.gen_callers.clear();
        self.microtasks.clear();
        self.extra_programs.truncate(self.stdlib_prog_count);
        self.prog_id = 0;
        self.pc = 0;
        self.scope = self.root_env;
        self.arg_base = 0;
        self.arg_count = 0;
        self.is_top_level = true;
        self.is_eval = false;
        self.next_eval_is_script = false;
        self.is_script_eval = false;
        self.this_val = JsValue::from_obj(self.realm.global_obj);
        self.callee = JsValue::UNDEFINED;
        self.invoke_type = INVOKE_APPLY;
        self.strict = false;
        self.try_base = 0;
        self.eval_result = JsValue::UNDEFINED;
        self.temp_roots.clear();
        self.pending_host_call = None;
        self.pending_compile = None;
        self.last_vm_error = None;
        self.pending_new_target = None;
        self.new_target = JsValue::UNDEFINED;
    }

    pub fn run_once(&mut self) -> Result<JsValue, VmError> {
        self.reset_execution();
        loop {
            match self.step(u32::MAX) {
                StepResult::Done(v) => return Ok(v),
                StepResult::Yielded => continue,
                StepResult::HostCall(_) => return Err(VmError::TypeError),
                StepResult::CompileRequest => return Err(VmError::TypeError),
                StepResult::DebuggerPause => continue,
                StepResult::Thrown(_) => return Err(VmError::TypeError),
                StepResult::Error(e) => return Err(e),
            }
        }
    }

    pub fn run_bench(&mut self, count: i32) -> f64 {
        let mut sum = 0.0f64;
        for iter in 0..count {
            let v = self.run_once().expect("vm execution failed").to_f64();
            sum = if iter == 0 { v } else { sum + v };
        }
        sum
    }

    #[inline(always)]
    fn ensure_stack(&mut self, needed: usize) {
        if needed >= self.stack.len() {
            self.stack.resize((needed + 1).next_power_of_two(), JsValue::UNDEFINED);
        }
    }

    /// Trigger a precise mark-and-sweep GC from all explicit VM roots.
    pub fn collect_garbage(&mut self) {
        self.root_refs_scratch.clear();
        self.realm.push_roots(&mut self.root_refs_scratch);
        for r in &self.realms {
            r.push_roots(&mut self.root_refs_scratch);
            self.root_refs_scratch.push(r.root_env);
        }
        self.root_refs_scratch.push(self.root_env);
        self.root_refs_scratch.push(self.scope);
        for f in &self.frames {
            self.root_refs_scratch.push(f.scope);
            if let FrameType::CompileSetProto(p) | FrameType::PromiseExecutor(p) = f.kind {
                self.root_refs_scratch.push(p);
            } else if let FrameType::OverrideReturn(v) = f.kind {
                if let Some(r) = v.as_gc_ref() {
                    self.root_refs_scratch.push(r);
                }
            } else if let FrameType::DerivedClassInit { proto, ctor, .. } = f.kind {
                if let Some(p) = proto {
                    self.root_refs_scratch.push(p);
                }
                if let Some(c) = ctor {
                    self.root_refs_scratch.push(c);
                }
            }
            if let Some(r) = f.this_val.as_obj() { self.root_refs_scratch.push(r); }
            if let Some(r) = f.callee.as_obj() { self.root_refs_scratch.push(r); }
        }
        if let Some(pc) = &self.pending_compile {
            if let Some(p) = pc.override_proto {
                self.root_refs_scratch.push(p);
            }
        }
        self.collect_debug_saved_roots();
        for tf in &self.try_frames {
            self.root_refs_scratch.push(tf.saved_scope);
            if let Some(r) = tf.value.as_obj() { self.root_refs_scratch.push(r); }
            if let Some(r) = tf.saved_eval_result.as_obj() { self.root_refs_scratch.push(r); }
        }
        for m in &self.modules {
            self.root_refs_scratch.push(m.module_env);
            if let Some(ms) = m.module_scope { self.root_refs_scratch.push(ms); }
            if let Some(ns) = m.namespace { self.root_refs_scratch.push(ns); }
            if let Some(dns) = m.deferred_namespace { self.root_refs_scratch.push(dns); }
            if let Some(er) = m.eval_error.as_gc_ref() { self.root_refs_scratch.push(er); }
            self.root_refs_scratch.push(m.meta);
        }
        for cont in &self.continuations {
            match cont {
                NativeContinuation::ArrayCallback(cf) => {
                    self.root_refs_scratch.push(cf.array_ref);
                    self.root_refs_scratch.push(cf.callback);
                    self.root_refs_scratch.push(cf.caller_scope);
                    if let Some(r) = cf.result_arr { self.root_refs_scratch.push(r); }
                    if let Some(r) = cf.this_arg.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = cf.acc.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = cf.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = cf.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::ClassInit(cif) => {
                    self.root_refs_scratch.push(cif.receiver);
                    self.root_refs_scratch.push(cif.caller_scope);
                    if let Some(r) = cif.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = cif.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                    for it in &cif.items {
                        match it {
                            ClassInitItem::Field { name, storage, initializer } => {
                                if let Some(r) = name.as_gc_ref() { self.root_refs_scratch.push(r); }
                                if let Some(s) = storage { self.root_refs_scratch.push(*s); }
                                self.root_refs_scratch.push(*initializer);
                            }
                            ClassInitItem::PrivateBrandInstall { brand } => self.root_refs_scratch.push(*brand),
                            ClassInitItem::StaticBlock { block_fn } => self.root_refs_scratch.push(*block_fn),
                        }
                    }
                }
                NativeContinuation::YieldStarNext(ys) => {
                    self.root_refs_scratch.push(ys.gen_ref);
                    self.root_refs_scratch.push(ys.caller_scope);
                    if let Some(r) = ys.target.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = ys.resume_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = ys.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = ys.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::ArraySpread(sc) => {
                    self.root_refs_scratch.push(sc.dst_arr);
                    self.root_refs_scratch.push(sc.caller_scope);
                    if let Some(r) = sc.iterable.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = sc.iter_obj.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = sc.step_res.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = sc.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = sc.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::DisposableMethod(dm) => {
                    self.root_refs_scratch.push(dm.caller_scope);
                    if let Some(r) = dm.val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = dm.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = dm.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::DisposeResource(dc) => {
                    self.root_refs_scratch.push(dc.caller_scope);
                    if let Some(r) = dc.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = dc.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::ObjectRest(orc) => {
                    self.root_refs_scratch.push(orc.out);
                    self.root_refs_scratch.push(orc.caller_scope);
                    if let Some(r) = orc.src.as_gc_ref() { self.root_refs_scratch.push(r); }
                    for (_, g) in &orc.pending { self.root_refs_scratch.push(*g); }
                    if let Some(r) = orc.proxy_target { self.root_refs_scratch.push(r); }
                    if let Some(r) = orc.proxy_handler { self.root_refs_scratch.push(r); }
                    if let Some(r) = orc.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = orc.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::InstanceOfCheck(ic) => {
                    self.root_refs_scratch.push(ic.caller_scope);
                    if let Some(r) = ic.left.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = ic.right.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = ic.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = ic.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::WithUnscopables(wu) => {
                    self.root_refs_scratch.push(wu.wo);
                    if let Some(ep) = wu.env_parent { self.root_refs_scratch.push(ep); }
                    if let Some(r) = wu.set_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = wu.set_result_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    self.root_refs_scratch.push(wu.caller_scope);
                    if let Some(r) = wu.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = wu.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::ReflectSet(rs) => {
                    self.root_refs_scratch.push(rs.receiver_proxy);
                    if let Some(r) = rs.key.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = rs.val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    self.root_refs_scratch.push(rs.caller_scope);
                    if let Some(r) = rs.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = rs.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::IterWrapResult(iw) => {
                    self.root_refs_scratch.push(iw.caller_scope);
                    if let Some(r) = iw.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = iw.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::IterClose(ic) => {
                    if let Some(r) = ic.iter_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    self.root_refs_scratch.push(ic.caller_scope);
                    if let Some(r) = ic.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = ic.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::ToPrimitive(tp) => {
                    if let Some(r) = tp.orig.as_gc_ref() { self.root_refs_scratch.push(r); }
                    self.root_refs_scratch.push(tp.caller_scope);
                    if let Some(r) = tp.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = tp.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(uc) = &tp.then_update {
                        if let Some(r) = uc.target.as_gc_ref() { self.root_refs_scratch.push(r); }
                        if let Some(r) = uc.key.as_gc_ref() { self.root_refs_scratch.push(r); }
                        if let Some(r) = uc.result_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                        self.root_refs_scratch.push(uc.caller_scope);
                        if let Some(r) = uc.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                        if let Some(r) = uc.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                    }
                }
                NativeContinuation::UpdateOp(uc) => {
                    if let Some(r) = uc.target.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = uc.key.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = uc.result_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    self.root_refs_scratch.push(uc.caller_scope);
                    if let Some(r) = uc.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = uc.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::ProxyCallTrap(pc) => {
                    self.root_refs_scratch.push(pc.p_target);
                    self.root_refs_scratch.push(pc.handler);
                    self.root_refs_scratch.push(pc.caller_scope);
                    if let Some(r) = pc.this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = pc.new_target.as_gc_ref() { self.root_refs_scratch.push(r); }
                    for a in &pc.args { if let Some(r) = a.as_gc_ref() { self.root_refs_scratch.push(r); } }
                    if let Some(r) = pc.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = pc.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::CreateClassProto(cc) => {
                    if let Some(r) = cc.ctor_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    self.root_refs_scratch.push(cc.super_ref);
                    if let Some(r) = cc.name_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    self.root_refs_scratch.push(cc.caller_scope);
                    if let Some(r) = cc.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = cc.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::CallAfterGet(cag) => {
                    if let Some(r) = cag.receiver.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(w) = cag.cache_wrapper { self.root_refs_scratch.push(w); }
                    self.root_refs_scratch.push(cag.caller_scope);
                    if let Some(r) = cag.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = cag.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::SettleThenGetter(stg) => {
                    self.root_refs_scratch.push(stg.promise_ref);
                    self.root_refs_scratch.push(stg.thenable);
                    self.root_refs_scratch.push(stg.caller_scope);
                    if let Some(r) = stg.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = stg.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::PromiseResolveCtor(prc) => {
                    if let Some(r) = prc.awaited.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some((rp, _, _)) = prc.async_from_sync { self.root_refs_scratch.push(rp); }
                    self.root_refs_scratch.push(prc.caller_scope);
                    if let Some(r) = prc.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = prc.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                }
                NativeContinuation::ApplyDecorators(dc) => {
                    self.root_refs_scratch.push(dc.ctor_ref);
                    self.root_refs_scratch.push(dc.result_ctor);
                    self.root_refs_scratch.push(dc.metadata);
                    self.root_refs_scratch.push(dc.cur_el_fn);
                    self.root_refs_scratch.push(dc.caller_scope);
                    if let Some(r) = dc.cname.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = dc.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
                    if let Some(r) = dc.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
                    for &(recv, f) in &dc.class_decorators {
                        if let Some(r) = recv.as_gc_ref() { self.root_refs_scratch.push(r); }
                        self.root_refs_scratch.push(f);
                    }
                    for el in &dc.elements {
                        if let Some(r) = el.name.as_gc_ref() { self.root_refs_scratch.push(r); }
                        self.root_refs_scratch.push(el.fn_ref);
                        for &(recv, f) in &el.decorators {
                            if let Some(r) = recv.as_gc_ref() { self.root_refs_scratch.push(r); }
                            self.root_refs_scratch.push(f);
                        }
                    }
                }
            }
        }
        for gc in &self.gen_callers {
            self.root_refs_scratch.push(gc.gen_ref);
            self.root_refs_scratch.push(gc.caller_scope);
            if let Some(r) = gc.caller_this_val.as_gc_ref() { self.root_refs_scratch.push(r); }
            if let Some(r) = gc.caller_callee.as_gc_ref() { self.root_refs_scratch.push(r); }
        }
        if let Some(t) = self.active_microtask_target {
            self.root_refs_scratch.push(t);
        }
        for (ctor, items) in self.class_static_inits.iter().chain(self.class_instance_inits.iter()) {
            self.root_refs_scratch.push(*ctor);
            for it in items {
                match it {
                    ClassInitItem::Field { name, storage, initializer } => {
                        if let Some(r) = name.as_gc_ref() { self.root_refs_scratch.push(r); }
                        if let Some(s) = storage { self.root_refs_scratch.push(*s); }
                        self.root_refs_scratch.push(*initializer);
                    }
                    ClassInitItem::PrivateBrandInstall { brand } => self.root_refs_scratch.push(*brand),
                    ClassInitItem::StaticBlock { block_fn } => self.root_refs_scratch.push(*block_fn),
                }
            }
        }
        for (ctor, ds) in &self.decorations {
            self.root_refs_scratch.push(*ctor);
            self.root_refs_scratch.push(ds.metadata);
            self.root_refs_scratch.push(ds.result_ctor);
            for &(recv, f) in ds.class_decorators.iter().chain(ds.pending.iter()) {
                if let Some(r) = recv.as_gc_ref() { self.root_refs_scratch.push(r); }
                self.root_refs_scratch.push(f);
            }
            for el in &ds.elements {
                if let Some(r) = el.name.as_gc_ref() { self.root_refs_scratch.push(r); }
                self.root_refs_scratch.push(el.fn_ref);
                for &(recv, f) in &el.decorators {
                    if let Some(r) = recv.as_gc_ref() { self.root_refs_scratch.push(r); }
                    self.root_refs_scratch.push(f);
                }
            }
        }
        for (_, list) in &self.disposables {
            for &(v, m, _, _) in list {
                if let Some(r) = v.as_gc_ref() { self.root_refs_scratch.push(r); }
                if let Some(mr) = m { self.root_refs_scratch.push(mr); }
            }
        }
        for mt in &self.microtasks {
            if let Some(r) = mt.value.as_gc_ref() { self.root_refs_scratch.push(r); }
            match mt.reaction {
                PromiseReaction::Then { target_promise, on_fulfilled, on_rejected } => {
                    self.root_refs_scratch.push(target_promise);
                    if let Some(f) = on_fulfilled { self.root_refs_scratch.push(f); }
                    if let Some(f) = on_rejected { self.root_refs_scratch.push(f); }
                }
                PromiseReaction::ResumeAsync { gen_ref } | PromiseReaction::AsyncGenDrain { gen_ref } => {
                    self.root_refs_scratch.push(gen_ref);
                }
                PromiseReaction::AsyncFromSyncWrap { result_p, .. } => {
                    self.root_refs_scratch.push(result_p);
                }
                PromiseReaction::ResolveThenable { target_promise, thenable, then_fn } => {
                    self.root_refs_scratch.push(target_promise);
                    self.root_refs_scratch.push(thenable);
                    self.root_refs_scratch.push(then_fn);
                }
                PromiseReaction::Combinator { combinator, .. } => {
                    self.root_refs_scratch.push(combinator);
                }
            }
        }
        for v in [self.eval_result, self.this_val, self.callee, self.last_result, self.last_error, self.new_target] {
            if let Some(r) = v.as_gc_ref() { self.root_refs_scratch.push(r); }
        }
        if let Some(nt) = self.pending_new_target {
            if let Some(r) = nt.as_gc_ref() { self.root_refs_scratch.push(r); }
        }
        for &(_, _, _, tr) in &self.template_cache {
            self.root_refs_scratch.push(tr);
        }
        for &v in &self.temp_roots {
            if let Some(r) = v.as_obj() { self.root_refs_scratch.push(r); }
        }
        if let Some(hc) = &self.pending_host_call {
            if let Some(r) = hc.this_val.as_obj() { self.root_refs_scratch.push(r); }
            for &a in &hc.args {
                if let Some(r) = a.as_obj() { self.root_refs_scratch.push(r); }
            }
        }
        for &v in &self.pool {
            if let Some(r) = v.as_gc_ref() { self.root_refs_scratch.push(r); }
        }
        for ep in &self.extra_programs {
            for &v in &ep.pool {
                if let Some(r) = v.as_gc_ref() { self.root_refs_scratch.push(r); }
            }
        }
        let sp = self.sp;
        self.heap.collect(&self.root_refs_scratch, &self.stack[..sp]);
    }

    #[inline(always)]
    pub(crate) fn is_truthy(&self, v: JsValue) -> bool {
        if v.is_bool() {
            v.as_bool_unchecked()
        } else if v.is_int32() {
            v.as_i32_unchecked() != 0
        } else if v.is_f64() {
            let d = v.as_f64_unchecked();
            d != 0.0 && !d.is_nan()
        } else if v.is_null() || v.is_undefined() || v.is_empty() {
            false
        } else if v.is_str() {
            !self.strings.is_empty(v.as_str_unchecked())
        } else if let Some(br) = v.as_bigint() {
            match self.heap.get(br) {
                HeapObj::BigInt(bi) => !bi.is_zero(),
                _ => false,
            }
        } else {
            true
        }
    }

    pub fn format_value(&mut self, v: JsValue) -> String {
        if let Some(r) = v.as_obj() {
            match self.heap.get(r) {
                HeapObj::Fn(f) => {
                    let is_builtin = f.is_builtin;
                    let (pid, entry) = (f.prog_id, f.entry);
                    if !is_builtin {
                        if let Some(sr) = self.lookup_fn_source(pid, entry) {
                            return self.strings.get(sr).to_rust_string();
                        }
                    }
                    let name = match self.heap.get(r) {
                        HeapObj::Fn(f) => self.strings.get(f.name).to_rust_string(),
                        _ => String::new(),
                    };
                    return format!("function {}() {{ [native code] }}", name);
                }
                HeapObj::NativeFn(nf) => {
                    let is_default_ctor = nf.id == B_DEFAULT_CLASS_CTOR;
                    let name_sr = nf.name;
                    if is_default_ctor {
                        if let Some((_, pid, pc)) = self.default_ctor_sites.iter().find(|(cr, _, _)| *cr == r).copied() {
                            if let Some(sr) = self.lookup_fn_source(pid, pc) {
                                return self.strings.get(sr).to_rust_string();
                            }
                        }
                    }
                    let name = self.strings.get(name_sr).to_rust_string();
                    return format!("function {}() {{ [native code] }}", name);
                }
                HeapObj::BoundFn(_) => {
                    return "function () { [native code] }".to_string();
                }
                _ => {}
            }
        }
        let sr = value_to_string(v, &self.heap, &mut self.strings, &self.wk);
        self.strings.get(sr).to_rust_string()
    }

    fn strict_eq_val(&self, a: JsValue, b: JsValue) -> bool {
        if let (Some(ar), Some(br)) = (a.as_bigint(), b.as_bigint()) {
            if let (HeapObj::BigInt(ab), HeapObj::BigInt(bb)) = (self.heap.get(ar), self.heap.get(br)) {
                return ab == bb;
            }
        }
        JsValue::strict_eq(a, b)
    }

    /// Abstract equality `==` per ES262.
    fn abstract_eq(&self, a: JsValue, b: JsValue) -> bool {
        if a.is_bigint() || b.is_bigint() {
            if let (Some(ar), Some(br)) = (a.as_bigint(), b.as_bigint()) {
                if let (HeapObj::BigInt(ab), HeapObj::BigInt(bb)) = (self.heap.get(ar), self.heap.get(br)) {
                    return ab == bb;
                }
            }
            if let (Some(ar), true) = (a.as_bigint(), b.is_number()) {
                let bf = b.to_f64();
                if !bf.is_finite() || bf.fract() != 0.0 { return false; }
                if let HeapObj::BigInt(ab) = self.heap.get(ar) {
                    return *ab == JsBigInt::from_finite_integer_f64(bf);
                }
            }
            if let (true, Some(br)) = (a.is_number(), b.as_bigint()) {
                let af = a.to_f64();
                if !af.is_finite() || af.fract() != 0.0 { return false; }
                if let HeapObj::BigInt(bb) = self.heap.get(br) {
                    return JsBigInt::from_finite_integer_f64(af) == *bb;
                }
            }
            if let (Some(ar), true) = (a.as_bigint(), b.is_str()) {
                let s = self.strings.get(b.as_str_unchecked()).to_rust_string();
                if let (HeapObj::BigInt(ab), Some(bb)) = (self.heap.get(ar), JsBigInt::parse_str(&s)) {
                    return *ab == bb;
                }
                return false;
            }
            if let (true, Some(br)) = (a.is_str(), b.as_bigint()) {
                let s = self.strings.get(a.as_str_unchecked()).to_rust_string();
                if let (Some(ab), HeapObj::BigInt(bb)) = (JsBigInt::parse_str(&s), self.heap.get(br)) {
                    return ab == *bb;
                }
                return false;
            }
            if a.is_bool() {
                return self.abstract_eq(JsValue::from_i32(a.as_bool_unchecked() as i32), b);
            }
            if b.is_bool() {
                return self.abstract_eq(a, JsValue::from_i32(b.as_bool_unchecked() as i32));
            }
            return false;
        }
        if a.is_number() && b.is_number() {
            return a.to_f64() == b.to_f64();
        }
        if a.0 == b.0 {
            return true;
        }
        if a.is_nullish() && b.is_nullish() {
            return true;
        }
        if a.is_number() && b.is_str() {
            let s = self.strings.get(b.as_str_unchecked()).to_rust_string();
            return a.to_f64() == js_string_to_number(&s);
        }
        if a.is_str() && b.is_number() {
            let s = self.strings.get(a.as_str_unchecked()).to_rust_string();
            return js_string_to_number(&s) == b.to_f64();
        }
        if a.is_bool() {
            return self.abstract_eq(JsValue::from_i32(a.as_bool_unchecked() as i32), b);
        }
        if b.is_bool() {
            return self.abstract_eq(a, JsValue::from_i32(b.as_bool_unchecked() as i32));
        }
        false
    }

    fn typeof_val(&self, v: JsValue) -> StrRef {
        if v.is_undefined() || v.is_empty() {
            self.wk.typeof_undefined
        } else if v.is_null() {
            self.wk.typeof_object
        } else if v.is_bool() {
            self.wk.typeof_boolean
        } else if v.is_number() {
            self.wk.typeof_number
        } else if v.is_str() {
            self.wk.typeof_string
        } else if v.is_sym() {
            self.wk.typeof_symbol
        } else if v.is_bigint() {
            self.wk.typeof_bigint
        } else if v.is_host() {
            self.wk.typeof_function
        } else if let Some(r) = v.as_obj() {
            match self.heap.get(r) {
                HeapObj::Fn(_)
                | HeapObj::NativeFn(_)
                | HeapObj::BoundFn(_)
                | HeapObj::PromiseResolver(_)
                | HeapObj::ProxyRevoker(_) => self.wk.typeof_function,
                HeapObj::Proxy(px) => self.typeof_val(JsValue::from_obj(px.target)),
                _ => self.wk.typeof_object,
            }
        } else {
            self.wk.typeof_undefined
        }
    }

    fn to_property_key(&mut self, v: JsValue) -> PropKey {
        if v.is_sym() {
            PropKey::Sym(v.as_sym_unchecked())
        } else {
            PropKey::Str(value_to_string(v, &self.heap, &mut self.strings, &self.wk))
        }
    }

    fn to_str_key(&mut self, v: JsValue) -> StrRef {
        value_to_string(v, &self.heap, &mut self.strings, &self.wk)
    }

    fn lookup_proto_prop(&self, start: Option<GcRef>, key: PropKey) -> Option<PropDesc> {
        let mut cur = start;
        let mut guard = 0;
        while let Some(r) = cur {
            if guard > 64 {
                break;
            }
            guard += 1;
            if let Some(props) = self.heap.own_props(r) {
                if let Some(d) = prop_list_get(props, key) {
                    if let HeapObj::Object(o) = self.heap.get(r) {
                        if let Some(ma) = &o.mapped_args {
                            if let Some(&(_, slot)) = ma.1.iter().find(|(k, _)| *k == key) {
                                if let PropKind::Data { writable, .. } = d.kind {
                                    let live = self.heap.get_env(ma.0).get_slot(slot);
                                    return Some(PropDesc {
                                        kind: PropKind::Data { value: live, writable },
                                        enumerable: d.enumerable,
                                        configurable: d.configurable,
                                    });
                                }
                            }
                        }
                    }
                    return Some(*d);
                }
            }
            cur = self.heap.proto_of(r);
        }
        None
    }

    fn lookup_proto_prop_checked(
        &mut self,
        start: Option<GcRef>,
        key: PropKey,
    ) -> Result<Option<PropDesc>, JsValue> {
        let mut cur = start;
        let mut guard = 0;
        while let Some(r) = cur {
            if guard > 64 {
                break;
            }
            guard += 1;
            if let PropKey::Str(ksr) = key {
                if let HeapObj::Object(o) = self.heap.get(r) {
                    if let Some(mns) = &o.module_ns {
                        if let Some(&(_, tenv, tname)) = mns.iter().find(|(en, _, _)| *en == ksr) {
                            let te = self.heap.get_env(tenv);
                            if let Some(slot) = te.resolve_index(tname) {
                                if (te.get_flag(slot) & SLOT_TDZ) != 0 {
                                    let nstr = self.strings.get(tname).to_rust_string();
                                    return Err(make_error_obj(
                                        &mut self.heap,
                                        &mut self.strings,
                                        &self.wk,
                                        self.realm.reference_error_proto,
                                        "ReferenceError",
                                        &format!("Cannot access '{nstr}' before initialization"),
                                    ));
                                }
                                return Ok(Some(PropDesc {
                                    kind: PropKind::Data { value: te.get_slot(slot), writable: true },
                                    enumerable: true,
                                    configurable: false,
                                }));
                            }
                        }
                    }
                }
            }
            if let Some(props) = self.heap.own_props(r) {
                if let Some(d) = prop_list_get(props, key) {
                    if let HeapObj::Object(o) = self.heap.get(r) {
                        if let Some(ma) = &o.mapped_args {
                            if let Some(&(_, slot)) = ma.1.iter().find(|(k, _)| *k == key) {
                                if let PropKind::Data { writable, .. } = d.kind {
                                    let live = self.heap.get_env(ma.0).get_slot(slot);
                                    return Ok(Some(PropDesc {
                                        kind: PropKind::Data { value: live, writable },
                                        enumerable: d.enumerable,
                                        configurable: d.configurable,
                                    }));
                                }
                            }
                        }
                    }
                    return Ok(Some(*d));
                }
            }
            cur = self.heap.proto_of(r);
        }
        Ok(None)
    }

    /// Walks `start`'s prototype chain; returns `Some(proxy_ref)` if a `Proxy` is encountered
    /// before any own property matching `key`.
    fn find_proto_proxy(&self, start: GcRef, key: PropKey) -> Option<GcRef> {
        let mut cur = self.heap.proto_of(start);
        for _ in 0..64 {
            let Some(r) = cur else { break; };
            if matches!(self.heap.get(r), HeapObj::Proxy(_)) {
                return Some(r);
            }
            if let Some(props) = self.heap.own_props(r) {
                if prop_list_get(props, key).is_some() {
                    return None;
                }
            }
            cur = self.heap.proto_of(r);
        }
        None
    }

    fn get_proxy_prop_with_receiver(&mut self, proxy_ref: GcRef, key: JsValue, receiver: JsValue) -> Result<PropGet, JsValue> {
        let HeapObj::Proxy(px) = self.heap.get(proxy_ref) else {
            return Ok(PropGet::Value(JsValue::UNDEFINED));
        };
        let p_target = px.target;
        let Some(handler) = px.handler else {
            return Err(make_error_obj(
                &mut self.heap, &mut self.strings, &self.wk,
                self.realm.type_error_proto, "TypeError",
                "Cannot perform 'get' on a proxy that has been revoked",
            ));
        };
        let k_get = self.strings.intern_str("get");
        if let Some(PropDesc { kind: PropKind::Data { value: tv, .. }, .. }) =
            self.lookup_proto_prop(Some(handler), PropKey::Str(k_get))
        {
            if let Some(trap) = tv.as_obj() {
                if !tv.is_nullish() {
                    return Ok(PropGet::ProxyTrap {
                        trap,
                        handler,
                        target: p_target,
                        key,
                        receiver,
                    });
                }
            }
        }
        if matches!(self.heap.get(p_target), HeapObj::Proxy(_)) {
            return self.get_proxy_prop_with_receiver(p_target, key, receiver);
        }
        self.get_property_or_env(JsValue::from_obj(p_target), key)
    }

    fn parse_array_index(&self, key: JsValue) -> Option<usize> {
        if key.is_int32() {
            let i = key.as_i32_unchecked();
            if i >= 0 {
                return Some(i as usize);
            }
            return None;
        }
        if key.is_f64() {
            let f = key.as_f64_unchecked();
            if f >= 0.0 && f.fract() == 0.0 && f < (u32::MAX as f64) {
                return Some(f as usize);
            }
            return None;
        }
        if key.is_str() {
            let s = self.strings.get(key.as_str_unchecked()).to_rust_string();
            if let Ok(idx) = s.parse::<usize>() {
                if idx.to_string() == s {
                    return Some(idx);
                }
            }
        }
        None
    }

    fn read_typed_array(&mut self, ta_ref: GcRef, idx: usize) -> JsValue {
        let (buf_ref, kind, byte_offset, len) = match self.heap.get(ta_ref) {
            HeapObj::TypedArray(t) => {
                let Some(eff) = t.effective_length(&self.heap) else {
                    return JsValue::UNDEFINED;
                };
                (t.buffer, t.kind, t.byte_offset, eff)
            }
            _ => return JsValue::UNDEFINED,
        };
        if idx >= len {
            return JsValue::UNDEFINED;
        }
        let data = match self.heap.get(buf_ref) {
            HeapObj::ArrayBuffer(ab) if !ab.detached => &ab.data,
            _ => return JsValue::UNDEFINED,
        };
        let esize = kind.elem_size();
        let off = byte_offset + idx * esize;
        if off + esize > data.len() {
            return JsValue::UNDEFINED;
        }
        match kind {
            TypedArrayKind::Int8 => JsValue::from_i32(data[off] as i8 as i32),
            TypedArrayKind::Uint8 | TypedArrayKind::Uint8Clamped => JsValue::from_i32(data[off] as i32),
            TypedArrayKind::Int16 => {
                let bytes: [u8; 2] = data[off..off + 2].try_into().unwrap();
                JsValue::from_i32(i16::from_le_bytes(bytes) as i32)
            }
            TypedArrayKind::Uint16 => {
                let bytes: [u8; 2] = data[off..off + 2].try_into().unwrap();
                JsValue::from_i32(u16::from_le_bytes(bytes) as i32)
            }
            TypedArrayKind::Int32 => {
                let bytes: [u8; 4] = data[off..off + 4].try_into().unwrap();
                JsValue::from_i32(i32::from_le_bytes(bytes))
            }
            TypedArrayKind::Uint32 => {
                let bytes: [u8; 4] = data[off..off + 4].try_into().unwrap();
                JsValue::from_number(u32::from_le_bytes(bytes) as f64)
            }
            TypedArrayKind::Float32 => {
                let bytes: [u8; 4] = data[off..off + 4].try_into().unwrap();
                JsValue::from_f64(f32::from_le_bytes(bytes) as f64)
            }
            TypedArrayKind::Float64 => {
                let bytes: [u8; 8] = data[off..off + 8].try_into().unwrap();
                JsValue::from_f64(f64::from_le_bytes(bytes))
            }
            TypedArrayKind::BigInt64 => {
                let bytes: [u8; 8] = data[off..off + 8].try_into().unwrap();
                let v = i64::from_le_bytes(bytes);
                JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(JsBigInt::from_i64(v))))
            }
            TypedArrayKind::BigUint64 => {
                let bytes: [u8; 8] = data[off..off + 8].try_into().unwrap();
                let v = u64::from_le_bytes(bytes);
                JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(JsBigInt::from_u64(v))))
            }
        }
    }

    fn write_typed_array(&mut self, ta_ref: GcRef, idx: usize, val: JsValue) {
        let (buf_ref, kind, byte_offset, len) = match self.heap.get(ta_ref) {
            HeapObj::TypedArray(t) => {
                let Some(eff) = t.effective_length(&self.heap) else {
                    return;
                };
                (t.buffer, t.kind, t.byte_offset, eff)
            }
            _ => return,
        };
        if idx >= len {
            return;
        }
        let bi_i64 = if let Some(br) = val.as_bigint() {
            match self.heap.get(br) {
                HeapObj::BigInt(bi) => Some(bi.to_i64_wrapping()),
                _ => None,
            }
        } else {
            None
        };
        let f = value_to_f64(val, &self.strings);
        let esize = kind.elem_size();
        let off = byte_offset + idx * esize;
        if let HeapObj::ArrayBuffer(ab) = self.heap.get_mut(buf_ref) {
            if ab.detached || off + esize > ab.data.len() {
                return;
            }
            match kind {
                TypedArrayKind::Int8 => ab.data[off] = to_int32_f64(f) as i8 as u8,
                TypedArrayKind::Uint8 => ab.data[off] = to_int32_f64(f) as u8,
                TypedArrayKind::Uint8Clamped => {
                    ab.data[off] = if f.is_nan() || f <= 0.0 { 0 } else if f >= 255.0 { 255 } else { f.round_ties_even() as u8 };
                }
                TypedArrayKind::Int16 => ab.data[off..off + 2].copy_from_slice(&(to_int32_f64(f) as i16).to_le_bytes()),
                TypedArrayKind::Uint16 => ab.data[off..off + 2].copy_from_slice(&(to_int32_f64(f) as u16).to_le_bytes()),
                TypedArrayKind::Int32 => ab.data[off..off + 4].copy_from_slice(&to_int32_f64(f).to_le_bytes()),
                TypedArrayKind::Uint32 => ab.data[off..off + 4].copy_from_slice(&to_uint32_f64(f).to_le_bytes()),
                TypedArrayKind::Float32 => ab.data[off..off + 4].copy_from_slice(&(f as f32).to_le_bytes()),
                TypedArrayKind::Float64 => ab.data[off..off + 8].copy_from_slice(&f.to_le_bytes()),
                TypedArrayKind::BigInt64 => {
                    let v = bi_i64.unwrap_or(f as i64);
                    ab.data[off..off + 8].copy_from_slice(&v.to_le_bytes());
                }
                TypedArrayKind::BigUint64 => {
                    let v = bi_i64.map_or(f as u64, |x| x as u64);
                    ab.data[off..off + 8].copy_from_slice(&v.to_le_bytes());
                }
            }
        }
    }

    /// Read property or binding. Returns `Ok(GetPropOutcome)` where an accessor getter
    /// may need to be invoked by the dispatch loop.
    fn get_property_or_env(&mut self, target: JsValue, key: JsValue) -> Result<PropGet, JsValue> {
        if target.is_nullish() {
            let tname = if target.is_null() { "null" } else { "undefined" };
            let kname = if let Some(sr) = key.as_str() {
                self.strings.get(sr).to_rust_string()
            } else if key.is_int32() {
                key.as_i32_unchecked().to_string()
            } else if key.is_sym() {
                let sid = key.as_sym_unchecked();
                format!("Symbol({})", self.symbols.description(sid).map(|s| self.strings.get(s).to_rust_string()).unwrap_or_default())
            } else if key.is_undefined() {
                String::from("undefined")
            } else if key.is_null() {
                String::from("null")
            } else {
                format!("bits=0x{:x}", key.0)
            };
            let cname = self.callee.as_obj().and_then(|r| match self.heap.get(r) {
                HeapObj::Fn(f) => Some(self.strings.get(f.name).to_rust_string()),
                HeapObj::NativeFn(nf) => Some(self.strings.get(nf.name).to_rust_string()),
                _ => None,
            }).unwrap_or_default();
            let msg = format!("Cannot read properties of {tname} (reading '{kname}') at pc={} fn={cname}", self.pc);
            return Err(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                &msg,
            ));
        }
        if let Some(br) = key.as_obj() {
            if let HeapObj::PrivateBrand(pb) = self.heap.get(br) {
                let Some(tr) = target.as_obj() else {
                    return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Invalid private field receiver"));
                };
                if let Some(&(_, v)) = pb.entries.iter().find(|(k, _)| *k == tr) {
                    if !pb.is_method_or_accessor {
                        return Ok(PropGet::Value(v));
                    }
                    if let Some(m) = pb.method {
                        return Ok(PropGet::Value(JsValue::from_obj(m)));
                    }
                    if let Some(g) = pb.get {
                        return Ok(PropGet::Getter(g, target));
                    }
                    return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Private accessor was defined without a getter"));
                }
                return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot read private member from an object whose class did not declare it"));
            }
        }
        if target.is_str() {
            let sr = target.as_str_unchecked();
            if let Some(idx) = self.parse_array_index(key) {
                if let Some(u) = self.strings.get(sr).code_unit_at(idx) {
                    return Ok(PropGet::Value(JsValue::from_str(self.strings.intern_utf16(&[u]))));
                }
                return Ok(PropGet::Value(JsValue::UNDEFINED));
            }
            let k = self.to_property_key(key);
            if k == PropKey::Str(self.wk.length) {
                return Ok(PropGet::Value(JsValue::from_i32(self.strings.get(sr).len() as i32)));
            }
            if let Some(d) = self.lookup_proto_prop(Some(self.realm.string_proto), k) {
                return Ok(self.desc_to_prop_get(d, target));
            }
            return Ok(PropGet::Value(JsValue::UNDEFINED));
        }
        if target.is_number() {
            let k = self.to_property_key(key);
            if let Some(d) = self.lookup_proto_prop(Some(self.realm.number_proto), k) {
                return Ok(self.desc_to_prop_get(d, target));
            }
            return Ok(PropGet::Value(JsValue::UNDEFINED));
        }
        if target.is_bool() {
            let k = self.to_property_key(key);
            if let Some(d) = self.lookup_proto_prop(Some(self.realm.boolean_proto), k) {
                return Ok(self.desc_to_prop_get(d, target));
            }
            return Ok(PropGet::Value(JsValue::UNDEFINED));
        }
        if target.is_sym() {
            let k = self.to_property_key(key);
            if k == PropKey::Str(self.strings.intern_str("description")) {
                return Ok(PropGet::Value(
                    self.symbols
                        .description(target.as_sym_unchecked())
                        .map_or(JsValue::UNDEFINED, JsValue::from_str),
                ));
            }
            if let Some(d) = self.lookup_proto_prop(Some(self.realm.symbol_proto), k) {
                return Ok(self.desc_to_prop_get(d, target));
            }
            return Ok(PropGet::Value(JsValue::UNDEFINED));
        }
        if target.is_bigint() {
            let k = self.to_property_key(key);
            if let Some(d) = self.lookup_proto_prop(Some(self.realm.bigint_proto), k) {
                return Ok(self.desc_to_prop_get(d, target));
            }
            return Ok(PropGet::Value(JsValue::UNDEFINED));
        }
        let Some(r) = target.as_obj() else {
            return Ok(PropGet::Value(JsValue::UNDEFINED));
        };

        match self.heap.get(r) {
            HeapObj::Env(_) => {
                let name = self.to_str_key(key);
                // Walk scope chain supporting `with` object environments
                let mut cur = Some(r);
                while let Some(er) = cur {
                    let env = self.heap.get_env(er);
                    if let Some(wo) = env.with_obj {
                        let env_parent = env.parent;
                        if env_parent.is_none() {
                            // Bound Object Environment Record from ResolveScope/ResolveScopeGetValue:
                            // ES262 9.1.1.2.6 GetBindingValue(N, S)
                            if let HeapObj::Proxy(px) = self.heap.get(wo) {
                                if px.handler.is_none() {
                                    return Err(make_error_obj(
                                        &mut self.heap,
                                        &mut self.strings,
                                        &self.wk,
                                        self.realm.type_error_proto,
                                        "TypeError",
                                        "Cannot perform 'has' on a proxy that has been revoked",
                                    ));
                                }
                                let hook_name = self.strings.intern_str("[proxyHas]");
                                if let Some((er_h, slot_h)) = self.heap.env_resolve_opt(self.root_env, hook_name) {
                                    if let Some(has_hook) = self.heap.get_env(er_h).get_slot(slot_h).as_obj() {
                                        return Ok(PropGet::WithUnscopables {
                                            wo,
                                            name,
                                            env_parent: None,
                                            getter: has_hook,
                                            recv: JsValue::UNDEFINED,
                                            stage: 3,
                                        });
                                    }
                                }
                            }
                            if let Some(d) = self.lookup_proto_prop(Some(wo), PropKey::Str(name)) {
                                return Ok(self.desc_to_prop_get(d, JsValue::from_obj(wo)));
                            }
                            if self.strict {
                                let nstr = self.strings.get(name).to_rust_string();
                                return Err(make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.reference_error_proto,
                                    "ReferenceError",
                                    &format!("{nstr} is not defined"),
                                ));
                            }
                            return Ok(PropGet::Value(JsValue::UNDEFINED));
                        }
                        if let HeapObj::Proxy(px) = self.heap.get(wo) {
                            if px.handler.is_none() {
                                return Err(make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.type_error_proto,
                                    "TypeError",
                                    "Cannot perform 'has' on a proxy that has been revoked",
                                ));
                            }
                            let hook_name = self.strings.intern_str("[proxyHas]");
                            if let Some((er_h, slot_h)) = self.heap.env_resolve_opt(self.root_env, hook_name) {
                                if let Some(has_hook) = self.heap.get_env(er_h).get_slot(slot_h).as_obj() {
                                    return Ok(PropGet::WithUnscopables {
                                        wo,
                                        name,
                                        env_parent,
                                        getter: has_hook,
                                        recv: JsValue::UNDEFINED,
                                        stage: 2,
                                    });
                                }
                            }
                        }
                        if let Some(d) = self.lookup_proto_prop(Some(wo), PropKey::Str(name)) {
                            if let Some(ud) = self.lookup_proto_prop(Some(wo), PropKey::Sym(SYM_UNSCOPABLES)) {
                                match ud.kind {
                                    PropKind::Accessor { get: Some(getter), .. } => {
                                        return Ok(PropGet::WithUnscopables {
                                            wo,
                                            name,
                                            env_parent,
                                            getter,
                                            recv: JsValue::from_obj(wo),
                                            stage: 0,
                                        });
                                    }
                                    PropKind::Data { value, .. } => {
                                        if let Some(ur) = value.as_obj() {
                                            if let Some(nd) = self.lookup_proto_prop(Some(ur), PropKey::Str(name)) {
                                                match nd.kind {
                                                    PropKind::Accessor { get: Some(g2), .. } => {
                                                        return Ok(PropGet::WithUnscopables {
                                                            wo,
                                                            name,
                                                            env_parent,
                                                            getter: g2,
                                                            recv: value,
                                                            stage: 1,
                                                        });
                                                    }
                                                    PropKind::Data { value: nv, .. } => {
                                                        if self.is_truthy(nv) {
                                                            cur = env_parent;
                                                            continue;
                                                        }
                                                    }
                                                    _ => {}
                                                }
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                            return Ok(self.desc_to_prop_get(d, JsValue::from_obj(wo)));
                        }
                        cur = env.parent;
                        continue;
                    }
                    if let Some(slot) = env.resolve_index(name) {
                        if er == self.root_env && (env.get_flag(slot) & SLOT_VAR) != 0 {
                            // Unify global `var` bindings with `globalThis` (Section 12 #3)
                            break;
                        }
                        if (env.get_flag(slot) & SLOT_TDZ) != 0 {
                            let nstr = self.strings.get(name).to_rust_string();
                            return Err(make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.reference_error_proto,
                                "ReferenceError",
                                &format!("Cannot access '{nstr}' before initialization"),
                            ));
                        }
                        let slot_val = env.get_slot(slot);
                        if slot_val.is_empty() {
                            return Err(make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.reference_error_proto,
                                "ReferenceError",
                                "Must call super constructor in derived class before accessing 'this' or returning from derived constructor",
                            ));
                        }
                        return Ok(PropGet::Value(slot_val));
                    }
                    if let Some(ind) = &env.indirect {
                        if let Some(&(_, tenv, tname)) = ind.iter().find(|(ln, _, _)| *ln == name) {
                            let te = self.heap.get_env(tenv);
                            if let Some(slot) = te.resolve_index(tname) {
                                if (te.get_flag(slot) & SLOT_TDZ) != 0 {
                                    let nstr = self.strings.get(tname).to_rust_string();
                                    return Err(make_error_obj(
                                        &mut self.heap,
                                        &mut self.strings,
                                        &self.wk,
                                        self.realm.reference_error_proto,
                                        "ReferenceError",
                                        &format!("Cannot access '{nstr}' before initialization"),
                                    ));
                                }
                                return Ok(PropGet::Value(te.get_slot(slot)));
                            }
                        }
                    }
                    cur = env.parent;
                }
                // Check globalThis object properties as fallback
                if let Some(d) = self.lookup_proto_prop(Some(self.realm.global_obj), PropKey::Str(name)) {
                    return Ok(self.desc_to_prop_get(d, JsValue::from_obj(self.realm.global_obj)));
                }
                let nstr = self.strings.get(name).to_rust_string();
                Err(make_error_obj(
                    &mut self.heap,
                    &mut self.strings,
                    &self.wk,
                    self.realm.reference_error_proto,
                    "ReferenceError",
                    &format!("{nstr} is not defined"),
                ))
            }
            HeapObj::RegExp(re) => {
                let li = re.last_index;
                let k = self.to_property_key(key);
                if let PropKey::Str(sr) = k {
                    if self.strings.get(sr).to_rust_string() == "lastIndex" {
                        if let Some(d) = self.heap.own_props(r).and_then(|p| prop_list_get(p, k)).copied() {
                            return Ok(self.desc_to_prop_get(d, target));
                        }
                        return Ok(PropGet::Value(JsValue::from_i32(li as i32)));
                    }
                }
                if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_proxy_prop_with_receiver(pr, key, target);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::Array(arr) => {
                if let Some(idx) = self.parse_array_index(key) {
                    if let Some(v) = arr.get_present(idx) {
                        return Ok(PropGet::Value(v));
                    }
                    let k = self.to_property_key(key);
                    if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                        return Ok(self.desc_to_prop_get(d, target));
                    }
                    return Ok(PropGet::Value(JsValue::UNDEFINED));
                }
                let len = arr.elements.len();
                let k = self.to_property_key(key);
                if k == PropKey::Str(self.wk.length) {
                    return Ok(PropGet::Value(JsValue::from_i32(len as i32)));
                }
                if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_proxy_prop_with_receiver(pr, key, target);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::TypedArray(_) => {
                if let Some(idx) = self.parse_array_index(key) {
                    return Ok(PropGet::Value(self.read_typed_array(r, idx)));
                }
                let k = self.to_property_key(key);
                if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_proxy_prop_with_receiver(pr, key, target);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::ArrayBuffer(ab) => {
                let blen = ab.data.len();
                let k = self.to_property_key(key);
                if k == PropKey::Str(self.wk.byte_length) {
                    return Ok(PropGet::Value(JsValue::from_i32(blen as i32)));
                }
                if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_proxy_prop_with_receiver(pr, key, target);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::Map(m) => {
                let sz = m.entries.len();
                let k = self.to_property_key(key);
                if k == PropKey::Str(self.wk.size) {
                    return Ok(PropGet::Value(JsValue::from_i32(sz as i32)));
                }
                if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_proxy_prop_with_receiver(pr, key, target);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::Set(s) => {
                let sz = s.entries.len();
                let k = self.to_property_key(key);
                if k == PropKey::Str(self.wk.size) {
                    return Ok(PropGet::Value(JsValue::from_i32(sz as i32)));
                }
                if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_proxy_prop_with_receiver(pr, key, target);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::Fn(_) => {
                let k = self.to_property_key(key);
                if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_proxy_prop_with_receiver(pr, key, target);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::NativeFn(_) => {
                let k = self.to_property_key(key);
                if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_proxy_prop_with_receiver(pr, key, target);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::PromiseResolver(_) => {
                let k = self.to_property_key(key);
                if k == PropKey::Str(self.wk.length) {
                    return Ok(PropGet::Value(JsValue::from_i32(1)));
                }
                if k == PropKey::Str(self.wk.name) {
                    return Ok(PropGet::Value(JsValue::from_str(self.wk.empty)));
                }
                if let Some(d) = self.lookup_proto_prop(Some(r), k) {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_proxy_prop_with_receiver(pr, key, target);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::SuperRef(sr) => {
                let receiver = sr.receiver;
                let proto = sr.proto;
                let Some(proto_ref) = proto else {
                    return Err(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Cannot read properties of null",
                    ));
                };
                let k = self.to_property_key(key);
                if let Some(d) = self.lookup_proto_prop_checked(Some(proto_ref), k)? {
                    return Ok(self.desc_to_prop_get(d, receiver));
                }
                if matches!(self.heap.get(proto_ref), HeapObj::Proxy(_)) {
                    return self.get_proxy_prop_with_receiver(proto_ref, key, receiver);
                }
                if let Some(pr) = self.find_proto_proxy(proto_ref, k) {
                    return self.get_proxy_prop_with_receiver(pr, key, receiver);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
            HeapObj::Proxy(px) => {
                let p_target = px.target;
                let Some(handler) = px.handler else {
                    return Err(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Cannot perform 'get' on a proxy that has been revoked",
                    ));
                };
                let k_get = self.strings.intern_str("get");
                if let Some(PropDesc { kind: PropKind::Data { value: tv, .. }, .. }) =
                    self.lookup_proto_prop(Some(handler), PropKey::Str(k_get))
                {
                    if let Some(trap) = tv.as_obj() {
                        if !tv.is_nullish() {
                            return Ok(PropGet::ProxyTrap {
                                trap,
                                handler,
                                target: p_target,
                                key,
                                receiver: target,
                            });
                        }
                    }
                }
                self.get_property_or_env(JsValue::from_obj(p_target), key)
            }
            _ => {
                let k = self.to_property_key(key);
                if let Some(d) = self.lookup_proto_prop_checked(Some(r), k)? {
                    return Ok(self.desc_to_prop_get(d, target));
                }
                if let Some(pr) = self.find_proto_proxy(r, k) {
                    return self.get_proxy_prop_with_receiver(pr, key, target);
                }
                Ok(PropGet::Value(JsValue::UNDEFINED))
            }
        }
    }

    fn desc_to_prop_get(&self, desc: PropDesc, receiver: JsValue) -> PropGet {
        match desc.kind {
            PropKind::Data { value, .. } => PropGet::Value(value),
            PropKind::Accessor { get, .. } => match get {
                Some(g) => PropGet::Getter(g, receiver),
                None => PropGet::Value(JsValue::UNDEFINED),
            },
        }
    }

    fn set_property_or_env(
        &mut self,
        target: JsValue,
        key: JsValue,
        val: JsValue,
        init_mode: bool,
    ) -> Result<PropSet, JsValue> {
        if target.is_empty() {
            let name = self.to_str_key(key);
            let nstr = self.strings.get(name).to_rust_string();
            return Err(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.reference_error_proto,
                "ReferenceError",
                &format!("{nstr} is not defined"),
            ));
        }
        if target.is_nullish() {
            return Err(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Cannot set properties of null or undefined",
            ));
        }
        let Some(r) = target.as_obj() else {
            let prim_proto = if target.is_number() {
                Some(self.realm.number_proto)
            } else if target.is_str() {
                Some(self.realm.string_proto)
            } else if target.is_bool() {
                Some(self.realm.boolean_proto)
            } else if target.is_sym() {
                Some(self.realm.symbol_proto)
            } else if target.is_bigint() {
                Some(self.realm.bigint_proto)
            } else {
                None
            };
            if let Some(proto) = prim_proto {
                let k = self.to_property_key(key);
                if let Some(d) = self.lookup_proto_prop(Some(proto), k) {
                    match d.kind {
                        PropKind::Accessor { set: Some(setter), .. } => {
                            return Ok(PropSet::Setter(setter, target, val));
                        }
                        PropKind::Accessor { set: None, .. } | PropKind::Data { writable: false, .. } => {
                            if self.strict {
                                return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot assign to read only or getter-only property"));
                            }
                            return Ok(PropSet::Done);
                        }
                        PropKind::Data { writable: true, .. } => {}
                    }
                } else if let Some(pr) = self.find_proto_proxy(proto, k) {
                    if let HeapObj::Proxy(px) = self.heap.get(pr) {
                        let (p_target, p_handler) = (px.target, px.handler);
                        let Some(handler) = p_handler else {
                            return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot perform 'set' on a proxy that has been revoked"));
                        };
                        let k_set = self.strings.intern_str("set");
                        if let Some(PropDesc { kind: PropKind::Data { value: tv, .. }, .. }) = self.lookup_proto_prop(Some(handler), PropKey::Str(k_set)) {
                            if let Some(trap) = tv.as_obj() {
                                if !tv.is_nullish() {
                                    return Ok(PropSet::ProxyTrap {
                                        trap,
                                        handler,
                                        target: p_target,
                                        key,
                                        val,
                                        receiver: target,
                                    });
                                }
                            }
                        }
                    }
                }
            }
            if self.strict {
                return Err(make_error_obj(
                    &mut self.heap,
                    &mut self.strings,
                    &self.wk,
                    self.realm.type_error_proto,
                    "TypeError",
                    "Cannot create property on primitive",
                ));
            }
            return Ok(PropSet::Done);
        };
        if let Some(br) = key.as_obj() {
            if matches!(self.heap.get(br), HeapObj::PrivateBrand(_)) {
                let (is_ma, set_fn, found) = match self.heap.get_mut(br) {
                    HeapObj::PrivateBrand(pb) => {
                        if let Some(entry) = pb.entries.iter_mut().find(|(k, _)| *k == r) {
                            if !pb.is_method_or_accessor {
                                entry.1 = val;
                                return Ok(PropSet::Done);
                            }
                            (true, pb.set, true)
                        } else {
                            (pb.is_method_or_accessor, pb.set, false)
                        }
                    }
                    _ => unreachable!(),
                };
                if !found {
                    return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot write private member to an object whose class did not declare it"));
                }
                if is_ma {
                    if let Some(s) = set_fn {
                        return Ok(PropSet::Setter(s, target, val));
                    }
                    return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Private method or accessor is not writable"));
                }
            }
        }
        match self.heap.get(r) {
            HeapObj::Env(_) => {
                let name = self.to_str_key(key);
                // Walk scope chain supporting `with` object environments (respecting Symbol.unscopables)
                let mut cur = Some(r);
                while let Some(er) = cur {
                    let env_with = self.heap.get_env(er).with_obj;
                    let env_parent = self.heap.get_env(er).parent;
                    if let Some(wo) = env_with {
                        if env_parent.is_none() {
                            // Bound Object Environment Record from ResolveScope/ResolveScopeGetValue:
                            // ES262 9.1.1.2.5 SetMutableBinding(N, V, S)
                            if let HeapObj::Proxy(px) = self.heap.get(wo) {
                                if px.handler.is_none() {
                                    return Err(make_error_obj(
                                        &mut self.heap,
                                        &mut self.strings,
                                        &self.wk,
                                        self.realm.type_error_proto,
                                        "TypeError",
                                        "Cannot perform 'has' on a proxy that has been revoked",
                                    ));
                                }
                                let hook_name = self.strings.intern_str("[proxyHas]");
                                if let Some((er_h, slot_h)) = self.heap.env_resolve_opt(self.root_env, hook_name) {
                                    if let Some(has_hook) = self.heap.get_env(er_h).get_slot(slot_h).as_obj() {
                                        return Ok(PropSet::WithProxyHas { wo, name, has_hook, val });
                                    }
                                }
                            }
                            if self.strict && self.lookup_proto_prop(Some(wo), PropKey::Str(name)).is_none() {
                                let nstr = self.strings.get(name).to_rust_string();
                                return Err(make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.reference_error_proto,
                                    "ReferenceError",
                                    &format!("{nstr} is not defined"),
                                ));
                            }
                            return self.set_property_or_env(
                                JsValue::from_obj(wo),
                                key,
                                val,
                                false,
                            );
                        }
                        if self.lookup_proto_prop(Some(wo), PropKey::Str(name)).is_some()
                            && !self.is_unscopable(wo, name)
                        {
                            return self.set_property_or_env(
                                JsValue::from_obj(wo),
                                key,
                                val,
                                false,
                            );
                        }
                        cur = env_parent;
                        continue;
                    }
                    if let Some(ind) = &self.heap.get_env(er).indirect {
                        if ind.iter().any(|(ln, _, _)| *ln == name) {
                            return Err(make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.type_error_proto,
                                "TypeError",
                                "Assignment to constant variable.",
                            ));
                        }
                    }
                    if let Some(slot) = self.heap.get_env(er).resolve_index(name) {
                        let env = self.heap.get_env_mut(er);
                        if init_mode {
                            env.set_flag(slot, env.get_flag(slot) & !SLOT_TDZ);
                            env.set_slot(slot, val);
                            let is_gvar = er == self.root_env && (env.get_flag(slot) & SLOT_VAR) != 0;
                            if is_gvar {
                                if let Some(props) = self.heap.own_props_mut(self.realm.global_obj) {
                                    prop_list_set_data(props, PropKey::Str(name), val);
                                }
                            }
                            return Ok(PropSet::Done);
                        }
                        let flag = env.get_flag(slot);
                        if (flag & SLOT_TDZ) != 0 {
                            let nstr = self.strings.get(name).to_rust_string();
                            return Err(make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.reference_error_proto,
                                "ReferenceError",
                                &format!("Cannot access '{nstr}' before initialization"),
                            ));
                        }
                        if (flag & SLOT_FROZEN) != 0 {
                            return Err(make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.type_error_proto,
                                "TypeError",
                                "Assignment to constant variable.",
                            ));
                        }
                        if (flag & SLOT_FN_NAME) != 0 {
                            if self.strict {
                                return Err(make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.type_error_proto,
                                    "TypeError",
                                    "Assignment to constant variable.",
                                ));
                            }
                            return Ok(PropSet::Done);
                        }
                        if er == self.root_env && (flag & SLOT_VAR) != 0 {
                            // Unify global `var` assignments with `globalThis` (Section 12 #3)
                            return self.set_property_or_env(
                                JsValue::from_obj(self.realm.global_obj),
                                key,
                                val,
                                false,
                            );
                        }
                        env.set_slot(slot, val);
                        return Ok(PropSet::Done);
                    }
                    cur = self.heap.get_env(er).parent;
                }
                if self.lookup_proto_prop(Some(self.realm.global_obj), PropKey::Str(name)).is_some() {
                    return self.set_property_or_env(
                        JsValue::from_obj(self.realm.global_obj),
                        key,
                        val,
                        init_mode,
                    );
                }
                if self.strict && !init_mode {
                    let nstr = self.strings.get(name).to_rust_string();
                    return Err(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.reference_error_proto,
                        "ReferenceError",
                        &format!("{nstr} is not defined"),
                    ));
                }
                // Sloppy-mode global assignment (only on globalThis)
                self.heap.define_own_str_prop(self.realm.global_obj, name, PropDesc::data(val));
                Ok(PropSet::Done)
            }
            HeapObj::Array(_) => {
                if let Some(idx) = self.parse_array_index(key) {
                    let k = self.to_property_key(key);
                    if let Some(desc) = self.lookup_proto_prop(Some(r), k) {
                        match desc.kind {
                            PropKind::Accessor { set, .. } => {
                                if let Some(s) = set {
                                    return Ok(PropSet::Setter(s, target, val));
                                }
                                if self.strict {
                                    return Err(make_error_obj(
                                        &mut self.heap,
                                        &mut self.strings,
                                        &self.wk,
                                        self.realm.type_error_proto,
                                        "TypeError",
                                        "Cannot set property which has only a getter",
                                    ));
                                }
                                return Ok(PropSet::Done);
                            }
                            PropKind::Data { writable: false, .. } => {
                                if self.strict {
                                    return Err(make_error_obj(
                                        &mut self.heap,
                                        &mut self.strings,
                                        &self.wk,
                                        self.realm.type_error_proto,
                                        "TypeError",
                                        "Cannot assign to read only property",
                                    ));
                                }
                                return Ok(PropSet::Done);
                            }
                            PropKind::Data { writable: true, .. } => {
                                // Own data descriptor in a.props (e.g. non-enumerable/non-configurable)
                                if let Some(props) = self.heap.own_props_mut(r) {
                                    if prop_list_get(props, k).is_some() {
                                        prop_list_set_data(props, k, val);
                                        return Ok(PropSet::Done);
                                    }
                                }
                            }
                        }
                    }
                    if let HeapObj::Array(arr) = self.heap.get_mut(r) {
                        if !arr.extensible && (idx >= arr.elements.len() || arr.elements[idx].is_empty()) {
                            if self.strict {
                                return Err(make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.type_error_proto,
                                    "TypeError",
                                    "Cannot add property, object is not extensible",
                                ));
                            }
                            return Ok(PropSet::Done);
                        }
                        arr.set(idx, val);
                    }
                    return Ok(PropSet::Done);
                }
                let k = self.to_property_key(key);
                if k == PropKey::Str(self.wk.length) {
                    let len_readonly = self.heap.own_props(r)
                        .and_then(|p| prop_list_get(p, k))
                        .map_or(false, |d| matches!(d.kind, PropKind::Data { writable: false, .. }));
                    if len_readonly {
                        if self.strict {
                            return Err(make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.type_error_proto,
                                "TypeError",
                                "Cannot assign to read only property 'length'",
                            ));
                        }
                        return Ok(PropSet::Done);
                    }
                    let f = value_to_f64(val, &self.strings);
                    if !f.is_finite() || f < 0.0 || f > 4294967295.0 || f.trunc() != f {
                        return Err(make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.range_error_proto,
                            "RangeError",
                            "Invalid array length",
                        ));
                    }
                    let new_len = f as usize;
                    if new_len <= 1_000_000 {
                        if let HeapObj::Array(arr) = self.heap.get_mut(r) {
                            arr.elements.resize(new_len, JsValue::EMPTY);
                        }
                    }
                    return Ok(PropSet::Done);
                }
                if let Some(desc) = self.lookup_proto_prop(Some(r), k) {
                    match desc.kind {
                        PropKind::Accessor { set, .. } => {
                            if let Some(s) = set {
                                return Ok(PropSet::Setter(s, target, val));
                            }
                            if self.strict {
                                return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot set property which has only a getter"));
                            }
                            return Ok(PropSet::Done);
                        }
                        PropKind::Data { writable: false, .. } => {
                            if self.strict {
                                return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot assign to read only property"));
                            }
                            return Ok(PropSet::Done);
                        }
                        PropKind::Data { writable: true, .. } => {}
                    }
                }
                let arr_not_ext = matches!(self.heap.get(r), HeapObj::Array(a) if !a.extensible);
                let has_own = self.heap.own_props(r).map_or(false, |p| prop_list_get(p, k).is_some());
                if arr_not_ext && !has_own {
                    if self.strict {
                        return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot add property, object is not extensible"));
                    }
                    return Ok(PropSet::Done);
                }
                let mapped_target = match self.heap.get(r) {
                    HeapObj::Object(o) => o.mapped_args.as_ref().and_then(|ma| {
                        ma.1.iter().find(|(pk, _)| *pk == k).map(|&(_, slot)| (ma.0, slot))
                    }),
                    _ => None,
                };
                if let Some((env, slot)) = mapped_target {
                    self.heap.get_env_mut(env).set_slot(slot, val);
                }
                if let Some(props) = self.heap.own_props_mut(r) {
                    prop_list_set_data(props, k, val);
                }
                // Sync globalThis property writes back to root_env var bindings
                if r == self.realm.global_obj {
                    if let PropKey::Str(sr) = k {
                        let env = self.heap.get_env_mut(self.root_env);
                        if let Some(slot) = env.resolve_index(sr) {
                            if (env.get_flag(slot) & SLOT_VAR) != 0 {
                                env.set_slot(slot, val);
                            }
                        }
                    }
                }
                Ok(PropSet::Done)
            }
            HeapObj::TypedArray(ta) => {
                if let Some(idx) = self.parse_array_index(key) {
                    let is_bi_ta = matches!(ta.kind, TypedArrayKind::BigInt64 | TypedArrayKind::BigUint64);
                    if val.is_sym() {
                        return Err(make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Cannot convert a Symbol value to a number",
                        ));
                    }
                    if is_bi_ta && !val.is_bigint() {
                        return Err(make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Cannot convert value to a BigInt",
                        ));
                    }
                    if !is_bi_ta && val.is_bigint() {
                        return Err(make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Cannot convert a BigInt value to a number",
                        ));
                    }
                    self.write_typed_array(r, idx, val);
                    return Ok(PropSet::Done);
                }
                let k = self.to_property_key(key);
                if let Some(desc) = self.lookup_proto_prop(Some(r), k) {
                    match desc.kind {
                        PropKind::Accessor { set, .. } => {
                            if let Some(s) = set {
                                return Ok(PropSet::Setter(s, target, val));
                            }
                            if self.strict {
                                return Err(make_error_obj(
                                    &mut self.heap, &mut self.strings, &self.wk,
                                    self.realm.type_error_proto, "TypeError",
                                    "Cannot set property which has only a getter",
                                ));
                            }
                            return Ok(PropSet::Done);
                        }
                        PropKind::Data { writable: false, .. } => {
                            if self.strict {
                                return Err(make_error_obj(
                                    &mut self.heap, &mut self.strings, &self.wk,
                                    self.realm.type_error_proto, "TypeError",
                                    "Cannot assign to read only property",
                                ));
                            }
                            return Ok(PropSet::Done);
                        }
                        PropKind::Data { writable: true, .. } => {}
                    }
                }
                let mapped_target = match self.heap.get(r) {
                    HeapObj::Object(o) => o.mapped_args.as_ref().and_then(|ma| {
                        ma.1.iter().find(|(pk, _)| *pk == k).map(|&(_, slot)| (ma.0, slot))
                    }),
                    _ => None,
                };
                if let Some((env, slot)) = mapped_target {
                    self.heap.get_env_mut(env).set_slot(slot, val);
                }
                if let Some(props) = self.heap.own_props_mut(r) {
                    prop_list_set_data(props, k, val);
                }
                Ok(PropSet::Done)
            }
            HeapObj::RegExp(_) => {
                let k = self.to_property_key(key);
                if let PropKey::Str(sr) = k {
                    if self.strings.get(sr).to_rust_string() == "lastIndex" {
                        let writable = self.heap.own_props(r)
                            .and_then(|p| prop_list_get(p, k))
                            .map_or(true, |d| match d.kind {
                                PropKind::Data { writable, .. } => writable,
                                _ => true,
                            });
                        if !writable {
                            if self.strict {
                                return Err(make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.type_error_proto,
                                    "TypeError",
                                    "Cannot assign to read only property 'lastIndex'",
                                ));
                            }
                            return Ok(PropSet::Done);
                        }
                        let li = value_to_f64(val, &self.strings).max(0.0) as usize;
                        if let HeapObj::RegExp(re) = self.heap.get_mut(r) {
                            re.last_index = li;
                        }
                        if let Some(props) = self.heap.own_props_mut(r) {
                            if let Some(d) = crate::heap::prop_list_get_mut(props, k) {
                                if let PropKind::Data { ref mut value, .. } = d.kind {
                                    *value = val;
                                }
                            } else {
                                prop_list_define(props, k, PropDesc {
                                    kind: PropKind::Data { value: val, writable: true },
                                    enumerable: false,
                                    configurable: false,
                                });
                            }
                        }
                        return Ok(PropSet::Done);
                    }
                }
                if let Some(props) = self.heap.own_props_mut(r) {
                    prop_list_set_data(props, k, val);
                }
                Ok(PropSet::Done)
            }
            HeapObj::SuperRef(sr) => {
                let receiver = sr.receiver;
                let proto = sr.proto;
                let Some(proto_ref) = proto else {
                    return Err(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Cannot set properties of null",
                    ));
                };
                let k = self.to_property_key(key);
                if let Some(d) = self.lookup_proto_prop_checked(Some(proto_ref), k)? {
                    match d.kind {
                        PropKind::Accessor { set: Some(setter), .. } => {
                            return Ok(PropSet::Setter(setter, receiver, val));
                        }
                        PropKind::Accessor { set: None, .. } => {
                            if self.strict {
                                return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot set property which has only a getter"));
                            }
                            return Ok(PropSet::Done);
                        }
                        PropKind::Data { writable: false, .. } => {
                            if self.strict {
                                return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot assign to read only property"));
                            }
                            return Ok(PropSet::Done);
                        }
                        PropKind::Data { writable: true, .. } => {}
                    }
                }
                let Some(recv_ref) = receiver.as_obj() else {
                    if self.strict {
                        return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot create property on primitive"));
                    }
                    return Ok(PropSet::Done);
                };
                if let HeapObj::Object(o) = self.heap.get(recv_ref) {
                    if let Some(mns) = &o.module_ns {
                        if let PropKey::Str(ksr) = k {
                            if let Some(&(_, tenv, tname)) = mns.iter().find(|(en, _, _)| *en == ksr) {
                                let te = self.heap.get_env(tenv);
                                if let Some(slot) = te.resolve_index(tname) {
                                    if (te.get_flag(slot) & SLOT_TDZ) != 0 {
                                        let nstr = self.strings.get(tname).to_rust_string();
                                        return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.reference_error_proto, "ReferenceError", &format!("Cannot access '{nstr}' before initialization")));
                                    }
                                    if JsValue::same_value(te.get_slot(slot), val) {
                                        return Ok(PropSet::Done);
                                    }
                                }
                            }
                        }
                        if self.strict {
                            return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot assign to property of module namespace"));
                        }
                        return Ok(PropSet::Done);
                    }
                }
                if let Some(existing) = self.heap.own_props(recv_ref).and_then(|p| prop_list_get(p, k)) {
                    match existing.kind {
                        PropKind::Accessor { .. } | PropKind::Data { writable: false, .. } => {
                            if self.strict {
                                return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot assign to read only or accessor property"));
                            }
                            return Ok(PropSet::Done);
                        }
                        PropKind::Data { writable: true, .. } => {
                            self.heap.define_own_prop(recv_ref, k, PropDesc {
                                kind: PropKind::Data { value: val, writable: true },
                                enumerable: existing.enumerable,
                                configurable: existing.configurable,
                            });
                            return Ok(PropSet::Done);
                        }
                    }
                }
                if matches!(self.heap.get(recv_ref), HeapObj::Object(o) if !o.extensible) {
                    if self.strict {
                        return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot add property, object is not extensible"));
                    }
                    return Ok(PropSet::Done);
                }
                self.heap.define_own_prop(recv_ref, k, PropDesc::data(val));
                Ok(PropSet::Done)
            }
            HeapObj::Proxy(px) => {
                let p_target = px.target;
                let Some(handler) = px.handler else {
                    return Err(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Cannot perform 'set' on a proxy that has been revoked",
                    ));
                };
                let k_set = self.strings.intern_str("set");
                if let Some(PropDesc { kind: PropKind::Data { value: tv, .. }, .. }) =
                    self.lookup_proto_prop(Some(handler), PropKey::Str(k_set))
                {
                    if let Some(trap) = tv.as_obj() {
                        return Ok(PropSet::ProxyTrap {
                            trap,
                            handler,
                            target: p_target,
                            key,
                            val,
                            receiver: target,
                        });
                    }
                }
                self.set_property_or_env(JsValue::from_obj(p_target), key, val, init_mode)
            }
            _ => {
                let k = self.to_property_key(key);
                // Check prototype chain for setter accessor or non-writable data property
                if let Some(desc) = self.lookup_proto_prop(Some(r), k) {
                    match desc.kind {
                        PropKind::Accessor { set, .. } => {
                            if let Some(s) = set {
                                return Ok(PropSet::Setter(s, target, val));
                            }
                            if self.strict {
                                return Err(make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.type_error_proto,
                                    "TypeError",
                                    "Cannot set property which has only a getter",
                                ));
                            }
                            return Ok(PropSet::Done);
                        }
                        PropKind::Data { writable: false, .. } => {
                            if self.strict {
                                return Err(make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.type_error_proto,
                                    "TypeError",
                                    "Cannot assign to read only property",
                                ));
                            }
                            return Ok(PropSet::Done);
                        }
                        PropKind::Data { writable: true, .. } => {}
                    }
                } else if let Some(pr) = self.find_proto_proxy(r, k) {
                    if let HeapObj::Proxy(px) = self.heap.get(pr) {
                        let (p_target, p_handler) = (px.target, px.handler);
                        let Some(handler) = p_handler else {
                            return Err(make_error_obj(
                                &mut self.heap, &mut self.strings, &self.wk,
                                self.realm.type_error_proto, "TypeError",
                                "Cannot perform 'set' on a proxy that has been revoked",
                            ));
                        };
                        let k_set = self.strings.intern_str("set");
                        if let Some(PropDesc { kind: PropKind::Data { value: tv, .. }, .. }) =
                            self.lookup_proto_prop(Some(handler), PropKey::Str(k_set))
                        {
                            if let Some(trap) = tv.as_obj() {
                                if !tv.is_nullish() {
                                    return Ok(PropSet::ProxyTrap {
                                        trap,
                                        handler,
                                        target: p_target,
                                        key,
                                        val,
                                        receiver: target,
                                    });
                                }
                            }
                        }
                    }
                } else if let PropKey::Str(sr) = k {
                    // ES262 10.4.5.5 TypedArray.[[Set]](P, V, Receiver) step 1.b.ii:
                    // If a TypedArray is in the prototype chain and P is a CanonicalNumericIndexString
                    // that is not a valid integer index, [[Set]] returns true without defining on Receiver.
                    let mut proto_cur = self.heap.proto_of(r);
                    let mut depth = 0usize;
                    while let Some(pr) = proto_cur {
                        if depth > 64 { break; }
                        depth += 1;
                        if let HeapObj::TypedArray(ta) = self.heap.get(pr) {
                            let s = self.strings.get(sr).to_rust_string();
                            let canon_idx = if s == "-0" {
                                Some(-0.0f64)
                            } else {
                                let n = js_string_to_number(&s);
                                if crate::value::js_number_to_string(n) == s { Some(n) } else { None }
                            };
                            if let Some(num_idx) = canon_idx {
                                let is_valid = num_idx.is_finite()
                                    && num_idx.fract() == 0.0
                                    && !(num_idx == 0.0 && num_idx.is_sign_negative())
                                    && num_idx >= 0.0
                                    && (num_idx as usize) < ta.length;
                                if !is_valid {
                                    return Ok(PropSet::Done);
                                }
                            }
                            break;
                        }
                        proto_cur = self.heap.proto_of(pr);
                    }
                }
                if let HeapObj::Object(o) = self.heap.get(r) {
                    if o.module_ns.is_some() {
                        if self.strict {
                            return Err(make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.type_error_proto,
                                "TypeError",
                                "Cannot assign to read only property of Module Namespace",
                            ));
                        }
                        return Ok(PropSet::Done);
                    }
                    if !o.extensible && prop_list_get(&o.props, k).is_none() {
                        if self.strict {
                            return Err(make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.type_error_proto,
                                "TypeError",
                                "Cannot add property, object is not extensible",
                            ));
                        }
                        return Ok(PropSet::Done);
                    }
                }
                let mapped_target = match self.heap.get(r) {
                    HeapObj::Object(o) => o.mapped_args.as_ref().and_then(|ma| {
                        ma.1.iter().find(|(pk, _)| *pk == k).map(|&(_, slot)| (ma.0, slot))
                    }),
                    _ => None,
                };
                if let Some((env, slot)) = mapped_target {
                    self.heap.get_env_mut(env).set_slot(slot, val);
                }
                if let Some(props) = self.heap.own_props_mut(r) {
                    prop_list_set_data(props, k, val);
                }
                // Sync globalThis property writes back to root_env var bindings
                if r == self.realm.global_obj {
                    if let PropKey::Str(sr) = k {
                        let env = self.heap.get_env_mut(self.root_env);
                        if let Some(slot) = env.resolve_index(sr) {
                            if (env.get_flag(slot) & SLOT_VAR) != 0 {
                                env.set_slot(slot, val);
                            }
                        }
                    }
                }
                Ok(PropSet::Done)
            }
        }
    }

    /// Unwind the VM frames to handle a thrown JS exception.
    /// Returns `true` if caught/intercepted by a `TryFrame`, `false` if uncaught.
    pub(crate) fn throw_value(&mut self, value: JsValue) -> bool {
        self.pending_new_target = None;
        loop {
            // Check if the current function frame has an active TryFrame
            while self.try_frames.len() > self.try_base {
                let tf = self.try_frames.last_mut().unwrap();
                match tf.state {
                    TryState::Try => {
                        let catch_addr = tf.catch_addr;
                        let finally_addr = tf.finally_addr;
                        let exit_addr = tf.exit_addr;
                        let saved_scope = tf.saved_scope;
                        let saved_sp = tf.saved_sp;
                        let catch_var = tf.catch_var;

                        self.sp = saved_sp;
                        self.scope = saved_scope;
                        tf.resolve_kind = ResolveKind::Throw;
                        tf.value = value;

                        if catch_addr >= 0 {
                            tf.state = TryState::Catch;
                            if let Some(var_name) = catch_var {
                                let env = self.heap.alloc(HeapObj::Env(JsEnv::new(
                                    Some(saved_scope),
                                    &[var_name],
                                )));
                                self.heap.get_env_mut(env).set_slot(0, value);
                                self.scope = env;
                            }
                            self.pc = catch_addr as usize;
                            return true;
                        } else if finally_addr >= 0 {
                            tf.state = TryState::Finally;
                            tf.saved_eval_result = self.eval_result;
                            self.pc = finally_addr as usize;
                            return true;
                        } else {
                            self.try_frames.pop();
                            self.pc = exit_addr;
                            return true;
                        }
                    }
                    TryState::Catch => {
                        let finally_addr = tf.finally_addr;
                        let saved_scope = tf.saved_scope;
                        let saved_sp = tf.saved_sp;
                        self.sp = saved_sp;
                        self.scope = saved_scope;
                        if finally_addr >= 0 {
                            tf.state = TryState::Finally;
                            tf.resolve_kind = ResolveKind::Throw;
                            tf.value = value;
                            tf.saved_eval_result = self.eval_result;
                            self.pc = finally_addr as usize;
                            return true;
                        } else {
                            self.try_frames.pop();
                        }
                    }
                    TryState::Finally => {
                        let saved_sp = tf.saved_sp;
                        self.sp = saved_sp;
                        self.try_frames.pop();
                    }
                }
            }

            // Check if unwinding out of an active generator/async base frame
            if let Some(gc) = self.gen_callers.last().copied() {
                if self.frames.len() == gc.gen_frame_base {
                    self.gen_callers.pop();
                    let async_p = match self.heap.get_mut(gc.gen_ref) {
                        HeapObj::Generator(g) => {
                            g.state = GEN_COMPLETED;
                            g.saved_stack.clear();
                            g.async_promise.take()
                        }
                        _ => None,
                    };
                    self.prog_id = gc.caller_prog_id;
                    self.pc = gc.caller_pc;
                    self.scope = gc.caller_scope;
                    self.arg_base = gc.caller_arg_base;
                    self.arg_count = gc.caller_arg_count;
                    self.is_top_level = gc.caller_is_top_level;
                    self.is_eval = gc.caller_is_eval;
                    self.this_val = gc.caller_this_val;
                    self.callee = gc.caller_callee;
                    self.invoke_type = gc.caller_invoke_type;
                    self.strict = gc.caller_strict;
                    self.try_base = gc.caller_try_base;
                    self.sp = gc.ret_dst;
                    if let Some(ap) = async_p {
                        // Async function rejects its returned promise instead of throwing synchronously!
                        self.settle_promise(ap, true, value);
                        self.enqueue_async_gen_drain_if_needed(gc.gen_ref);
                        if let Some(cidx) = gc.cont_idx {
                            self.resume_native_continuation(cidx, JsValue::from_obj(ap));
                            return true;
                        }
                        self.ensure_stack(self.sp + 1);
                        self.stack[self.sp] = JsValue::from_obj(ap);
                        self.sp += 1;
                        if gc.caller_pc != usize::MAX {
                            return true;
                        }
                        self.last_result = JsValue::from_obj(ap);
                        self.pc = usize::MAX;
                        return true;
                    }
                    continue;
                }
            }

            // No TryFrame in current function — unwind to caller frame (or callback frame).
            if let Some(caller) = self.frames.pop() {
                if let FrameType::ModuleEval(mid) = caller.kind {
                    if let Some(m) = self.modules.get_mut(mid as usize) {
                        m.status = MOD_FAILED;
                        m.eval_error = value;
                    }
                }
                if let FrameType::NativeContinuation(cont_idx) = caller.kind {
                    if cont_idx < self.continuations.len() {
                        let cont = self.continuations.remove(cont_idx);
                        match cont {
                            NativeContinuation::ArrayCallback(cf) => {
                                self.pc = cf.caller_pc;
                                self.scope = cf.caller_scope;
                                self.arg_base = cf.caller_arg_base;
                                self.arg_count = cf.caller_arg_count;
                                self.is_top_level = cf.caller_is_top_level;
                                self.this_val = cf.caller_this_val;
                                self.callee = cf.caller_callee;
                                self.invoke_type = cf.caller_invoke_type;
                                self.strict = cf.caller_strict;
                                self.try_base = cf.caller_try_base;
                                self.sp = cf.ret_dst;
                            }
                            NativeContinuation::ClassInit(cif) => {
                                self.prog_id = cif.caller_prog_id;
                                self.pc = cif.caller_pc;
                                self.scope = cif.caller_scope;
                                self.arg_base = cif.caller_arg_base;
                                self.arg_count = cif.caller_arg_count;
                                self.is_top_level = cif.caller_is_top_level;
                                self.is_eval = cif.caller_is_eval;
                                self.this_val = cif.caller_this_val;
                                self.callee = cif.caller_callee;
                                self.invoke_type = cif.caller_invoke_type;
                                self.strict = cif.caller_strict;
                                self.try_base = cif.caller_try_base;
                                self.sp = cif.ret_dst;
                            }
                            NativeContinuation::YieldStarNext(ys) => {
                                self.prog_id = ys.caller_prog_id;
                                self.pc = ys.next_pc;
                                self.scope = ys.caller_scope;
                                self.arg_base = ys.caller_arg_base;
                                self.arg_count = ys.caller_arg_count;
                                self.is_top_level = ys.caller_is_top_level;
                                self.is_eval = ys.caller_is_eval;
                                self.this_val = ys.caller_this_val;
                                self.callee = ys.caller_callee;
                                self.invoke_type = ys.caller_invoke_type;
                                self.strict = ys.caller_strict;
                                self.try_base = ys.caller_try_base;
                                self.sp = ys.slot;
                            }
                            NativeContinuation::ArraySpread(sc) => {
                                self.prog_id = sc.caller_prog_id;
                                self.pc = sc.next_pc;
                                self.scope = sc.caller_scope;
                                self.arg_base = sc.caller_arg_base;
                                self.arg_count = sc.caller_arg_count;
                                self.is_top_level = sc.caller_is_top_level;
                                self.is_eval = sc.caller_is_eval;
                                self.this_val = sc.caller_this_val;
                                self.callee = sc.caller_callee;
                                self.invoke_type = sc.caller_invoke_type;
                                self.strict = sc.caller_strict;
                                self.try_base = sc.caller_try_base;
                                self.sp = sc.saved_sp;
                            }
                            NativeContinuation::DisposableMethod(dm) => {
                                self.prog_id = dm.caller_prog_id;
                                self.pc = dm.next_pc;
                                self.scope = dm.caller_scope;
                                self.arg_base = dm.caller_arg_base;
                                self.arg_count = dm.caller_arg_count;
                                self.is_top_level = dm.caller_is_top_level;
                                self.is_eval = dm.caller_is_eval;
                                self.this_val = dm.caller_this_val;
                                self.callee = dm.caller_callee;
                                self.invoke_type = dm.caller_invoke_type;
                                self.strict = dm.caller_strict;
                                self.try_base = dm.caller_try_base;
                                self.sp = dm.saved_sp;
                            }
                            NativeContinuation::DisposeResource(dc) => {
                                self.restore_dispose_resource_caller(&dc);
                                if dc.is_async && dc.is_fallback {
                                    let rej_p = self.alloc_promise(PROMISE_REJECTED, value);
                                    let _ = self.suspend_for_disposal_await(JsValue::from_obj(rej_p), dc.op_pc);
                                } else {
                                    self.record_disposal_error(value);
                                }
                                return true;
                            }
                            NativeContinuation::UpdateOp(uc) => {
                                self.restore_update_op_caller(&uc);
                            }
                            NativeContinuation::ObjectRest(orc) => {
                                self.prog_id = orc.caller_prog_id;
                                self.pc = orc.next_pc;
                                self.scope = orc.caller_scope;
                                self.arg_base = orc.caller_arg_base;
                                self.arg_count = orc.caller_arg_count;
                                self.is_top_level = orc.caller_is_top_level;
                                self.is_eval = orc.caller_is_eval;
                                self.this_val = orc.caller_this_val;
                                self.callee = orc.caller_callee;
                                self.invoke_type = orc.caller_invoke_type;
                                self.strict = orc.caller_strict;
                                self.try_base = orc.caller_try_base;
                                self.sp = orc.slot;
                            }
                            NativeContinuation::ApplyDecorators(dc) => {
                                self.prog_id = dc.caller_prog_id;
                                self.pc = dc.next_pc;
                                self.scope = dc.caller_scope;
                                self.arg_base = dc.caller_arg_base;
                                self.arg_count = dc.caller_arg_count;
                                self.is_top_level = dc.caller_is_top_level;
                                self.is_eval = dc.caller_is_eval;
                                self.this_val = dc.caller_this_val;
                                self.callee = dc.caller_callee;
                                self.invoke_type = dc.caller_invoke_type;
                                self.strict = dc.caller_strict;
                                self.try_base = dc.caller_try_base;
                                self.sp = dc.saved_sp;
                            }
                            NativeContinuation::InstanceOfCheck(ic) => {
                                self.prog_id = ic.caller_prog_id;
                                self.pc = ic.next_pc;
                                self.scope = ic.caller_scope;
                                self.arg_base = ic.caller_arg_base;
                                self.arg_count = ic.caller_arg_count;
                                self.is_top_level = ic.caller_is_top_level;
                                self.is_eval = ic.caller_is_eval;
                                self.this_val = ic.caller_this_val;
                                self.callee = ic.caller_callee;
                                self.invoke_type = ic.caller_invoke_type;
                                self.strict = ic.caller_strict;
                                self.try_base = ic.caller_try_base;
                                self.sp = ic.ret_slot;
                            }
                            NativeContinuation::WithUnscopables(wu) => {
                                self.prog_id = wu.caller_prog_id;
                                self.pc = wu.next_pc;
                                self.scope = wu.caller_scope;
                                self.arg_base = wu.caller_arg_base;
                                self.arg_count = wu.caller_arg_count;
                                self.is_top_level = wu.caller_is_top_level;
                                self.is_eval = wu.caller_is_eval;
                                self.this_val = wu.caller_this_val;
                                self.callee = wu.caller_callee;
                                self.invoke_type = wu.caller_invoke_type;
                                self.strict = wu.caller_strict;
                                self.try_base = wu.caller_try_base;
                                self.sp = wu.ret_dst;
                            }
                            NativeContinuation::ReflectSet(rs) => {
                                self.prog_id = rs.caller_prog_id;
                                self.pc = rs.caller_pc;
                                self.scope = rs.caller_scope;
                                self.arg_base = rs.caller_arg_base;
                                self.arg_count = rs.caller_arg_count;
                                self.is_top_level = rs.caller_is_top_level;
                                self.is_eval = rs.caller_is_eval;
                                self.this_val = rs.caller_this_val;
                                self.callee = rs.caller_callee;
                                self.invoke_type = rs.caller_invoke_type;
                                self.strict = rs.caller_strict;
                                self.try_base = rs.caller_try_base;
                                self.sp = rs.ret_dst;
                            }
                            NativeContinuation::IterWrapResult(iw) => {
                                self.prog_id = iw.caller_prog_id;
                                self.pc = iw.caller_pc;
                                self.scope = iw.caller_scope;
                                self.arg_base = iw.caller_arg_base;
                                self.arg_count = iw.caller_arg_count;
                                self.is_top_level = iw.caller_is_top_level;
                                self.is_eval = iw.caller_is_eval;
                                self.this_val = iw.caller_this_val;
                                self.callee = iw.caller_callee;
                                self.invoke_type = iw.caller_invoke_type;
                                self.strict = iw.caller_strict;
                                self.try_base = iw.caller_try_base;
                                self.sp = iw.ret_dst;
                            }
                            NativeContinuation::IterClose(ic) => {
                                self.prog_id = ic.caller_prog_id;
                                self.pc = ic.next_pc;
                                self.scope = ic.caller_scope;
                                self.arg_base = ic.caller_arg_base;
                                self.arg_count = ic.caller_arg_count;
                                self.is_top_level = ic.caller_is_top_level;
                                self.is_eval = ic.caller_is_eval;
                                self.this_val = ic.caller_this_val;
                                self.callee = ic.caller_callee;
                                self.invoke_type = ic.caller_invoke_type;
                                self.strict = ic.caller_strict;
                                self.try_base = ic.caller_try_base;
                                self.sp = ic.saved_sp;
                                if ic.suppress {
                                    // Abrupt completion suppresses errors thrown during IteratorClose
                                    return true;
                                }
                            }
                            NativeContinuation::ToPrimitive(tp) => {
                                self.prog_id = tp.caller_prog_id;
                                self.pc = tp.op_pc;
                                self.scope = tp.caller_scope;
                                self.arg_base = tp.caller_arg_base;
                                self.arg_count = tp.caller_arg_count;
                                self.is_top_level = tp.caller_is_top_level;
                                self.is_eval = tp.caller_is_eval;
                                self.this_val = tp.caller_this_val;
                                self.callee = tp.caller_callee;
                                self.invoke_type = tp.caller_invoke_type;
                                self.strict = tp.caller_strict;
                                self.try_base = tp.caller_try_base;
                                self.sp = tp.saved_sp;
                            }
                            NativeContinuation::ProxyCallTrap(pc) => {
                                self.prog_id = pc.caller_prog_id;
                                self.pc = pc.caller_pc;
                                self.scope = pc.caller_scope;
                                self.arg_base = pc.caller_arg_base;
                                self.arg_count = pc.caller_arg_count;
                                self.is_top_level = pc.caller_is_top_level;
                                self.is_eval = pc.caller_is_eval;
                                self.this_val = pc.caller_this_val;
                                self.callee = pc.caller_callee;
                                self.invoke_type = pc.caller_invoke_type;
                                self.strict = pc.caller_strict;
                                self.try_base = pc.caller_try_base;
                                self.sp = pc.ret_dst;
                            }
                            NativeContinuation::CreateClassProto(cc) => {
                                self.prog_id = cc.caller_prog_id;
                                self.pc = cc.next_pc;
                                self.scope = cc.caller_scope;
                                self.arg_base = cc.caller_arg_base;
                                self.arg_count = cc.caller_arg_count;
                                self.is_top_level = cc.caller_is_top_level;
                                self.is_eval = cc.caller_is_eval;
                                self.this_val = cc.caller_this_val;
                                self.callee = cc.caller_callee;
                                self.invoke_type = cc.caller_invoke_type;
                                self.strict = cc.caller_strict;
                                self.try_base = cc.caller_try_base;
                                self.sp = cc.ret_dst;
                            }
                            NativeContinuation::CallAfterGet(cag) => {
                                self.prog_id = cag.caller_prog_id;
                                self.pc = cag.next_pc;
                                self.scope = cag.caller_scope;
                                self.arg_base = cag.caller_arg_base;
                                self.arg_count = cag.caller_arg_count;
                                self.is_top_level = cag.caller_is_top_level;
                                self.is_eval = cag.caller_is_eval;
                                self.this_val = cag.caller_this_val;
                                self.callee = cag.caller_callee;
                                self.invoke_type = cag.caller_invoke_type;
                                self.strict = cag.caller_strict;
                                self.try_base = cag.caller_try_base;
                                self.sp = cag.ret_dst;
                            }
                            NativeContinuation::PromiseResolveCtor(prc) => {
                                self.prog_id = prc.caller_prog_id;
                                self.pc = prc.next_pc;
                                self.scope = prc.caller_scope;
                                self.arg_base = prc.caller_arg_base;
                                self.arg_count = prc.caller_arg_count;
                                self.is_top_level = prc.caller_is_top_level;
                                self.is_eval = prc.caller_is_eval;
                                self.this_val = prc.caller_this_val;
                                self.callee = prc.caller_callee;
                                self.invoke_type = prc.caller_invoke_type;
                                self.strict = prc.caller_strict;
                                self.try_base = prc.caller_try_base;
                                if let Some((result_p, _, ret_dst)) = prc.async_from_sync {
                                    self.settle_promise(result_p, true, value);
                                    self.sp = ret_dst;
                                    self.ensure_stack(self.sp + 1);
                                    self.stack[self.sp] = JsValue::from_obj(result_p);
                                    self.sp += 1;
                                    return true;
                                }
                                self.sp = prc.saved_sp;
                            }
                            NativeContinuation::SettleThenGetter(stg) => {
                                self.prog_id = stg.caller_prog_id;
                                self.pc = stg.caller_pc;
                                self.scope = stg.caller_scope;
                                self.arg_base = stg.caller_arg_base;
                                self.arg_count = stg.caller_arg_count;
                                self.is_top_level = stg.caller_is_top_level;
                                self.is_eval = stg.caller_is_eval;
                                self.this_val = stg.caller_this_val;
                                self.callee = stg.caller_callee;
                                self.invoke_type = stg.caller_invoke_type;
                                self.strict = stg.caller_strict;
                                self.try_base = stg.caller_try_base;
                                self.sp = stg.saved_sp;
                                self.settle_promise_direct(stg.promise_ref, true, value);
                                return true;
                            }
                        }
                    }
                    continue;
                }
                self.prog_id = caller.prog_id;
                self.pc = caller.pc;
                self.scope = caller.scope;
                self.arg_base = caller.arg_base;
                self.arg_count = caller.arg_count;
                self.is_top_level = caller.is_top_level;
                self.is_eval = caller.is_eval;
                self.eval_result = caller.saved_eval_result;
                self.this_val = caller.this_val;
                self.callee = caller.callee;
                self.invoke_type = caller.invoke_type;
                self.strict = caller.strict;
                self.try_base = caller.try_base;
                self.switch_realm(caller.realm_id);
                if let FrameType::PromiseExecutor(p) = caller.kind {
                    self.settle_promise(p, true, value);
                    self.sp = caller.restore_sp;
                    if self.sp > 0 {
                        self.ensure_stack(self.sp);
                        self.stack[self.sp - 1] = JsValue::from_obj(p);
                    }
                    self.last_result = JsValue::from_obj(p);
                    return true;
                }
                self.sp = caller.ret_dst;
                continue;
            }
            return false;
        }
    }

    /// Initiate a `return` (potentially passing through `finally` blocks).
    /// Returns `Some(final_val)` if returning from top-level script.
    fn execute_return(&mut self, value: JsValue) -> Option<JsValue> {
        // Check if we're inside a TryFrame with a pending finally
        while self.try_frames.len() > self.try_base {
            let tf = self.try_frames.last_mut().unwrap();
            let finally_addr = tf.finally_addr;
            let saved_scope = tf.saved_scope;
            let saved_sp = tf.saved_sp;
            self.scope = saved_scope;
            self.sp = saved_sp;
            match tf.state {
                TryState::Try | TryState::Catch if finally_addr >= 0 => {
                    tf.state = TryState::Finally;
                    tf.resolve_kind = ResolveKind::Return;
                    tf.value = value;
                    tf.saved_eval_result = self.eval_result;
                    self.pc = finally_addr as usize;
                    return None;
                }
                _ => {
                    self.try_frames.pop();
                }
            }
        }

        if self.is_top_level {
            self.last_result = self.eval_result;
            return Some(self.eval_result);
        }

        let is_derived_ctor = self.invoke_type == INVOKE_CONSTRUCT
            && self.callee.as_obj().map_or(false, |r| {
                matches!(self.heap.get(r), HeapObj::Fn(f) if f.fn_type == FN_TYPE_DERIVED_CTOR)
            });
        let effective = if self.is_eval {
            self.eval_result
        } else if is_derived_ctor && !value.is_obj() {
            if !value.is_undefined() {
                let err = make_error_obj(
                    &mut self.heap,
                    &mut self.strings,
                    &self.wk,
                    self.realm.type_error_proto,
                    "TypeError",
                    "Derived constructors may only return object or undefined",
                );
                if !self.throw_value(err) {
                    self.last_error = err;
                    return Some(JsValue::UNDEFINED);
                }
                return None;
            }
            let bound_this = self
                .heap
                .env_resolve_opt(self.scope, self.wk.special_this)
                .map(|(er, slot)| self.heap.get_env(er).get_slot(slot))
                .unwrap_or(JsValue::EMPTY);
            if bound_this.is_empty() {
                let err = make_error_obj(
                    &mut self.heap,
                    &mut self.strings,
                    &self.wk,
                    self.realm.reference_error_proto,
                    "ReferenceError",
                    "Must call super constructor in derived class before accessing 'this' or returning from derived constructor",
                );
                if !self.throw_value(err) {
                    self.last_error = err;
                    return Some(JsValue::UNDEFINED);
                }
                return None;
            }
            bound_this
        } else if self.invoke_type == INVOKE_CONSTRUCT && !value.is_obj() {
            self.this_val
        } else {
            value
        };

        // Check if returning from a generator or async function's base frame!
        if let Some(gc) = self.gen_callers.last().copied() {
            if self.frames.len() == gc.gen_frame_base {
                self.gen_callers.pop();
                let (async_p, is_async_gen) = match self.heap.get_mut(gc.gen_ref) {
                    HeapObj::Generator(g) => {
                        g.state = GEN_COMPLETED;
                        g.saved_stack.clear();
                        (g.async_promise.take(), g.is_async_gen)
                    }
                    _ => (None, false),
                };
                self.prog_id = gc.caller_prog_id;
                self.pc = gc.caller_pc;
                self.scope = gc.caller_scope;
                self.arg_base = gc.caller_arg_base;
                self.arg_count = gc.caller_arg_count;
                self.is_top_level = gc.caller_is_top_level;
                self.is_eval = gc.caller_is_eval;
                self.this_val = gc.caller_this_val;
                self.callee = gc.caller_callee;
                self.invoke_type = gc.caller_invoke_type;
                self.strict = gc.caller_strict;
                self.try_base = gc.caller_try_base;
                if let Some(ap) = async_p {
                    let settle_val = if is_async_gen {
                        self.make_iter_result(effective, true)
                    } else {
                        effective
                    };
                    self.settle_promise(ap, false, settle_val);
                    self.enqueue_async_gen_drain_if_needed(gc.gen_ref);
                    self.sp = gc.ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::from_obj(ap);
                    self.sp += 1;
                    if gc.caller_pc == usize::MAX {
                        // Resumed from microtask drain — finish microtask!
                        self.last_result = JsValue::from_obj(ap);
                        return Some(JsValue::from_obj(ap));
                    }
                    return None;
                }
                if gc.caller_pc == usize::MAX {
                    return Some(JsValue::UNDEFINED);
                }
                let res_obj = self.make_iter_result(effective, true);
                if let Some(cidx) = gc.cont_idx {
                    self.resume_native_continuation(cidx, res_obj);
                    return None;
                }
                self.sp = gc.ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = res_obj;
                self.sp += 1;
                return None;
            }
        }

        // Unified in-VM trampoline dispatch for NativeContinuation frames
        if let Some(FrameType::NativeContinuation(cont_idx)) = self.frames.last().map(|f| f.kind) {
            self.frames.pop();
            self.resume_native_continuation(cont_idx, effective);
            return if self.pc == usize::MAX { Some(self.last_result) } else { None };
        }

        let caller = self.frames.pop().expect("call frame underflow");
        if let FrameType::ModuleEval(mid) = caller.kind {
            if let Some(m) = self.modules.get_mut(mid as usize) {
                if !m.has_tla {
                    m.status = MOD_EVALUATED;
                }
            }
        }
        if matches!(caller.kind, FrameType::ProxyConstructCheck) && !effective.is_obj() {
            let err = make_error_obj(
                &mut self.heap, &mut self.strings, &self.wk,
                self.realm.type_error_proto, "TypeError",
                "'construct' on proxy: trap returned non-object",
            );
            // Restore caller state first so throw_value unwinds from caller
            self.prog_id = caller.prog_id;
            self.pc = caller.pc;
            self.scope = caller.scope;
            self.arg_base = caller.arg_base;
            self.arg_count = caller.arg_count;
            self.is_top_level = caller.is_top_level;
            self.is_eval = caller.is_eval;
            self.eval_result = caller.saved_eval_result;
            self.this_val = caller.this_val;
            self.callee = caller.callee;
            self.invoke_type = caller.invoke_type;
            self.strict = caller.strict;
            self.try_base = caller.try_base;
            self.sp = caller.ret_dst;
            if !self.throw_value(err) {
                self.last_error = err;
                return Some(JsValue::UNDEFINED);
            }
            return None;
        }
        let effective = match caller.kind {
            FrameType::OverrideReturn(v) => v,
            FrameType::TypeofResult => JsValue::from_str(self.typeof_val(effective)),
            FrameType::WrapCustomIter => {
                if let Some(ir) = effective.as_obj() {
                    if matches!(self.heap.get(ir), HeapObj::Iterator(_)) {
                        effective
                    } else {
                        JsValue::from_obj(self.heap.alloc(HeapObj::Iterator(JsIterator {
                            kind: JsIterKind::Custom(ir, JsValue::EMPTY),
                            index: 0,
                            done: false,
                            proto: None,
                        })))
                    }
                } else {
                    effective
                }
            }
            FrameType::WrapAsyncFromSyncIter => {
                if let Some(ir) = effective.as_obj() {
                    JsValue::from_obj(self.heap.alloc(HeapObj::Iterator(JsIterator {
                        kind: JsIterKind::AsyncFromSync(ir),
                        index: 0,
                        done: false,
                        proto: None,
                    })))
                } else {
                    effective
                }
            }
            _ => effective,
        };
        let mut derived_init_after: Option<GcRef> = None;
        let mut derived_bind_this = false;
        if let FrameType::CompileSetProto(proto_ref) = caller.kind {
            if let Some(obj) = effective.as_obj() {
                self.heap.set_proto(obj, Some(proto_ref));
            }
        } else if let FrameType::DerivedClassInit { proto, ctor, bind_this } = caller.kind {
            derived_bind_this = bind_this;
            if let Some(obj) = effective.as_obj() {
                if let Some(p) = proto {
                    self.heap.set_proto(obj, Some(p));
                }
                derived_init_after = ctor;
            }
        }
        if caller.kind == FrameType::TopLevel || (caller.pc == usize::MAX && caller.is_top_level) {
            // Returning from a microtask / nested sync call sentinel!
            self.sp = caller.ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = effective;
            self.sp += 1;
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
            return Some(effective);
        }
        if caller.restore_sp > 0 {
            self.ensure_stack(caller.restore_sp);
            self.stack[caller.ret_dst] = effective;
            self.sp = caller.restore_sp;
        } else {
            self.sp = caller.ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = effective;
            self.sp += 1;
        }
        self.prog_id = caller.prog_id;
        self.pc = caller.pc;
        self.scope = caller.scope;
        self.arg_base = caller.arg_base;
        self.arg_count = caller.arg_count;
        self.is_top_level = caller.is_top_level;
        if self.is_eval {
            self.eval_result = caller.saved_eval_result;
        }
        self.is_eval = caller.is_eval;
        self.this_val = caller.this_val;
        self.callee = caller.callee;
        self.invoke_type = caller.invoke_type;
        self.strict = caller.strict;
        self.try_base = caller.try_base;
        self.switch_realm(caller.realm_id);
        if derived_bind_this {
            if let Some((er, slot)) = self.heap.env_resolve_opt(self.scope, self.wk.special_this) {
                if !self.heap.get_env(er).get_slot(slot).is_empty() {
                    let err = make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.reference_error_proto,
                        "ReferenceError",
                        "Super constructor may only be called once",
                    );
                    if !self.throw_value(err) {
                        self.last_error = err;
                        return Some(JsValue::UNDEFINED);
                    }
                    return None;
                }
                self.heap.get_env_mut(er).set_slot(slot, effective);
            }
            if effective.is_obj() {
                self.this_val = effective;
            }
        }
        if let Some(ctor) = derived_init_after {
            if let Some(obj) = effective.as_obj() {
                let inst_inits = self.clone_class_instance_inits(ctor);
                if !inst_inits.is_empty() {
                    let cif = ClassInitFrame {
                        receiver: obj,
                        items: inst_inits,
                        index: 0,
                        skip_finalize: false,
                        ret_dst: caller.ret_dst,
                        restore_sp: if caller.restore_sp > 0 { caller.restore_sp } else { caller.ret_dst + 1 },
                        push_receiver: true,
                        caller_prog_id: self.prog_id,
                        caller_pc: self.pc,
                        caller_scope: self.scope,
                        caller_arg_base: self.arg_base,
                        caller_arg_count: self.arg_count,
                        caller_is_top_level: self.is_top_level,
                        caller_is_eval: self.is_eval,
                        caller_this_val: self.this_val,
                        caller_callee: self.callee,
                        caller_invoke_type: self.invoke_type,
                        caller_strict: self.strict,
                        caller_try_base: self.try_base,
                    };
                    if let CallOutcome::Throw(err) = self.drive_class_init_frame(cif) {
                        self.throw_value(err);
                    }
                }
            }
        }
        None
    }

    fn attach_continuation(&mut self, saved_frames_len: usize, saved_gen_len: usize, cont_idx: usize) {
        if self.gen_callers.len() > saved_gen_len {
            self.gen_callers[saved_gen_len].cont_idx = Some(cont_idx);
        } else if let Some(f) = self.frames.get_mut(saved_frames_len) {
            f.kind = FrameType::NativeContinuation(cont_idx);
        }
    }

    fn resume_native_continuation(&mut self, cont_idx: usize, ret_val: JsValue) {
        let cont = self.continuations.remove(cont_idx);
        match cont {
            NativeContinuation::ArrayCallback(cf) => self.advance_callback_frame(cf, ret_val),
            NativeContinuation::ClassInit(cif) => self.advance_class_init_frame(cif, ret_val),
            NativeContinuation::YieldStarNext(ys) => self.finish_yield_star_step(ys, ret_val),
            NativeContinuation::ArraySpread(mut sc) => {
                match sc.stage {
                    4 => {
                        self.start_array_spread_with_method(sc, ret_val);
                    }
                    0 => {
                        sc.iter_obj = ret_val;
                        sc.stage = 1;
                        self.drive_array_spread(sc);
                    }
                    1 => {
                        self.advance_array_spread_step(sc, ret_val);
                    }
                    2 => {
                        if self.is_truthy(ret_val) {
                            self.restore_array_spread_caller(&sc);
                        } else {
                            self.advance_array_spread_value(sc);
                        }
                    }
                    _ => {
                        if let Err(err) = self.push_spread_dst(sc.dst_arr, ret_val) {
                            self.restore_array_spread_caller(&sc);
                            if !self.throw_value(err) { self.last_error = err; }
                        } else {
                            sc.stage = 1;
                            self.drive_array_spread(sc);
                        }
                    }
                }
            }
            NativeContinuation::DisposableMethod(dm) => {
                self.advance_disposable_method(dm, ret_val);
            }
            NativeContinuation::DisposeResource(dc) => {
                self.restore_dispose_resource_caller(&dc);
                if dc.is_async {
                    let await_val = if dc.is_fallback { JsValue::UNDEFINED } else { ret_val };
                    let _ = self.suspend_for_disposal_await(await_val, dc.op_pc);
                }
            }
            NativeContinuation::UpdateOp(uc) => {
                self.resume_update_op(uc, ret_val);
            }
            NativeContinuation::ObjectRest(mut orc) => {
                if orc.proxy_stage != 0 {
                    self.resume_object_rest_proxy(orc, ret_val);
                } else {
                    let (k, _) = orc.pending[orc.index];
                    self.heap.define_own_prop(orc.out, k, PropDesc::data(ret_val));
                    orc.index += 1;
                    self.drive_object_rest(orc);
                }
            }
            NativeContinuation::ApplyDecorators(dc) => self.advance_apply_decorators(dc, ret_val),
            NativeContinuation::InstanceOfCheck(ic) => self.advance_instanceof(ic, ret_val),
            NativeContinuation::WithUnscopables(wu) => self.resume_with_unscopables_cont(wu, ret_val),
            NativeContinuation::ReflectSet(rs) => self.resume_reflect_set_cont(rs, ret_val),
            NativeContinuation::IterWrapResult(iw) => {
                let final_val = if iw.is_entry {
                    let mut pair = JsArray::new(Some(self.realm.array_proto));
                    pair.elements.push(JsValue::from_i32(iw.idx as i32));
                    pair.elements.push(ret_val);
                    JsValue::from_obj(self.heap.alloc(HeapObj::Array(pair)))
                } else {
                    ret_val
                };
                let iter_res = self.make_iter_result(final_val, false);
                self.prog_id = iw.caller_prog_id;
                self.pc = iw.caller_pc;
                self.scope = iw.caller_scope;
                self.arg_base = iw.caller_arg_base;
                self.arg_count = iw.caller_arg_count;
                self.is_top_level = iw.caller_is_top_level;
                self.is_eval = iw.caller_is_eval;
                self.this_val = iw.caller_this_val;
                self.callee = iw.caller_callee;
                self.invoke_type = iw.caller_invoke_type;
                self.strict = iw.caller_strict;
                self.try_base = iw.caller_try_base;
                self.sp = iw.ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = iter_res;
                self.sp += 1;
            }
            NativeContinuation::IterClose(ic) => {
                self.prog_id = ic.caller_prog_id;
                self.pc = ic.next_pc;
                self.scope = ic.caller_scope;
                self.arg_base = ic.caller_arg_base;
                self.arg_count = ic.caller_arg_count;
                self.is_top_level = ic.caller_is_top_level;
                self.is_eval = ic.caller_is_eval;
                self.this_val = ic.caller_this_val;
                self.callee = ic.caller_callee;
                self.invoke_type = ic.caller_invoke_type;
                self.strict = ic.caller_strict;
                self.try_base = ic.caller_try_base;
                self.sp = ic.saved_sp;
                if ic.stage == 0 {
                    // `get return()` finished -> invoke `ret_val` if non-nullish
                    let ret_fn = ret_val;
                    if !ret_fn.is_nullish() {
                        if !ret_fn.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                            if !ic.suppress {
                                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Iterator return is not a function");
                                if !self.throw_value(err) { self.last_error = err; }
                            }
                        } else {
                            let slot = ic.saved_sp;
                            self.ensure_stack(slot + 2);
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            let next_ic = IterCloseCont { stage: 1, ..ic };
                            match self.invoke_callable(ret_fn, next_ic.iter_val, slot, 0, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::IterClose(next_ic));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                }
                                CallOutcome::Returned => {
                                    let res = self.stack[slot];
                                    self.sp = slot;
                                    if !next_ic.suppress && !res.is_obj() {
                                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Iterator result is not an object");
                                        if !self.throw_value(err) { self.last_error = err; }
                                    }
                                }
                                CallOutcome::Throw(err) => {
                                    if !next_ic.suppress {
                                        if !self.throw_value(err) { self.last_error = err; }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                } else {
                    // `return()` finished -> verify result is an object unless suppressed
                    if !ic.suppress && !ret_val.is_obj() {
                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Iterator result is not an object");
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                }
            }
            NativeContinuation::ToPrimitive(tp) => {
                self.resume_to_primitive(tp, ret_val);
            }
            NativeContinuation::ProxyCallTrap(pc) => {
                self.resume_proxy_call_trap(pc, ret_val);
            }
            NativeContinuation::CreateClassProto(cc) => {
                self.prog_id = cc.caller_prog_id;
                self.pc = cc.next_pc;
                self.scope = cc.caller_scope;
                self.arg_base = cc.caller_arg_base;
                self.arg_count = cc.caller_arg_count;
                self.is_top_level = cc.caller_is_top_level;
                self.is_eval = cc.caller_is_eval;
                self.this_val = cc.caller_this_val;
                self.callee = cc.caller_callee;
                self.invoke_type = cc.caller_invoke_type;
                self.strict = cc.caller_strict;
                self.try_base = cc.caller_try_base;
                let proto_parent = if ret_val.is_null() {
                    None
                } else if let Some(pr) = ret_val.as_obj() {
                    Some(pr)
                } else {
                    self.sp = cc.ret_dst;
                    let err = make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Class extends value does not have valid prototype property",
                    );
                    if !self.throw_value(err) { self.last_error = err; }
                    return;
                };
                let class_ref = self.finish_create_class(cc.ctor_val, Some(cc.super_ref), proto_parent, cc.name_val, cc.op_pc);
                self.sp = cc.ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = JsValue::from_obj(class_ref);
                self.sp += 1;
            }
            NativeContinuation::CallAfterGet(cag) => {
                self.resume_call_after_get(cag, ret_val);
            }
            NativeContinuation::PromiseResolveCtor(prc) => {
                self.resume_promise_resolve_ctor(prc, ret_val);
            }
            NativeContinuation::SettleThenGetter(stg) => {
                self.prog_id = stg.caller_prog_id;
                self.pc = stg.caller_pc;
                self.scope = stg.caller_scope;
                self.arg_base = stg.caller_arg_base;
                self.arg_count = stg.caller_arg_count;
                self.is_top_level = stg.caller_is_top_level;
                self.is_eval = stg.caller_is_eval;
                self.this_val = stg.caller_this_val;
                self.callee = stg.caller_callee;
                self.invoke_type = stg.caller_invoke_type;
                self.strict = stg.caller_strict;
                self.try_base = stg.caller_try_base;
                self.sp = stg.saved_sp;
                if let Some(then_fn) = ret_val.as_obj() {
                    if self.is_callable_ref(then_fn) {
                        self.microtasks.push_back(Microtask {
                            reaction: PromiseReaction::ResolveThenable {
                                target_promise: stg.promise_ref,
                                thenable: stg.thenable,
                                then_fn,
                            },
                            is_rejected: false,
                            value: JsValue::UNDEFINED,
                        });
                        return;
                    }
                }
                self.settle_promise_direct(stg.promise_ref, false, JsValue::from_obj(stg.thenable));
            }
        }
    }

    fn resume_with_unscopables_cont(&mut self, mut wu: WithUnscopablesCont, ret_val: JsValue) {
        self.prog_id = wu.caller_prog_id;
        self.pc = wu.next_pc;
        self.scope = wu.caller_scope;
        self.arg_base = wu.caller_arg_base;
        self.arg_count = wu.caller_arg_count;
        self.is_top_level = wu.caller_is_top_level;
        self.is_eval = wu.caller_is_eval;
        self.this_val = wu.caller_this_val;
        self.callee = wu.caller_callee;
        self.invoke_type = wu.caller_invoke_type;
        self.strict = wu.caller_strict;
        self.try_base = wu.caller_try_base;

        let scratch_slot = if wu.resolve_mode == 1 || wu.resolve_mode == 2 {
            wu.ret_dst + 2
        } else {
            wu.ret_dst
        };

        // Stage 4: SetMutableBinding(N, V, S) step 2 — Proxy.has(wo, name) result
        if wu.stage == 4 {
            if !self.is_truthy(ret_val) && self.strict {
                let nstr = self.strings.get(wu.name).to_rust_string();
                let err = make_error_obj(
                    &mut self.heap, &mut self.strings, &self.wk,
                    self.realm.reference_error_proto, "ReferenceError",
                    &format!("{nstr} is not defined"),
                );
                if !self.throw_value(err) { self.last_error = err; }
                return;
            }
            match self.set_property_or_env(
                JsValue::from_obj(wu.wo),
                JsValue::from_str(wu.name),
                wu.set_val,
                false,
            ) {
                Ok(PropSet::Done) => {
                    self.sp = wu.ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = wu.set_result_val;
                    self.sp += 1;
                }
                Ok(PropSet::Setter(setter, recv, sval)) => {
                    let arg_start = wu.ret_dst;
                    self.ensure_stack(arg_start + 2);
                    self.stack[arg_start] = sval;
                    self.sp = arg_start + 1;
                    let saved_flen = self.frames.len();
                    match self.invoke_callable(JsValue::from_obj(setter), recv, arg_start, 1, arg_start, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame => {
                            if let Some(f) = self.frames.get_mut(saved_flen) {
                                if f.kind == FrameType::Normal {
                                    f.kind = FrameType::OverrideReturn(wu.set_result_val);
                                }
                            }
                        }
                        CallOutcome::Returned => {
                            self.stack[arg_start] = wu.set_result_val;
                            self.sp = arg_start + 1;
                        }
                        CallOutcome::Throw(err) => {
                            if !self.throw_value(err) { self.last_error = err; }
                        }
                        _ => {}
                    }
                }
                Ok(PropSet::ProxyTrap { trap, handler, target: pt, key: pk, val: pv, receiver }) => {
                    let arg_start = wu.ret_dst;
                    self.ensure_stack(arg_start + 5);
                    self.stack[arg_start] = JsValue::from_obj(pt);
                    self.stack[arg_start + 1] = pk;
                    self.stack[arg_start + 2] = pv;
                    self.stack[arg_start + 3] = receiver;
                    self.sp = arg_start + 4;
                    let saved_flen = self.frames.len();
                    match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 4, arg_start, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame => {
                            if let Some(f) = self.frames.get_mut(saved_flen) {
                                if f.kind == FrameType::Normal {
                                    f.kind = FrameType::OverrideReturn(wu.set_result_val);
                                }
                            }
                        }
                        CallOutcome::Returned => {
                            self.stack[arg_start] = wu.set_result_val;
                            self.sp = arg_start + 1;
                        }
                        CallOutcome::Throw(err) => {
                            if !self.throw_value(err) { self.last_error = err; }
                        }
                        _ => {}
                    }
                }
                Ok(PropSet::WithProxyHas { .. }) => {
                    self.sp = wu.ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = wu.set_result_val;
                    self.sp += 1;
                }
                Err(err) => {
                    if !self.throw_value(err) { self.last_error = err; }
                }
            }
            return;
        }

        // Stage 3: GetBindingValue(N, S) step 2 — Proxy.has(wo, name) result
        if wu.stage == 3 {
            if !self.is_truthy(ret_val) {
                if self.strict {
                    let nstr = self.strings.get(wu.name).to_rust_string();
                    let err = make_error_obj(
                        &mut self.heap, &mut self.strings, &self.wk,
                        self.realm.reference_error_proto, "ReferenceError",
                        &format!("{nstr} is not defined"),
                    );
                    if !self.throw_value(err) { self.last_error = err; }
                } else if wu.update_op != 0 {
                    let uc = UpdateOpCont {
                        is_static: false,
                        is_inc: wu.update_op == 119 || wu.update_op == 126,
                        is_post: wu.update_op == 116 || wu.update_op == 119,
                        checked: false,
                        stage: 0,
                        target: JsValue::from_obj(wu.wo),
                        key: JsValue::from_str(wu.name),
                        result_val: JsValue::UNDEFINED,
                        ret_dst: wu.ret_dst,
                        next_pc: wu.next_pc,
                        caller_prog_id: wu.caller_prog_id,
                        caller_scope: wu.caller_scope,
                        caller_arg_base: wu.caller_arg_base,
                        caller_arg_count: wu.caller_arg_count,
                        caller_is_top_level: wu.caller_is_top_level,
                        caller_is_eval: wu.caller_is_eval,
                        caller_this_val: wu.caller_this_val,
                        caller_callee: wu.caller_callee,
                        caller_invoke_type: wu.caller_invoke_type,
                        caller_strict: wu.caller_strict,
                        caller_try_base: wu.caller_try_base,
                    };
                    match self.drive_update_op_with_old(uc, JsValue::UNDEFINED) {
                        CoerceOutcome::Throw(err) => {
                            if !self.throw_value(err) { self.last_error = err; }
                        }
                        _ => {}
                    }
                } else {
                    self.sp = wu.ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::UNDEFINED;
                    self.sp += 1;
                }
                return;
            }
            // HasProperty returned true -> Get(wo, name) (or UpdateOp)
            if wu.update_op != 0 {
                let uc = UpdateOpCont {
                    is_static: false,
                    is_inc: wu.update_op == 119 || wu.update_op == 126,
                    is_post: wu.update_op == 116 || wu.update_op == 119,
                    checked: false,
                    stage: 0,
                    target: JsValue::from_obj(wu.wo),
                    key: JsValue::from_str(wu.name),
                    result_val: JsValue::UNDEFINED,
                    ret_dst: wu.ret_dst,
                    next_pc: wu.next_pc,
                    caller_prog_id: wu.caller_prog_id,
                    caller_scope: wu.caller_scope,
                    caller_arg_base: wu.caller_arg_base,
                    caller_arg_count: wu.caller_arg_count,
                    caller_is_top_level: wu.caller_is_top_level,
                    caller_is_eval: wu.caller_is_eval,
                    caller_this_val: wu.caller_this_val,
                    caller_callee: wu.caller_callee,
                    caller_invoke_type: wu.caller_invoke_type,
                    caller_strict: wu.caller_strict,
                    caller_try_base: wu.caller_try_base,
                };
                match self.start_dynamic_update_op(uc) {
                    CoerceOutcome::Throw(err) => {
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                    _ => {}
                }
                return;
            }
            self.finish_with_get_value(JsValue::from_obj(wu.wo), wu.name, wu.ret_dst, &wu);
            return;
        }

        let is_unscopable = if wu.stage == 2 {
            // Result of `Proxy.has(wo, name)`
            if !self.is_truthy(ret_val) {
                true
            } else {
                // Has returned true -> check `wo[Symbol.unscopables]` (data/getter/Proxy)
                match self.get_property_or_env(JsValue::from_obj(wu.wo), JsValue::from_sym(SYM_UNSCOPABLES)) {
                    Ok(PropGet::Value(v)) => {
                        if let Some(ur) = v.as_obj() {
                            match self.get_property_or_env(JsValue::from_obj(ur), JsValue::from_str(wu.name)) {
                                Ok(PropGet::Value(nv)) => self.is_truthy(nv),
                                Ok(PropGet::Getter(g2, r2)) => {
                                    wu.stage = 1;
                                    let slot = scratch_slot;
                                    self.ensure_stack(slot + 1);
                                    let saved_flen = self.frames.len();
                                    let saved_glen = self.gen_callers.len();
                                    match self.invoke_callable(JsValue::from_obj(g2), r2, slot, 0, slot, INVOKE_APPLY, false) {
                                        CallOutcome::EnteredFrame => {
                                            let cidx = self.continuations.len();
                                            self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                            self.attach_continuation(saved_flen, saved_glen, cidx);
                                        }
                                        CallOutcome::Returned => {
                                            let vv = self.stack[slot];
                                            self.resume_with_unscopables_cont(wu, vv);
                                        }
                                        CallOutcome::Throw(err) => {
                                            if !self.throw_value(err) { self.last_error = err; }
                                        }
                                        _ => {}
                                    }
                                    return;
                                }
                                Err(err) => {
                                    if !self.throw_value(err) { self.last_error = err; }
                                    return;
                                }
                                _ => false,
                            }
                        } else {
                            false
                        }
                    }
                    Ok(PropGet::Getter(g, recv)) => {
                        wu.stage = 0;
                        let slot = scratch_slot;
                        self.ensure_stack(slot + 1);
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(JsValue::from_obj(g), recv, slot, 0, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                            }
                            CallOutcome::Returned => {
                                let vv = self.stack[slot];
                                self.resume_with_unscopables_cont(wu, vv);
                            }
                            CallOutcome::Throw(err) => {
                                if !self.throw_value(err) { self.last_error = err; }
                            }
                            _ => {}
                        }
                        return;
                    }
                    Ok(PropGet::ProxyTrap { trap, handler, target: pt, key: pk, receiver }) => {
                        wu.stage = 0;
                        let slot = scratch_slot;
                        self.ensure_stack(slot + 4);
                        self.stack[slot] = JsValue::from_obj(pt);
                        self.stack[slot + 1] = pk;
                        self.stack[slot + 2] = receiver;
                        self.sp = slot + 3;
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), slot, 3, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                            }
                            CallOutcome::Returned => {
                                let vv = self.stack[slot];
                                self.resume_with_unscopables_cont(wu, vv);
                            }
                            CallOutcome::Throw(err) => {
                                if !self.throw_value(err) { self.last_error = err; }
                            }
                            _ => {}
                        }
                        return;
                    }
                    Err(err) => {
                        if !self.throw_value(err) { self.last_error = err; }
                        return;
                    }
                    _ => false,
                }
            }
        } else if wu.stage == 0 {
            if let Some(ur) = ret_val.as_obj() {
                match self.get_property_or_env(JsValue::from_obj(ur), JsValue::from_str(wu.name)) {
                    Ok(PropGet::Value(v)) => self.is_truthy(v),
                    Ok(PropGet::Getter(g2, r2)) => {
                        wu.stage = 1;
                        let slot = scratch_slot;
                        self.ensure_stack(slot + 1);
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(JsValue::from_obj(g2), r2, slot, 0, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                            }
                            CallOutcome::Returned => {
                                let v = self.stack[slot];
                                self.resume_with_unscopables_cont(wu, v);
                            }
                            CallOutcome::Throw(err) => {
                                if !self.throw_value(err) { self.last_error = err; }
                            }
                            _ => {}
                        }
                        return;
                    }
                    Err(err) => {
                        if !self.throw_value(err) { self.last_error = err; }
                        return;
                    }
                    _ => false,
                }
            } else {
                false
            }
        } else {
            self.is_truthy(ret_val)
        };

        // ResolveScope (resolve_mode == 1) / ResolveScopeGetValue (resolve_mode == 2)
        if wu.resolve_mode == 1 || wu.resolve_mode == 2 {
            if !is_unscopable {
                let bound_env = self.heap.alloc(HeapObj::Env(JsEnv::new_with_obj(None, wu.wo)));
                self.stack[wu.ret_dst] = JsValue::from_obj(bound_env);
                self.sp = wu.ret_dst + 2;
                if wu.resolve_mode == 2 {
                    let mut get_wu = wu.clone();
                    get_wu.resolve_mode = 0;
                    get_wu.ret_dst = wu.ret_dst + 2;
                    self.finish_with_get_value(JsValue::from_obj(bound_env), wu.name, wu.ret_dst + 2, &get_wu);
                }
            } else {
                self.continue_resolve_scope(wu.env_parent, wu);
            }
            return;
        }

        // Normal Get or UpdateOp: if HasBinding succeeded on `wo`, perform ES262 9.1.1.2.6 GetBindingValue step 2 (HasProperty)
        if !is_unscopable {
            if let HeapObj::Proxy(px) = self.heap.get(wu.wo) {
                if px.handler.is_none() {
                    let err = make_error_obj(
                        &mut self.heap, &mut self.strings, &self.wk,
                        self.realm.type_error_proto, "TypeError",
                        "Cannot perform 'has' on a proxy that has been revoked",
                    );
                    if !self.throw_value(err) { self.last_error = err; }
                    return;
                }
                let hook_name = self.strings.intern_str("[proxyHas]");
                if let Some((er_h, slot_h)) = self.heap.env_resolve_opt(self.root_env, hook_name) {
                    if let Some(has_hook) = self.heap.get_env(er_h).get_slot(slot_h).as_obj() {
                        wu.stage = 3;
                        let slot = wu.ret_dst;
                        self.ensure_stack(slot + 3);
                        self.stack[slot] = JsValue::from_obj(wu.wo);
                        self.stack[slot + 1] = JsValue::from_str(wu.name);
                        self.sp = slot + 2;
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(JsValue::from_obj(has_hook), JsValue::UNDEFINED, slot, 2, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                            }
                            CallOutcome::Returned => {
                                let vv = self.stack[slot];
                                self.resume_with_unscopables_cont(wu, vv);
                            }
                            CallOutcome::Throw(err) => {
                                if !self.throw_value(err) { self.last_error = err; }
                            }
                            _ => {}
                        }
                        return;
                    }
                }
            } else if self.lookup_proto_prop(Some(wu.wo), PropKey::Str(wu.name)).is_none() {
                // Binding was deleted during get [Symbol.unscopables] (ES262 9.1.1.2.6 step 3)
                if self.strict {
                    let nstr = self.strings.get(wu.name).to_rust_string();
                    let err = make_error_obj(
                        &mut self.heap, &mut self.strings, &self.wk,
                        self.realm.reference_error_proto, "ReferenceError",
                        &format!("{nstr} is not defined"),
                    );
                    if !self.throw_value(err) { self.last_error = err; }
                    return;
                }
                if wu.update_op == 0 {
                    self.sp = wu.ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::UNDEFINED;
                    self.sp += 1;
                    return;
                }
            }
        }

        let target = if is_unscopable {
            match wu.env_parent {
                Some(ep) => JsValue::from_obj(ep),
                None => {
                    let nstr = self.strings.get(wu.name).to_rust_string();
                    let err = make_error_obj(
                        &mut self.heap, &mut self.strings, &self.wk,
                        self.realm.reference_error_proto, "ReferenceError",
                        &format!("{nstr} is not defined"),
                    );
                    if !self.throw_value(err) { self.last_error = err; }
                    return;
                }
            }
        } else {
            JsValue::from_obj(wu.wo)
        };

        if wu.update_op != 0 {
            let uc = UpdateOpCont {
                is_static: false,
                is_inc: wu.update_op == 119 || wu.update_op == 126,
                is_post: wu.update_op == 116 || wu.update_op == 119,
                checked: false,
                stage: 0,
                target,
                key: JsValue::from_str(wu.name),
                result_val: JsValue::UNDEFINED,
                ret_dst: wu.ret_dst,
                next_pc: wu.next_pc,
                caller_prog_id: wu.caller_prog_id,
                caller_scope: wu.caller_scope,
                caller_arg_base: wu.caller_arg_base,
                caller_arg_count: wu.caller_arg_count,
                caller_is_top_level: wu.caller_is_top_level,
                caller_is_eval: wu.caller_is_eval,
                caller_this_val: wu.caller_this_val,
                caller_callee: wu.caller_callee,
                caller_invoke_type: wu.caller_invoke_type,
                caller_strict: wu.caller_strict,
                caller_try_base: wu.caller_try_base,
            };
            match self.start_dynamic_update_op(uc) {
                CoerceOutcome::Throw(err) => {
                    if !self.throw_value(err) { self.last_error = err; }
                }
                _ => {}
            }
            return;
        }

        self.finish_with_get_value(target, wu.name, wu.ret_dst, &wu);
    }

    fn finish_with_get_value(&mut self, target: JsValue, name: StrRef, ret_dst: usize, template_wu: &WithUnscopablesCont) {
        match self.get_property_or_env(target, JsValue::from_str(name)) {
            Ok(PropGet::Value(val)) => {
                self.sp = ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = val;
                self.sp += 1;
            }
            Ok(PropGet::Getter(getter, recv)) => {
                let slot = ret_dst;
                self.sp = slot;
                match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                    CallOutcome::Throw(err) => {
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                    _ => {}
                }
            }
            Ok(PropGet::ProxyTrap { trap, handler, target: pt, key: pk, receiver }) => {
                let slot = ret_dst;
                self.ensure_stack(slot + 4);
                self.stack[slot] = JsValue::from_obj(pt);
                self.stack[slot + 1] = pk;
                self.stack[slot + 2] = receiver;
                self.sp = slot + 3;
                match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), slot, 3, slot, INVOKE_APPLY, false) {
                    CallOutcome::Throw(err) => {
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                    _ => {}
                }
            }
            Ok(PropGet::WithUnscopables { wo, name, env_parent, getter, recv, stage }) => {
                let next_wu = WithUnscopablesCont { wo, name, env_parent, stage, ret_dst, ..template_wu.clone() };
                let slot = next_wu.ret_dst;
                let argc = if stage == 2 || stage == 3 {
                    self.ensure_stack(slot + 3);
                    self.stack[slot] = JsValue::from_obj(wo);
                    self.stack[slot + 1] = JsValue::from_str(name);
                    self.sp = slot + 2;
                    2
                } else {
                    self.ensure_stack(slot + 1);
                    self.sp = slot;
                    0
                };
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(getter), recv, slot, argc, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::WithUnscopables(next_wu));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                    }
                    CallOutcome::Returned => {
                        let v = self.stack[slot];
                        self.resume_with_unscopables_cont(next_wu, v);
                    }
                    CallOutcome::Throw(err) => {
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                    _ => {}
                }
            }
            Err(err) => {
                if !self.throw_value(err) { self.last_error = err; }
            }
        }
    }

    fn continue_resolve_scope(&mut self, start_env: Option<GcRef>, wu: WithUnscopablesCont) {
        let name = wu.name;
        let base_slot = wu.ret_dst;
        let resolve_mode = wu.resolve_mode;
        let orig_target = self.stack[base_slot];
        let mut resolved = orig_target;
        let mut found = false;
        let mut cur = start_env;
        while let Some(er) = cur {
            let env_with = self.heap.get_env(er).with_obj;
            let env_parent = self.heap.get_env(er).parent;
            if let Some(wo) = env_with {
                if let HeapObj::Proxy(px) = self.heap.get(wo) {
                    if px.handler.is_none() {
                        let err = make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Cannot perform 'has' on a proxy that has been revoked",
                        );
                        if !self.throw_value(err) { self.last_error = err; }
                        return;
                    }
                    let hook_name = self.strings.intern_str("[proxyHas]");
                    if let Some((er_h, slot_h)) = self.heap.env_resolve_opt(self.root_env, hook_name) {
                        if let Some(has_hook) = self.heap.get_env(er_h).get_slot(slot_h).as_obj() {
                            let next_wu = WithUnscopablesCont { wo, name, env_parent, stage: 2, ..wu };
                            let slot = base_slot + 2;
                            self.ensure_stack(slot + 3);
                            self.stack[slot] = JsValue::from_obj(wo);
                            self.stack[slot + 1] = JsValue::from_str(name);
                            self.sp = slot + 2;
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(has_hook), JsValue::UNDEFINED, slot, 2, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::WithUnscopables(next_wu));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                }
                                CallOutcome::Returned => {
                                    let vv = self.stack[slot];
                                    self.resume_with_unscopables_cont(next_wu, vv);
                                }
                                CallOutcome::Throw(err) => {
                                    if !self.throw_value(err) { self.last_error = err; }
                                }
                                _ => {}
                            }
                            return;
                        }
                    }
                }
                if self.lookup_proto_prop(Some(wo), PropKey::Str(name)).is_some() {
                    if let Some(ud) = self.lookup_proto_prop(Some(wo), PropKey::Sym(SYM_UNSCOPABLES)) {
                        match ud.kind {
                            PropKind::Accessor { get: Some(getter), .. } => {
                                let next_wu = WithUnscopablesCont { wo, name, env_parent, stage: 0, ..wu };
                                let slot = base_slot + 2;
                                self.ensure_stack(slot + 1);
                                self.sp = slot;
                                let saved_flen = self.frames.len();
                                let saved_glen = self.gen_callers.len();
                                match self.invoke_callable(JsValue::from_obj(getter), JsValue::from_obj(wo), slot, 0, slot, INVOKE_APPLY, false) {
                                    CallOutcome::EnteredFrame => {
                                        let cidx = self.continuations.len();
                                        self.continuations.push(NativeContinuation::WithUnscopables(next_wu));
                                        self.attach_continuation(saved_flen, saved_glen, cidx);
                                    }
                                    CallOutcome::Returned => {
                                        let vv = self.stack[slot];
                                        self.resume_with_unscopables_cont(next_wu, vv);
                                    }
                                    CallOutcome::Throw(err) => {
                                        if !self.throw_value(err) { self.last_error = err; }
                                    }
                                    _ => {}
                                }
                                return;
                            }
                            PropKind::Data { value, .. } => {
                                if let Some(ur) = value.as_obj() {
                                    if let Some(nd) = self.lookup_proto_prop(Some(ur), PropKey::Str(name)) {
                                        match nd.kind {
                                            PropKind::Accessor { get: Some(g2), .. } => {
                                                let next_wu = WithUnscopablesCont { wo, name, env_parent, stage: 1, ..wu };
                                                let slot = base_slot + 2;
                                                self.ensure_stack(slot + 1);
                                                self.sp = slot;
                                                let saved_flen = self.frames.len();
                                                let saved_glen = self.gen_callers.len();
                                                match self.invoke_callable(JsValue::from_obj(g2), value, slot, 0, slot, INVOKE_APPLY, false) {
                                                    CallOutcome::EnteredFrame => {
                                                        let cidx = self.continuations.len();
                                                        self.continuations.push(NativeContinuation::WithUnscopables(next_wu));
                                                        self.attach_continuation(saved_flen, saved_glen, cidx);
                                                    }
                                                    CallOutcome::Returned => {
                                                        let vv = self.stack[slot];
                                                        self.resume_with_unscopables_cont(next_wu, vv);
                                                    }
                                                    CallOutcome::Throw(err) => {
                                                        if !self.throw_value(err) { self.last_error = err; }
                                                    }
                                                    _ => {}
                                                }
                                                return;
                                            }
                                            PropKind::Data { value: nv, .. } => {
                                                if self.is_truthy(nv) {
                                                    cur = env_parent;
                                                    continue;
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    let bound_env = self.heap.alloc(HeapObj::Env(JsEnv::new_with_obj(None, wo)));
                    resolved = JsValue::from_obj(bound_env);
                    found = true;
                    break;
                }
                cur = env_parent;
                continue;
            }
            let env = self.heap.get_env(er);
            if env.resolve_index(name).is_some()
                || env.indirect.as_ref().map_or(false, |ind| ind.iter().any(|(ln, _, _)| *ln == name))
            {
                resolved = JsValue::from_obj(er);
                found = true;
                break;
            }
            cur = env_parent;
        }
        if !found {
            if resolve_mode == 1
                && self.strict
                && self.lookup_proto_prop(Some(self.realm.global_obj), PropKey::Str(name)).is_none()
            {
                resolved = JsValue::EMPTY;
            } else {
                resolved = JsValue::from_obj(self.root_env);
            }
        }
        self.stack[base_slot] = resolved;
        self.sp = base_slot + 2;
        if resolve_mode == 2 {
            let mut get_wu = wu;
            get_wu.resolve_mode = 0;
            get_wu.ret_dst = base_slot + 2;
            self.finish_with_get_value(resolved, name, base_slot + 2, &get_wu);
        }
    }

    fn resume_reflect_set_cont(&mut self, mut rs: ReflectSetCont, ret_val: JsValue) {
        self.prog_id = rs.caller_prog_id;
        self.pc = rs.caller_pc;
        self.scope = rs.caller_scope;
        self.arg_base = rs.caller_arg_base;
        self.arg_count = rs.caller_arg_count;
        self.is_top_level = rs.caller_is_top_level;
        self.is_eval = rs.caller_is_eval;
        self.this_val = rs.caller_this_val;
        self.callee = rs.caller_callee;
        self.invoke_type = rs.caller_invoke_type;
        self.strict = rs.caller_strict;
        self.try_base = rs.caller_try_base;

        if rs.stage == 1 {
            self.sp = rs.ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = JsValue::from_bool(self.is_truthy(ret_val));
            self.sp += 1;
            return;
        }

        // stage == 0: ret_val is existingDescriptor from Receiver.[[GetOwnProperty]](P)
        let desc_obj = self.heap.alloc(HeapObj::Object(JsObject::new(Some(self.realm.object_proto))));
        let k_val = self.strings.intern_str("value");
        self.heap.define_own_str_prop(desc_obj, k_val, PropDesc::data(rs.val));
        if ret_val.is_undefined() {
            let k_w = self.strings.intern_str("writable");
            let k_e = self.strings.intern_str("enumerable");
            let k_c = self.strings.intern_str("configurable");
            self.heap.define_own_str_prop(desc_obj, k_w, PropDesc::data(JsValue::TRUE));
            self.heap.define_own_str_prop(desc_obj, k_e, PropDesc::data(JsValue::TRUE));
            self.heap.define_own_str_prop(desc_obj, k_c, PropDesc::data(JsValue::TRUE));
        } else if let Some(dr) = ret_val.as_obj() {
            // Check if accessor or non-writable data descriptor
            let k_get = self.strings.intern_str("get");
            let k_set = self.strings.intern_str("set");
            let k_w = self.strings.intern_str("writable");
            let has_get = self.lookup_proto_prop(Some(dr), PropKey::Str(k_get))
                .map_or(false, |d| matches!(d.kind, PropKind::Data { value, .. } if !value.is_undefined()));
            let has_set = self.lookup_proto_prop(Some(dr), PropKey::Str(k_set))
                .map_or(false, |d| matches!(d.kind, PropKind::Data { value, .. } if !value.is_undefined()));
            let writable = self.lookup_proto_prop(Some(dr), PropKey::Str(k_w))
                .map_or(true, |d| match d.kind {
                    PropKind::Data { value, .. } => self.is_truthy(value),
                    _ => true,
                });
            if has_get || has_set || !writable {
                self.sp = rs.ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = JsValue::FALSE;
                self.sp += 1;
                return;
            }
        }

        // Now call Receiver.[[DefineOwnProperty]](P, desc_obj)
        let (p_target, p_handler) = match self.heap.get(rs.receiver_proxy) {
            HeapObj::Proxy(px) => (px.target, px.handler),
            _ => {
                self.sp = rs.ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = JsValue::FALSE;
                self.sp += 1;
                return;
            }
        };
        let Some(handler) = p_handler else {
            let err = make_error_obj(
                &mut self.heap, &mut self.strings, &self.wk,
                self.realm.type_error_proto, "TypeError",
                "Cannot perform 'defineProperty' on a proxy that has been revoked",
            );
            if !self.throw_value(err) { self.last_error = err; }
            return;
        };
        let k_dp = self.strings.intern_str("defineProperty");
        if let Some(PropDesc { kind: PropKind::Data { value: tv, .. }, .. }) =
            self.lookup_proto_prop(Some(handler), PropKey::Str(k_dp))
        {
            if let Some(trap) = tv.as_obj() {
                rs.stage = 1;
                let slot = rs.ret_dst;
                self.ensure_stack(slot + 4);
                self.stack[slot] = JsValue::from_obj(p_target);
                self.stack[slot + 1] = rs.key;
                self.stack[slot + 2] = JsValue::from_obj(desc_obj);
                self.sp = slot + 3;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), slot, 3, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::ReflectSet(rs));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                    }
                    CallOutcome::Returned => {
                        let vv = self.stack[slot];
                        self.resume_reflect_set_cont(rs, vv);
                    }
                    CallOutcome::Throw(err) => {
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                    _ => {}
                }
                return;
            }
        }
        // Fallback: define directly on p_target
        let pk = self.to_property_key(rs.key);
        let ok = if ret_val.is_undefined() {
            self.heap.define_own_prop(p_target, pk, PropDesc::data(rs.val));
            true
        } else if let Some(props) = self.heap.own_props_mut(p_target) {
            prop_list_set_data(props, pk, rs.val);
            true
        } else {
            false
        };
        self.sp = rs.ret_dst;
        self.ensure_stack(self.sp + 1);
        self.stack[self.sp] = JsValue::from_bool(ok);
        self.sp += 1;
    }

    fn finish_yield_star_step(&mut self, mut ys: YieldStarCont, iter_res: JsValue) {
        self.prog_id = ys.caller_prog_id;
        self.scope = ys.caller_scope;
        self.arg_base = ys.caller_arg_base;
        self.arg_count = ys.caller_arg_count;
        self.is_top_level = ys.caller_is_top_level;
        self.is_eval = ys.caller_is_eval;
        self.this_val = ys.caller_this_val;
        self.callee = ys.caller_callee;
        self.invoke_type = ys.caller_invoke_type;
        self.strict = ys.caller_strict;
        self.try_base = ys.caller_try_base;
        self.sp = ys.slot;

        // Stage 2: result of `get [Symbol.asyncIterator]()`
        if ys.stage == YS_STAGE_GET_ASYNC_ITER_GETTER {
            if iter_res.is_nullish() {
                match self.get_property_or_env(ys.target, JsValue::from_sym(SYM_ITERATOR)) {
                    Ok(PropGet::Value(v)) => {
                        ys.stage = YS_STAGE_GET_SYNC_ITER_GETTER;
                        self.finish_yield_star_step(ys, v);
                        return;
                    }
                    Ok(PropGet::Getter(getter, recv)) => {
                        ys.stage = YS_STAGE_GET_SYNC_ITER_GETTER;
                        self.ensure_stack(ys.slot + 1);
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(JsValue::from_obj(getter), recv, ys.slot, 0, ys.slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::YieldStarNext(ys));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                            }
                            CallOutcome::Returned => {
                                let gv = self.stack[ys.slot];
                                self.finish_yield_star_step(ys, gv);
                            }
                            CallOutcome::Throw(err) => {
                                self.pc = ys.next_pc;
                                if !self.throw_value(err) { self.last_error = err; }
                            }
                            _ => {}
                        }
                        return;
                    }
                    Err(err) => {
                        self.pc = ys.next_pc;
                        if !self.throw_value(err) { self.last_error = err; }
                        return;
                    }
                    _ => {
                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Value is not iterable");
                        self.pc = ys.next_pc;
                        if !self.throw_value(err) { self.last_error = err; }
                        return;
                    }
                }
            }
            ys.stage = YS_STAGE_GET_SYNC_ITER_GETTER;
            self.finish_yield_star_step(ys, iter_res);
            return;
        }

        // Stage 3: have iterator method `iter_res` (from `@@asyncIterator` or `@@iterator`); invoke it
        if ys.stage == YS_STAGE_GET_SYNC_ITER_GETTER {
            if !iter_res.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Value is not iterable");
                self.pc = ys.next_pc;
                if !self.throw_value(err) { self.last_error = err; }
                return;
            }
            ys.stage = YS_STAGE_GET_ITER;
            let iterable = ys.target;
            self.ensure_stack(ys.slot + 1);
            let saved_flen = self.frames.len();
            let saved_glen = self.gen_callers.len();
            match self.invoke_callable(iter_res, iterable, ys.slot, 0, ys.slot, INVOKE_APPLY, false) {
                CallOutcome::EnteredFrame => {
                    let cidx = self.continuations.len();
                    self.continuations.push(NativeContinuation::YieldStarNext(ys));
                    self.attach_continuation(saved_flen, saved_glen, cidx);
                }
                CallOutcome::Returned => {
                    let ir = self.stack[ys.slot];
                    self.finish_yield_star_step(ys, ir);
                }
                CallOutcome::Throw(err) => {
                    self.pc = ys.next_pc;
                    if !self.throw_value(err) { self.last_error = err; }
                }
                _ => {}
            }
            return;
        }

        // Stage 1: result of calling `@@asyncIterator()` / `@@iterator()`
        if ys.stage == YS_STAGE_GET_ITER {
            let Some(ir) = iter_res.as_obj() else {
                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Iterator result is not an object");
                self.pc = ys.next_pc;
                if !self.throw_value(err) { self.last_error = err; }
                return;
            };
            if let HeapObj::Generator(g) = self.heap.get_mut(ys.gen_ref) {
                g.delegate = Some(ir);
                g.delegate_next = None;
            }
            self.ensure_stack(ys.slot + 1);
            self.stack[ys.slot] = JsValue::UNDEFINED;
            self.sp = ys.slot + 1;
            self.pc = ys.op_pc;
            return;
        }

        // Stage 7: result of `get return()` during IteratorClose for missing `throw`
        if ys.stage == YS_STAGE_CLOSE_GET_RETURN {
            self.finish_yield_star_throw_close(ys, iter_res);
            return;
        }
        // Stage 8: result of calling `return()` during IteratorClose for missing `throw`
        if ys.stage == YS_STAGE_CLOSE_CALL_RETURN {
            let msg = if !iter_res.is_obj() {
                "Iterator result is not an object"
            } else {
                "The iterator does not provide a 'throw' method."
            };
            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", msg);
            self.pc = ys.next_pc;
            if !self.throw_value(err) { self.last_error = err; }
            return;
        }

        // Stage 4: result of `get next()` / `get throw()` / `get return()`
        if ys.stage == YS_STAGE_GET_METHOD_GETTER {
            let step_fn = iter_res;
            if ys.resume_kind == GEN_RESUME_NEXT {
                if let HeapObj::Generator(g) = self.heap.get_mut(ys.gen_ref) {
                    g.delegate_next = Some(step_fn);
                }
            }
            if ys.resume_kind == GEN_RESUME_THROW && step_fn.is_nullish() {
                self.start_yield_star_throw_close(ys);
                return;
            }
            if ys.resume_kind == GEN_RESUME_RETURN && step_fn.is_nullish() {
                let is_ag = matches!(self.heap.get(ys.gen_ref), HeapObj::Generator(g) if g.is_async_gen);
                if let HeapObj::Generator(g) = self.heap.get_mut(ys.gen_ref) {
                    g.delegate = None;
                    g.delegate_next = None;
                }
                if is_ag {
                    let _ = self.suspend_async_gen_await_return(ys.resume_val, ys.op_pc);
                    return;
                }
                self.pc = ys.next_pc;
                let _ = self.execute_return(ys.resume_val);
                return;
            }
            let del_val = ys.target;
            let slot = ys.slot;
            self.ensure_stack(slot + 3);
            let call_argc = if ys.has_arg {
                self.stack[slot] = ys.resume_val;
                1
            } else {
                0
            };
            self.sp = slot + call_argc;
            ys.stage = YS_STAGE_STEP;
            let saved_flen = self.frames.len();
            let saved_glen = self.gen_callers.len();
            match self.invoke_callable(step_fn, del_val, slot, call_argc, slot, INVOKE_APPLY, false) {
                CallOutcome::EnteredFrame => {
                    let cidx = self.continuations.len();
                    self.continuations.push(NativeContinuation::YieldStarNext(ys));
                    self.attach_continuation(saved_flen, saved_glen, cidx);
                }
                CallOutcome::Returned => {
                    let res = self.stack[slot];
                    self.finish_yield_star_step(ys, res);
                }
                CallOutcome::Throw(err) => {
                    self.pc = ys.next_pc;
                    if !self.throw_value(err) { self.last_error = err; }
                }
                _ => {}
            }
            return;
        }

        // Stage 0: result of calling `next()`/`throw()`/`return()` (or Stage 9: after awaiting in async gen)
        let done = if ys.stage == YS_STAGE_STEP || ys.stage == YS_STAGE_AWAITED {
            let is_ag = matches!(self.heap.get(ys.gen_ref), HeapObj::Generator(g) if g.is_async_gen);
            if is_ag && ys.stage == YS_STAGE_STEP {
                // ES262 AsyncGenerator yield*: await `innerResult` via PromiseResolve + ResumeAsync!
                let awaited_p = if let Some(pr) = iter_res.as_obj() {
                    if matches!(self.heap.get(pr), HeapObj::Promise(_)) {
                        pr
                    } else {
                        self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED)
                    }
                } else {
                    self.alloc_promise(PROMISE_FULFILLED, iter_res)
                };
                let needs_settle = iter_res.as_obj().map_or(false, |pr| !matches!(self.heap.get(pr), HeapObj::Promise(_)));
                if let Some(gc) = self.gen_callers.pop() {
                    let saved_stack = self.stack[gc.gen_sp_base..ys.slot].to_vec();
                    let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(gc.gen_try_base..).map(|mut tf| {
                        tf.saved_sp = tf.saved_sp.saturating_sub(gc.gen_sp_base);
                        tf
                    }).collect();
                    let async_p = match self.heap.get_mut(gc.gen_ref) {
                        HeapObj::Generator(g) => {
                            g.state = GEN_SUSPENDED_YIELD;
                            g.prog_id = self.prog_id;
                            g.pc = ys.op_pc;
                            g.scope = self.scope;
                            g.strict = self.strict;
                            g.saved_stack = saved_stack;
                            g.saved_try_frames = saved_try_frames;
                            g.awaiting_ys_kind = ys.resume_kind + 1;
                            g.async_promise.unwrap_or(awaited_p)
                        }
                        _ => awaited_p,
                    };
                    self.attach_promise_reaction(awaited_p, PromiseReaction::ResumeAsync { gen_ref: gc.gen_ref });
                    self.prog_id = gc.caller_prog_id;
                    self.pc = gc.caller_pc;
                    self.scope = gc.caller_scope;
                    self.arg_base = gc.caller_arg_base;
                    self.arg_count = gc.caller_arg_count;
                    self.is_top_level = gc.caller_is_top_level;
                    self.is_eval = gc.caller_is_eval;
                    self.this_val = gc.caller_this_val;
                    self.callee = gc.caller_callee;
                    self.invoke_type = gc.caller_invoke_type;
                    self.strict = gc.caller_strict;
                    self.try_base = gc.caller_try_base;
                    if gc.caller_pc != usize::MAX {
                        self.sp = gc.ret_dst;
                        self.ensure_stack(self.sp + 1);
                        self.stack[self.sp] = JsValue::from_obj(async_p);
                        self.sp += 1;
                    }
                    if needs_settle {
                        self.settle_promise(awaited_p, false, iter_res);
                    }
                    return;
                }
            }
            if !iter_res.is_obj() {
                let err = make_error_obj(
                    &mut self.heap, &mut self.strings, &self.wk,
                    self.realm.type_error_proto, "TypeError",
                    "Iterator result is not an object",
                );
                self.pc = ys.next_pc;
                if !self.throw_value(err) { self.last_error = err; }
                return;
            }
            ys.target = iter_res;
            match self.get_property_or_env(iter_res, JsValue::from_str(self.wk.done)) {
                Ok(PropGet::Value(v)) => self.is_truthy(v),
                Ok(PropGet::Getter(getter, recv)) => {
                    ys.stage = YS_STAGE_GET_DONE_GETTER;
                    self.ensure_stack(ys.slot + 1);
                    let saved_flen = self.frames.len();
                    let saved_glen = self.gen_callers.len();
                    match self.invoke_callable(JsValue::from_obj(getter), recv, ys.slot, 0, ys.slot, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame => {
                            let cidx = self.continuations.len();
                            self.continuations.push(NativeContinuation::YieldStarNext(ys));
                            self.attach_continuation(saved_flen, saved_glen, cidx);
                        }
                        CallOutcome::Returned => {
                            let dv = self.stack[ys.slot];
                            self.finish_yield_star_step(ys, dv);
                        }
                        CallOutcome::Throw(err) => {
                            self.pc = ys.next_pc;
                            if !self.throw_value(err) { self.last_error = err; }
                        }
                        _ => {}
                    }
                    return;
                }
                Err(err) => {
                    self.pc = ys.next_pc;
                    if !self.throw_value(err) { self.last_error = err; }
                    return;
                }
                _ => true,
            }
        } else if ys.stage == YS_STAGE_GET_DONE_GETTER {
            self.is_truthy(iter_res)
        } else {
            ys.done_flag
        };

        let is_async_gen_ys = matches!(self.heap.get(ys.gen_ref), HeapObj::Generator(g) if g.is_async_gen);
        if !done && !is_async_gen_ys {
            // ES262 15.5.5 step 7.b.iii: Sync yield* yields innerResult directly without reading .value
            if let Some(gc) = self.gen_callers.last().copied() {
                if self.frames.len() == gc.gen_frame_base {
                    self.gen_callers.pop();
                    let saved_stack = self.stack[gc.gen_sp_base..ys.slot].to_vec();
                    let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(gc.gen_try_base..).map(|mut tf| {
                        tf.saved_sp -= gc.gen_sp_base;
                        tf
                    }).collect();
                    if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
                        g.state = GEN_SUSPENDED_YIELD;
                        g.prog_id = self.prog_id;
                        g.pc = ys.op_pc;
                        g.scope = self.scope;
                        g.strict = self.strict;
                        g.saved_stack = saved_stack;
                        g.saved_try_frames = saved_try_frames;
                    }
                    let out_val = ys.target;
                    self.prog_id = gc.caller_prog_id;
                    self.pc = gc.caller_pc;
                    self.scope = gc.caller_scope;
                    self.arg_base = gc.caller_arg_base;
                    self.arg_count = gc.caller_arg_count;
                    self.is_top_level = gc.caller_is_top_level;
                    self.is_eval = gc.caller_is_eval;
                    self.this_val = gc.caller_this_val;
                    self.callee = gc.caller_callee;
                    self.invoke_type = gc.caller_invoke_type;
                    self.strict = gc.caller_strict;
                    self.try_base = gc.caller_try_base;
                    if let Some(cidx) = gc.cont_idx {
                        self.resume_native_continuation(cidx, out_val);
                    } else if gc.caller_pc != usize::MAX {
                        self.sp = gc.ret_dst;
                        self.ensure_stack(self.sp + 1);
                        self.stack[self.sp] = out_val;
                        self.sp += 1;
                    }
                }
            }
            return;
        }

        let val = if ys.stage == YS_STAGE_GET_VALUE_GETTER {
            iter_res
        } else {
            ys.done_flag = done;
            match self.get_property_or_env(ys.target, JsValue::from_str(self.wk.value)) {
                Ok(PropGet::Value(v)) => v,
                Ok(PropGet::Getter(getter, recv)) => {
                    ys.stage = YS_STAGE_GET_VALUE_GETTER;
                    self.ensure_stack(ys.slot + 1);
                    let saved_flen = self.frames.len();
                    let saved_glen = self.gen_callers.len();
                    match self.invoke_callable(JsValue::from_obj(getter), recv, ys.slot, 0, ys.slot, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame => {
                            let cidx = self.continuations.len();
                            self.continuations.push(NativeContinuation::YieldStarNext(ys));
                            self.attach_continuation(saved_flen, saved_glen, cidx);
                        }
                        CallOutcome::Returned => {
                            let vv = self.stack[ys.slot];
                            self.finish_yield_star_step(ys, vv);
                        }
                        CallOutcome::Throw(err) => {
                            self.pc = ys.next_pc;
                            if !self.throw_value(err) { self.last_error = err; }
                        }
                        _ => {}
                    }
                    return;
                }
                Err(err) => {
                    self.pc = ys.next_pc;
                    if !self.throw_value(err) { self.last_error = err; }
                    return;
                }
                _ => JsValue::UNDEFINED,
            }
        };

        if done {
            if let HeapObj::Generator(g) = self.heap.get_mut(ys.gen_ref) {
                g.delegate = None;
            }
            self.pc = ys.next_pc;
            if ys.resume_kind == GEN_RESUME_RETURN {
                let _ = self.execute_return(val);
                return;
            }
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = val;
            self.sp += 1;
        } else {
            let gc = self.gen_callers.pop().unwrap();
            let saved_stack = self.stack[gc.gen_sp_base..self.sp].to_vec();
            let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(gc.gen_try_base..).map(|mut tf| {
                tf.saved_sp = tf.saved_sp.saturating_sub(gc.gen_sp_base);
                tf
            }).collect();
            let async_p = match self.heap.get_mut(gc.gen_ref) {
                HeapObj::Generator(g) => {
                    g.state = GEN_SUSPENDED_YIELD;
                    g.prog_id = self.prog_id;
                    g.pc = ys.op_pc;
                    g.scope = self.scope;
                    g.strict = self.strict;
                    g.saved_stack = saved_stack;
                    g.saved_try_frames = saved_try_frames;
                    if g.is_async_gen { g.async_promise.take() } else { None }
                }
                _ => None,
            };
            let res_obj = self.make_iter_result(val, false);
            let out_val = if let Some(ap) = async_p {
                self.settle_promise(ap, false, res_obj);
                self.enqueue_async_gen_drain_if_needed(gc.gen_ref);
                JsValue::from_obj(ap)
            } else {
                res_obj
            };
            self.prog_id = gc.caller_prog_id;
            self.pc = gc.caller_pc;
            self.scope = gc.caller_scope;
            self.arg_base = gc.caller_arg_base;
            self.arg_count = gc.caller_arg_count;
            self.is_top_level = gc.caller_is_top_level;
            self.is_eval = gc.caller_is_eval;
            self.this_val = gc.caller_this_val;
            self.callee = gc.caller_callee;
            self.invoke_type = gc.caller_invoke_type;
            self.strict = gc.caller_strict;
            self.try_base = gc.caller_try_base;
            if let Some(cidx) = gc.cont_idx {
                self.resume_native_continuation(cidx, out_val);
                return;
            }
            self.sp = gc.ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = out_val;
            self.sp += 1;
        }
    }

    fn start_yield_star_throw_close(&mut self, mut ys: YieldStarCont) {
        if let HeapObj::Generator(g) = self.heap.get_mut(ys.gen_ref) {
            g.delegate = None;
        }
        let ret_key = JsValue::from_str(self.strings.intern_str("return"));
        let ret_fn = match self.get_property_or_env(ys.target, ret_key) {
            Ok(PropGet::Value(v)) => v,
            Ok(PropGet::Getter(getter, recv)) => {
                let slot = ys.slot;
                self.ensure_stack(slot + 3);
                ys.stage = YS_STAGE_CLOSE_GET_RETURN;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::YieldStarNext(ys));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                    }
                    CallOutcome::Returned => {
                        let gv = self.stack[slot];
                        self.finish_yield_star_throw_close(ys, gv);
                    }
                    CallOutcome::Throw(err) => {
                        self.pc = ys.next_pc;
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                    _ => {}
                }
                return;
            }
            Err(err) => {
                self.pc = ys.next_pc;
                if !self.throw_value(err) { self.last_error = err; }
                return;
            }
            _ => JsValue::UNDEFINED,
        };
        self.finish_yield_star_throw_close(ys, ret_fn);
    }

    fn finish_yield_star_throw_close(&mut self, mut ys: YieldStarCont, ret_fn: JsValue) {
        if ret_fn.is_nullish() {
            let err = make_error_obj(
                &mut self.heap, &mut self.strings, &self.wk,
                self.realm.type_error_proto, "TypeError",
                "The iterator does not provide a 'throw' method.",
            );
            self.pc = ys.next_pc;
            if !self.throw_value(err) { self.last_error = err; }
            return;
        }
        if !ret_fn.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
            let err = make_error_obj(
                &mut self.heap, &mut self.strings, &self.wk,
                self.realm.type_error_proto, "TypeError",
                "Iterator return is not a function",
            );
            self.pc = ys.next_pc;
            if !self.throw_value(err) { self.last_error = err; }
            return;
        }
        let slot = ys.slot;
        self.ensure_stack(slot + 3);
        let del_val = ys.target;
        ys.stage = YS_STAGE_CLOSE_CALL_RETURN;
        let saved_flen = self.frames.len();
        let saved_glen = self.gen_callers.len();
        match self.invoke_callable(ret_fn, del_val, slot, 0, slot, INVOKE_APPLY, false) {
            CallOutcome::EnteredFrame => {
                let cidx = self.continuations.len();
                self.continuations.push(NativeContinuation::YieldStarNext(ys));
                self.attach_continuation(saved_flen, saved_glen, cidx);
            }
            CallOutcome::Returned => {
                let res = self.stack[slot];
                let msg = if !res.is_obj() {
                    "Iterator result is not an object"
                } else {
                    "The iterator does not provide a 'throw' method."
                };
                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", msg);
                self.pc = ys.next_pc;
                if !self.throw_value(err) { self.last_error = err; }
            }
            CallOutcome::Throw(err) => {
                self.pc = ys.next_pc;
                if !self.throw_value(err) { self.last_error = err; }
            }
            _ => {}
        }
    }

    fn resume_native_continuation_iter_close_from_getter(&mut self, ic: IterCloseCont, ret_fn: JsValue) {
        if ret_fn.is_nullish() {
            return;
        }
        if !ret_fn.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
            if !ic.suppress {
                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Iterator return is not a function");
                if !self.throw_value(err) { self.last_error = err; }
            }
            return;
        }
        let slot = ic.saved_sp;
        self.ensure_stack(slot + 2);
        let saved_flen = self.frames.len();
        let saved_glen = self.gen_callers.len();
        let next_ic = IterCloseCont { stage: 1, ..ic };
        match self.invoke_callable(ret_fn, next_ic.iter_val, slot, 0, slot, INVOKE_APPLY, false) {
            CallOutcome::EnteredFrame => {
                let cidx = self.continuations.len();
                self.continuations.push(NativeContinuation::IterClose(next_ic));
                self.attach_continuation(saved_flen, saved_glen, cidx);
            }
            CallOutcome::Returned => {
                let res = self.stack[slot];
                self.sp = slot;
                if !next_ic.suppress && !res.is_obj() {
                    let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Iterator result is not an object");
                    if !self.throw_value(err) { self.last_error = err; }
                }
            }
            CallOutcome::Throw(err) => {
                if !next_ic.suppress {
                    if !self.throw_value(err) { self.last_error = err; }
                }
            }
            _ => {}
        }
    }

    fn invoke_builtin_iter_next(&mut self, this_val: JsValue, ret_dst: usize) -> CallOutcome {
        let Some(ir) = this_val.as_obj() else {
            let res = self.make_iter_result(JsValue::UNDEFINED, true);
            self.sp = ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = res;
            self.sp += 1;
            return CallOutcome::Returned;
        };
        if let Some((done, val)) = advance_builtin_iterator(ir, &mut self.heap, &mut self.strings, &self.realm) {
            let res = self.make_iter_result(val, done);
            self.sp = ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = res;
            self.sp += 1;
            return CallOutcome::Returned;
        }
        // Slow path: Array / ArrayEntries / ArrayKeys on sparse hole, accessor, or array-like/Proxy
        let (idx, ar, is_entry, is_keys) = match self.heap.get_mut(ir) {
            HeapObj::Iterator(it) => {
                let cur = it.index;
                it.index += 1;
                match it.kind {
                    JsIterKind::Array(ar) => (cur, ar, false, false),
                    JsIterKind::ArrayEntries(ar) => (cur, ar, true, false),
                    JsIterKind::ArrayKeys(ar) => (cur, ar, false, true),
                    _ => {
                        let res = self.make_iter_result(JsValue::UNDEFINED, true);
                        self.sp = ret_dst;
                        self.ensure_stack(self.sp + 1);
                        self.stack[self.sp] = res;
                        self.sp += 1;
                        return CallOutcome::Returned;
                    }
                }
            }
            _ => {
                let res = self.make_iter_result(JsValue::UNDEFINED, true);
                self.sp = ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = res;
                self.sp += 1;
                return CallOutcome::Returned;
            }
        };
        let len: usize = match self.heap.get(ar) {
            HeapObj::Array(a) => a.elements.len(),
            HeapObj::TypedArray(t) => match t.effective_length(&self.heap) {
                Some(eff) => eff,
                None => {
                    let err = make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "TypedArray buffer is detached or out of bounds",
                    );
                    return CallOutcome::Throw(err);
                }
            },
            _ => match self.get_property_or_env(JsValue::from_obj(ar), JsValue::from_str(self.wk.length)) {
                Ok(PropGet::Value(v)) => {
                    let f = value_to_f64(v, &self.strings);
                    if f.is_nan() || f <= 0.0 { 0 } else { (f.trunc() as u64).min(usize::MAX as u64) as usize }
                }
                Err(err) => return CallOutcome::Throw(err),
                _ => 0,
            },
        };
        if idx >= len {
            if let HeapObj::Iterator(it) = self.heap.get_mut(ir) {
                it.done = true;
            }
            let res = self.make_iter_result(JsValue::UNDEFINED, true);
            self.sp = ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = res;
            self.sp += 1;
            return CallOutcome::Returned;
        }
        if is_keys {
            let res = self.make_iter_result(JsValue::from_i32(idx as i32), false);
            self.sp = ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = res;
            self.sp += 1;
            return CallOutcome::Returned;
        }
        let key_val = JsValue::from_i32(idx as i32);
        match self.get_property_or_env(JsValue::from_obj(ar), key_val) {
            Ok(PropGet::Value(v)) => {
                let final_val = if is_entry {
                    let mut pair = JsArray::new(Some(self.realm.array_proto));
                    pair.elements.push(JsValue::from_i32(idx as i32));
                    pair.elements.push(v);
                    JsValue::from_obj(self.heap.alloc(HeapObj::Array(pair)))
                } else {
                    v
                };
                let res = self.make_iter_result(final_val, false);
                self.sp = ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = res;
                self.sp += 1;
                CallOutcome::Returned
            }
            Ok(PropGet::Getter(getter, recv)) => {
                let iw = IterWrapCont {
                    is_entry,
                    idx,
                    ret_dst,
                    caller_prog_id: self.prog_id,
                    caller_pc: self.pc,
                    caller_scope: self.scope,
                    caller_arg_base: self.arg_base,
                    caller_arg_count: self.arg_count,
                    caller_is_top_level: self.is_top_level,
                    caller_is_eval: self.is_eval,
                    caller_this_val: self.this_val,
                    caller_callee: self.callee,
                    caller_invoke_type: self.invoke_type,
                    caller_strict: self.strict,
                    caller_try_base: self.try_base,
                };
                let slot = self.sp;
                self.ensure_stack(slot + 2);
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::IterWrapResult(iw));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        CallOutcome::EnteredFrame
                    }
                    CallOutcome::Returned => {
                        let v = self.stack[slot];
                        let final_val = if is_entry {
                            let mut pair = JsArray::new(Some(self.realm.array_proto));
                            pair.elements.push(JsValue::from_i32(idx as i32));
                            pair.elements.push(v);
                            JsValue::from_obj(self.heap.alloc(HeapObj::Array(pair)))
                        } else {
                            v
                        };
                        let res = self.make_iter_result(final_val, false);
                        self.sp = ret_dst;
                        self.ensure_stack(self.sp + 1);
                        self.stack[self.sp] = res;
                        self.sp += 1;
                        CallOutcome::Returned
                    }
                    other => other,
                }
            }
            Ok(PropGet::ProxyTrap { trap, target, handler, .. }) => {
                let iw = IterWrapCont {
                    is_entry,
                    idx,
                    ret_dst,
                    caller_prog_id: self.prog_id,
                    caller_pc: self.pc,
                    caller_scope: self.scope,
                    caller_arg_base: self.arg_base,
                    caller_arg_count: self.arg_count,
                    caller_is_top_level: self.is_top_level,
                    caller_is_eval: self.is_eval,
                    caller_this_val: self.this_val,
                    caller_callee: self.callee,
                    caller_invoke_type: self.invoke_type,
                    caller_strict: self.strict,
                    caller_try_base: self.try_base,
                };
                let slot = self.sp;
                self.ensure_stack(slot + 4);
                let k_sr = self.strings.intern_str(&idx.to_string());
                self.stack[slot] = JsValue::from_obj(target);
                self.stack[slot + 1] = JsValue::from_str(k_sr);
                self.stack[slot + 2] = JsValue::from_obj(ar);
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), slot, 3, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::IterWrapResult(iw));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        CallOutcome::EnteredFrame
                    }
                    CallOutcome::Returned => {
                        let v = self.stack[slot];
                        let final_val = if is_entry {
                            let mut pair = JsArray::new(Some(self.realm.array_proto));
                            pair.elements.push(JsValue::from_i32(idx as i32));
                            pair.elements.push(v);
                            JsValue::from_obj(self.heap.alloc(HeapObj::Array(pair)))
                        } else {
                            v
                        };
                        let res = self.make_iter_result(final_val, false);
                        self.sp = ret_dst;
                        self.ensure_stack(self.sp + 1);
                        self.stack[self.sp] = res;
                        self.sp += 1;
                        CallOutcome::Returned
                    }
                    other => other,
                }
            }
            Err(err) => CallOutcome::Throw(err),
            _ => {
                let res = self.make_iter_result(JsValue::UNDEFINED, false);
                self.sp = ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = res;
                self.sp += 1;
                CallOutcome::Returned
            }
        }
    }

    fn push_spread_dst(&mut self, dst: GcRef, val: JsValue) -> Result<(), JsValue> {
        match self.heap.get(dst) {
            HeapObj::Array(_) => {
                if let HeapObj::Array(a) = self.heap.get_mut(dst) {
                    a.elements.push(val);
                }
                Ok(())
            }
            HeapObj::Set(_) => {
                let exists = if let HeapObj::Set(s) = self.heap.get(dst) {
                    s.entries.iter().any(|&ev| crate::builtins::same_value_zero_heap(ev, val, &self.heap))
                } else {
                    false
                };
                if !exists {
                    if let HeapObj::Set(s) = self.heap.get_mut(dst) {
                        s.entries.push(val);
                    }
                }
                Ok(())
            }
            HeapObj::Map(_) => {
                let Some(er) = val.as_obj() else {
                    return Err(make_error_obj(
                        &mut self.heap, &mut self.strings, &self.wk,
                        self.realm.type_error_proto, "TypeError", "Iterator value is not an entry object",
                    ));
                };
                let (k, v) = match self.heap.get(er) {
                    HeapObj::Array(pa) => (pa.get(0), pa.get(1)),
                    _ => {
                        let k0 = JsValue::from_str(self.strings.intern_str("0"));
                        let k1 = JsValue::from_str(self.strings.intern_str("1"));
                        let v0 = match self.get_property_or_env(val, k0)? {
                            PropGet::Value(x) => x,
                            _ => JsValue::UNDEFINED,
                        };
                        let v1 = match self.get_property_or_env(val, k1)? {
                            PropGet::Value(x) => x,
                            _ => JsValue::UNDEFINED,
                        };
                        (v0, v1)
                    }
                };
                let pos = if let HeapObj::Map(m) = self.heap.get(dst) {
                    m.entries.iter().position(|&(ek, _)| crate::builtins::same_value_zero_heap(ek, k, &self.heap))
                } else {
                    None
                };
                if let HeapObj::Map(m) = self.heap.get_mut(dst) {
                    if let Some(idx) = pos {
                        m.entries[idx].1 = v;
                    } else {
                        m.entries.push((k, v));
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn restore_array_spread_caller(&mut self, sc: &ArraySpreadCont) {
        self.prog_id = sc.caller_prog_id;
        self.pc = sc.next_pc;
        self.scope = sc.caller_scope;
        self.arg_base = sc.caller_arg_base;
        self.arg_count = sc.caller_arg_count;
        self.is_top_level = sc.caller_is_top_level;
        self.is_eval = sc.caller_is_eval;
        self.this_val = sc.caller_this_val;
        self.callee = sc.caller_callee;
        self.invoke_type = sc.caller_invoke_type;
        self.strict = sc.caller_strict;
        self.try_base = sc.caller_try_base;
        self.sp = sc.saved_sp;
    }

    fn start_array_spread_with_method(&mut self, mut sc: ArraySpreadCont, im: JsValue) {
        if !im.is_obj() {
            self.restore_array_spread_caller(&sc);
            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Value is not iterable");
            if !self.throw_value(err) { self.last_error = err; }
            return;
        }
        let slot = sc.slot;
        let iterable = sc.iterable;
        sc.stage = 0;
        self.ensure_stack(slot + 2);
        self.sp = slot;
        let saved_flen = self.frames.len();
        let saved_glen = self.gen_callers.len();
        match self.invoke_callable(im, iterable, slot, 0, slot, INVOKE_APPLY, false) {
            CallOutcome::EnteredFrame => {
                let cidx = self.continuations.len();
                self.continuations.push(NativeContinuation::ArraySpread(sc));
                self.attach_continuation(saved_flen, saved_glen, cidx);
            }
            CallOutcome::Returned => {
                sc.iter_obj = self.stack[slot];
                sc.stage = 1;
                self.drive_array_spread(sc);
            }
            CallOutcome::Throw(err) => {
                self.restore_array_spread_caller(&sc);
                if !self.throw_value(err) { self.last_error = err; }
            }
            _ => {}
        }
    }

    fn restore_disposable_caller(&mut self, dm: &DisposableMethodCont) {
        self.prog_id = dm.caller_prog_id;
        self.pc = dm.next_pc;
        self.scope = dm.caller_scope;
        self.arg_base = dm.caller_arg_base;
        self.arg_count = dm.caller_arg_count;
        self.is_top_level = dm.caller_is_top_level;
        self.is_eval = dm.caller_is_eval;
        self.this_val = dm.caller_this_val;
        self.callee = dm.caller_callee;
        self.invoke_type = dm.caller_invoke_type;
        self.strict = dm.caller_strict;
        self.try_base = dm.caller_try_base;
        self.sp = dm.saved_sp;
    }

    fn ensure_try_frame_disposables_id(&mut self) -> u32 {
        if let Some(tf) = self.try_frames.last_mut() {
            if tf.disposables_id == 0 {
                let id = self.next_disposables_id;
                self.next_disposables_id = self.next_disposables_id.wrapping_add(1).max(1);
                tf.disposables_id = id;
            }
            tf.disposables_id
        } else {
            0
        }
    }

    fn restore_dispose_resource_caller(&mut self, dc: &DisposeResourceCont) {
        self.prog_id = dc.caller_prog_id;
        self.pc = dc.op_pc;
        self.scope = dc.caller_scope;
        self.arg_base = dc.caller_arg_base;
        self.arg_count = dc.caller_arg_count;
        self.is_top_level = dc.caller_is_top_level;
        self.is_eval = dc.caller_is_eval;
        self.this_val = dc.caller_this_val;
        self.callee = dc.caller_callee;
        self.invoke_type = dc.caller_invoke_type;
        self.strict = dc.caller_strict;
        self.try_base = dc.caller_try_base;
        self.sp = dc.saved_sp;
    }

    fn record_disposal_error(&mut self, err: JsValue) {
        if let Some(tf) = self.try_frames.last_mut() {
            if tf.resolve_kind == ResolveKind::Throw {
                let prev = tf.value;
                let mut sup = JsObject::new(Some(self.realm.suppressed_error_proto));
                let ke = PropKey::Str(self.strings.intern_str("error"));
                let ks = PropKey::Str(self.strings.intern_str("suppressed"));
                let km = PropKey::Str(self.wk.message);
                let msg = JsValue::from_str(self.strings.intern_str("An error was suppressed during disposal."));
                prop_list_define(&mut sup.props, ke, PropDesc::data(err));
                prop_list_define(&mut sup.props, ks, PropDesc::data(prev));
                prop_list_define(&mut sup.props, km, PropDesc::method(msg, false));
                tf.value = JsValue::from_obj(self.heap.alloc(HeapObj::Object(sup)));
            } else {
                tf.resolve_kind = ResolveKind::Throw;
                tf.value = err;
            }
        }
    }

    fn suspend_for_disposal_await(&mut self, awaited: JsValue, op_pc: usize) -> Option<JsValue> {
        let awaited_p = if let Some(r) = awaited.as_obj() {
            if matches!(self.heap.get(r), HeapObj::Promise(_)) {
                r
            } else {
                let p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                self.settle_promise(p, false, awaited);
                p
            }
        } else {
            self.alloc_promise(PROMISE_FULFILLED, awaited)
        };
        if let Some(tf) = self.try_frames.last_mut() {
            tf.awaiting_disposal = true;
        }
        if let Some(gc) = self.gen_callers.pop() {
            let saved_stack = self.stack[gc.gen_sp_base..self.sp].to_vec();
            let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(gc.gen_try_base..).map(|mut tf| {
                tf.saved_sp = tf.saved_sp.saturating_sub(gc.gen_sp_base);
                tf
            }).collect();
            let async_p = match self.heap.get_mut(gc.gen_ref) {
                HeapObj::Generator(g) => {
                    g.state = GEN_SUSPENDED_YIELD;
                    g.prog_id = self.prog_id;
                    g.pc = op_pc;
                    g.scope = self.scope;
                    g.strict = self.strict;
                    g.saved_stack = saved_stack;
                    g.saved_try_frames = saved_try_frames;
                    g.async_promise.unwrap_or(awaited_p)
                }
                _ => awaited_p,
            };
            self.attach_promise_reaction(awaited_p, PromiseReaction::ResumeAsync { gen_ref: gc.gen_ref });
            self.prog_id = gc.caller_prog_id;
            self.pc = gc.caller_pc;
            self.scope = gc.caller_scope;
            self.arg_base = gc.caller_arg_base;
            self.arg_count = gc.caller_arg_count;
            self.is_top_level = gc.caller_is_top_level;
            self.is_eval = gc.caller_is_eval;
            self.this_val = gc.caller_this_val;
            self.callee = gc.caller_callee;
            self.invoke_type = gc.caller_invoke_type;
            self.strict = gc.caller_strict;
            self.try_base = gc.caller_try_base;
            if let Some(cidx) = gc.cont_idx {
                self.resume_native_continuation(cidx, JsValue::from_obj(async_p));
                return None;
            }
            if self.pc == usize::MAX {
                return Some(JsValue::UNDEFINED);
            }
            self.sp = gc.ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = JsValue::from_obj(async_p);
            self.sp += 1;
            None
        } else {
            let saved_stack = self.stack[0..self.sp].to_vec();
            let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(..).collect();
            let tla_p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
            let gen_ref = self.heap.alloc(HeapObj::Generator(JsGenerator {
                state: GEN_SUSPENDED_YIELD,
                prog_id: self.prog_id,
                pc: op_pc,
                scope: self.scope,
                this_val: self.this_val,
                callee: self.callee,
                strict: self.strict,
                saved_args: Vec::new(),
                saved_stack,
                saved_try_frames,
                pending_resume_kind: GEN_RESUME_NEXT,
                pending_resume_val: JsValue::UNDEFINED,
                async_promise: Some(tla_p),
                async_queue: Vec::new(),
                delegate: None,
                delegate_next: None,
                is_async_gen: false,
                awaiting_ys_kind: 0,
                proto: Some(self.realm.generator_proto),
            }));
            self.attach_promise_reaction(awaited_p, PromiseReaction::ResumeAsync { gen_ref });
            Some(JsValue::from_obj(tla_p))
        }
    }

    fn finish_disposable_method(&mut self, dm: DisposableMethodCont, method: JsValue) {
        let is_callable = method.as_obj().map_or(false, |r| {
            matches!(self.heap.get(r), HeapObj::Fn(_) | HeapObj::NativeFn(_) | HeapObj::BoundFn(_) | HeapObj::AutoAccessorFn(_) | HeapObj::Proxy(_))
        });
        if !is_callable {
            self.restore_disposable_caller(&dm);
            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Invalid disposal method");
            if !self.throw_value(err) { self.last_error = err; }
            return;
        }
        let m_ref = method.as_obj().unwrap();
        let is_fallback = dm.is_async && dm.stage == 1;
        if let Some((_, list)) = self.disposables.iter_mut().find(|(i, _)| *i == dm.disposables_id) {
            list.push((dm.val, Some(m_ref), dm.is_async, is_fallback));
        } else {
            self.disposables.push((dm.disposables_id, vec![(dm.val, Some(m_ref), dm.is_async, is_fallback)]));
        }
        self.restore_disposable_caller(&dm);
    }

    fn lookup_disposable_sym(&mut self, mut dm: DisposableMethodCont, sym_id: u32, stage: u8) {
        dm.stage = stage;
        match self.get_property_or_env(dm.val, JsValue::from_sym(sym_id)) {
            Ok(PropGet::Value(v)) => {
                self.advance_disposable_method(dm, v);
            }
            Ok(PropGet::Getter(getter, recv)) => {
                let slot = dm.slot;
                self.ensure_stack(slot + 2);
                self.sp = slot;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::DisposableMethod(dm));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                    }
                    CallOutcome::Returned => {
                        let v = self.stack[slot];
                        self.advance_disposable_method(dm, v);
                    }
                    CallOutcome::Throw(err) => {
                        self.restore_disposable_caller(&dm);
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                    _ => {}
                }
            }
            Ok(PropGet::ProxyTrap { handler, trap, target: pt, key, receiver }) => {
                let slot = dm.slot;
                self.ensure_stack(slot + 5);
                self.stack[slot] = JsValue::from_obj(pt);
                self.stack[slot + 1] = key;
                self.stack[slot + 2] = receiver;
                self.sp = slot + 3;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), slot, 3, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::DisposableMethod(dm));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                    }
                    CallOutcome::Returned => {
                        let v = self.stack[slot];
                        self.advance_disposable_method(dm, v);
                    }
                    CallOutcome::Throw(err) => {
                        self.restore_disposable_caller(&dm);
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                    _ => {}
                }
            }
            Err(err) => {
                self.restore_disposable_caller(&dm);
                if !self.throw_value(err) { self.last_error = err; }
            }
            _ => {
                self.advance_disposable_method(dm, JsValue::UNDEFINED);
            }
        }
    }

    fn advance_disposable_method(&mut self, dm: DisposableMethodCont, ret_val: JsValue) {
        if dm.stage == 0 && ret_val.is_nullish() {
            self.lookup_disposable_sym(dm, SYM_DISPOSE, 1);
        } else {
            self.finish_disposable_method(dm, ret_val);
        }
    }

    fn restore_update_op_caller(&mut self, uc: &UpdateOpCont) {
        self.prog_id = uc.caller_prog_id;
        self.pc = uc.next_pc;
        self.scope = uc.caller_scope;
        self.arg_base = uc.caller_arg_base;
        self.arg_count = uc.caller_arg_count;
        self.is_top_level = uc.caller_is_top_level;
        self.is_eval = uc.caller_is_eval;
        self.this_val = uc.caller_this_val;
        self.callee = uc.caller_callee;
        self.invoke_type = uc.caller_invoke_type;
        self.strict = uc.caller_strict;
        self.try_base = uc.caller_try_base;
        self.sp = uc.ret_dst;
    }

    fn start_dynamic_update_op(&mut self, mut uc: UpdateOpCont) -> CoerceOutcome {
        match self.get_property_or_env(uc.target, uc.key) {
            Ok(PropGet::Value(v)) => self.drive_update_op_with_old(uc, v),
            Ok(PropGet::Getter(getter, recv)) => {
                uc.stage = 0;
                let slot = uc.ret_dst;
                self.ensure_stack(slot + 1);
                self.sp = slot;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::UpdateOp(uc));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        CoerceOutcome::Called
                    }
                    CallOutcome::Returned => {
                        let v = self.stack[slot];
                        self.drive_update_op_with_old(uc, v)
                    }
                    CallOutcome::HostCall(id) => CoerceOutcome::HostCall(id),
                    CallOutcome::CompileRequest => CoerceOutcome::CompileRequest,
                    CallOutcome::Throw(err) => {
                        self.restore_update_op_caller(&uc);
                        CoerceOutcome::Throw(err)
                    }
                }
            }
            Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
                uc.stage = 0;
                let slot = uc.ret_dst;
                self.ensure_stack(slot + 4);
                self.stack[slot] = JsValue::from_obj(target);
                self.stack[slot + 1] = key;
                self.stack[slot + 2] = receiver;
                self.sp = slot + 3;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), slot, 3, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::UpdateOp(uc));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        CoerceOutcome::Called
                    }
                    CallOutcome::Returned => {
                        let v = self.stack[slot];
                        self.drive_update_op_with_old(uc, v)
                    }
                    CallOutcome::HostCall(id) => CoerceOutcome::HostCall(id),
                    CallOutcome::CompileRequest => CoerceOutcome::CompileRequest,
                    CallOutcome::Throw(err) => {
                        self.restore_update_op_caller(&uc);
                        CoerceOutcome::Throw(err)
                    }
                }
            }
            Ok(PropGet::WithUnscopables { wo, name, env_parent, getter, recv, stage }) => {
                let update_op = match (uc.is_post, uc.is_inc) {
                    (true, false) => 116,
                    (true, true) => 119,
                    (false, true) => 126,
                    (false, false) => 129,
                };
                let wu = WithUnscopablesCont {
                    wo,
                    name,
                    env_parent,
                    stage,
                    resolve_mode: 0,
                    update_op,
                    set_val: JsValue::UNDEFINED,
                    set_result_val: JsValue::UNDEFINED,
                    ret_dst: uc.ret_dst,
                    next_pc: uc.next_pc,
                    caller_prog_id: uc.caller_prog_id,
                    caller_scope: uc.caller_scope,
                    caller_arg_base: uc.caller_arg_base,
                    caller_arg_count: uc.caller_arg_count,
                    caller_is_top_level: uc.caller_is_top_level,
                    caller_is_eval: uc.caller_is_eval,
                    caller_this_val: uc.caller_this_val,
                    caller_callee: uc.caller_callee,
                    caller_invoke_type: uc.caller_invoke_type,
                    caller_strict: uc.caller_strict,
                    caller_try_base: uc.caller_try_base,
                };
                let arg_start = uc.ret_dst;
                let argc = if stage == 2 || stage == 3 {
                    self.ensure_stack(arg_start + 3);
                    self.stack[arg_start] = JsValue::from_obj(wo);
                    self.stack[arg_start + 1] = JsValue::from_str(name);
                    self.sp = arg_start + 2;
                    2
                } else {
                    self.sp = arg_start;
                    0
                };
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, argc, uc.ret_dst, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::WithUnscopables(wu));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        CoerceOutcome::Called
                    }
                    CallOutcome::Returned => {
                        let v = self.stack[uc.ret_dst];
                        self.resume_with_unscopables_cont(wu, v);
                        CoerceOutcome::Called
                    }
                    CallOutcome::HostCall(id) => CoerceOutcome::HostCall(id),
                    CallOutcome::CompileRequest => CoerceOutcome::CompileRequest,
                    CallOutcome::Throw(err) => {
                        self.restore_update_op_caller(&uc);
                        CoerceOutcome::Throw(err)
                    }
                }
            }
            Err(err) => {
                self.restore_update_op_caller(&uc);
                CoerceOutcome::Throw(err)
            }
        }
    }

    fn drive_update_op_with_old(&mut self, uc: UpdateOpCont, old: JsValue) -> CoerceOutcome {
        if old.is_obj() {
            let tp = ToPrimitiveCont {
                orig: old,
                hint_kind: 1,
                stage: TP_STAGE_GET_EXOTIC,
                slot: uc.ret_dst,
                op_pc: uc.next_pc,
                saved_sp: uc.ret_dst,
                caller_prog_id: uc.caller_prog_id,
                caller_scope: uc.caller_scope,
                caller_arg_base: uc.caller_arg_base,
                caller_arg_count: uc.caller_arg_count,
                caller_is_top_level: uc.caller_is_top_level,
                caller_is_eval: uc.caller_is_eval,
                caller_this_val: uc.caller_this_val,
                caller_callee: uc.caller_callee,
                caller_invoke_type: uc.caller_invoke_type,
                caller_strict: uc.caller_strict,
                caller_try_base: uc.caller_try_base,
                then_update: Some(Box::new(uc)),
            };
            self.drive_to_primitive_from_step(tp, TP_STAGE_GET_EXOTIC, None)
        } else {
            self.finish_update_op_with_prim(uc, old)
        }
    }

    fn finish_update_op_with_prim(&mut self, mut uc: UpdateOpCont, prim: JsValue) -> CoerceOutcome {
        self.restore_update_op_caller(&uc);
        let (old_num, next) = if prim.is_sym() {
            let err = make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Cannot convert a Symbol value to a number",
            );
            return CoerceOutcome::Throw(err);
        } else if let Some(br) = prim.as_bigint() {
            let one = JsBigInt::from_i64(1);
            let res_bi = if let HeapObj::BigInt(bi) = self.heap.get(br) {
                if uc.is_inc { bi.add(&one) } else { bi.sub(&one) }
            } else {
                JsBigInt::zero()
            };
            let next_val = JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(res_bi)));
            (prim, next_val)
        } else if prim.is_int32() {
            let oi = prim.as_i32_unchecked();
            let n = if uc.is_inc {
                oi.checked_add(1).map_or_else(|| JsValue::from_f64(oi as f64 + 1.0), JsValue::from_i32)
            } else {
                oi.checked_sub(1).map_or_else(|| JsValue::from_f64(oi as f64 - 1.0), JsValue::from_i32)
            };
            (prim, n)
        } else {
            let of = value_to_f64(prim, &self.strings);
            let delta = if uc.is_inc { 1.0 } else { -1.0 };
            (JsValue::from_number(of), JsValue::from_number(of + delta))
        };
        uc.result_val = if uc.is_post { old_num } else { next };
        if uc.is_static {
            let env_ref = uc.target.as_obj().unwrap();
            let idx = uc.key.to_i32_fast() as usize;
            let is_frozen = uc.checked && (self.heap.get_env(env_ref).get_flag(idx) & SLOT_FROZEN) != 0;
            if is_frozen {
                let err = make_error_obj(
                    &mut self.heap,
                    &mut self.strings,
                    &self.wk,
                    self.realm.type_error_proto,
                    "TypeError",
                    "Assignment to constant variable.",
                );
                return CoerceOutcome::Throw(err);
            }
            self.heap.get_env_mut(env_ref).set_slot(idx, next);
            self.ensure_stack(uc.ret_dst + 1);
            self.stack[uc.ret_dst] = uc.result_val;
            self.sp = uc.ret_dst + 1;
            return CoerceOutcome::Called;
        }
        match self.set_property_or_env(uc.target, uc.key, next, false) {
            Ok(PropSet::Done) => {
                self.ensure_stack(uc.ret_dst + 1);
                self.stack[uc.ret_dst] = uc.result_val;
                self.sp = uc.ret_dst + 1;
                CoerceOutcome::Called
            }
            Ok(PropSet::Setter(setter, recv, val)) => {
                uc.stage = 1;
                let slot = uc.ret_dst;
                self.ensure_stack(slot + 2);
                self.stack[slot] = val;
                self.sp = slot + 1;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(setter), recv, slot, 1, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::UpdateOp(uc));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        CoerceOutcome::Called
                    }
                    CallOutcome::Returned => {
                        self.restore_update_op_caller(&uc);
                        self.ensure_stack(uc.ret_dst + 1);
                        self.stack[uc.ret_dst] = uc.result_val;
                        self.sp = uc.ret_dst + 1;
                        CoerceOutcome::Called
                    }
                    CallOutcome::HostCall(id) => CoerceOutcome::HostCall(id),
                    CallOutcome::CompileRequest => CoerceOutcome::CompileRequest,
                    CallOutcome::Throw(err) => {
                        self.restore_update_op_caller(&uc);
                        CoerceOutcome::Throw(err)
                    }
                }
            }
            Ok(PropSet::ProxyTrap { trap, handler, target, key, val, receiver }) => {
                uc.stage = 2;
                let slot = uc.ret_dst;
                self.ensure_stack(slot + 5);
                self.stack[slot] = JsValue::from_obj(target);
                self.stack[slot + 1] = key;
                self.stack[slot + 2] = val;
                self.stack[slot + 3] = receiver;
                self.sp = slot + 4;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), slot, 4, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::UpdateOp(uc));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        CoerceOutcome::Called
                    }
                    CallOutcome::Returned => {
                        let trap_ret = self.stack[slot];
                        self.restore_update_op_caller(&uc);
                        if !self.is_truthy(trap_ret) && uc.caller_strict {
                            let err = make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.type_error_proto,
                                "TypeError",
                                "'set' on proxy: trap returned falsy",
                            );
                            return CoerceOutcome::Throw(err);
                        }
                        self.ensure_stack(uc.ret_dst + 1);
                        self.stack[uc.ret_dst] = uc.result_val;
                        self.sp = uc.ret_dst + 1;
                        CoerceOutcome::Called
                    }
                    CallOutcome::HostCall(id) => CoerceOutcome::HostCall(id),
                    CallOutcome::CompileRequest => CoerceOutcome::CompileRequest,
                    CallOutcome::Throw(err) => {
                        self.restore_update_op_caller(&uc);
                        CoerceOutcome::Throw(err)
                    }
                }
            }
            Ok(PropSet::WithProxyHas { wo, name, has_hook, val }) => {
                let wu = WithUnscopablesCont {
                    wo,
                    name,
                    env_parent: None,
                    stage: 4,
                    resolve_mode: 3,
                    update_op: 0,
                    set_val: val,
                    set_result_val: uc.result_val,
                    ret_dst: uc.ret_dst,
                    next_pc: uc.next_pc,
                    caller_prog_id: uc.caller_prog_id,
                    caller_scope: uc.caller_scope,
                    caller_arg_base: uc.caller_arg_base,
                    caller_arg_count: uc.caller_arg_count,
                    caller_is_top_level: uc.caller_is_top_level,
                    caller_is_eval: uc.caller_is_eval,
                    caller_this_val: uc.caller_this_val,
                    caller_callee: uc.caller_callee,
                    caller_invoke_type: uc.caller_invoke_type,
                    caller_strict: uc.caller_strict,
                    caller_try_base: uc.caller_try_base,
                };
                let slot = uc.ret_dst;
                self.ensure_stack(slot + 3);
                self.stack[slot] = JsValue::from_obj(wo);
                self.stack[slot + 1] = JsValue::from_str(name);
                self.sp = slot + 2;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(has_hook), JsValue::UNDEFINED, slot, 2, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::WithUnscopables(wu));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        CoerceOutcome::Called
                    }
                    CallOutcome::Returned => {
                        let vv = self.stack[slot];
                        self.resume_with_unscopables_cont(wu, vv);
                        CoerceOutcome::Called
                    }
                    CallOutcome::HostCall(id) => CoerceOutcome::HostCall(id),
                    CallOutcome::CompileRequest => CoerceOutcome::CompileRequest,
                    CallOutcome::Throw(err) => {
                        self.restore_update_op_caller(&uc);
                        CoerceOutcome::Throw(err)
                    }
                }
            }
            Err(err) => CoerceOutcome::Throw(err),
        }
    }

    fn resume_update_op(&mut self, uc: UpdateOpCont, ret_val: JsValue) {
        match uc.stage {
            0 => {
                if let CoerceOutcome::Throw(err) = self.drive_update_op_with_old(uc, ret_val) {
                    if !self.throw_value(err) {
                        self.last_error = err;
                    }
                }
            }
            1 => {
                self.restore_update_op_caller(&uc);
                self.ensure_stack(uc.ret_dst + 1);
                self.stack[uc.ret_dst] = uc.result_val;
                self.sp = uc.ret_dst + 1;
            }
            _ => {
                self.restore_update_op_caller(&uc);
                if !self.is_truthy(ret_val) && uc.caller_strict {
                    let err = make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "'set' on proxy: trap returned falsy",
                    );
                    if !self.throw_value(err) {
                        self.last_error = err;
                    }
                    return;
                }
                self.ensure_stack(uc.ret_dst + 1);
                self.stack[uc.ret_dst] = uc.result_val;
                self.sp = uc.ret_dst + 1;
            }
        }
    }

    fn advance_array_spread_step(&mut self, mut sc: ArraySpreadCont, step_res: JsValue) {
        sc.step_res = step_res;
        match self.get_property_or_env(step_res, JsValue::from_str(self.wk.done)) {
            Ok(PropGet::Value(v)) => {
                if self.is_truthy(v) {
                    self.restore_array_spread_caller(&sc);
                    return;
                }
                self.advance_array_spread_value(sc);
            }
            Ok(PropGet::Getter(getter, recv)) => {
                let slot = sc.slot;
                self.ensure_stack(slot + 2);
                self.sp = slot;
                sc.stage = 2;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::ArraySpread(sc));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                    }
                    CallOutcome::Returned => {
                        let v = self.stack[slot];
                        if self.is_truthy(v) {
                            self.restore_array_spread_caller(&sc);
                        } else {
                            self.advance_array_spread_value(sc);
                        }
                    }
                    CallOutcome::Throw(err) => {
                        self.restore_array_spread_caller(&sc);
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                    _ => {}
                }
            }
            Err(err) => {
                self.restore_array_spread_caller(&sc);
                if !self.throw_value(err) { self.last_error = err; }
            }
            _ => {
                self.restore_array_spread_caller(&sc);
            }
        }
    }

    fn advance_array_spread_value(&mut self, mut sc: ArraySpreadCont) {
        let step_res = sc.step_res;
        match self.get_property_or_env(step_res, JsValue::from_str(self.wk.value)) {
            Ok(PropGet::Value(val)) => {
                if let Err(err) = self.push_spread_dst(sc.dst_arr, val) {
                    self.restore_array_spread_caller(&sc);
                    if !self.throw_value(err) { self.last_error = err; }
                    return;
                }
                sc.stage = 1;
                self.drive_array_spread(sc);
            }
            Ok(PropGet::Getter(getter, recv)) => {
                let slot = sc.slot;
                self.ensure_stack(slot + 2);
                self.sp = slot;
                sc.stage = 3;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::ArraySpread(sc));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                    }
                    CallOutcome::Returned => {
                        let val = self.stack[slot];
                        if let Err(err) = self.push_spread_dst(sc.dst_arr, val) {
                            self.restore_array_spread_caller(&sc);
                            if !self.throw_value(err) { self.last_error = err; }
                            return;
                        }
                        sc.stage = 1;
                        self.drive_array_spread(sc);
                    }
                    CallOutcome::Throw(err) => {
                        self.restore_array_spread_caller(&sc);
                        if !self.throw_value(err) { self.last_error = err; }
                    }
                    _ => {}
                }
            }
            Err(err) => {
                self.restore_array_spread_caller(&sc);
                if !self.throw_value(err) { self.last_error = err; }
            }
            _ => {
                if let Err(err) = self.push_spread_dst(sc.dst_arr, JsValue::UNDEFINED) {
                    self.restore_array_spread_caller(&sc);
                    if !self.throw_value(err) { self.last_error = err; }
                    return;
                }
                sc.stage = 1;
                self.drive_array_spread(sc);
            }
        }
    }

    fn ordinary_has_instance(&mut self, left: JsValue, rr: GcRef) -> Result<bool, JsValue> {
        let is_callable = matches!(
            self.heap.get(rr),
            HeapObj::Fn(_) | HeapObj::NativeFn(_) | HeapObj::BoundFn(_) | HeapObj::Proxy(_)
        );
        if !is_callable {
            return Err(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Right-hand side of 'instanceof' is not callable",
            ));
        }
        let target_proto = self
            .lookup_proto_prop(Some(rr), PropKey::Str(self.wk.prototype))
            .and_then(|d| match d.kind {
                PropKind::Data { value, .. } => value.as_obj(),
                _ => None,
            });
        let Some(tp) = target_proto else {
            return Err(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Function has non-object prototype in instanceof check",
            ));
        };
        let mut found = false;
        if let Some(lr) = left.as_obj() {
            let mut cur = self.heap.proto_of(lr);
            let mut guard = 0;
            while let Some(p) = cur {
                if guard > 64 { break; }
                guard += 1;
                if p == tp {
                    found = true;
                    break;
                }
                cur = self.heap.proto_of(p);
            }
        }
        Ok(found)
    }

    fn restore_instanceof_caller(&mut self, ic: &InstanceOfCont) {
        self.prog_id = ic.caller_prog_id;
        self.pc = ic.next_pc;
        self.scope = ic.caller_scope;
        self.arg_base = ic.caller_arg_base;
        self.arg_count = ic.caller_arg_count;
        self.is_top_level = ic.caller_is_top_level;
        self.is_eval = ic.caller_is_eval;
        self.this_val = ic.caller_this_val;
        self.callee = ic.caller_callee;
        self.invoke_type = ic.caller_invoke_type;
        self.strict = ic.caller_strict;
        self.try_base = ic.caller_try_base;
        self.sp = ic.ret_slot;
    }

    fn finish_instanceof_bool(&mut self, ic: &InstanceOfCont, res: bool) {
        self.restore_instanceof_caller(ic);
        self.ensure_stack(self.sp + 1);
        self.stack[self.sp] = JsValue::from_bool(res);
        self.sp += 1;
    }

    fn advance_instanceof(&mut self, mut ic: InstanceOfCont, ret: JsValue) {
        if ic.calling_method {
            let b = self.is_truthy(ret);
            self.finish_instanceof_bool(&ic, b);
            return;
        }
        if ret.is_nullish() {
            let rr = ic.right.as_obj().unwrap();
            match self.ordinary_has_instance(ic.left, rr) {
                Ok(b) => self.finish_instanceof_bool(&ic, b),
                Err(err) => {
                    self.restore_instanceof_caller(&ic);
                    if !self.throw_value(err) { self.last_error = err; }
                }
            }
            return;
        }
        ic.calling_method = true;
        let slot = ic.ret_slot;
        self.ensure_stack(slot + 2);
        self.stack[slot] = ic.left;
        self.sp = slot + 1;
        let saved_flen = self.frames.len();
        let saved_glen = self.gen_callers.len();
        match self.invoke_callable(ret, ic.right, slot, 1, slot, INVOKE_APPLY, false) {
            CallOutcome::EnteredFrame => {
                let cidx = self.continuations.len();
                self.continuations.push(NativeContinuation::InstanceOfCheck(ic));
                self.attach_continuation(saved_flen, saved_glen, cidx);
            }
            CallOutcome::Returned => {
                let b = self.is_truthy(self.stack[slot]);
                self.finish_instanceof_bool(&ic, b);
            }
            CallOutcome::Throw(err) => {
                self.restore_instanceof_caller(&ic);
                if !self.throw_value(err) { self.last_error = err; }
            }
            _ => {}
        }
    }

    fn finish_object_rest_ok(&mut self, orc: &ObjectRestCont) {
        self.prog_id = orc.caller_prog_id;
        self.pc = orc.next_pc;
        self.scope = orc.caller_scope;
        self.arg_base = orc.caller_arg_base;
        self.arg_count = orc.caller_arg_count;
        self.is_top_level = orc.caller_is_top_level;
        self.is_eval = orc.caller_is_eval;
        self.this_val = orc.caller_this_val;
        self.callee = orc.caller_callee;
        self.invoke_type = orc.caller_invoke_type;
        self.strict = orc.caller_strict;
        self.try_base = orc.caller_try_base;
        self.sp = orc.slot;
        self.ensure_stack(self.sp + 1);
        self.stack[self.sp] = JsValue::from_obj(orc.out);
        self.sp += 1;
    }

    fn finish_object_rest_err(&mut self, orc: &ObjectRestCont, err: JsValue) {
        self.prog_id = orc.caller_prog_id;
        self.pc = orc.next_pc;
        self.scope = orc.caller_scope;
        self.arg_base = orc.caller_arg_base;
        self.arg_count = orc.caller_arg_count;
        self.is_top_level = orc.caller_is_top_level;
        self.is_eval = orc.caller_is_eval;
        self.this_val = orc.caller_this_val;
        self.callee = orc.caller_callee;
        self.invoke_type = orc.caller_invoke_type;
        self.strict = orc.caller_strict;
        self.try_base = orc.caller_try_base;
        self.sp = orc.slot;
        if !self.throw_value(err) { self.last_error = err; }
    }

    fn extract_proxy_own_keys_list(&mut self, ret_val: JsValue) -> Result<Vec<PropKey>, JsValue> {
        let Some(r) = ret_val.as_obj() else {
            return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "CreateListFromArrayLike called on non-object"));
        };
        let mut keys = Vec::new();
        match self.heap.get(r) {
            HeapObj::Array(arr) => {
                let elems = arr.elements.clone();
                for v in elems {
                    if let Some(sr) = v.as_str() {
                        keys.push(PropKey::Str(sr));
                    } else if let Some(sid) = v.as_sym() {
                        keys.push(PropKey::Sym(sid));
                    } else {
                        return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Proxy ownKeys trap returned non-string/symbol key"));
                    }
                }
            }
            _ => {
                let len_v = match self.get_property_or_env(ret_val, JsValue::from_str(self.wk.length)) {
                    Ok(PropGet::Value(v)) => v,
                    Err(e) => return Err(e),
                    _ => JsValue::UNDEFINED,
                };
                let len = len_v.to_i32_fast().max(0) as usize;
                for i in 0..len {
                    let iv = JsValue::from_i32(i as i32);
                    let elem = match self.get_property_or_env(ret_val, iv) {
                        Ok(PropGet::Value(v)) => v,
                        Err(e) => return Err(e),
                        _ => JsValue::UNDEFINED,
                    };
                    if let Some(sr) = elem.as_str() {
                        keys.push(PropKey::Str(sr));
                    } else if let Some(sid) = elem.as_sym() {
                        keys.push(PropKey::Sym(sid));
                    } else {
                        return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Proxy ownKeys trap returned non-string/symbol key"));
                    }
                }
            }
        }
        Ok(keys)
    }

    fn resume_object_rest_proxy(&mut self, mut orc: ObjectRestCont, ret_val: JsValue) {
        match orc.proxy_stage {
            1 => {
                match self.extract_proxy_own_keys_list(ret_val) {
                    Ok(keys) => {
                        orc.proxy_keys = keys;
                        orc.proxy_key_idx = 0;
                        orc.proxy_stage = 2;
                        self.drive_object_rest_proxy(orc);
                    }
                    Err(err) => self.finish_object_rest_err(&orc, err),
                }
            }
            2 => {
                let is_enum = if let Some(dr) = ret_val.as_obj() {
                    let k_enum = self.strings.intern_str("enumerable");
                    match self.get_property_or_env(JsValue::from_obj(dr), JsValue::from_str(k_enum)) {
                        Ok(PropGet::Value(v)) => self.is_truthy(v),
                        _ => false,
                    }
                } else {
                    false
                };
                if is_enum {
                    orc.proxy_stage = 3;
                } else {
                    orc.proxy_key_idx += 1;
                    orc.proxy_stage = 2;
                }
                self.drive_object_rest_proxy(orc);
            }
            3 => {
                let k = orc.proxy_keys[orc.proxy_key_idx];
                self.heap.define_own_prop(orc.out, k, PropDesc::data(ret_val));
                orc.proxy_key_idx += 1;
                orc.proxy_stage = 2;
                self.drive_object_rest_proxy(orc);
            }
            _ => self.finish_object_rest_ok(&orc),
        }
    }

    fn drive_object_rest_proxy(&mut self, mut orc: ObjectRestCont) {
        let Some(p_target) = orc.proxy_target else { self.finish_object_rest_ok(&orc); return; };
        let Some(p_handler) = orc.proxy_handler else {
            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot perform 'ownKeys' on a proxy that has been revoked");
            self.finish_object_rest_err(&orc, err);
            return;
        };
        loop {
            match orc.proxy_stage {
                1 => {
                    let k_ok = self.strings.intern_str("ownKeys");
                    let trap_val = match self.get_property_or_env(JsValue::from_obj(p_handler), JsValue::from_str(k_ok)) {
                        Ok(PropGet::Value(v)) => v,
                        Err(err) => { self.finish_object_rest_err(&orc, err); return; }
                        _ => JsValue::UNDEFINED,
                    };
                    if !trap_val.is_nullish() {
                        if !trap_val.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Proxy ownKeys trap is not a function");
                            self.finish_object_rest_err(&orc, err);
                            return;
                        }
                        let slot = orc.slot;
                        self.ensure_stack(slot + 3);
                        self.stack[slot] = JsValue::from_obj(p_target);
                        self.sp = slot + 1;
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(trap_val, JsValue::from_obj(p_handler), slot, 1, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::ObjectRest(orc));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                                return;
                            }
                            CallOutcome::Returned => {
                                let rv = self.stack[slot];
                                match self.extract_proxy_own_keys_list(rv) {
                                    Ok(keys) => {
                                        orc.proxy_keys = keys;
                                        orc.proxy_key_idx = 0;
                                        orc.proxy_stage = 2;
                                    }
                                    Err(err) => { self.finish_object_rest_err(&orc, err); return; }
                                }
                            }
                            CallOutcome::Throw(err) => { self.finish_object_rest_err(&orc, err); return; }
                            _ => { self.finish_object_rest_ok(&orc); return; }
                        }
                    } else {
                        let mut keys = Vec::new();
                        if let Some(props) = self.heap.own_props(p_target).cloned() {
                            let mut idx_keys: Vec<(u32, PropKey)> = Vec::new();
                            let mut str_keys: Vec<PropKey> = Vec::new();
                            let mut sym_keys: Vec<PropKey> = Vec::new();
                            for (k, _) in props {
                                match k {
                                    PropKey::Str(ksr) => {
                                        let s = self.strings.get(ksr).to_rust_string();
                                        if let Ok(n) = s.parse::<u32>() {
                                            if n < u32::MAX && n.to_string() == s {
                                                idx_keys.push((n, k));
                                                continue;
                                            }
                                        }
                                        str_keys.push(k);
                                    }
                                    PropKey::Sym(_) => sym_keys.push(k),
                                }
                            }
                            idx_keys.sort_by_key(|(n, _)| *n);
                            for (_, k) in idx_keys { keys.push(k); }
                            keys.extend(str_keys);
                            keys.extend(sym_keys);
                        }
                        orc.proxy_keys = keys;
                        orc.proxy_key_idx = 0;
                        orc.proxy_stage = 2;
                    }
                }
                2 => {
                    while orc.proxy_key_idx < orc.proxy_keys.len() && orc.excluded.contains(&orc.proxy_keys[orc.proxy_key_idx]) {
                        orc.proxy_key_idx += 1;
                    }
                    if orc.proxy_key_idx >= orc.proxy_keys.len() {
                        self.finish_object_rest_ok(&orc);
                        return;
                    }
                    let k = orc.proxy_keys[orc.proxy_key_idx];
                    let kv = match k {
                        PropKey::Str(sr) => JsValue::from_str(sr),
                        PropKey::Sym(sid) => JsValue::from_sym(sid),
                    };
                    let k_gopd = self.strings.intern_str("getOwnPropertyDescriptor");
                    let trap_val = match self.get_property_or_env(JsValue::from_obj(p_handler), JsValue::from_str(k_gopd)) {
                        Ok(PropGet::Value(v)) => v,
                        Err(err) => { self.finish_object_rest_err(&orc, err); return; }
                        _ => JsValue::UNDEFINED,
                    };
                    if !trap_val.is_nullish() {
                        if !trap_val.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Proxy getOwnPropertyDescriptor trap is not a function");
                            self.finish_object_rest_err(&orc, err);
                            return;
                        }
                        let slot = orc.slot;
                        self.ensure_stack(slot + 4);
                        self.stack[slot] = JsValue::from_obj(p_target);
                        self.stack[slot + 1] = kv;
                        self.sp = slot + 2;
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(trap_val, JsValue::from_obj(p_handler), slot, 2, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::ObjectRest(orc));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                                return;
                            }
                            CallOutcome::Returned => {
                                let rv = self.stack[slot];
                                let is_enum = if let Some(dr) = rv.as_obj() {
                                    let k_enum = self.strings.intern_str("enumerable");
                                    match self.get_property_or_env(JsValue::from_obj(dr), JsValue::from_str(k_enum)) {
                                        Ok(PropGet::Value(v)) => self.is_truthy(v),
                                        _ => false,
                                    }
                                } else {
                                    false
                                };
                                if is_enum {
                                    orc.proxy_stage = 3;
                                } else {
                                    orc.proxy_key_idx += 1;
                                }
                            }
                            CallOutcome::Throw(err) => { self.finish_object_rest_err(&orc, err); return; }
                            _ => { orc.proxy_key_idx += 1; }
                        }
                    } else {
                        let is_enum = self.heap.own_props(p_target).and_then(|p| prop_list_get(p, k)).map_or(false, |d| d.enumerable);
                        if is_enum {
                            orc.proxy_stage = 3;
                        } else {
                            orc.proxy_key_idx += 1;
                        }
                    }
                }
                3 => {
                    let k = orc.proxy_keys[orc.proxy_key_idx];
                    let kv = match k {
                        PropKey::Str(sr) => JsValue::from_str(sr),
                        PropKey::Sym(sid) => JsValue::from_sym(sid),
                    };
                    match self.get_property_or_env(orc.src, kv) {
                        Ok(PropGet::Value(v)) => {
                            self.heap.define_own_prop(orc.out, k, PropDesc::data(v));
                            orc.proxy_key_idx += 1;
                            orc.proxy_stage = 2;
                        }
                        Ok(PropGet::Getter(getter, recv)) => {
                            let slot = orc.slot;
                            self.ensure_stack(slot + 2);
                            self.sp = slot;
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::ObjectRest(orc));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    return;
                                }
                                CallOutcome::Returned => {
                                    let v = self.stack[slot];
                                    self.heap.define_own_prop(orc.out, k, PropDesc::data(v));
                                    orc.proxy_key_idx += 1;
                                    orc.proxy_stage = 2;
                                }
                                CallOutcome::Throw(err) => { self.finish_object_rest_err(&orc, err); return; }
                                _ => { orc.proxy_key_idx += 1; orc.proxy_stage = 2; }
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, target, handler, key, receiver }) => {
                            let slot = orc.slot;
                            self.ensure_stack(slot + 5);
                            self.stack[slot] = JsValue::from_obj(target);
                            self.stack[slot + 1] = key;
                            self.stack[slot + 2] = receiver;
                            self.sp = slot + 3;
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), slot, 3, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::ObjectRest(orc));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    return;
                                }
                                CallOutcome::Returned => {
                                    let v = self.stack[slot];
                                    self.heap.define_own_prop(orc.out, k, PropDesc::data(v));
                                    orc.proxy_key_idx += 1;
                                    orc.proxy_stage = 2;
                                }
                                CallOutcome::Throw(err) => { self.finish_object_rest_err(&orc, err); return; }
                                _ => { orc.proxy_key_idx += 1; orc.proxy_stage = 2; }
                            }
                        }
                        Err(err) => { self.finish_object_rest_err(&orc, err); return; }
                        _ => {
                            orc.proxy_key_idx += 1;
                            orc.proxy_stage = 2;
                        }
                    }
                }
                _ => { self.finish_object_rest_ok(&orc); return; }
            }
        }
    }

    fn drive_object_rest(&mut self, mut orc: ObjectRestCont) {
        while orc.index < orc.pending.len() {
            let (k, getter) = orc.pending[orc.index];
            let slot = orc.slot;
            self.ensure_stack(slot + 2);
            self.sp = slot;
            let saved_flen = self.frames.len();
            let saved_glen = self.gen_callers.len();
            match self.invoke_callable(JsValue::from_obj(getter), orc.src, slot, 0, slot, INVOKE_APPLY, false) {
                CallOutcome::EnteredFrame => {
                    let cidx = self.continuations.len();
                    self.continuations.push(NativeContinuation::ObjectRest(orc));
                    self.attach_continuation(saved_flen, saved_glen, cidx);
                    return;
                }
                CallOutcome::Returned => {
                    let val = self.stack[slot];
                    self.heap.define_own_prop(orc.out, k, PropDesc::data(val));
                    orc.index += 1;
                }
                CallOutcome::Throw(err) => {
                    self.prog_id = orc.caller_prog_id;
                    self.pc = orc.next_pc;
                    self.scope = orc.caller_scope;
                    self.arg_base = orc.caller_arg_base;
                    self.arg_count = orc.caller_arg_count;
                    self.is_top_level = orc.caller_is_top_level;
                    self.is_eval = orc.caller_is_eval;
                    self.this_val = orc.caller_this_val;
                    self.callee = orc.caller_callee;
                    self.invoke_type = orc.caller_invoke_type;
                    self.strict = orc.caller_strict;
                    self.try_base = orc.caller_try_base;
                    self.sp = orc.slot;
                    if !self.throw_value(err) { self.last_error = err; }
                    return;
                }
                _ => {
                    orc.index += 1;
                }
            }
        }
        self.prog_id = orc.caller_prog_id;
        self.pc = orc.next_pc;
        self.scope = orc.caller_scope;
        self.arg_base = orc.caller_arg_base;
        self.arg_count = orc.caller_arg_count;
        self.is_top_level = orc.caller_is_top_level;
        self.is_eval = orc.caller_is_eval;
        self.this_val = orc.caller_this_val;
        self.callee = orc.caller_callee;
        self.invoke_type = orc.caller_invoke_type;
        self.strict = orc.caller_strict;
        self.try_base = orc.caller_try_base;
        self.sp = orc.slot;
        self.ensure_stack(self.sp + 1);
        self.stack[self.sp] = JsValue::from_obj(orc.out);
        self.sp += 1;
    }

    fn drive_array_spread(&mut self, sc: ArraySpreadCont) {
        loop {
            if let Some(it_ref) = sc.iter_obj.as_obj() {
                if matches!(self.heap.get(it_ref), HeapObj::Iterator(_)) {
                    if let Some((done, val)) = advance_builtin_iterator(it_ref, &mut self.heap, &mut self.strings, &self.realm) {
                        if done {
                            self.restore_array_spread_caller(&sc);
                            return;
                        }
                        if let Err(err) = self.push_spread_dst(sc.dst_arr, val) {
                            self.restore_array_spread_caller(&sc);
                            if !self.throw_value(err) { self.last_error = err; }
                            return;
                        }
                        continue;
                    }
                }
            }
            let next_fn = match self.get_property_or_env(sc.iter_obj, JsValue::from_str(self.wk.next)) {
                Ok(PropGet::Value(v)) => v,
                Err(err) => {
                    self.restore_array_spread_caller(&sc);
                    if !self.throw_value(err) { self.last_error = err; }
                    return;
                }
                _ => JsValue::UNDEFINED,
            };
            let slot = sc.slot;
            self.ensure_stack(slot + 2);
            self.sp = slot;
            let saved_flen = self.frames.len();
            let saved_glen = self.gen_callers.len();
            match self.invoke_callable(next_fn, sc.iter_obj, slot, 0, slot, INVOKE_APPLY, false) {
                CallOutcome::EnteredFrame => {
                    let cidx = self.continuations.len();
                    self.continuations.push(NativeContinuation::ArraySpread(sc));
                    self.attach_continuation(saved_flen, saved_glen, cidx);
                    return;
                }
                CallOutcome::Returned => {
                    let step_res = self.stack[slot];
                    self.advance_array_spread_step(sc, step_res);
                    return;
                }
                CallOutcome::Throw(err) => {
                    self.restore_array_spread_caller(&sc);
                    if !self.throw_value(err) { self.last_error = err; }
                    return;
                }
                _ => return,
            }
        }
    }

    fn restore_apply_decorators_caller(&mut self, dc: &ApplyDecoratorsCont) {
        self.prog_id = dc.caller_prog_id;
        self.pc = dc.next_pc;
        self.scope = dc.caller_scope;
        self.arg_base = dc.caller_arg_base;
        self.arg_count = dc.caller_arg_count;
        self.is_top_level = dc.caller_is_top_level;
        self.is_eval = dc.caller_is_eval;
        self.this_val = dc.caller_this_val;
        self.callee = dc.caller_callee;
        self.invoke_type = dc.caller_invoke_type;
        self.strict = dc.caller_strict;
        self.try_base = dc.caller_try_base;
        self.sp = dc.saved_sp;
    }

    fn advance_apply_decorators(&mut self, mut dc: ApplyDecoratorsCont, ret: JsValue) {
        if dc.el_idx < dc.elements.len() {
            if !ret.is_undefined() {
                if let Some(nr) = ret.as_obj() { dc.cur_el_fn = nr; }
            }
            dc.el_dec_idx += 1;
            if dc.el_dec_idx >= dc.elements[dc.el_idx].decorators.len() {
                let el = &dc.elements[dc.el_idx];
                let target_obj = if el.is_static {
                    Some(dc.ctor_ref)
                } else {
                    self.lookup_proto_prop(Some(dc.ctor_ref), PropKey::Str(self.wk.prototype))
                        .and_then(|d| match d.kind { PropKind::Data { value, .. } => value.as_obj(), _ => None })
                };
                if let Some(to) = target_obj {
                    let pk = self.to_property_key(el.name);
                    let cur_fn = dc.cur_el_fn;
                    let desc = match el.kind {
                        1 => PropDesc { kind: PropKind::Accessor { get: Some(cur_fn), set: None }, enumerable: false, configurable: true },
                        2 => PropDesc { kind: PropKind::Accessor { get: None, set: Some(cur_fn) }, enumerable: false, configurable: true },
                        _ => PropDesc::method(JsValue::from_obj(cur_fn), false),
                    };
                    self.heap.define_own_prop(to, pk, desc);
                }
                dc.el_idx += 1;
                dc.el_dec_idx = 0;
                if dc.el_idx < dc.elements.len() {
                    dc.cur_el_fn = dc.elements[dc.el_idx].fn_ref;
                }
            }
        } else {
            if !ret.is_undefined() {
                if let Some(nr) = ret.as_obj() { dc.result_ctor = nr; }
            }
            dc.cls_dec_idx += 1;
        }
        self.drive_apply_decorators(dc);
    }

    fn drive_apply_decorators(&mut self, mut dc: ApplyDecoratorsCont) {
        loop {
            while dc.el_idx < dc.elements.len() {
                if dc.el_dec_idx >= dc.elements[dc.el_idx].decorators.len() {
                    dc.el_idx += 1;
                    dc.el_dec_idx = 0;
                    if dc.el_idx < dc.elements.len() {
                        dc.cur_el_fn = dc.elements[dc.el_idx].fn_ref;
                    }
                    continue;
                }
                let (recv, dec_fn) = dc.elements[dc.el_idx].decorators[dc.el_dec_idx];
                let el_kind = dc.elements[dc.el_idx].kind;
                let el_name = dc.elements[dc.el_idx].name;
                let el_is_static = dc.elements[dc.el_idx].is_static;
                let kind_str = match el_kind { 1 => "getter", 2 => "setter", _ => "method" };
                let mut ctx = JsObject::new(Some(self.realm.object_proto));
                let kk = PropKey::Str(self.strings.intern_str("kind"));
                let ks = PropKey::Str(self.strings.intern_str("static"));
                let kp = PropKey::Str(self.strings.intern_str("private"));
                let km = PropKey::Str(self.strings.intern_str("metadata"));
                let kv = JsValue::from_str(self.strings.intern_str(kind_str));
                prop_list_define(&mut ctx.props, kk, PropDesc::data(kv));
                prop_list_define(&mut ctx.props, PropKey::Str(self.wk.name), PropDesc::data(el_name));
                prop_list_define(&mut ctx.props, ks, PropDesc::data(JsValue::from_bool(el_is_static)));
                prop_list_define(&mut ctx.props, kp, PropDesc::data(JsValue::FALSE));
                prop_list_define(&mut ctx.props, km, PropDesc::data(JsValue::from_obj(dc.metadata)));
                let ctx_ref = self.heap.alloc(HeapObj::Object(ctx));
                let slot = dc.slot;
                self.ensure_stack(slot + 3);
                self.stack[slot] = JsValue::from_obj(dc.cur_el_fn);
                self.stack[slot + 1] = JsValue::from_obj(ctx_ref);
                self.sp = slot + 2;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(dec_fn), recv, slot, 2, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::ApplyDecorators(dc));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        return;
                    }
                    CallOutcome::Returned => {
                        let ret = self.stack[slot];
                        self.advance_apply_decorators(dc, ret);
                        return;
                    }
                    CallOutcome::Throw(err) => {
                        self.restore_apply_decorators_caller(&dc);
                        if !self.throw_value(err) { self.last_error = err; }
                        return;
                    }
                    _ => return,
                }
            }
            if dc.cls_dec_idx < dc.class_decorators.len() {
                let (recv, dec_fn) = dc.class_decorators[dc.cls_dec_idx];
                let mut ctx = JsObject::new(Some(self.realm.object_proto));
                let kk = PropKey::Str(self.strings.intern_str("kind"));
                let km = PropKey::Str(self.strings.intern_str("metadata"));
                let kv = JsValue::from_str(self.strings.intern_str("class"));
                prop_list_define(&mut ctx.props, kk, PropDesc::data(kv));
                prop_list_define(&mut ctx.props, PropKey::Str(self.wk.name), PropDesc::data(dc.cname));
                prop_list_define(&mut ctx.props, km, PropDesc::data(JsValue::from_obj(dc.metadata)));
                let ctx_ref = self.heap.alloc(HeapObj::Object(ctx));
                let slot = dc.slot;
                self.ensure_stack(slot + 3);
                self.stack[slot] = JsValue::from_obj(dc.result_ctor);
                self.stack[slot + 1] = JsValue::from_obj(ctx_ref);
                self.sp = slot + 2;
                let saved_flen = self.frames.len();
                let saved_glen = self.gen_callers.len();
                match self.invoke_callable(JsValue::from_obj(dec_fn), recv, slot, 2, slot, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        let cidx = self.continuations.len();
                        self.continuations.push(NativeContinuation::ApplyDecorators(dc));
                        self.attach_continuation(saved_flen, saved_glen, cidx);
                        return;
                    }
                    CallOutcome::Returned => {
                        let ret = self.stack[slot];
                        self.advance_apply_decorators(dc, ret);
                        return;
                    }
                    CallOutcome::Throw(err) => {
                        self.restore_apply_decorators_caller(&dc);
                        if !self.throw_value(err) { self.last_error = err; }
                        return;
                    }
                    _ => return,
                }
            }
            // All decorators finished!
            self.heap.define_own_prop(dc.result_ctor, PropKey::Sym(SYM_METADATA), PropDesc::data(JsValue::from_obj(dc.metadata)));
            if let Some((_, st)) = self.decorations.iter_mut().find(|(c, _)| *c == dc.ctor_ref) {
                st.result_ctor = dc.result_ctor;
            }
            self.restore_apply_decorators_caller(&dc);
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = JsValue::from_obj(dc.result_ctor);
            self.sp += 1;
            return;
        }
    }

    fn register_class_init(&mut self, ctor: GcRef, is_static: bool, item: ClassInitItem, prepend: bool) {
        let table = if is_static { &mut self.class_static_inits } else { &mut self.class_instance_inits };
        if let Some((_, list)) = table.iter_mut().find(|(c, _)| *c == ctor) {
            if prepend { list.insert(0, item); } else { list.push(item); }
        } else {
            table.push((ctor, vec![item]));
        }
    }

    fn take_class_static_inits(&mut self, ctor: GcRef) -> Vec<ClassInitItem> {
        if let Some(pos) = self.class_static_inits.iter().position(|(c, _)| *c == ctor) {
            self.class_static_inits.swap_remove(pos).1
        } else {
            Vec::new()
        }
    }

    fn clone_class_instance_inits(&self, ctor: GcRef) -> Vec<ClassInitItem> {
        self.class_instance_inits
            .iter()
            .find(|(c, _)| *c == ctor)
            .map_or_else(Vec::new, |(_, list)| list.clone())
    }

    fn finalize_class_init_item(&mut self, receiver: GcRef, item: &ClassInitItem, val: JsValue) -> Result<(), JsValue> {
        if let ClassInitItem::Field { name, storage, .. } = item {
            if let Some(brand_ref) = *storage {
                if let Some(fn_ref) = val.as_obj() {
                    let stripped = match self.heap.get(fn_ref) {
                        HeapObj::Fn(f) => {
                            let s = self.strings.get(f.name).to_rust_string();
                            if s.starts_with("[#") && s.ends_with(']') {
                                Some(s[1..s.len() - 1].to_string())
                            } else {
                                None
                            }
                        }
                        HeapObj::NativeFn(nf) if nf.id == B_DEFAULT_CLASS_CTOR => {
                            let s = self.strings.get(nf.name).to_rust_string();
                            if s.starts_with("[#") && s.ends_with(']') {
                                Some(s[1..s.len() - 1].to_string())
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    if let Some(clean_name) = stripped {
                        let name_sr = self.strings.intern_str(&clean_name);
                        match self.heap.get_mut(fn_ref) {
                            HeapObj::Fn(f) => f.name = name_sr,
                            HeapObj::NativeFn(nf) => nf.name = name_sr,
                            _ => {}
                        }
                        self.heap.define_own_str_prop(
                            fn_ref,
                            self.wk.name,
                            PropDesc::readonly(JsValue::from_str(name_sr), false, true),
                        );
                    }
                }
                if let HeapObj::PrivateBrand(pb) = self.heap.get_mut(brand_ref) {
                    if pb.entries.iter().any(|(k, _)| *k == receiver) {
                        return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot initialize private field twice on the same object"));
                    }
                    pb.entries.push((receiver, val));
                }
            } else {
                let k = self.to_property_key(*name);
                // ES262 CreateDataPropertyOrThrow: reject non-extensible objects when property does not exist
                let non_ext_new = match self.heap.get(receiver) {
                    HeapObj::Object(o) => !o.extensible && prop_list_get(&o.props, k).is_none(),
                    HeapObj::Array(a) => !a.extensible && a.props.as_deref().map_or(true, |p| prop_list_get(p, k).is_none()),
                    _ => false,
                };
                if non_ext_new {
                    return Err(make_error_obj(
                        &mut self.heap, &mut self.strings, &self.wk,
                        self.realm.type_error_proto, "TypeError",
                        "Cannot define property on non-extensible object",
                    ));
                }
                self.heap.define_own_prop(receiver, k, PropDesc::data(val));
            }
        }
        Ok(())
    }

    fn define_proxy_class_field(&mut self, mut cif: ClassInitFrame, name: JsValue, val: JsValue) -> CallOutcome {
        let k_obj = self.strings.intern_str("Object");
        let k_def = self.strings.intern_str("defineProperty");
        let obj_ctor_ref = self
            .lookup_proto_prop(Some(self.realm.global_obj), PropKey::Str(k_obj))
            .and_then(|d| match d.kind { PropKind::Data { value, .. } => value.as_obj(), _ => None });
        let def_fn = obj_ctor_ref.and_then(|oc| {
            self.lookup_proto_prop(Some(oc), PropKey::Str(k_def))
                .and_then(|d| match d.kind { PropKind::Data { value, .. } => Some((oc, value)), _ => None })
        });
        let Some((oc, hook_fn)) = def_fn else {
            cif.index += 1;
            return self.drive_class_init_frame(cif);
        };
        let mut desc_obj = JsObject::new(Some(self.realm.object_proto));
        let kw = self.strings.intern_str("writable");
        let ke = self.strings.intern_str("enumerable");
        let kc = self.strings.intern_str("configurable");
        prop_list_define(&mut desc_obj.props, PropKey::Str(self.wk.value), PropDesc::data(val));
        prop_list_define(&mut desc_obj.props, PropKey::Str(kw), PropDesc::data(JsValue::TRUE));
        prop_list_define(&mut desc_obj.props, PropKey::Str(ke), PropDesc::data(JsValue::TRUE));
        prop_list_define(&mut desc_obj.props, PropKey::Str(kc), PropDesc::data(JsValue::TRUE));
        let desc_ref = self.heap.alloc(HeapObj::Object(desc_obj));
        let receiver = cif.receiver;
        let arg_start = self.sp;
        self.ensure_stack(arg_start + 4);
        self.stack[arg_start] = JsValue::from_obj(receiver);
        self.stack[arg_start + 1] = name;
        self.stack[arg_start + 2] = JsValue::from_obj(desc_ref);
        self.sp = arg_start + 3;
        cif.skip_finalize = true;
        let cont_idx = self.continuations.len();
        self.continuations.push(NativeContinuation::ClassInit(cif));
        let saved_frames_len = self.frames.len();
        self.is_top_level = false;
        match self.invoke_callable(hook_fn, JsValue::from_obj(oc), arg_start, 3, arg_start, INVOKE_APPLY, false) {
            CallOutcome::EnteredFrame => {
                if let Some(f) = self.frames.get_mut(saved_frames_len) {
                    f.kind = FrameType::NativeContinuation(cont_idx);
                }
                CallOutcome::EnteredFrame
            }
            CallOutcome::Returned => {
                let mut cif2 = match self.continuations.pop() {
                    Some(NativeContinuation::ClassInit(c)) => c,
                    _ => unreachable!(),
                };
                cif2.skip_finalize = false;
                cif2.index += 1;
                self.drive_class_init_frame(cif2)
            }
            CallOutcome::Throw(err) => {
                self.continuations.pop();
                CallOutcome::Throw(err)
            }
            other => other,
        }
    }

    fn advance_class_init_frame(&mut self, mut cif: ClassInitFrame, init_ret: JsValue) {
        if cif.skip_finalize {
            cif.skip_finalize = false;
        } else {
            let item = cif.items[cif.index].clone();
            if let ClassInitItem::Field { name, storage: None, .. } = item {
                if matches!(self.heap.get(cif.receiver), HeapObj::Proxy(_)) {
                    match self.define_proxy_class_field(cif, name, init_ret) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => {}
                        CallOutcome::Throw(err) => {
                            if !self.throw_value(err) { self.last_error = err; }
                        }
                        _ => {}
                    }
                    return;
                }
            }
            if let Err(err) = self.finalize_class_init_item(cif.receiver, &item, init_ret) {
                if !self.throw_value(err) {
                    self.last_error = err;
                }
                return;
            }
        }
        cif.index += 1;
        match self.drive_class_init_frame(cif) {
            CallOutcome::EnteredFrame | CallOutcome::Returned => {}
            CallOutcome::Throw(err) => {
                if !self.throw_value(err) {
                    self.last_error = err;
                }
            }
            _ => {}
        }
    }

    fn drive_class_init_frame(&mut self, mut cif: ClassInitFrame) -> CallOutcome {
        while cif.index < cif.items.len() {
            let item = cif.items[cif.index].clone();
            match item {
                ClassInitItem::PrivateBrandInstall { brand } => {
                    let dup = match self.heap.get_mut(brand) {
                        HeapObj::PrivateBrand(pb) => {
                            if pb.entries.iter().any(|(k, _)| *k == cif.receiver) {
                                true
                            } else {
                                pb.entries.push((cif.receiver, JsValue::UNDEFINED));
                                false
                            }
                        }
                        _ => false,
                    };
                    if dup {
                        return CallOutcome::Throw(make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Cannot initialize private methods of class twice on the same object",
                        ));
                    }
                    cif.index += 1;
                }
                ClassInitItem::Field { name, initializer, .. } => {
                    let receiver = cif.receiver;
                    let arg_start = self.sp;
                    self.ensure_stack(arg_start + 3);
                    self.stack[arg_start] = name;
                    self.sp = arg_start + 1;
                    let cont_idx = self.continuations.len();
                    self.continuations.push(NativeContinuation::ClassInit(cif));
                    let saved_frames_len = self.frames.len();
                    self.is_top_level = false;
                    match self.invoke_callable(
                        JsValue::from_obj(initializer),
                        JsValue::from_obj(receiver),
                        arg_start,
                        1,
                        arg_start,
                        INVOKE_APPLY,
                        false,
                    ) {
                        CallOutcome::EnteredFrame => {
                            if let Some(f) = self.frames.get_mut(saved_frames_len) {
                                f.kind = FrameType::NativeContinuation(cont_idx);
                            }
                            return CallOutcome::EnteredFrame;
                        }
                        CallOutcome::Returned => {
                            let val = self.stack[arg_start];
                            cif = match self.continuations.pop() {
                                Some(NativeContinuation::ClassInit(c)) => c,
                                _ => unreachable!(),
                            };
                            if let ClassInitItem::Field { name, storage: None, .. } = item {
                                if matches!(self.heap.get(cif.receiver), HeapObj::Proxy(_)) {
                                    return self.define_proxy_class_field(cif, name, val);
                                }
                            }
                            if let Err(err) = self.finalize_class_init_item(cif.receiver, &item, val) {
                                return CallOutcome::Throw(err);
                            }
                            cif.index += 1;
                        }
                        CallOutcome::Throw(err) => {
                            self.continuations.pop();
                            return CallOutcome::Throw(err);
                        }
                        other => return other,
                    }
                }
                ClassInitItem::StaticBlock { block_fn } => {
                    let receiver = cif.receiver;
                    let arg_start = self.sp;
                    self.ensure_stack(arg_start + 2);
                    let cont_idx = self.continuations.len();
                    self.continuations.push(NativeContinuation::ClassInit(cif));
                    let saved_frames_len = self.frames.len();
                    self.is_top_level = false;
                    match self.invoke_callable(
                        JsValue::from_obj(block_fn),
                        JsValue::from_obj(receiver),
                        arg_start,
                        0,
                        arg_start,
                        INVOKE_APPLY,
                        false,
                    ) {
                        CallOutcome::EnteredFrame => {
                            if let Some(f) = self.frames.get_mut(saved_frames_len) {
                                f.kind = FrameType::NativeContinuation(cont_idx);
                            }
                            return CallOutcome::EnteredFrame;
                        }
                        CallOutcome::Returned => {
                            cif = match self.continuations.pop() {
                                Some(NativeContinuation::ClassInit(c)) => c,
                                _ => unreachable!(),
                            };
                            cif.index += 1;
                        }
                        CallOutcome::Throw(err) => {
                            self.continuations.pop();
                            return CallOutcome::Throw(err);
                        }
                        other => return other,
                    }
                }
            }
        }
        // All items finished; restore caller state
        self.prog_id = cif.caller_prog_id;
        self.pc = cif.caller_pc;
        self.scope = cif.caller_scope;
        self.arg_base = cif.caller_arg_base;
        self.arg_count = cif.caller_arg_count;
        self.is_top_level = cif.caller_is_top_level;
        self.is_eval = cif.caller_is_eval;
        self.this_val = cif.caller_this_val;
        self.callee = cif.caller_callee;
        self.invoke_type = cif.caller_invoke_type;
        self.strict = cif.caller_strict;
        self.try_base = cif.caller_try_base;
        if cif.push_receiver {
            self.sp = cif.ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = JsValue::from_obj(cif.receiver);
            self.sp += 1;
        } else {
            self.sp = cif.restore_sp;
        }
        CallOutcome::Returned
    }

    fn array_like_len(&mut self, r: GcRef) -> usize {
        match self.heap.get(r) {
            HeapObj::Array(a) => return a.elements.len(),
            HeapObj::TypedArray(t) => return t.effective_length(&self.heap).unwrap_or(0),
            HeapObj::Object(o) => {
                if let Some(pv) = o.primitive {
                    if let Some(sr) = pv.as_str() {
                        return self.strings.get(sr).len();
                    }
                }
            }
            _ => {}
        }
        if let Some(PropDesc { kind: PropKind::Data { value, .. }, .. }) =
            self.lookup_proto_prop(Some(r), PropKey::Str(self.wk.length))
        {
            let f = value_to_f64(value, &self.strings);
            if !f.is_finite() || f <= 0.0 {
                return if f == f64::INFINITY { 100_000 } else { 0 };
            }
            return (f.trunc() as usize).min(100_000);
        }
        0
    }

    fn read_array_like_elem(&mut self, r: GcRef, idx: usize) -> Option<JsValue> {
        match self.heap.get(r) {
            HeapObj::Array(a) => a.get_present(idx),
            HeapObj::TypedArray(t) => {
                let len = t.effective_length(&self.heap).unwrap_or(0);
                if idx < len { Some(self.read_typed_array(r, idx)) } else { None }
            }
            HeapObj::Object(o) => {
                if let Some(pv) = o.primitive {
                    if let Some(sr) = pv.as_str() {
                        if let Some(u) = self.strings.get(sr).code_unit_at(idx) {
                            return Some(JsValue::from_str(self.strings.intern_utf16(&[u])));
                        }
                    }
                }
                let k = PropKey::Str(self.strings.intern_str(&idx.to_string()));
                self.lookup_proto_prop(Some(r), k).and_then(|d| match d.kind {
                    PropKind::Data { value, .. } => Some(value),
                    _ => None,
                })
            }
            _ => {
                let k = PropKey::Str(self.strings.intern_str(&idx.to_string()));
                self.lookup_proto_prop(Some(r), k).and_then(|d| match d.kind {
                    PropKind::Data { value, .. } => Some(value),
                    _ => None,
                })
            }
        }
    }

    fn advance_callback_frame(&mut self, mut cf: ArrayCallbackFrame, cb_ret: JsValue) {
        let cur_idx = cf.index;
        let elem = self.read_array_like_elem(cf.array_ref, cur_idx).unwrap_or(JsValue::UNDEFINED);

        let mut early_done: Option<JsValue> = None;
        match cf.builtin_id {
            B_ARRAY_MAP => {
                if let Some(rr) = cf.result_arr {
                    if let HeapObj::Array(a) = self.heap.get_mut(rr) {
                        a.set(cur_idx, cb_ret);
                    }
                }
            }
            B_ARRAY_FILTER => {
                if self.is_truthy(cb_ret) {
                    if let Some(rr) = cf.result_arr {
                        if let HeapObj::Array(a) = self.heap.get_mut(rr) {
                            a.elements.push(elem);
                        }
                    }
                }
            }
            B_ARRAY_REDUCE => {
                cf.acc = cb_ret;
            }
            B_ARRAY_FOR_EACH => {}
            B_ARRAY_SOME => {
                if self.is_truthy(cb_ret) {
                    early_done = Some(JsValue::TRUE);
                }
            }
            B_ARRAY_EVERY => {
                if !self.is_truthy(cb_ret) {
                    early_done = Some(JsValue::FALSE);
                }
            }
            B_ARRAY_FIND => {
                if self.is_truthy(cb_ret) {
                    early_done = Some(elem);
                }
            }
            B_ARRAY_FIND_INDEX => {
                if self.is_truthy(cb_ret) {
                    early_done = Some(JsValue::from_i32(cur_idx as i32));
                }
            }
            _ => {}
        }

        cf.index += 1;
        if let Some(res) = early_done {
            self.finish_callback_frame(cf, res);
            return;
        }
        if cf.index >= cf.len {
            let final_res = match cf.builtin_id {
                B_ARRAY_MAP | B_ARRAY_FILTER => JsValue::from_obj(cf.result_arr.unwrap()),
                B_ARRAY_REDUCE => cf.acc,
                B_ARRAY_FOR_EACH | B_ARRAY_FIND => JsValue::UNDEFINED,
                B_ARRAY_SOME => JsValue::FALSE,
                B_ARRAY_EVERY => JsValue::TRUE,
                B_ARRAY_FIND_INDEX => JsValue::from_i32(-1),
                _ => JsValue::UNDEFINED,
            };
            self.finish_callback_frame(cf, final_res);
            return;
        }

        // Dispatch next iteration
        self.dispatch_callback_iteration(cf);
    }

    fn finish_callback_frame(&mut self, cf: ArrayCallbackFrame, result: JsValue) {
        self.sp = cf.ret_dst;
        self.ensure_stack(self.sp + 1);
        self.stack[self.sp] = result;
        self.sp += 1;
        self.pc = cf.caller_pc;
        self.scope = cf.caller_scope;
        self.arg_base = cf.caller_arg_base;
        self.arg_count = cf.caller_arg_count;
        self.is_top_level = cf.caller_is_top_level;
        self.this_val = cf.caller_this_val;
        self.callee = cf.caller_callee;
        self.invoke_type = cf.caller_invoke_type;
        self.strict = cf.caller_strict;
        self.try_base = cf.caller_try_base;
    }

    fn dispatch_callback_iteration(&mut self, mut cf: ArrayCallbackFrame) {
        let skip_holes = !matches!(cf.builtin_id, B_ARRAY_FIND | B_ARRAY_FIND_INDEX);
        let elem = loop {
            if cf.index >= cf.len {
                let final_res = match cf.builtin_id {
                    B_ARRAY_MAP | B_ARRAY_FILTER => JsValue::from_obj(cf.result_arr.unwrap()),
                    B_ARRAY_REDUCE => cf.acc,
                    B_ARRAY_FOR_EACH | B_ARRAY_FIND => JsValue::UNDEFINED,
                    B_ARRAY_SOME => JsValue::FALSE,
                    B_ARRAY_EVERY => JsValue::TRUE,
                    B_ARRAY_FIND_INDEX => JsValue::from_i32(-1),
                    _ => JsValue::UNDEFINED,
                };
                self.finish_callback_frame(cf, final_res);
                return;
            }
            if let Some(v) = self.read_array_like_elem(cf.array_ref, cf.index) {
                break v;
            }
            if !skip_holes {
                break JsValue::UNDEFINED;
            }
            cf.index += 1;
        };
        let idx = cf.index;
        let arg_start = cf.ret_dst;
        self.ensure_stack(arg_start + 5);
        let arg_count = if cf.builtin_id == B_ARRAY_REDUCE {
            self.stack[arg_start] = cf.acc;
            self.stack[arg_start + 1] = elem;
            self.stack[arg_start + 2] = JsValue::from_i32(idx as i32);
            self.stack[arg_start + 3] = JsValue::from_obj(cf.array_ref);
            4
        } else {
            self.stack[arg_start] = elem;
            self.stack[arg_start + 1] = JsValue::from_i32(idx as i32);
            self.stack[arg_start + 2] = JsValue::from_obj(cf.array_ref);
            3
        };
        self.sp = arg_start + arg_count;

        let callback_val = JsValue::from_obj(cf.callback);
        let this_arg = cf.this_arg;
        let saved_flen = self.frames.len();
        let saved_glen = self.gen_callers.len();
        match self.invoke_callable(callback_val, this_arg, arg_start, arg_count, arg_start, INVOKE_APPLY, false) {
            CallOutcome::EnteredFrame => {
                let cont_idx = self.continuations.len();
                self.continuations.push(NativeContinuation::ArrayCallback(cf));
                self.attach_continuation(saved_flen, saved_glen, cont_idx);
            }
            CallOutcome::Returned => {
                let cb_ret = self.stack[arg_start];
                self.advance_callback_frame(cf, cb_ret);
            }
            CallOutcome::Throw(err) => {
                self.finish_callback_frame(cf, JsValue::UNDEFINED);
                if !self.throw_value(err) {
                    self.last_error = err;
                }
            }
            _ => {}
        }
    }

    fn execute_break(&mut self) {
        let mut frame = self.try_frames.pop().expect("break without try frame");
        let mut depth = frame.break_depth;
        let break_addr = frame.break_addr;
        loop {
            depth -= 1;
            if depth <= 0 {
                self.pc = break_addr;
                return;
            }
            if let Some(next) = self.try_frames.last_mut() {
                let finally_addr = next.finally_addr;
                if finally_addr >= 0 && matches!(next.state, TryState::Try | TryState::Catch) {
                    self.scope = next.saved_scope;
                    self.sp = next.saved_sp;
                    next.state = TryState::Finally;
                    next.resolve_kind = ResolveKind::Break;
                    next.break_depth = depth;
                    next.break_addr = break_addr;
                    next.saved_eval_result = self.eval_result;
                    self.pc = finally_addr as usize;
                    return;
                } else {
                    frame = self.try_frames.pop().unwrap();
                    let _ = frame;
                }
            } else {
                self.pc = break_addr;
                return;
            }
        }
    }

    /// Unified call invocation (JS function, native leaf builtin, callback builtin, or host trampoline).
    /// Returns `CallOutcome`.
    fn invoke_callable(
        &mut self,
        callee_val: JsValue,
        this_val: JsValue,
        arg_start: usize,
        arg_count: usize,
        ret_dst: usize,
        invoke_type: u8,
        direct_eval: bool,
    ) -> CallOutcome {
        // Host capability trampoline!
        if callee_val.is_host() {
            let host_id = callee_val.as_host_unchecked();
            let args = self.stack[arg_start..arg_start + arg_count].to_vec();
            self.pending_host_call = Some(PendingHostCall {
                host_id,
                this_val,
                args,
                ret_dst,
            });
            return CallOutcome::HostCall(host_id);
        }

        let eff_new_target = if invoke_type == INVOKE_CONSTRUCT {
            self.pending_new_target.take().unwrap_or(callee_val)
        } else {
            self.pending_new_target.take().unwrap_or(JsValue::UNDEFINED)
        };
        let Some(cr) = callee_val.as_obj() else {
            let fn_name = self.callee.as_obj().and_then(|r| match self.heap.get(r) {
                HeapObj::Fn(f) => Some(self.strings.get(f.name).to_rust_string()),
                HeapObj::NativeFn(nf) => Some(self.strings.get(nf.name).to_rust_string()),
                _ => None,
            }).unwrap_or_default();
            let val_s = self.format_value(callee_val);
            let msg = format!("Value is not a function (got {}) at pc={} fn={}", val_s, self.pc, fn_name);
            let err = make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                &msg,
            );
            return CallOutcome::Throw(err);
        };

        enum Dispatch {
            Js { prog_id: usize, entry: usize, body_offset: usize, capture: GcRef, fn_type: u8, realm_id: u16 },
            Native { id: u16, realm_id: u16 },
            Bound { target: GcRef, bound_this: JsValue, bound_args: Vec<JsValue> },
            PromiseResolver { promise: GcRef, is_reject: bool },
            Proxy { target: GcRef, handler: Option<GcRef> },
            ProxyRevoker(GcRef),
            AutoAccessor { storage: GcRef, is_setter: bool },
            NotCallable,
        }
        let disp = match self.heap.get(cr) {
            HeapObj::Fn(f) => Dispatch::Js {
                prog_id: f.prog_id,
                entry: f.entry,
                body_offset: f.body_offset,
                capture: f.capture,
                fn_type: f.fn_type,
                realm_id: f.realm_id,
            },
            HeapObj::NativeFn(nf) => Dispatch::Native { id: nf.id, realm_id: nf.realm_id },
            HeapObj::BoundFn(bf) => Dispatch::Bound {
                target: bf.target,
                bound_this: bf.bound_this,
                bound_args: bf.bound_args.clone(),
            },
            HeapObj::PromiseResolver(pr) => Dispatch::PromiseResolver {
                promise: pr.promise,
                is_reject: pr.is_reject,
            },
            HeapObj::Proxy(px) => Dispatch::Proxy {
                target: px.target,
                handler: px.handler,
            },
            HeapObj::ProxyRevoker(pr) => Dispatch::ProxyRevoker(*pr),
            HeapObj::AutoAccessorFn(af) => Dispatch::AutoAccessor {
                storage: af.storage,
                is_setter: af.is_setter,
            },
            _ => Dispatch::NotCallable,
        };

        match disp {
            Dispatch::AutoAccessor { storage, is_setter } => {
                let Some(tr) = this_val.as_obj() else {
                    return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Invalid accessor receiver"));
                };
                if is_setter {
                    let v = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                    if let HeapObj::PrivateBrand(pb) = self.heap.get_mut(storage) {
                        if let Some(entry) = pb.entries.iter_mut().find(|(k, _)| *k == tr) {
                            entry.1 = v;
                            self.sp = ret_dst;
                            self.ensure_stack(self.sp + 1);
                            self.stack[self.sp] = JsValue::UNDEFINED;
                            self.sp += 1;
                            return CallOutcome::Returned;
                        }
                    }
                    return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Invalid accessor receiver"));
                } else {
                    if let HeapObj::PrivateBrand(pb) = self.heap.get(storage) {
                        if let Some(&(_, v)) = pb.entries.iter().find(|(k, _)| *k == tr) {
                            self.sp = ret_dst;
                            self.ensure_stack(self.sp + 1);
                            self.stack[self.sp] = v;
                            self.sp += 1;
                            return CallOutcome::Returned;
                        }
                    }
                    return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Invalid accessor receiver"));
                }
            }
            Dispatch::ProxyRevoker(proxy_ref) => {
                if let HeapObj::Proxy(px) = self.heap.get_mut(proxy_ref) {
                    px.handler = None;
                }
                self.sp = ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = JsValue::UNDEFINED;
                self.sp += 1;
                CallOutcome::Returned
            }
            Dispatch::Proxy { target: p_target, handler } => {
                if invoke_type == INVOKE_CONSTRUCT && !self.is_constructor_ref(p_target) {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Proxy target is not a constructor",
                    ));
                }
                if invoke_type == INVOKE_APPLY && !self.is_callable_ref(p_target) {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Proxy target is not a function",
                    ));
                }
                let Some(h) = handler else {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Cannot perform 'apply' on a proxy that has been revoked",
                    ));
                };
                let trap_name = if invoke_type == INVOKE_CONSTRUCT { "construct" } else { "apply" };
                let k_trap = self.strings.intern_str(trap_name);
                let args_vec = self.stack[arg_start..arg_start + arg_count].to_vec();
                match self.get_property_or_env(JsValue::from_obj(h), JsValue::from_str(k_trap)) {
                    Ok(PropGet::Value(tv)) => {
                        self.finish_proxy_call_trap(p_target, h, invoke_type, this_val, args_vec, eff_new_target, ret_dst, tv)
                    }
                    Ok(PropGet::Getter(getter, recv)) => {
                        let pc_cont = ProxyCallTrapCont {
                            p_target,
                            handler: h,
                            invoke_type,
                            this_val,
                            args: args_vec,
                            new_target: eff_new_target,
                            ret_dst,
                            caller_prog_id: self.prog_id,
                            caller_pc: self.pc,
                            caller_scope: self.scope,
                            caller_arg_base: self.arg_base,
                            caller_arg_count: self.arg_count,
                            caller_is_top_level: self.is_top_level,
                            caller_is_eval: self.is_eval,
                            caller_this_val: self.this_val,
                            caller_callee: self.callee,
                            caller_invoke_type: self.invoke_type,
                            caller_strict: self.strict,
                            caller_try_base: self.try_base,
                        };
                        let slot = self.sp;
                        self.ensure_stack(slot + 2);
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::ProxyCallTrap(pc_cont));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                                CallOutcome::EnteredFrame
                            }
                            CallOutcome::Returned => {
                                let tv = self.stack[slot];
                                self.finish_proxy_call_trap(pc_cont.p_target, pc_cont.handler, pc_cont.invoke_type, pc_cont.this_val, pc_cont.args, pc_cont.new_target, pc_cont.ret_dst, tv)
                            }
                            other => other,
                        }
                    }
                    Ok(PropGet::ProxyTrap { trap, target, handler: h2, key, receiver }) => {
                        let pc_cont = ProxyCallTrapCont {
                            p_target,
                            handler: h,
                            invoke_type,
                            this_val,
                            args: args_vec,
                            new_target: eff_new_target,
                            ret_dst,
                            caller_prog_id: self.prog_id,
                            caller_pc: self.pc,
                            caller_scope: self.scope,
                            caller_arg_base: self.arg_base,
                            caller_arg_count: self.arg_count,
                            caller_is_top_level: self.is_top_level,
                            caller_is_eval: self.is_eval,
                            caller_this_val: self.this_val,
                            caller_callee: self.callee,
                            caller_invoke_type: self.invoke_type,
                            caller_strict: self.strict,
                            caller_try_base: self.try_base,
                        };
                        let slot = self.sp;
                        self.ensure_stack(slot + 4);
                        self.stack[slot] = JsValue::from_obj(target);
                        self.stack[slot + 1] = key;
                        self.stack[slot + 2] = receiver;
                        self.sp = slot + 3;
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(h2), slot, 3, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::ProxyCallTrap(pc_cont));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                                CallOutcome::EnteredFrame
                            }
                            CallOutcome::Returned => {
                                let tv = self.stack[slot];
                                self.finish_proxy_call_trap(pc_cont.p_target, pc_cont.handler, pc_cont.invoke_type, pc_cont.this_val, pc_cont.args, pc_cont.new_target, pc_cont.ret_dst, tv)
                            }
                            other => other,
                        }
                    }
                    Err(err) => CallOutcome::Throw(err),
                    _ => self.finish_proxy_call_trap(p_target, h, invoke_type, this_val, args_vec, eff_new_target, ret_dst, JsValue::UNDEFINED),
                }
            }
            Dispatch::PromiseResolver { promise, is_reject } => {
                if invoke_type == INVOKE_CONSTRUCT {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap, &mut self.strings, &self.wk,
                        self.realm.type_error_proto, "TypeError",
                        "Promise resolver is not a constructor",
                    ));
                }
                let arg_v = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                self.settle_promise(promise, is_reject, arg_v);
                self.sp = ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = JsValue::UNDEFINED;
                self.sp += 1;
                CallOutcome::Returned
            }
            Dispatch::Bound { target, bound_this, bound_args } => {
                if invoke_type == INVOKE_CONSTRUCT {
                    if !self.is_constructor_ref(target) {
                        return CallOutcome::Throw(make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Value is not a constructor",
                        ));
                    }
                    if eff_new_target == JsValue::from_obj(cr) {
                        self.pending_new_target = Some(JsValue::from_obj(target));
                    } else {
                        self.pending_new_target = Some(eff_new_target);
                    }
                }
                let mut combined = bound_args;
                combined.extend_from_slice(&self.stack[arg_start..arg_start + arg_count]);
                let new_start = ret_dst;
                self.ensure_stack(new_start + combined.len() + 1);
                for (i, &v) in combined.iter().enumerate() {
                    self.stack[new_start + i] = v;
                }
                self.sp = new_start + combined.len();
                self.invoke_callable(
                    JsValue::from_obj(target),
                    if invoke_type == INVOKE_CONSTRUCT { this_val } else { bound_this },
                    new_start,
                    combined.len(),
                    ret_dst,
                    invoke_type,
                    false,
                )
            }
            Dispatch::Js { prog_id, entry, body_offset, capture, fn_type, realm_id } => {
                if invoke_type == INVOKE_CONSTRUCT && !matches!(fn_type, 3 | 4 | 9 | FN_TYPE_DERIVED_CTOR) {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Value is not a constructor",
                    ));
                }
                if invoke_type != INVOKE_CONSTRUCT && eff_new_target.is_undefined() && matches!(fn_type, 9 | FN_TYPE_DERIVED_CTOR) {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Class constructor cannot be invoked without 'new'",
                    ));
                }
                // Generator (sync or async) function call evaluates its parameter prologue
                // synchronously (`entry..body_offset`) and suspends at `body_offset` returning the Generator!
                if matches!(
                    fn_type,
                    FN_TYPE_GEN_DECL
                        | FN_TYPE_GEN_EXPR
                        | FN_TYPE_GEN_METHOD
                        | FN_TYPE_ASYNC_GEN_DECL
                        | FN_TYPE_ASYNC_GEN_EXPR
                        | FN_TYPE_ASYNC_GEN_METHOD
                ) {
                    let is_async_gen = matches!(
                        fn_type,
                        FN_TYPE_ASYNC_GEN_DECL | FN_TYPE_ASYNC_GEN_EXPR | FN_TYPE_ASYNC_GEN_METHOD
                    );
                    let fn_realm = self.realms.get(realm_id as usize).unwrap_or(&self.realm);
                    let default_gen_proto = if is_async_gen {
                        fn_realm.async_generator_proto
                    } else {
                        fn_realm.generator_proto
                    };
                    let gen_proto = self
                        .lookup_proto_prop(Some(cr), PropKey::Str(self.wk.prototype))
                        .and_then(|d| match d.kind {
                            PropKind::Data { value, .. } => value.as_obj(),
                            _ => None,
                        })
                        .unwrap_or(default_gen_proto);
                    let saved_args = self.stack[arg_start..arg_start + arg_count].to_vec();
                    let gen_ref = self.heap.alloc(HeapObj::Generator(JsGenerator {
                        state: GEN_SUSPENDED_START,
                        prog_id,
                        pc: entry,
                        scope: capture,
                        this_val,
                        callee: callee_val,
                        strict: self.strict,
                        saved_args,
                        saved_stack: Vec::new(),
                        saved_try_frames: Vec::new(),
                        pending_resume_kind: GEN_RESUME_NEXT,
                        pending_resume_val: JsValue::UNDEFINED,
                        async_promise: None,
                        async_queue: Vec::new(),
                        delegate: None,
                        delegate_next: None,
                        is_async_gen,
                        awaiting_ys_kind: 0,
                        proto: Some(gen_proto),
                    }));
                    if body_offset > entry {
                        // Run prologue synchronously until `pc == body_offset` at generator base frame depth.
                        let gen_sp_base = self.sp;
                        self.gen_callers.push(GenCallerFrame {
                            gen_ref,
                            gen_sp_base,
                            gen_frame_base: self.frames.len(),
                            gen_try_base: self.try_frames.len(),
                            ret_dst,
                            caller_prog_id: self.prog_id,
                            caller_pc: self.pc,
                            caller_scope: self.scope,
                            caller_arg_base: self.arg_base,
                            caller_arg_count: self.arg_count,
                            caller_is_top_level: self.is_top_level,
                            caller_is_eval: self.is_eval,
                            caller_this_val: self.this_val,
                            caller_callee: self.callee,
                            caller_invoke_type: self.invoke_type,
                            caller_strict: self.strict,
                            caller_try_base: self.try_base,
                            stop_at_pc: body_offset,
                            cont_idx: None,
                        });
                        if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
                            g.state = GEN_EXECUTING;
                        }
                        self.prog_id = prog_id;
                        self.pc = entry;
                        self.scope = capture;
                        self.this_val = this_val;
                        self.callee = callee_val;
                        self.invoke_type = INVOKE_APPLY;
                        self.is_top_level = false;
                        self.is_eval = false;
                        self.try_base = self.try_frames.len();
                        self.ensure_stack(gen_sp_base + arg_count + 4);
                        for i in 0..arg_count {
                            self.stack[gen_sp_base + i] = self.stack[arg_start + i];
                        }
                        self.arg_base = gen_sp_base;
                        self.arg_count = arg_count;
                        self.sp = gen_sp_base + arg_count;
                        return CallOutcome::EnteredFrame;
                    }
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::from_obj(gen_ref);
                    self.sp += 1;
                    return CallOutcome::Returned;
                }
                // Async function: create promise + internal generator frame and execute immediately until first `await`!
                if matches!(fn_type, FN_TYPE_ASYNC_DECL | FN_TYPE_ASYNC_EXPR | FN_TYPE_ASYNC_ARROW | FN_TYPE_ASYNC_METHOD) {
                    let result_promise = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                    let saved_args = self.stack[arg_start..arg_start + arg_count].to_vec();
                    let gen_ref = self.heap.alloc(HeapObj::Generator(JsGenerator {
                        state: GEN_SUSPENDED_START,
                        prog_id,
                        pc: entry,
                        scope: capture,
                        this_val,
                        callee: callee_val,
                        strict: self.strict,
                        saved_args,
                        saved_stack: Vec::new(),
                        saved_try_frames: Vec::new(),
                        pending_resume_kind: GEN_RESUME_NEXT,
                        pending_resume_val: JsValue::UNDEFINED,
                        async_promise: Some(result_promise),
                        async_queue: Vec::new(),
                        delegate: None,
                        delegate_next: None,
                        is_async_gen: false,
                        awaiting_ys_kind: 0,
                        proto: Some(self.realm.generator_proto),
                    }));
                    return self.resume_generator(JsValue::from_obj(gen_ref), GEN_RESUME_NEXT, JsValue::UNDEFINED, ret_dst, false);
                }
                let effective_this = if invoke_type == INVOKE_CONSTRUCT {
                    let nt_ref = eff_new_target.as_obj().unwrap_or(cr);
                    let nt_realm_proto = {
                        let mut cur = nt_ref;
                        let mut rid: Option<u16> = None;
                        for _ in 0..16 {
                            match self.heap.get(cur) {
                                HeapObj::Fn(f) => { rid = Some(f.realm_id); break; }
                                HeapObj::NativeFn(nf) => { rid = Some(nf.realm_id); break; }
                                HeapObj::BoundFn(bf) => cur = bf.target,
                                HeapObj::Proxy(px) => cur = px.target,
                                _ => break,
                            }
                        }
                        rid.and_then(|id| self.realms.get(id as usize))
                            .map(|r| r.object_proto)
                            .unwrap_or(self.realm.object_proto)
                    };
                    let proto = self
                        .lookup_proto_prop(Some(nt_ref), PropKey::Str(self.wk.prototype))
                        .and_then(|d| match d.kind {
                            PropKind::Data { value, .. } => value.as_obj(),
                            _ => None,
                        })
                        .or(Some(nt_realm_proto));
                    JsValue::from_obj(self.heap.alloc(HeapObj::Object(JsObject::new(proto))))
                } else {
                    this_val
                };

                let prev_realm = self.cur_realm_id;
                self.frames.push(CallFrame {
                    kind: FrameType::Normal,
                    prog_id: self.prog_id,
                    pc: self.pc,
                    scope: self.scope,
                    arg_base: self.arg_base,
                    arg_count: self.arg_count,
                    ret_dst,
                    restore_sp: 0,
                    is_top_level: self.is_top_level,
                    is_eval: self.is_eval,
                    saved_eval_result: self.eval_result,
                    this_val: self.this_val,
                    callee: self.callee,
                    invoke_type: self.invoke_type,
                    strict: self.strict,
                    try_base: self.try_base,
                    realm_id: prev_realm,
                });
                self.switch_realm(realm_id);
                self.prog_id = prog_id;
                self.pc = entry;
                self.scope = capture;
                self.arg_base = arg_start;
                self.arg_count = arg_count;
                self.is_top_level = false;
                self.is_eval = false;
                self.this_val = effective_this;
                self.callee = callee_val;
                self.new_target = eff_new_target;
                self.invoke_type = invoke_type;
                self.try_base = self.try_frames.len();
                if invoke_type == INVOKE_CONSTRUCT && fn_type != FN_TYPE_DERIVED_CTOR {
                    let inst_inits = self.clone_class_instance_inits(cr);
                    if !inst_inits.is_empty() {
                        if let Some(inst_ref) = effective_this.as_obj() {
                            let cif = ClassInitFrame {
                                receiver: inst_ref,
                                items: inst_inits,
                                index: 0,
                                skip_finalize: false,
                                ret_dst: self.sp,
                                restore_sp: self.sp,
                                push_receiver: false,
                                caller_prog_id: self.prog_id,
                                caller_pc: self.pc,
                                caller_scope: self.scope,
                                caller_arg_base: self.arg_base,
                                caller_arg_count: self.arg_count,
                                caller_is_top_level: self.is_top_level,
                                caller_is_eval: self.is_eval,
                                caller_this_val: self.this_val,
                                caller_callee: self.callee,
                                caller_invoke_type: self.invoke_type,
                                caller_strict: self.strict,
                                caller_try_base: self.try_base,
                            };
                            let _ = self.drive_class_init_frame(cif);
                        }
                    }
                }
                CallOutcome::EnteredFrame
            }
            Dispatch::Native { id, realm_id } => {
                if invoke_type == INVOKE_CONSTRUCT && !is_native_constructor(id) {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Value is not a constructor",
                    ));
                }
                let prev_realm = self.switch_realm(realm_id);
                let saved_flen = self.frames.len();
                let outcome = self.invoke_native_dispatch(
                    id, cr, this_val, arg_start, arg_count, ret_dst, invoke_type, direct_eval, prev_realm, realm_id, eff_new_target,
                );
                match outcome {
                    CallOutcome::Returned | CallOutcome::Throw(_) => {
                        self.switch_realm(prev_realm);
                    }
                    CallOutcome::EnteredFrame => {
                        if self.frames.len() > saved_flen {
                            self.frames[saved_flen].realm_id = prev_realm;
                        }
                    }
                    CallOutcome::CompileRequest | CallOutcome::HostCall(_) => {}
                }
                outcome
            }
            Dispatch::NotCallable => {
                let fn_name = self.callee.as_obj().and_then(|r| match self.heap.get(r) {
                    HeapObj::Fn(f) => Some(self.strings.get(f.name).to_rust_string()),
                    HeapObj::NativeFn(nf) => Some(self.strings.get(nf.name).to_rust_string()),
                    _ => None,
                }).unwrap_or_default();
                let msg = format!("Value is not a function (object) at pc={} fn={}", self.pc, fn_name);
                let err = make_error_obj(
                    &mut self.heap,
                    &mut self.strings,
                    &self.wk,
                    self.realm.type_error_proto,
                    "TypeError",
                    &msg,
                );
                CallOutcome::Throw(err)
            }
        }
    }

    fn invoke_native_dispatch(
        &mut self,
        id: u16,
        cr: GcRef,
        this_val: JsValue,
        arg_start: usize,
        arg_count: usize,
        ret_dst: usize,
        invoke_type: u8,
        direct_eval: bool,
        prev_realm: u16,
        target_realm: u16,
        eff_new_target: JsValue,
    ) -> CallOutcome {
                if invoke_type == INVOKE_CONSTRUCT && (!is_native_constructor(id) || matches!(id, B_SYMBOL_CTOR | B_BIGINT_CTOR)) {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Value is not a constructor",
                    ));
                }
                // Dynamic compilation trampoline for `eval(str)` and `Function(...args, body)`
                if id == B_GLOBAL_EVAL {
                    let direct_eval = direct_eval && target_realm == prev_realm;
                    if arg_count == 0 {
                        self.sp = ret_dst;
                        self.stack[self.sp] = JsValue::UNDEFINED;
                        self.sp += 1;
                        return CallOutcome::Returned;
                    }
                    let first = self.stack[arg_start];
                    if !first.is_str() {
                        self.sp = ret_dst;
                        self.stack[self.sp] = first;
                        self.sp += 1;
                        return CallOutcome::Returned;
                    }
                    let src = self.strings.get(first.as_str_unchecked()).to_rust_string();
                    let mut compile_flags: u32 = 0;
                    if !self.next_eval_is_script {
                        compile_flags |= 1; // runtimeEval
                    }
                    if direct_eval && self.strict {
                        compile_flags |= 2; // withStrict
                    }
                    if direct_eval {
                        if self.heap.env_resolve_opt(self.scope, self.wk.special_new_target).map_or(false, |(er, _)| er != self.root_env) {
                            compile_flags |= 4; // allowDirectEvalNewTarget
                        }
                        if self.heap.env_resolve_opt(self.scope, self.wk.special_super_home).is_some() {
                            compile_flags |= 8; // allowDirectEvalSuperProperty
                        }
                        let k_ici = self.strings.intern_str("[inClassInit]");
                        if let Some((er, slot)) = self.heap.env_resolve_opt(self.scope, k_ici) {
                            if self.heap.get_env(er).get_slot(slot) == JsValue::TRUE {
                                compile_flags |= 16; // inClassInitializer
                            }
                        }
                    }
                    self.pending_compile = Some(PendingCompile {
                        source: src,
                        direct: direct_eval,
                        compile_flags,
                        ret_dst,
                        override_proto: None,
                        caller_realm_id: prev_realm,
                        target_realm_id: target_realm,
                        staging_code: Vec::new(),
                        staging_neg_zero: Vec::new(),
                    });
                    return CallOutcome::CompileRequest;
                }
                if matches!(
                    id,
                    B_FUNCTION_CTOR
                        | B_GENERATOR_FUNCTION_CTOR
                        | B_ASYNC_FUNCTION_CTOR
                        | B_ASYNC_GENERATOR_FUNCTION_CTOR
                ) {
                    let mut params = Vec::new();
                    let mut body = String::new();
                    if arg_count > 0 {
                        for i in 0..arg_count - 1 {
                            let sr = value_to_string(self.stack[arg_start + i], &self.heap, &mut self.strings, &self.wk);
                            params.push(self.strings.get(sr).to_rust_string());
                        }
                        let bsr = value_to_string(self.stack[arg_start + arg_count - 1], &self.heap, &mut self.strings, &self.wk);
                        body = self.strings.get(bsr).to_rust_string();
                    }
                    let prefix = match id {
                        B_GENERATOR_FUNCTION_CTOR => "function*",
                        B_ASYNC_FUNCTION_CTOR => "async function",
                        B_ASYNC_GENERATOR_FUNCTION_CTOR => "async function*",
                        _ => "function",
                    };
                    let src = format!("({prefix} anonymous({}) {{\n{}\n}})", params.join(","), body);
                    // Support subclassing via super(): set [[Prototype]] to newTarget.prototype
                    let override_proto = if invoke_type == INVOKE_CONSTRUCT {
                        self.heap
                            .env_resolve_opt(self.scope, self.wk.special_new_target)
                            .and_then(|(er, slot)| self.heap.get_env(er).get_slot(slot).as_obj())
                            .filter(|&nt| nt != cr)
                            .and_then(|nt| {
                                self.lookup_proto_prop(Some(nt), PropKey::Str(self.wk.prototype))
                                    .and_then(|d| match d.kind {
                                        PropKind::Data { value, .. } => value.as_obj(),
                                        _ => None,
                                    })
                            })
                    } else {
                        None
                    };
                    self.pending_compile = Some(PendingCompile {
                        source: src,
                        direct: false,
                        compile_flags: 0,
                        ret_dst,
                        override_proto,
                        caller_realm_id: prev_realm,
                        target_realm_id: target_realm,
                        staging_code: Vec::new(),
                        staging_neg_zero: Vec::new(),
                    });
                    return CallOutcome::CompileRequest;
                }

                // Default synthesized class constructor: forward to superclass if derived,
                // otherwise allocate instance with class's `.prototype`.
                if id == B_DEFAULT_CLASS_CTOR {
                    if invoke_type != INVOKE_CONSTRUCT {
                        return CallOutcome::Throw(make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Class constructor cannot be invoked without 'new'",
                        ));
                    }
                    let nt_ref = eff_new_target.as_obj().unwrap_or(cr);
                    let nt_realm_proto = {
                        let mut cur = nt_ref;
                        let mut rid: Option<u16> = None;
                        for _ in 0..16 {
                            match self.heap.get(cur) {
                                HeapObj::Fn(f) => { rid = Some(f.realm_id); break; }
                                HeapObj::NativeFn(nf) => { rid = Some(nf.realm_id); break; }
                                HeapObj::BoundFn(bf) => cur = bf.target,
                                HeapObj::Proxy(px) => cur = px.target,
                                _ => break,
                            }
                        }
                        rid.and_then(|id| self.realms.get(id as usize))
                            .map(|r| r.object_proto)
                            .unwrap_or(self.realm.object_proto)
                    };
                    let proto = self
                        .lookup_proto_prop(Some(nt_ref), PropKey::Str(self.wk.prototype))
                        .and_then(|d| match d.kind {
                            PropKind::Data { value, .. } => value.as_obj(),
                            _ => None,
                        })
                        .or(Some(nt_realm_proto));
                    if let Some(super_ctor) = self.heap.proto_of(cr) {
                        if super_ctor != self.realm.function_proto {
                            let before_frames = self.frames.len();
                            self.pending_new_target = Some(eff_new_target);
                            let outcome = self.invoke_callable(
                                JsValue::from_obj(super_ctor),
                                JsValue::UNDEFINED,
                                arg_start,
                                arg_count,
                                ret_dst,
                                INVOKE_CONSTRUCT,
                                false,
                            );
                            match outcome {
                                CallOutcome::Returned => {
                                    if let Some(inst) = self.stack[ret_dst].as_obj() {
                                        if let Some(p) = proto {
                                            self.heap.set_proto(inst, Some(p));
                                        }
                                        let inst_inits = self.clone_class_instance_inits(cr);
                                        if !inst_inits.is_empty() {
                                            let cif = ClassInitFrame {
                                                receiver: inst,
                                                items: inst_inits,
                                                index: 0,
                                                skip_finalize: false,
                                                ret_dst,
                                                restore_sp: ret_dst + 1,
                                                push_receiver: true,
                                                caller_prog_id: self.prog_id,
                                                caller_pc: self.pc,
                                                caller_scope: self.scope,
                                                caller_arg_base: self.arg_base,
                                                caller_arg_count: self.arg_count,
                                                caller_is_top_level: self.is_top_level,
                                                caller_is_eval: self.is_eval,
                                                caller_this_val: self.this_val,
                                                caller_callee: self.callee,
                                                caller_invoke_type: self.invoke_type,
                                                caller_strict: self.strict,
                                                caller_try_base: self.try_base,
                                            };
                                            return self.drive_class_init_frame(cif);
                                        }
                                    }
                                }
                                CallOutcome::CompileRequest => {
                                    if let Some(p) = proto {
                                        if let Some(pc) = self.pending_compile.as_mut() {
                                            if pc.override_proto.is_none() {
                                                pc.override_proto = Some(p);
                                            }
                                        }
                                    }
                                }
                                CallOutcome::EnteredFrame => {
                                    let existing_kind = self.frames.get(before_frames).map(|f| f.kind);
                                    match existing_kind {
                                        Some(FrameType::Normal) => {
                                            self.frames[before_frames].kind = FrameType::DerivedClassInit { proto, ctor: Some(cr), bind_this: false };
                                        }
                                        Some(FrameType::NativeContinuation(cidx)) => {
                                            let extra_inits = self.clone_class_instance_inits(cr);
                                            if !extra_inits.is_empty() {
                                                if let Some(NativeContinuation::ClassInit(cif)) = self.continuations.get_mut(cidx) {
                                                    cif.items.extend(extra_inits);
                                                }
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                                _ => {}
                            }
                            return outcome;
                        }
                    }
                    let inst = self.heap.alloc(HeapObj::Object(JsObject::new(proto)));
                    let inst_inits = self.clone_class_instance_inits(cr);
                    if !inst_inits.is_empty() {
                        let cif = ClassInitFrame {
                            receiver: inst,
                            items: inst_inits,
                            index: 0,
                            skip_finalize: false,
                            ret_dst,
                            restore_sp: ret_dst + 1,
                            push_receiver: true,
                            caller_prog_id: self.prog_id,
                            caller_pc: self.pc,
                            caller_scope: self.scope,
                            caller_arg_base: self.arg_base,
                            caller_arg_count: self.arg_count,
                            caller_is_top_level: self.is_top_level,
                            caller_is_eval: self.is_eval,
                            caller_this_val: self.this_val,
                            caller_callee: self.callee,
                            caller_invoke_type: self.invoke_type,
                            caller_strict: self.strict,
                            caller_try_base: self.try_base,
                        };
                        return self.drive_class_init_frame(cif);
                    }
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::from_obj(inst);
                    self.sp += 1;
                    return CallOutcome::Returned;
                }

                // Proxy constructor & Proxy.revocable
                if id == B_PROXY_CTOR || id == B_PROXY_REVOCABLE {
                    if id == B_PROXY_CTOR && invoke_type != INVOKE_CONSTRUCT {
                        return CallOutcome::Throw(make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Constructor Proxy requires 'new'",
                        ));
                    }
                    let t_val = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                    let h_val = if arg_count >= 2 { self.stack[arg_start + 1] } else { JsValue::UNDEFINED };
                    let (Some(tr), Some(hr)) = (t_val.as_obj(), h_val.as_obj()) else {
                        return CallOutcome::Throw(make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Cannot create proxy with a non-object as target or handler",
                        ));
                    };
                    let px = self.heap.alloc(HeapObj::Proxy(JsProxy { target: tr, handler: Some(hr) }));
                    let out = if id == B_PROXY_REVOCABLE {
                        let rev = self.heap.alloc(HeapObj::ProxyRevoker(px));
                        let mut obj = JsObject::new(Some(self.realm.object_proto));
                        let k_p = self.strings.intern_str("proxy");
                        let k_r = self.strings.intern_str("revoke");
                        prop_list_define(&mut obj.props, PropKey::Str(k_p), PropDesc::data(JsValue::from_obj(px)));
                        prop_list_define(&mut obj.props, PropKey::Str(k_r), PropDesc::data(JsValue::from_obj(rev)));
                        JsValue::from_obj(self.heap.alloc(HeapObj::Object(obj)))
                    } else {
                        JsValue::from_obj(px)
                    };
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = out;
                    self.sp += 1;
                    return CallOutcome::Returned;
                }

                // Reflect.get / Reflect.set / Reflect.apply / Reflect.construct
                if id == B_REFLECT_GET {
                    let t_val = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                    if !t_val.is_obj() {
                        return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Reflect.get called on non-object"));
                    }
                    let key_val = if arg_count >= 2 { self.stack[arg_start + 1] } else { JsValue::UNDEFINED };
                    let recv = if arg_count >= 3 { self.stack[arg_start + 2] } else { t_val };
                    match self.get_property_or_env(t_val, key_val) {
                        Ok(PropGet::Value(v)) => {
                            self.sp = ret_dst;
                            self.stack[self.sp] = v;
                            self.sp += 1;
                            return CallOutcome::Returned;
                        }
                        Ok(PropGet::Getter(g, _)) => {
                            return self.invoke_callable(JsValue::from_obj(g), recv, ret_dst, 0, ret_dst, INVOKE_APPLY, false);
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target: pt, key: pk, .. }) => {
                            self.ensure_stack(ret_dst + 4);
                            self.stack[ret_dst] = JsValue::from_obj(pt);
                            self.stack[ret_dst + 1] = pk;
                            self.stack[ret_dst + 2] = recv;
                            self.sp = ret_dst + 3;
                            return self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), ret_dst, 3, ret_dst, INVOKE_APPLY, false);
                        }
                        Ok(PropGet::WithUnscopables { .. }) => {
                            self.sp = ret_dst;
                            self.stack[self.sp] = JsValue::UNDEFINED;
                            self.sp += 1;
                            return CallOutcome::Returned;
                        }
                        Err(e) => return CallOutcome::Throw(e),
                    }
                }
                if id == B_REFLECT_SET {
                    let t_val = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                    if !t_val.is_obj() {
                        return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Reflect.set called on non-object"));
                    }
                    let key_val = if arg_count >= 2 { self.stack[arg_start + 1] } else { JsValue::UNDEFINED };
                    let val = if arg_count >= 3 { self.stack[arg_start + 2] } else { JsValue::UNDEFINED };
                    let recv = if arg_count >= 4 { self.stack[arg_start + 3] } else { t_val };
                    // ES262 10.4.6.9 ModuleNamespace.[[Set]] always returns false
                    if let Some(tr) = t_val.as_obj() {
                        if matches!(self.heap.get(tr), HeapObj::Object(o) if o.module_ns.is_some()) {
                            let _ = self.to_property_key(key_val);
                            self.sp = ret_dst;
                            self.stack[self.sp] = JsValue::FALSE;
                            self.sp += 1;
                            return CallOutcome::Returned;
                        }
                        // ES262 10.1.9.2 OrdinarySetWithOwnDescriptor when Receiver != O and Receiver is a Proxy
                        if !matches!(self.heap.get(tr), HeapObj::Proxy(_)) && recv != t_val {
                            if let Some(rr) = recv.as_obj() {
                                if let HeapObj::Proxy(px) = self.heap.get(rr) {
                                    let (p_target, p_handler) = (px.target, px.handler);
                                    let pk = self.to_property_key(key_val);
                                    let own_or_proto = self.lookup_proto_prop(Some(tr), pk);
                                    let is_data_writable = match own_or_proto {
                                        None => true,
                                        Some(PropDesc { kind: PropKind::Data { writable: true, .. }, .. }) => true,
                                        _ => false,
                                    };
                                    if is_data_writable {
                                        let Some(handler) = p_handler else {
                                            return CallOutcome::Throw(make_error_obj(
                                                &mut self.heap, &mut self.strings, &self.wk,
                                                self.realm.type_error_proto, "TypeError",
                                                "Cannot perform 'getOwnPropertyDescriptor' on a proxy that has been revoked",
                                            ));
                                        };
                                        let rs = ReflectSetCont {
                                            stage: 0,
                                            receiver_proxy: rr,
                                            key: key_val,
                                            val,
                                            ret_dst,
                                            caller_prog_id: self.prog_id,
                                            caller_pc: self.pc,
                                            caller_scope: self.scope,
                                            caller_arg_base: self.arg_base,
                                            caller_arg_count: self.arg_count,
                                            caller_is_top_level: self.is_top_level,
                                            caller_is_eval: self.is_eval,
                                            caller_this_val: self.this_val,
                                            caller_callee: self.callee,
                                            caller_invoke_type: self.invoke_type,
                                            caller_strict: self.strict,
                                            caller_try_base: self.try_base,
                                        };
                                        let k_gopd = self.strings.intern_str("getOwnPropertyDescriptor");
                                        if let Some(PropDesc { kind: PropKind::Data { value: tv, .. }, .. }) =
                                            self.lookup_proto_prop(Some(handler), PropKey::Str(k_gopd))
                                        {
                                            if let Some(trap) = tv.as_obj() {
                                                self.ensure_stack(ret_dst + 3);
                                                self.stack[ret_dst] = JsValue::from_obj(p_target);
                                                self.stack[ret_dst + 1] = key_val;
                                                self.sp = ret_dst + 2;
                                                let saved_flen = self.frames.len();
                                                let saved_glen = self.gen_callers.len();
                                                return match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), ret_dst, 2, ret_dst, INVOKE_APPLY, false) {
                                                    CallOutcome::EnteredFrame => {
                                                        let cidx = self.continuations.len();
                                                        self.continuations.push(NativeContinuation::ReflectSet(rs));
                                                        self.attach_continuation(saved_flen, saved_glen, cidx);
                                                        CallOutcome::EnteredFrame
                                                    }
                                                    CallOutcome::Returned => {
                                                        let gv = self.stack[ret_dst];
                                                        self.resume_reflect_set_cont(rs, gv);
                                                        CallOutcome::Returned
                                                    }
                                                    other => other,
                                                };
                                            }
                                        }
                                        // No getOwnPropertyDescriptor trap: inspect p_target own prop and proceed to defineProperty
                                        let existing = self.heap.own_props(p_target).and_then(|p| prop_list_get(p, pk).copied());
                                        let desc_val = if let Some(d) = existing {
                                            let dobj = self.heap.alloc(HeapObj::Object(JsObject::new(Some(self.realm.object_proto))));
                                            match d.kind {
                                                PropKind::Data { value, writable } => {
                                                    let kv = self.strings.intern_str("value");
                                                    let kw = self.strings.intern_str("writable");
                                                    self.heap.define_own_str_prop(dobj, kv, PropDesc::data(value));
                                                    self.heap.define_own_str_prop(dobj, kw, PropDesc::data(JsValue::from_bool(writable)));
                                                }
                                                PropKind::Accessor { get, set } => {
                                                    let kg = self.strings.intern_str("get");
                                                    let ks = self.strings.intern_str("set");
                                                    self.heap.define_own_str_prop(dobj, kg, PropDesc::data(get.map_or(JsValue::UNDEFINED, JsValue::from_obj)));
                                                    self.heap.define_own_str_prop(dobj, ks, PropDesc::data(set.map_or(JsValue::UNDEFINED, JsValue::from_obj)));
                                                }
                                            }
                                            JsValue::from_obj(dobj)
                                        } else {
                                            JsValue::UNDEFINED
                                        };
                                        self.resume_reflect_set_cont(rs, desc_val);
                                        return CallOutcome::Returned;
                                    }
                                }
                            }
                        }
                    }
                    match self.set_property_or_env(t_val, key_val, val, false) {
                        Ok(PropSet::Done) | Ok(PropSet::WithProxyHas { .. }) => {
                            self.sp = ret_dst;
                            self.stack[self.sp] = JsValue::TRUE;
                            self.sp += 1;
                            return CallOutcome::Returned;
                        }
                        Ok(PropSet::Setter(s, _, sval)) => {
                            self.ensure_stack(ret_dst + 2);
                            self.stack[ret_dst] = sval;
                            self.sp = ret_dst + 1;
                            return self.invoke_callable(JsValue::from_obj(s), recv, ret_dst, 1, ret_dst, INVOKE_APPLY, false);
                        }
                        Ok(PropSet::ProxyTrap { trap, handler, target: pt, key: pk, val: pv, .. }) => {
                            self.ensure_stack(ret_dst + 5);
                            self.stack[ret_dst] = JsValue::from_obj(pt);
                            self.stack[ret_dst + 1] = pk;
                            self.stack[ret_dst + 2] = pv;
                            self.stack[ret_dst + 3] = recv;
                            self.sp = ret_dst + 4;
                            return self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), ret_dst, 4, ret_dst, INVOKE_APPLY, false);
                        }
                        Err(_) => {
                            self.sp = ret_dst;
                            self.stack[self.sp] = JsValue::FALSE;
                            self.sp += 1;
                            return CallOutcome::Returned;
                        }
                    }
                }
                if id == B_REFLECT_APPLY || id == B_REFLECT_CONSTRUCT {
                    let target_fn = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                    let is_ctor = id == B_REFLECT_CONSTRUCT;
                    let (call_this, list_val) = if is_ctor {
                        (JsValue::UNDEFINED, if arg_count >= 2 { self.stack[arg_start + 1] } else { JsValue::UNDEFINED })
                    } else {
                        (
                            if arg_count >= 2 { self.stack[arg_start + 1] } else { JsValue::UNDEFINED },
                            if arg_count >= 3 { self.stack[arg_start + 2] } else { JsValue::UNDEFINED },
                        )
                    };
                    if is_ctor {
                        // Verify target and optional newTarget are constructors (not arrow/non-callable)
                        let check_ctor = |v: JsValue, heap: &Heap| -> bool {
                            let Some(r) = v.as_obj() else { return false; };
                            match heap.get(r) {
                                HeapObj::Fn(f) => matches!(f.fn_type, 3 | 4 | 9 | FN_TYPE_DERIVED_CTOR),
                                HeapObj::NativeFn(nf) => is_native_constructor(nf.id),
                                HeapObj::BoundFn(_) | HeapObj::Proxy(_) => true,
                                _ => false,
                            }
                        };
                        if !check_ctor(target_fn, &self.heap) {
                            return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Reflect.construct target is not a constructor"));
                        }
                        if arg_count >= 3 {
                            let nt = self.stack[arg_start + 2];
                            if !check_ctor(nt, &self.heap) {
                                return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Reflect.construct newTarget is not a constructor"));
                            }
                        }
                    }
                    let call_args: Vec<JsValue> = if let Some(lr) = list_val.as_obj() {
                        match self.heap.get(lr) {
                            HeapObj::Array(a) => a.elements.iter().map(|&v| if v.is_empty() { JsValue::UNDEFINED } else { v }).collect(),
                            _ => self.collect_sync_iterable(list_val).unwrap_or_default(),
                        }
                    } else {
                        return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "CreateListFromArrayLike called on non-object"));
                    };
                    let new_start = self.sp;
                    self.ensure_stack(new_start + call_args.len() + 2);
                    for (i, &v) in call_args.iter().enumerate() {
                        self.stack[new_start + i] = v;
                    }
                    self.sp = new_start + call_args.len();
                    if is_ctor && arg_count >= 3 {
                        self.pending_new_target = Some(self.stack[arg_start + 2]);
                    }
                    return self.invoke_callable(
                        target_fn,
                        call_this,
                        new_start,
                        call_args.len(),
                        ret_dst,
                        if is_ctor { INVOKE_CONSTRUCT } else { INVOKE_APPLY },
                        false,
                    );
                }

                // Promise builtins (non-reentrant!)
                if id == B_PROMISE_CTOR && invoke_type != INVOKE_CONSTRUCT {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap, &mut self.strings, &self.wk,
                        self.realm.type_error_proto, "TypeError",
                        "Promise constructor cannot be invoked without 'new'",
                    ));
                }
                if matches!(
                    id,
                    B_PROMISE_CTOR
                        | B_PROMISE_RESOLVE
                        | B_PROMISE_REJECT
                        | B_PROMISE_THEN
                        | B_PROMISE_CATCH
                        | B_PROMISE_FINALLY
                        | B_PROMISE_WITH_RESOLVERS
                        | B_PROMISE_ALL
                        | B_PROMISE_ALL_SETTLED
                        | B_PROMISE_RACE
                        | B_PROMISE_ANY
                ) {
                    if id == B_PROMISE_CTOR {
                        self.pending_new_target = Some(eff_new_target);
                    }
                    return self.handle_promise_builtin(id, this_val, arg_start, arg_count, ret_dst);
                }

                // Map / Set constructor with arbitrary JS iterable (generators, custom [Symbol.iterator])
                if matches!(id, crate::builtins::B_MAP_CTOR | crate::builtins::B_SET_CTOR) && arg_count >= 1 {
                    let iterable = self.stack[arg_start];
                    if let Some(ir) = iterable.as_obj() {
                        let fast_path = matches!(
                            self.heap.get(ir),
                            HeapObj::Array(_) | HeapObj::Set(_) | HeapObj::Map(_) | HeapObj::Iterator(_)
                        );
                        if !fast_path {
                            let dst_ref = if id == crate::builtins::B_SET_CTOR {
                                self.heap.alloc(HeapObj::Set(crate::heap::JsSet {
                                    entries: Vec::new(),
                                    proto: Some(self.realm.set_proto),
                                    props: None,
                                }))
                            } else {
                                self.heap.alloc(HeapObj::Map(crate::heap::JsMap {
                                    entries: Vec::new(),
                                    proto: Some(self.realm.map_proto),
                                    props: None,
                                }))
                            };
                            self.ensure_stack(ret_dst + 4);
                            self.stack[ret_dst] = JsValue::from_obj(dst_ref);
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            let saved_pc = self.pc;
                            let sc = ArraySpreadCont {
                                dst_arr: dst_ref,
                                iterable,
                                iter_obj: JsValue::UNDEFINED,
                                step_res: JsValue::UNDEFINED,
                                stage: 0,
                                slot: ret_dst + 2,
                                next_pc: saved_pc,
                                saved_sp: ret_dst + 1,
                                caller_prog_id: self.prog_id,
                                caller_scope: self.scope,
                                caller_arg_base: self.arg_base,
                                caller_arg_count: self.arg_count,
                                caller_is_top_level: self.is_top_level,
                                caller_is_eval: self.is_eval,
                                caller_this_val: self.this_val,
                                caller_callee: self.callee,
                                caller_invoke_type: self.invoke_type,
                                caller_strict: self.strict,
                                caller_try_base: self.try_base,
                            };
                            match self.get_property_or_env(iterable, JsValue::from_sym(SYM_ITERATOR)) {
                                Ok(PropGet::Value(im)) => {
                                    self.start_array_spread_with_method(sc, im);
                                }
                                Ok(PropGet::Getter(getter, recv)) => {
                                    let slot = sc.slot;
                                    self.sp = slot;
                                    let mut sc4 = sc;
                                    sc4.stage = 4;
                                    let f0 = self.frames.len();
                                    let g0 = self.gen_callers.len();
                                    match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                                        CallOutcome::EnteredFrame => {
                                            let cidx = self.continuations.len();
                                            self.continuations.push(NativeContinuation::ArraySpread(sc4));
                                            self.attach_continuation(f0, g0, cidx);
                                        }
                                        CallOutcome::Returned => {
                                            let im = self.stack[slot];
                                            self.start_array_spread_with_method(sc4, im);
                                        }
                                        CallOutcome::Throw(err) => {
                                            return CallOutcome::Throw(err);
                                        }
                                        _ => {}
                                    }
                                }
                                Err(err) => return CallOutcome::Throw(err),
                                _ => {
                                    return CallOutcome::Throw(make_error_obj(
                                        &mut self.heap, &mut self.strings, &self.wk,
                                        self.realm.type_error_proto, "TypeError", "Value is not iterable",
                                    ));
                                }
                            }
                            if !self.last_error.is_undefined() {
                                let err = self.last_error;
                                self.last_error = JsValue::UNDEFINED;
                                return CallOutcome::Throw(err);
                            }
                            if self.frames.len() > saved_flen || self.gen_callers.len() > saved_glen || self.pc != saved_pc {
                                return CallOutcome::EnteredFrame;
                            }
                            self.sp = ret_dst + 1;
                            return CallOutcome::Returned;
                        }
                    }
                }

                // Generator.prototype.next / return / throw
                if matches!(id, B_GEN_NEXT | B_GEN_RETURN | B_GEN_THROW) {
                    let arg_val = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                    let kind = match id {
                        B_GEN_THROW => GEN_RESUME_THROW,
                        B_GEN_RETURN => GEN_RESUME_RETURN,
                        _ => GEN_RESUME_NEXT,
                    };
                    return self.resume_generator(this_val, kind, arg_val, ret_dst, true);
                }

                // Handle Function.prototype.call / apply non-reentrantly
                if id == B_FN_CALL {
                    let target_this = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                    let new_arg_start = arg_start + if arg_count >= 1 { 1 } else { 0 };
                    let new_arg_count = arg_count.saturating_sub(1);
                    return self.invoke_callable(this_val, target_this, new_arg_start, new_arg_count, ret_dst, INVOKE_APPLY, false);
                }
                if id == B_FN_APPLY {
                    let target_this = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
                    let mut expanded = Vec::new();
                    if arg_count >= 2 {
                        if let Some(ar) = self.stack[arg_start + 1].as_obj() {
                            if let HeapObj::Array(arr) = self.heap.get(ar) {
                                expanded.extend(arr.elements.iter().map(|&v| if v.is_empty() { JsValue::UNDEFINED } else { v }));
                            }
                        }
                    }
                    let new_arg_start = ret_dst;
                    self.ensure_stack(new_arg_start + expanded.len() + 1);
                    for (i, &v) in expanded.iter().enumerate() {
                        self.stack[new_arg_start + i] = v;
                    }
                    self.sp = new_arg_start + expanded.len();
                    return self.invoke_callable(this_val, target_this, new_arg_start, expanded.len(), ret_dst, INVOKE_APPLY, false);
                }

                // Dynamic import / native module graph helpers: B_VM_MOD_INFO, B_VM_MOD_SET_STATUS, B_VM_EXEC_MOD_BODY
                if id == B_VM_MOD_INFO {
                    let mid = if arg_count >= 1 { self.stack[arg_start].to_i32_fast() as usize } else { usize::MAX };
                    let out = if let Some(m) = self.modules.get(mid) {
                        let status = m.status;
                        let has_tla = m.has_tla;
                        let deps = m.eager_deps.clone();
                        let ns = m.namespace.map_or(JsValue::UNDEFINED, JsValue::from_obj);
                        let def_ns = m.deferred_namespace.map_or(JsValue::UNDEFINED, JsValue::from_obj);
                        let err = m.eval_error;
                        let mut dep_arr = JsArray::new(Some(self.realm.array_proto));
                        for d in deps {
                            dep_arr.elements.push(JsValue::from_i32(d as i32));
                        }
                        let dep_ref = self.heap.alloc(HeapObj::Array(dep_arr));
                        let mut info = JsArray::new(Some(self.realm.array_proto));
                        info.elements.push(JsValue::from_i32(status as i32));
                        info.elements.push(JsValue::from_bool(has_tla));
                        info.elements.push(JsValue::from_obj(dep_ref));
                        info.elements.push(ns);
                        info.elements.push(def_ns);
                        info.elements.push(err);
                        JsValue::from_obj(self.heap.alloc(HeapObj::Array(info)))
                    } else {
                        JsValue::UNDEFINED
                    };
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = out;
                    self.sp += 1;
                    return CallOutcome::Returned;
                }
                if id == B_VM_MOD_SET_STATUS {
                    let mid = if arg_count >= 1 { self.stack[arg_start].to_i32_fast() as usize } else { usize::MAX };
                    let st = if arg_count >= 2 { self.stack[arg_start + 1].to_i32_fast() as u8 } else { MOD_LINKED };
                    let err = if arg_count >= 3 { self.stack[arg_start + 2] } else { JsValue::UNDEFINED };
                    if let Some(m) = self.modules.get_mut(mid) {
                        m.status = st;
                        if st == MOD_FAILED {
                            m.eval_error = err;
                        }
                    }
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::UNDEFINED;
                    self.sp += 1;
                    return CallOutcome::Returned;
                }
                if id == B_VM_EXEC_MOD_BODY {
                    let mid = if arg_count >= 1 { self.stack[arg_start].to_i32_fast() as usize } else { usize::MAX };
                    let Some((m_prog_id, m_body_off, m_scope, m_has_tla)) = self.modules.get(mid).map(|m| {
                        (m.prog_id, m.body_offset, m.module_scope.unwrap_or(m.module_env), m.has_tla)
                    }) else {
                        self.sp = ret_dst;
                        self.ensure_stack(self.sp + 1);
                        self.stack[self.sp] = JsValue::UNDEFINED;
                        self.sp += 1;
                        return CallOutcome::Returned;
                    };
                    if m_has_tla {
                        let result_promise = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                        let gen_ref = self.heap.alloc(HeapObj::Generator(JsGenerator {
                            state: GEN_SUSPENDED_START,
                            prog_id: m_prog_id,
                            pc: m_body_off,
                            scope: m_scope,
                            this_val: JsValue::UNDEFINED,
                            callee: JsValue::UNDEFINED,
                            strict: true,
                            saved_args: Vec::new(),
                            saved_stack: Vec::new(),
                            saved_try_frames: Vec::new(),
                            pending_resume_kind: GEN_RESUME_NEXT,
                            pending_resume_val: JsValue::UNDEFINED,
                            async_promise: Some(result_promise),
                            async_queue: Vec::new(),
                            delegate: None,
                            delegate_next: None,
                            is_async_gen: false,
                            awaiting_ys_kind: 0,
                            proto: Some(self.realm.generator_proto),
                        }));
                        return self.resume_generator(JsValue::from_obj(gen_ref), GEN_RESUME_NEXT, JsValue::UNDEFINED, ret_dst, false);
                    }
                    self.frames.push(CallFrame {
                        kind: FrameType::ModuleEval(mid as u32),
                        prog_id: self.prog_id,
                        pc: self.pc,
                        scope: self.scope,
                        arg_base: self.arg_base,
                        arg_count: self.arg_count,
                        ret_dst,
                        restore_sp: ret_dst + 1,
                        is_top_level: self.is_top_level,
                        is_eval: self.is_eval,
                        saved_eval_result: self.eval_result,
                        this_val: self.this_val,
                        callee: self.callee,
                        invoke_type: self.invoke_type,
                        strict: self.strict,
                        try_base: self.try_base,
                        realm_id: self.cur_realm_id,
                    });
                    self.prog_id = m_prog_id;
                    self.pc = m_body_off;
                    self.scope = m_scope;
                    self.arg_base = 0;
                    self.arg_count = 0;
                    self.is_top_level = false;
                    self.is_eval = false;
                    self.this_val = JsValue::UNDEFINED;
                    self.callee = JsValue::UNDEFINED;
                    self.invoke_type = INVOKE_APPLY;
                    self.strict = true;
                    self.try_base = self.try_frames.len();
                    self.sp = ret_dst;
                    return CallOutcome::EnteredFrame;
                }

                // Handle B_VM_EVAL_DEFERRED_MOD (ES2026 import defer synchronous evaluation)
                if id == B_VM_EVAL_DEFERRED_MOD {
                    let target_mid = match self.heap.get(cr) {
                        HeapObj::NativeFn(nf) => nf.length,
                        _ => u32::MAX,
                    };
                    let Some(status) = self.modules.get(target_mid as usize).map(|m| m.status) else {
                        self.sp = ret_dst;
                        self.ensure_stack(self.sp + 1);
                        self.stack[self.sp] = JsValue::UNDEFINED;
                        self.sp += 1;
                        return CallOutcome::Returned;
                    };
                    if status == MOD_EVALUATED {
                        self.sp = ret_dst;
                        self.ensure_stack(self.sp + 1);
                        self.stack[self.sp] = JsValue::UNDEFINED;
                        self.sp += 1;
                        return CallOutcome::Returned;
                    }
                    if status == MOD_FAILED {
                        let err = self.modules[target_mid as usize].eval_error;
                        return CallOutcome::Throw(err);
                    }
                    let mut seen = Vec::new();
                    if !self.ready_for_sync_execution(target_mid, &mut seen) {
                        let err = make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Cannot synchronously evaluate a deferred module that is currently evaluating or has top-level await",
                        );
                        return CallOutcome::Throw(err);
                    }
                    let mut visited = Vec::new();
                    let mut order = Vec::new();
                    self.collect_deferred_eval_order(target_mid, &mut visited, &mut order);
                    if order.is_empty() {
                        self.sp = ret_dst;
                        self.ensure_stack(self.sp + 1);
                        self.stack[self.sp] = JsValue::UNDEFINED;
                        self.sp += 1;
                        return CallOutcome::Returned;
                    }
                    // Push frames in reverse order so order[0] runs first, returning into order[1], ..., returning to caller!
                    let orig_prog_id = self.prog_id;
                    let orig_pc = self.pc;
                    let orig_scope = self.scope;
                    let orig_arg_base = self.arg_base;
                    let orig_arg_count = self.arg_count;
                    let orig_is_top = self.is_top_level;
                    let orig_is_eval = self.is_eval;
                    let orig_eval_res = self.eval_result;
                    let orig_this = self.this_val;
                    let orig_callee = self.callee;
                    let orig_invoke = self.invoke_type;
                    let orig_strict = self.strict;
                    let orig_try_base = self.try_base;

                    // Bottom-most pushed frame restores the original JS caller when order.last() finishes
                    let last_mid = *order.last().unwrap();
                    self.frames.push(CallFrame {
                        kind: FrameType::ModuleEval(last_mid),
                        prog_id: orig_prog_id,
                        pc: orig_pc,
                        scope: orig_scope,
                        arg_base: orig_arg_base,
                        arg_count: orig_arg_count,
                        ret_dst,
                        restore_sp: ret_dst + 1,
                        is_top_level: orig_is_top,
                        is_eval: orig_is_eval,
                        saved_eval_result: orig_eval_res,
                        this_val: orig_this,
                        callee: orig_callee,
                        invoke_type: orig_invoke,
                        strict: orig_strict,
                        try_base: orig_try_base,
                        realm_id: self.cur_realm_id,
                    });
                    for i in (0..order.len() - 1).rev() {
                        let cur_mid = order[i];
                        let next_mid = order[i + 1];
                        let nm = &self.modules[next_mid as usize];
                        let nscope = nm.module_scope.unwrap_or(nm.module_env);
                        self.frames.push(CallFrame {
                            kind: FrameType::ModuleEval(cur_mid),
                            prog_id: nm.prog_id,
                            pc: nm.body_offset,
                            scope: nscope,
                            arg_base: 0,
                            arg_count: 0,
                            ret_dst,
                            restore_sp: ret_dst,
                            is_top_level: false,
                            is_eval: false,
                            saved_eval_result: JsValue::UNDEFINED,
                            this_val: JsValue::UNDEFINED,
                            callee: JsValue::UNDEFINED,
                            invoke_type: INVOKE_APPLY,
                            strict: true,
                            try_base: self.try_frames.len(),
                            realm_id: self.cur_realm_id,
                        });
                    }
                    for &mid in &order {
                        self.modules[mid as usize].status = MOD_EVALUATING;
                    }
                    let first_mid = order[0];
                    let fm = &self.modules[first_mid as usize];
                    let fscope = fm.module_scope.unwrap_or(fm.module_env);
                    self.prog_id = fm.prog_id;
                    self.pc = fm.body_offset;
                    self.scope = fscope;
                    self.arg_base = 0;
                    self.arg_count = 0;
                    self.is_top_level = false;
                    self.is_eval = false;
                    self.this_val = JsValue::UNDEFINED;
                    self.callee = JsValue::UNDEFINED;
                    self.invoke_type = INVOKE_APPLY;
                    self.strict = true;
                    self.try_base = self.try_frames.len();
                    self.sp = ret_dst;
                    return CallOutcome::EnteredFrame;
                }

                // Handle B_FN_PROTO_TO_STRING lazily via static per-program source span table
                if id == B_FN_PROTO_TO_STRING {
                    if let Some(r) = this_val.as_obj() {
                        let lookup = match self.heap.get(r) {
                            HeapObj::Fn(f) if !f.is_builtin => Some((f.prog_id, f.entry)),
                            HeapObj::NativeFn(nf) if nf.id == B_DEFAULT_CLASS_CTOR => {
                                self.default_ctor_sites.iter().find(|(cr, _, _)| *cr == r).map(|&(_, pid, pc)| (pid, pc))
                            }
                            _ => None,
                        };
                        if let Some((pid, offset)) = lookup {
                            if let Some(sr) = self.lookup_fn_source(pid, offset) {
                                self.sp = ret_dst;
                                self.ensure_stack(self.sp + 1);
                                self.stack[self.sp] = JsValue::from_str(sr);
                                self.sp += 1;
                                return CallOutcome::Returned;
                            }
                        }
                    }
                }

                // ES262 22.2.3.1 RegExp(pattern, flags): when called without `new`, if pattern
                // is a RegExp and flags is undefined and pattern.constructor === RegExp, return pattern.
                if id == B_REGEXP_CTOR && invoke_type != INVOKE_CONSTRUCT && arg_count >= 1 {
                    let pat = self.stack[arg_start];
                    let flags_undef = arg_count < 2 || self.stack[arg_start + 1].is_undefined();
                    if flags_undef {
                        if let Some(pr) = pat.as_obj() {
                            if matches!(self.heap.get(pr), HeapObj::RegExp(_)) {
                                if let Ok(PropGet::Value(ctor)) = self.get_property_or_env(pat, JsValue::from_str(self.wk.constructor)) {
                                    if ctor == JsValue::from_obj(cr) {
                                        self.sp = ret_dst;
                                        self.ensure_stack(self.sp + 1);
                                        self.stack[self.sp] = pat;
                                        self.sp += 1;
                                        return CallOutcome::Returned;
                                    }
                                }
                            }
                        }
                    }
                }

                // Handle B_ITER_NEXT with slow-path getter/Proxy support for Array iterators
                if id == B_ITER_NEXT {
                    return self.invoke_builtin_iter_next(this_val, ret_dst);
                }

                // Handle callback-taking Array.prototype methods non-reentrantly
                if matches!(
                    id,
                    B_ARRAY_MAP
                        | B_ARRAY_FILTER
                        | B_ARRAY_REDUCE
                        | B_ARRAY_FOR_EACH
                        | B_ARRAY_SOME
                        | B_ARRAY_EVERY
                        | B_ARRAY_FIND
                        | B_ARRAY_FIND_INDEX
                ) {
                    return self.start_array_callback(id, this_val, arg_start, arg_count, ret_dst);
                }

                // Leaf native builtin
                self.arg_scratch.clear();
                self.arg_scratch.extend_from_slice(&self.stack[arg_start..arg_start + arg_count]);
                let args = core::mem::take(&mut self.arg_scratch);
                let res = call_leaf_builtin(
                    id,
                    this_val,
                    &args,
                    &mut self.heap,
                    &mut self.strings,
                    &mut self.symbols,
                    &self.wk,
                    &self.realm,
                );
                self.arg_scratch = args;
                match res {
                    Ok(v) => {
                        let final_v = if invoke_type == INVOKE_CONSTRUCT {
                            match id {
                                B_NUMBER_CTOR => JsValue::from_obj(self.heap.alloc(HeapObj::Object(
                                    JsObject::new_boxed(Some(self.realm.number_proto), v),
                                ))),
                                B_STRING_CTOR => {
                                    if !self.arg_scratch.is_empty() && self.arg_scratch[0].is_sym() {
                                        let err = make_error_obj(
                                            &mut self.heap, &mut self.strings, &self.wk,
                                            self.realm.type_error_proto, "TypeError",
                                            "Cannot convert a Symbol value to a string",
                                        );
                                        return CallOutcome::Throw(err);
                                    }
                                    let mut obj = JsObject::new_boxed(Some(self.realm.string_proto), v);
                                    if v.is_str() {
                                        let units = self.strings.get(v.as_str_unchecked()).to_utf16();
                                        let len = units.len();
                                        for (i, &u) in units.iter().enumerate() {
                                            let k = PropKey::Str(self.strings.intern_str(&i.to_string()));
                                            let ch = self.strings.intern_utf16(&[u]);
                                            prop_list_define(&mut obj.props, k, PropDesc {
                                                kind: PropKind::Data { value: JsValue::from_str(ch), writable: false },
                                                enumerable: true,
                                                configurable: false,
                                            });
                                        }
                                        prop_list_define(&mut obj.props, PropKey::Str(self.wk.length), PropDesc {
                                            kind: PropKind::Data { value: JsValue::from_number(len as f64), writable: false },
                                            enumerable: false,
                                            configurable: false,
                                        });
                                    }
                                    JsValue::from_obj(self.heap.alloc(HeapObj::Object(obj)))
                                }
                                B_BOOLEAN_CTOR => JsValue::from_obj(self.heap.alloc(HeapObj::Object(
                                    JsObject::new_boxed(Some(self.realm.boolean_proto), v),
                                ))),
                                _ => v,
                            }
                        } else if id == B_DATE_CTOR {
                            JsValue::from_str(self.strings.intern_str("Thu Jan 01 1970 00:00:00 GMT+0000"))
                        } else {
                            v
                        };
                        self.sp = ret_dst;
                        self.ensure_stack(self.sp + 1);
                        self.stack[self.sp] = final_v;
                        self.sp += 1;
                        CallOutcome::Returned
                    }
                    Err(err) => CallOutcome::Throw(err),
                }
    }

    fn alloc_promise(&mut self, state: u8, result: JsValue) -> GcRef {
        self.heap.alloc(HeapObj::Promise(JsPromise {
            state,
            result,
            reactions: Vec::new(),
            proto: Some(self.realm.promise_proto),
            props: None,
        }))
    }

    fn settle_promise(&mut self, promise_ref: GcRef, is_reject: bool, value: JsValue) {
        // If resolving with another Promise, chain onto it!
        if !is_reject {
            if let Some(vr) = value.as_obj() {
                if vr == promise_ref {
                    let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Chaining cycle detected for promise");
                    self.settle_promise(promise_ref, true, err);
                    return;
                }
                if matches!(self.heap.get(vr), HeapObj::Promise(_)) {
                    self.attach_promise_reaction(
                        vr,
                        PromiseReaction::Then {
                            target_promise: promise_ref,
                            on_fulfilled: None,
                            on_rejected: None,
                        },
                    );
                    return;
                }
                // Check for custom thenable (`typeof value.then === 'function'`, including getters & Proxies!)
                let k_then = self.strings.intern_str("then");
                match self.get_property_or_env(value, JsValue::from_str(k_then)) {
                    Ok(PropGet::Value(then_val)) => {
                        if let Some(then_fn) = then_val.as_obj() {
                            if self.is_callable_ref(then_fn) {
                                self.microtasks.push_back(Microtask {
                                    reaction: PromiseReaction::ResolveThenable {
                                        target_promise: promise_ref,
                                        thenable: vr,
                                        then_fn,
                                    },
                                    is_rejected: false,
                                    value: JsValue::UNDEFINED,
                                });
                                return;
                            }
                        }
                    }
                    Ok(PropGet::Getter(getter, recv)) => {
                        let saved_sp = self.sp;
                        let stg = SettleThenGetterCont {
                            promise_ref,
                            thenable: vr,
                            saved_sp,
                            caller_prog_id: self.prog_id,
                            caller_pc: self.pc,
                            caller_scope: self.scope,
                            caller_arg_base: self.arg_base,
                            caller_arg_count: self.arg_count,
                            caller_is_top_level: self.is_top_level,
                            caller_is_eval: self.is_eval,
                            caller_this_val: self.this_val,
                            caller_callee: self.callee,
                            caller_invoke_type: self.invoke_type,
                            caller_strict: self.strict,
                            caller_try_base: self.try_base,
                        };
                        self.ensure_stack(saved_sp + 2);
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(JsValue::from_obj(getter), recv, saved_sp, 0, saved_sp, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::SettleThenGetter(stg));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                                return;
                            }
                            CallOutcome::Returned => {
                                let then_val = self.stack[saved_sp];
                                self.sp = saved_sp;
                                if let Some(then_fn) = then_val.as_obj() {
                                    if self.is_callable_ref(then_fn) {
                                        self.microtasks.push_back(Microtask {
                                            reaction: PromiseReaction::ResolveThenable {
                                                target_promise: promise_ref,
                                                thenable: vr,
                                                then_fn,
                                            },
                                            is_rejected: false,
                                            value: JsValue::UNDEFINED,
                                        });
                                        return;
                                    }
                                }
                            }
                            CallOutcome::Throw(err) => {
                                self.sp = saved_sp;
                                self.settle_promise_direct(promise_ref, true, err);
                                return;
                            }
                            _ => {}
                        }
                    }
                    Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
                        let saved_sp = self.sp;
                        let stg = SettleThenGetterCont {
                            promise_ref,
                            thenable: vr,
                            saved_sp,
                            caller_prog_id: self.prog_id,
                            caller_pc: self.pc,
                            caller_scope: self.scope,
                            caller_arg_base: self.arg_base,
                            caller_arg_count: self.arg_count,
                            caller_is_top_level: self.is_top_level,
                            caller_is_eval: self.is_eval,
                            caller_this_val: self.this_val,
                            caller_callee: self.callee,
                            caller_invoke_type: self.invoke_type,
                            caller_strict: self.strict,
                            caller_try_base: self.try_base,
                        };
                        self.ensure_stack(saved_sp + 4);
                        self.stack[saved_sp] = JsValue::from_obj(target);
                        self.stack[saved_sp + 1] = key;
                        self.stack[saved_sp + 2] = receiver;
                        self.sp = saved_sp + 3;
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), saved_sp, 3, saved_sp, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::SettleThenGetter(stg));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                                return;
                            }
                            CallOutcome::Returned => {
                                let then_val = self.stack[saved_sp];
                                self.sp = saved_sp;
                                if let Some(then_fn) = then_val.as_obj() {
                                    if self.is_callable_ref(then_fn) {
                                        self.microtasks.push_back(Microtask {
                                            reaction: PromiseReaction::ResolveThenable {
                                                target_promise: promise_ref,
                                                thenable: vr,
                                                then_fn,
                                            },
                                            is_rejected: false,
                                            value: JsValue::UNDEFINED,
                                        });
                                        return;
                                    }
                                }
                            }
                            CallOutcome::Throw(err) => {
                                self.sp = saved_sp;
                                self.settle_promise_direct(promise_ref, true, err);
                                return;
                            }
                            _ => {}
                        }
                    }
                    Err(err) => {
                        self.settle_promise_direct(promise_ref, true, err);
                        return;
                    }
                    _ => {}
                }
            }
        }
        self.settle_promise_direct(promise_ref, is_reject, value);
    }

    fn settle_promise_direct(&mut self, promise_ref: GcRef, is_reject: bool, value: JsValue) {
        let reactions = match self.heap.get_mut(promise_ref) {
            HeapObj::Promise(p) => {
                if p.state != PROMISE_PENDING {
                    return;
                }
                p.state = if is_reject { PROMISE_REJECTED } else { PROMISE_FULFILLED };
                p.result = value;
                core::mem::take(&mut p.reactions)
            }
            _ => return,
        };
        for reaction in reactions {
            self.microtasks.push_back(Microtask {
                reaction,
                is_rejected: is_reject,
                value,
            });
        }
    }

    fn attach_promise_reaction(&mut self, promise_ref: GcRef, reaction: PromiseReaction) {
        let settled = match self.heap.get_mut(promise_ref) {
            HeapObj::Promise(p) => {
                if p.state == PROMISE_PENDING {
                    p.reactions.push(reaction);
                    None
                } else {
                    Some((p.state == PROMISE_REJECTED, p.result))
                }
            }
            _ => None,
        };
        if let Some((is_rejected, value)) = settled {
            self.microtasks.push_back(Microtask {
                reaction,
                is_rejected,
                value,
            });
        }
    }

    fn handle_promise_builtin(
        &mut self,
        id: u16,
        this_val: JsValue,
        arg_start: usize,
        arg_count: usize,
        ret_dst: usize,
    ) -> CallOutcome {
        let arg = |vm: &Vm, i: usize| {
            if i < arg_count { vm.stack[arg_start + i] } else { JsValue::UNDEFINED }
        };
        match id {
            B_PROMISE_RESOLVE => {
                let v = arg(self, 0);
                let out = if v.as_obj().map_or(false, |r| matches!(self.heap.get(r), HeapObj::Promise(_))) {
                    v
                } else {
                    JsValue::from_obj(self.alloc_promise(PROMISE_FULFILLED, v))
                };
                self.sp = ret_dst;
                self.stack[self.sp] = out;
                self.sp += 1;
                CallOutcome::Returned
            }
            B_PROMISE_REJECT => {
                let reason = arg(self, 0);
                let p = self.alloc_promise(PROMISE_REJECTED, reason);
                self.sp = ret_dst;
                self.stack[self.sp] = JsValue::from_obj(p);
                self.sp += 1;
                CallOutcome::Returned
            }
            B_PROMISE_WITH_RESOLVERS => {
                let p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                let res_fn = self.heap.alloc(HeapObj::PromiseResolver(JsPromiseResolver {
                    promise: p,
                    is_reject: false,
                    proto: Some(self.realm.function_proto),
                }));
                let rej_fn = self.heap.alloc(HeapObj::PromiseResolver(JsPromiseResolver {
                    promise: p,
                    is_reject: true,
                    proto: Some(self.realm.function_proto),
                }));
                let mut obj = JsObject::new(Some(self.realm.object_proto));
                let k_p = self.strings.intern_str("promise");
                let k_res = self.strings.intern_str("resolve");
                let k_rej = self.strings.intern_str("reject");
                prop_list_define(&mut obj.props, PropKey::Str(k_p), PropDesc::data(JsValue::from_obj(p)));
                prop_list_define(&mut obj.props, PropKey::Str(k_res), PropDesc::data(JsValue::from_obj(res_fn)));
                prop_list_define(&mut obj.props, PropKey::Str(k_rej), PropDesc::data(JsValue::from_obj(rej_fn)));
                let or = self.heap.alloc(HeapObj::Object(obj));
                self.sp = ret_dst;
                self.stack[self.sp] = JsValue::from_obj(or);
                self.sp += 1;
                CallOutcome::Returned
            }
            B_PROMISE_CTOR => {
                let executor = arg(self, 0);
                if !executor.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                    return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Promise resolver is not a function"));
                }
                let override_proto = self.pending_new_target
                    .take()
                    .and_then(|v| v.as_obj())
                    .or_else(|| self.new_target.as_obj())
                    .or_else(|| {
                        self.heap
                            .env_resolve_opt(self.scope, self.wk.special_new_target)
                            .and_then(|(er, slot)| self.heap.get_env(er).get_slot(slot).as_obj())
                    })
                    .and_then(|nt| {
                        self.lookup_proto_prop(Some(nt), PropKey::Str(self.wk.prototype))
                            .and_then(|d| match d.kind {
                                PropKind::Data { value, .. } => value.as_obj(),
                                _ => None,
                            })
                    });
                let p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                if let Some(op) = override_proto {
                    if let HeapObj::Promise(pr) = self.heap.get_mut(p) {
                        pr.proto = Some(op);
                    }
                }
                let res_fn = self.heap.alloc(HeapObj::PromiseResolver(JsPromiseResolver {
                    promise: p,
                    is_reject: false,
                    proto: Some(self.realm.function_proto),
                }));
                let rej_fn = self.heap.alloc(HeapObj::PromiseResolver(JsPromiseResolver {
                    promise: p,
                    is_reject: true,
                    proto: Some(self.realm.function_proto),
                }));
                // Invoke executor(resolve, reject) synchronously; result of `new Promise(...)` is `p`!
                // Place `p` at `ret_dst`, run executor at `ret_dst + 1` with `restore_sp = ret_dst + 1`!
                self.ensure_stack(ret_dst + 5);
                self.stack[ret_dst] = JsValue::from_obj(p);
                let ex_arg_start = ret_dst + 1;
                self.stack[ex_arg_start] = JsValue::from_obj(res_fn);
                self.stack[ex_arg_start + 1] = JsValue::from_obj(rej_fn);
                self.sp = ex_arg_start + 2;
                let before_frames = self.frames.len();
                match self.invoke_callable(executor, JsValue::UNDEFINED, ex_arg_start, 2, ex_arg_start, INVOKE_APPLY, false) {
                    CallOutcome::EnteredFrame => {
                        if let Some(f) = self.frames.get_mut(before_frames) {
                            f.restore_sp = ret_dst + 1;
                            f.kind = FrameType::PromiseExecutor(p);
                        }
                        CallOutcome::EnteredFrame
                    }
                    CallOutcome::Returned => {
                        self.sp = ret_dst + 1;
                        CallOutcome::Returned
                    }
                    CallOutcome::Throw(err) => {
                        self.settle_promise(p, true, err);
                        self.sp = ret_dst + 1;
                        CallOutcome::Returned
                    }
                    other => other,
                }
            }
            B_PROMISE_THEN | B_PROMISE_CATCH | B_PROMISE_FINALLY => {
                let Some(pr) = this_val.as_obj() else {
                    return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Promise.prototype.then called on incompatible receiver"));
                };
                if !matches!(self.heap.get(pr), HeapObj::Promise(_)) {
                    return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Promise.prototype.then called on incompatible receiver"));
                }
                let (on_fulfilled, on_rejected) = match id {
                    B_PROMISE_CATCH => (None, arg(self, 0).as_obj()),
                    B_PROMISE_FINALLY => {
                        let f = arg(self, 0).as_obj();
                        (f, f)
                    }
                    _ => (arg(self, 0).as_obj(), arg(self, 1).as_obj()),
                };
                let target_promise = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                self.attach_promise_reaction(
                    pr,
                    PromiseReaction::Then {
                        target_promise,
                        on_fulfilled,
                        on_rejected,
                    },
                );
                self.sp = ret_dst;
                self.stack[self.sp] = JsValue::from_obj(target_promise);
                self.sp += 1;
                CallOutcome::Returned
            }
            B_PROMISE_ALL | B_PROMISE_ALL_SETTLED | B_PROMISE_RACE | B_PROMISE_ANY => {
                let iter_arg = arg(self, 0);
                let items = self.collect_sync_iterable(iter_arg);
                let items = match items {
                    Ok(v) => v,
                    Err(err) => {
                        let p = self.alloc_promise(PROMISE_REJECTED, err);
                        self.sp = ret_dst;
                        self.stack[self.sp] = JsValue::from_obj(p);
                        self.sp += 1;
                        return CallOutcome::Returned;
                    }
                };
                let target_promise = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                let kind = match id {
                    B_PROMISE_ALL => COMB_ALL,
                    B_PROMISE_ALL_SETTLED => COMB_ALL_SETTLED,
                    B_PROMISE_RACE => COMB_RACE,
                    _ => COMB_ANY,
                };
                if items.is_empty() {
                    match kind {
                        COMB_ALL | COMB_ALL_SETTLED => {
                            let arr = self.heap.alloc(HeapObj::Array(JsArray::new(Some(self.realm.array_proto))));
                            self.settle_promise(target_promise, false, JsValue::from_obj(arr));
                        }
                        COMB_ANY => {
                            let err = self.make_aggregate_error(Vec::new(), "All promises were rejected");
                            self.settle_promise(target_promise, true, err);
                        }
                        _ => {} // Promise.race([]) stays pending forever
                    }
                } else {
                    let count = items.len();
                    let combinator = self.heap.alloc(HeapObj::PromiseCombinator(JsPromiseCombinator {
                        kind,
                        target_promise,
                        results: vec![JsValue::UNDEFINED; count],
                        remaining: count,
                        settled: false,
                    }));
                    for (idx, item) in items.into_iter().enumerate() {
                        let item_p = if let Some(r) = item.as_obj() {
                            if matches!(self.heap.get(r), HeapObj::Promise(_)) {
                                r
                            } else {
                                let p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                                self.settle_promise(p, false, item);
                                p
                            }
                        } else {
                            self.alloc_promise(PROMISE_FULFILLED, item)
                        };
                        self.attach_promise_reaction(item_p, PromiseReaction::Combinator { combinator, index: idx });
                    }
                }
                self.sp = ret_dst;
                self.stack[self.sp] = JsValue::from_obj(target_promise);
                self.sp += 1;
                CallOutcome::Returned
            }
            _ => CallOutcome::Returned,
        }
    }

    /// Drain all queued Promise / async-await microtasks up to `fuel` instructions.
    pub fn drain_microtasks(&mut self, mut fuel: u32) -> StepResult {
        if self.active_microtask_running {
            match self.step(fuel) {
                StepResult::Done(v) => {
                    self.active_microtask_running = false;
                    if let Some(tp) = self.active_microtask_target.take() {
                        let rv = if self.sp > 0 { self.stack[0] } else { v };
                        self.settle_promise(tp, false, rv);
                    }
                }
                StepResult::Thrown(err) => {
                    self.active_microtask_running = false;
                    if let Some(tp) = self.active_microtask_target.take() {
                        self.settle_promise(tp, true, err);
                    } else {
                        self.last_error = err;
                        return StepResult::Thrown(err);
                    }
                }
                other => return other,
            }
        }
        while let Some(mt) = self.microtasks.pop_front() {
            match mt.reaction {
                PromiseReaction::Then { target_promise, on_fulfilled, on_rejected } => {
                    let handler = if mt.is_rejected { on_rejected } else { on_fulfilled };
                    if let Some(h_ref) = handler {
                        // Execute `handler(mt.value)` in a clean top-level frame
                        self.sp = 0;
                        self.frames.clear();
                        self.try_frames.clear();
                        self.is_top_level = true;
                        self.is_eval = false;
                        self.ensure_stack(4);
                        self.stack[0] = mt.value;
                        self.sp = 1;
                        self.pc = usize::MAX;
                        match self.invoke_callable(JsValue::from_obj(h_ref), JsValue::UNDEFINED, 0, 1, 0, INVOKE_APPLY, false) {
                            CallOutcome::Returned => {
                                let res = self.stack[0];
                                self.settle_promise(target_promise, false, res);
                            }
                            CallOutcome::Throw(err) => {
                                self.settle_promise(target_promise, true, err);
                            }
                            CallOutcome::EnteredFrame => {
                                if let Some(f) = self.frames.last_mut() {
                                    f.is_top_level = true;
                                }
                                self.active_microtask_running = true;
                                self.active_microtask_target = Some(target_promise);
                                match self.step(fuel) {
                                    StepResult::Done(v) => {
                                        self.active_microtask_running = false;
                                        self.active_microtask_target = None;
                                        let rv = if self.sp > 0 { self.stack[0] } else { v };
                                        self.settle_promise(target_promise, false, rv);
                                    }
                                    StepResult::Thrown(err) => {
                                        self.active_microtask_running = false;
                                        self.active_microtask_target = None;
                                        self.settle_promise(target_promise, true, err);
                                    }
                                    other => return other,
                                }
                            }
                            CallOutcome::HostCall(id) => {
                                self.active_microtask_running = true;
                                self.active_microtask_target = Some(target_promise);
                                return StepResult::HostCall(id);
                            }
                            CallOutcome::CompileRequest => {
                                self.active_microtask_running = true;
                                self.active_microtask_target = Some(target_promise);
                                return StepResult::CompileRequest;
                            }
                        }
                    } else {
                        self.settle_promise(target_promise, mt.is_rejected, mt.value);
                    }
                }
                PromiseReaction::ResolveThenable { target_promise, thenable, then_fn } => {
                    let res_fn = self.heap.alloc(HeapObj::PromiseResolver(JsPromiseResolver {
                        promise: target_promise,
                        is_reject: false,
                        proto: Some(self.realm.function_proto),
                    }));
                    let rej_fn = self.heap.alloc(HeapObj::PromiseResolver(JsPromiseResolver {
                        promise: target_promise,
                        is_reject: true,
                        proto: Some(self.realm.function_proto),
                    }));
                    self.sp = 0;
                    self.frames.clear();
                    self.try_frames.clear();
                    self.is_top_level = true;
                    self.is_eval = false;
                    self.ensure_stack(4);
                    self.stack[0] = JsValue::from_obj(res_fn);
                    self.stack[1] = JsValue::from_obj(rej_fn);
                    self.sp = 2;
                    self.pc = usize::MAX;
                    match self.invoke_callable(JsValue::from_obj(then_fn), JsValue::from_obj(thenable), 0, 2, 0, INVOKE_APPLY, false) {
                        CallOutcome::Returned => {}
                        CallOutcome::Throw(err) => self.settle_promise(target_promise, true, err),
                        CallOutcome::EnteredFrame => {
                            if let Some(f) = self.frames.last_mut() {
                                f.is_top_level = true;
                            }
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            match self.step(fuel) {
                                StepResult::Done(_) => {
                                    self.active_microtask_running = false;
                                }
                                StepResult::Thrown(err) => {
                                    self.active_microtask_running = false;
                                    self.settle_promise(target_promise, true, err);
                                }
                                other => return other,
                            }
                        }
                        CallOutcome::HostCall(id) => {
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            return StepResult::HostCall(id);
                        }
                        CallOutcome::CompileRequest => {
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            return StepResult::CompileRequest;
                        }
                    }
                }
                PromiseReaction::Combinator { combinator, index } => {
                    let (kind, target_promise, settled) = match self.heap.get(combinator) {
                        HeapObj::PromiseCombinator(c) => (c.kind, c.target_promise, c.settled),
                        _ => continue,
                    };
                    if settled { continue; }
                    match kind {
                        COMB_RACE => {
                            if let HeapObj::PromiseCombinator(c) = self.heap.get_mut(combinator) {
                                c.settled = true;
                            }
                            self.settle_promise(target_promise, mt.is_rejected, mt.value);
                        }
                        COMB_ALL => {
                            if mt.is_rejected {
                                if let HeapObj::PromiseCombinator(c) = self.heap.get_mut(combinator) {
                                    c.settled = true;
                                }
                                self.settle_promise(target_promise, true, mt.value);
                            } else {
                                let finished = if let HeapObj::PromiseCombinator(c) = self.heap.get_mut(combinator) {
                                    if index < c.results.len() { c.results[index] = mt.value; }
                                    c.remaining = c.remaining.saturating_sub(1);
                                    if c.remaining == 0 {
                                        c.settled = true;
                                        Some(core::mem::take(&mut c.results))
                                    } else { None }
                                } else { None };
                                if let Some(vals) = finished {
                                    let arr = self.heap.alloc(HeapObj::Array(JsArray::from_vec(vals, Some(self.realm.array_proto))));
                                    self.settle_promise(target_promise, false, JsValue::from_obj(arr));
                                }
                            }
                        }
                        COMB_ALL_SETTLED => {
                            let mut entry = JsObject::new(Some(self.realm.object_proto));
                            let k_status = self.strings.intern_str("status");
                            if mt.is_rejected {
                                let v_rej = self.strings.intern_str("rejected");
                                let k_reason = self.strings.intern_str("reason");
                                prop_list_define(&mut entry.props, PropKey::Str(k_status), PropDesc::data(JsValue::from_str(v_rej)));
                                prop_list_define(&mut entry.props, PropKey::Str(k_reason), PropDesc::data(mt.value));
                            } else {
                                let v_ful = self.strings.intern_str("fulfilled");
                                prop_list_define(&mut entry.props, PropKey::Str(k_status), PropDesc::data(JsValue::from_str(v_ful)));
                                prop_list_define(&mut entry.props, PropKey::Str(self.wk.value), PropDesc::data(mt.value));
                            }
                            let entry_ref = self.heap.alloc(HeapObj::Object(entry));
                            let finished = if let HeapObj::PromiseCombinator(c) = self.heap.get_mut(combinator) {
                                if index < c.results.len() { c.results[index] = JsValue::from_obj(entry_ref); }
                                c.remaining = c.remaining.saturating_sub(1);
                                if c.remaining == 0 {
                                    c.settled = true;
                                    Some(core::mem::take(&mut c.results))
                                } else { None }
                            } else { None };
                            if let Some(vals) = finished {
                                let arr = self.heap.alloc(HeapObj::Array(JsArray::from_vec(vals, Some(self.realm.array_proto))));
                                self.settle_promise(target_promise, false, JsValue::from_obj(arr));
                            }
                        }
                        COMB_ANY => {
                            if !mt.is_rejected {
                                if let HeapObj::PromiseCombinator(c) = self.heap.get_mut(combinator) {
                                    c.settled = true;
                                }
                                self.settle_promise(target_promise, false, mt.value);
                            } else {
                                let finished = if let HeapObj::PromiseCombinator(c) = self.heap.get_mut(combinator) {
                                    if index < c.results.len() { c.results[index] = mt.value; }
                                    c.remaining = c.remaining.saturating_sub(1);
                                    if c.remaining == 0 {
                                        c.settled = true;
                                        Some(core::mem::take(&mut c.results))
                                    } else { None }
                                } else { None };
                                if let Some(errs) = finished {
                                    let err = self.make_aggregate_error(errs, "All promises were rejected");
                                    self.settle_promise(target_promise, true, err);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                PromiseReaction::ResumeAsync { gen_ref } => {
                    self.sp = 0;
                    self.frames.clear();
                    self.try_frames.clear();
                    self.gen_callers.clear();
                    self.pc = usize::MAX;
                    match self.resume_generator(JsValue::from_obj(gen_ref), GEN_RESUME_NEXT, mt.value, 0, false) {
                        CallOutcome::EnteredFrame => {
                            if mt.is_rejected {
                                self.sp -= 1;
                                if self.try_frames.last().map_or(false, |tf| tf.awaiting_disposal) {
                                    if let Some(tf) = self.try_frames.last_mut() {
                                        tf.awaiting_disposal = false;
                                    }
                                    self.record_disposal_error(mt.value);
                                } else if !self.throw_value(mt.value) {
                                    self.last_error = mt.value;
                                    return StepResult::Thrown(mt.value);
                                } else if self.pc == usize::MAX {
                                    continue;
                                }
                            } else if self.try_frames.last().map_or(false, |tf| tf.awaiting_disposal) {
                                self.sp -= 1;
                                if let Some(tf) = self.try_frames.last_mut() {
                                    tf.awaiting_disposal = false;
                                }
                            }
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            match self.step(fuel) {
                                StepResult::Done(_) => {
                                    self.active_microtask_running = false;
                                }
                                StepResult::Thrown(err) => {
                                    self.active_microtask_running = false;
                                    self.last_error = err;
                                    return StepResult::Thrown(err);
                                }
                                other => return other,
                            }
                        }
                        CallOutcome::Returned => {}
                        CallOutcome::Throw(err) => {
                            self.last_error = err;
                            return StepResult::Thrown(err);
                        }
                        CallOutcome::HostCall(id) => {
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            return StepResult::HostCall(id);
                        }
                        CallOutcome::CompileRequest => {
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            return StepResult::CompileRequest;
                        }
                    }
                }
                PromiseReaction::AsyncFromSyncWrap { result_p, done } => {
                    if mt.is_rejected {
                        self.settle_promise(result_p, true, mt.value);
                    } else {
                        let iter_res = self.make_iter_result(mt.value, done);
                        self.settle_promise(result_p, false, iter_res);
                    }
                }
                PromiseReaction::AsyncGenDrain { gen_ref } => {
                    let next_req = match self.heap.get_mut(gen_ref) {
                        HeapObj::Generator(g) if g.is_async_gen && g.async_promise.is_none() && !g.async_queue.is_empty() => {
                            let req = g.async_queue.remove(0);
                            Some((g.state, req))
                        }
                        _ => None,
                    };
                    let Some((gstate, (rk, av, step_p))) = next_req else { continue; };
                    if gstate == GEN_COMPLETED {
                        if rk == GEN_RESUME_THROW {
                            self.settle_promise(step_p, true, av);
                        } else {
                            let v = if rk == GEN_RESUME_RETURN { av } else { JsValue::UNDEFINED };
                            let res = self.make_iter_result(v, true);
                            self.settle_promise(step_p, false, res);
                        }
                        self.enqueue_async_gen_drain_if_needed(gen_ref);
                        continue;
                    }
                    if gstate == GEN_SUSPENDED_START && (rk == GEN_RESUME_THROW || rk == GEN_RESUME_RETURN) {
                        if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
                            g.state = GEN_COMPLETED;
                        }
                        if rk == GEN_RESUME_THROW {
                            self.settle_promise(step_p, true, av);
                        } else {
                            let res = self.make_iter_result(av, true);
                            self.settle_promise(step_p, false, res);
                        }
                        self.enqueue_async_gen_drain_if_needed(gen_ref);
                        continue;
                    }
                    if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
                        g.async_promise = Some(step_p);
                    }
                    self.sp = 0;
                    self.frames.clear();
                    self.try_frames.clear();
                    self.gen_callers.clear();
                    self.pc = usize::MAX;
                    match self.resume_generator(JsValue::from_obj(gen_ref), rk, av, 0, false) {
                        CallOutcome::EnteredFrame => {
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            match self.step(fuel) {
                                StepResult::Done(_) => {
                                    self.active_microtask_running = false;
                                }
                                StepResult::Thrown(err) => {
                                    self.active_microtask_running = false;
                                    self.last_error = err;
                                    return StepResult::Thrown(err);
                                }
                                other => return other,
                            }
                        }
                        CallOutcome::Returned => {}
                        CallOutcome::Throw(err) => {
                            self.last_error = err;
                            return StepResult::Thrown(err);
                        }
                        CallOutcome::HostCall(id) => {
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            return StepResult::HostCall(id);
                        }
                        CallOutcome::CompileRequest => {
                            self.active_microtask_running = true;
                            self.active_microtask_target = None;
                            return StepResult::CompileRequest;
                        }
                    }
                }
            }
            if fuel > 1000 { fuel -= 1; }
        }
        StepResult::Done(self.last_result)
    }

    fn collect_sync_iterable(&mut self, val: JsValue) -> Result<Vec<JsValue>, JsValue> {
        if let Some(sr) = val.as_str() {
            let s = self.strings.get(sr).to_rust_string();
            let mut out = Vec::new();
            for ch in s.chars() {
                let mut buf = [0u8; 4];
                let cs = ch.encode_utf8(&mut buf);
                out.push(JsValue::from_str(self.strings.intern_str(cs)));
            }
            return Ok(out);
        }
        let Some(r) = val.as_obj() else {
            return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Value is not iterable"));
        };
        match self.heap.get(r) {
            HeapObj::Array(a) => Ok(a.elements.iter().map(|&v| if v.is_empty() { JsValue::UNDEFINED } else { v }).collect()),
            HeapObj::Set(s) => Ok(s.entries.clone()),
            HeapObj::TypedArray(t) => {
                let len = t.effective_length(&self.heap).unwrap_or(0);
                let mut out = Vec::with_capacity(len);
                for i in 0..len {
                    out.push(self.read_typed_array(r, i));
                }
                Ok(out)
            }
            HeapObj::Object(_) => {
                if let Some(PropDesc { kind: PropKind::Data { value: lv, .. }, .. }) = self.lookup_proto_prop(Some(r), PropKey::Str(self.wk.length)) {
                    let len = value_to_f64(lv, &self.strings).max(0.0) as usize;
                    let mut out = Vec::with_capacity(len);
                    for i in 0..len {
                        let k = self.strings.intern_str(&i.to_string());
                        let v = match self.lookup_proto_prop(Some(r), PropKey::Str(k)) {
                            Some(PropDesc { kind: PropKind::Data { value, .. }, .. }) => value,
                            _ => JsValue::UNDEFINED,
                        };
                        out.push(v);
                    }
                    return Ok(out);
                }
                Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Value is not iterable"))
            }
            _ => Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Value is not iterable")),
        }
    }

    fn make_aggregate_error(&mut self, errors: Vec<JsValue>, msg: &str) -> JsValue {
        let mut obj = JsObject::new(Some(self.realm.aggregate_error_proto));
        let k_name = self.wk.name;
        let v_name = self.strings.intern_str("AggregateError");
        prop_list_define(&mut obj.props, PropKey::Str(k_name), PropDesc::data(JsValue::from_str(v_name)));
        let v_msg = self.strings.intern_str(msg);
        prop_list_define(&mut obj.props, PropKey::Str(self.wk.message), PropDesc::data(JsValue::from_str(v_msg)));
        let arr = self.heap.alloc(HeapObj::Array(JsArray::from_vec(errors, Some(self.realm.array_proto))));
        let k_errors = self.strings.intern_str("errors");
        prop_list_define(&mut obj.props, PropKey::Str(k_errors), PropDesc::data(JsValue::from_obj(arr)));
        JsValue::from_obj(self.heap.alloc(HeapObj::Object(obj)))
    }

    fn make_iter_result(&mut self, value: JsValue, done: bool) -> JsValue {
        let mut entry = JsObject::new(Some(self.realm.object_proto));
        prop_list_define(&mut entry.props, PropKey::Str(self.wk.value), PropDesc::data(value));
        prop_list_define(&mut entry.props, PropKey::Str(self.wk.done), PropDesc::data(JsValue::from_bool(done)));
        JsValue::from_obj(self.heap.alloc(HeapObj::Object(entry)))
    }

    fn enqueue_async_gen_drain_if_needed(&mut self, gen_ref: GcRef) {
        let has_queued = matches!(
            self.heap.get(gen_ref),
            HeapObj::Generator(g) if g.is_async_gen && g.async_promise.is_none() && !g.async_queue.is_empty()
        );
        if has_queued {
            self.microtasks.push_front(Microtask {
                reaction: PromiseReaction::AsyncGenDrain { gen_ref },
                is_rejected: false,
                value: JsValue::UNDEFINED,
            });
        }
    }

    fn resume_generator(&mut self, this_val: JsValue, resume_kind: u8, arg_val: JsValue, ret_dst: usize, queue_if_busy: bool) -> CallOutcome {
        let Some(gen_ref) = this_val.as_obj() else {
            return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Method Generator.prototype.next called on incompatible receiver"));
        };
        let (state, prog_id, gpc, gscope, gthis, gcallee, gstrict, gargs, gstack, gtrys, is_async_gen, has_async_p) = match self.heap.get(gen_ref) {
            HeapObj::Generator(g) => (
                g.state,
                g.prog_id,
                g.pc,
                g.scope,
                g.this_val,
                g.callee,
                g.strict,
                g.saved_args.clone(),
                g.saved_stack.clone(),
                g.saved_try_frames.clone(),
                g.is_async_gen,
                g.async_promise.is_some(),
            ),
            _ => {
                return CallOutcome::Throw(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Method Generator.prototype.next called on incompatible receiver"));
            }
        };

        if is_async_gen && queue_if_busy && (state == GEN_EXECUTING || has_async_p) {
            let step_p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
            if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
                g.async_queue.push((resume_kind, arg_val, step_p));
            }
            self.sp = ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = JsValue::from_obj(step_p);
            self.sp += 1;
            return CallOutcome::Returned;
        }
        if state == GEN_EXECUTING {
            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Generator is already running");
            if is_async_gen {
                let p = self.alloc_promise(PROMISE_REJECTED, err);
                self.sp = ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = JsValue::from_obj(p);
                self.sp += 1;
                return CallOutcome::Returned;
            }
            return CallOutcome::Throw(err);
        }
        if state == GEN_COMPLETED {
            if resume_kind == GEN_RESUME_THROW {
                if is_async_gen {
                    let p = self.alloc_promise(PROMISE_REJECTED, arg_val);
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::from_obj(p);
                    self.sp += 1;
                    return CallOutcome::Returned;
                }
                return CallOutcome::Throw(arg_val);
            }
            let v = if resume_kind == GEN_RESUME_RETURN { arg_val } else { JsValue::UNDEFINED };
            let res = self.make_iter_result(v, true);
            let out = if is_async_gen {
                JsValue::from_obj(self.alloc_promise(PROMISE_FULFILLED, res))
            } else { res };
            self.sp = ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = out;
            self.sp += 1;
            return CallOutcome::Returned;
        }
        if state == GEN_SUSPENDED_START {
            if resume_kind == GEN_RESUME_THROW {
                if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
                    g.state = GEN_COMPLETED;
                }
                if is_async_gen {
                    let p = self.alloc_promise(PROMISE_REJECTED, arg_val);
                    self.sp = ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::from_obj(p);
                    self.sp += 1;
                    return CallOutcome::Returned;
                }
                return CallOutcome::Throw(arg_val);
            }
            if resume_kind == GEN_RESUME_RETURN {
                if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
                    g.state = GEN_COMPLETED;
                }
                let res = self.make_iter_result(arg_val, true);
                let out = if is_async_gen {
                    JsValue::from_obj(self.alloc_promise(PROMISE_FULFILLED, res))
                } else { res };
                self.sp = ret_dst;
                self.ensure_stack(self.sp + 1);
                self.stack[self.sp] = out;
                self.sp += 1;
                return CallOutcome::Returned;
            }
        }
        if is_async_gen && !has_async_p {
            let step_p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
            if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
                g.async_promise = Some(step_p);
            }
        }

        // Save caller state and enter generator
        let gen_sp_base = self.sp;
        self.gen_callers.push(GenCallerFrame {
            gen_ref,
            gen_sp_base,
            gen_frame_base: self.frames.len(),
            gen_try_base: self.try_frames.len(),
            ret_dst,
            caller_prog_id: self.prog_id,
            caller_pc: self.pc,
            caller_scope: self.scope,
            caller_arg_base: self.arg_base,
            caller_arg_count: self.arg_count,
            caller_is_top_level: self.is_top_level,
            caller_is_eval: self.is_eval,
            caller_this_val: self.this_val,
            caller_callee: self.callee,
            caller_invoke_type: self.invoke_type,
            caller_strict: self.strict,
            caller_try_base: self.try_base,
            stop_at_pc: usize::MAX,
            cont_idx: None,
        });

        if let HeapObj::Generator(g) = self.heap.get_mut(gen_ref) {
            g.state = GEN_EXECUTING;
            g.pending_resume_kind = resume_kind;
            g.pending_resume_val = arg_val;
        }

        self.prog_id = prog_id;
        self.pc = gpc;
        self.scope = gscope;
        self.this_val = gthis;
        self.callee = gcallee;
        self.strict = gstrict;
        self.invoke_type = INVOKE_APPLY;
        self.is_top_level = false;
        self.is_eval = false;
        self.try_base = self.try_frames.len();

        if state == GEN_SUSPENDED_START {
            self.ensure_stack(gen_sp_base + gargs.len() + 4);
            for (i, &a) in gargs.iter().enumerate() {
                self.stack[gen_sp_base + i] = a;
            }
            self.arg_base = gen_sp_base;
            self.arg_count = gargs.len();
            self.sp = gen_sp_base + gargs.len();
        } else {
            self.ensure_stack(gen_sp_base + gstack.len() + 4);
            for (i, &v) in gstack.iter().enumerate() {
                self.stack[gen_sp_base + i] = v;
            }
            self.sp = gen_sp_base + gstack.len();
            self.stack[self.sp] = arg_val;
            self.sp += 1;
            self.arg_base = gen_sp_base;
            self.arg_count = 0;
            for mut tf in gtrys {
                tf.saved_sp += gen_sp_base;
                self.try_frames.push(tf);
            }
        }
        CallOutcome::EnteredFrame
    }

    fn start_array_callback(
        &mut self,
        id: u16,
        this_val: JsValue,
        arg_start: usize,
        arg_count: usize,
        ret_dst: usize,
    ) -> CallOutcome {
        if this_val.is_nullish() {
            return CallOutcome::Throw(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Array.prototype method called on null or undefined",
            ));
        }
        let arr_ref = if let Some(r) = this_val.as_obj() {
            r
        } else {
            let proto = if this_val.is_str() {
                self.realm.string_proto
            } else if this_val.is_number() {
                self.realm.number_proto
            } else if this_val.is_bool() {
                self.realm.boolean_proto
            } else {
                self.realm.object_proto
            };
            self.heap.alloc(HeapObj::Object(JsObject::new_boxed(Some(proto), this_val)))
        };
        let len = self.array_like_len(arr_ref);
        let cb_val = if arg_count >= 1 { self.stack[arg_start] } else { JsValue::UNDEFINED };
        let Some(cb_ref) = cb_val.as_obj() else {
            return CallOutcome::Throw(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Callback is not a function",
            ));
        };
        if !matches!(self.heap.get(cb_ref), HeapObj::Fn(_) | HeapObj::NativeFn(_) | HeapObj::BoundFn(_) | HeapObj::Proxy(_)) {
            return CallOutcome::Throw(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Callback is not a function",
            ));
        }

        let result_arr = if matches!(id, B_ARRAY_MAP | B_ARRAY_FILTER) {
            let mut arr = JsArray::new(Some(self.realm.array_proto));
            if id == B_ARRAY_MAP && len <= 100_000 {
                arr.elements.resize(len, JsValue::EMPTY);
            }
            Some(self.heap.alloc(HeapObj::Array(arr)))
        } else {
            None
        };

        let (start_idx, acc, this_arg) = if id == B_ARRAY_REDUCE {
            if arg_count >= 2 {
                (0, self.stack[arg_start + 1], JsValue::UNDEFINED)
            } else {
                let mut found = None;
                for i in 0..len {
                    if let Some(v) = self.read_array_like_elem(arr_ref, i) {
                        found = Some((i + 1, v));
                        break;
                    }
                }
                if let Some((si, first)) = found {
                    (si, first, JsValue::UNDEFINED)
                } else {
                    return CallOutcome::Throw(make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Reduce of empty array with no initial value",
                    ));
                }
            }
        } else {
            let ta = if arg_count >= 2 { self.stack[arg_start + 1] } else { JsValue::UNDEFINED };
            (0, JsValue::UNDEFINED, ta)
        };

        if start_idx >= len {
            let val = match id {
                B_ARRAY_MAP | B_ARRAY_FILTER => JsValue::from_obj(result_arr.unwrap()),
                B_ARRAY_REDUCE => acc,
                B_ARRAY_FOR_EACH | B_ARRAY_FIND => JsValue::UNDEFINED,
                B_ARRAY_SOME => JsValue::FALSE,
                B_ARRAY_EVERY => JsValue::TRUE,
                B_ARRAY_FIND_INDEX => JsValue::from_i32(-1),
                _ => JsValue::UNDEFINED,
            };
            self.sp = ret_dst;
            self.stack[self.sp] = val;
            self.sp += 1;
            return CallOutcome::Returned;
        }

        let cf = ArrayCallbackFrame {
            builtin_id: id,
            array_ref: arr_ref,
            callback: cb_ref,
            this_arg,
            index: start_idx,
            len,
            result_arr,
            acc,
            ret_dst,
            caller_pc: self.pc,
            caller_scope: self.scope,
            caller_arg_base: self.arg_base,
            caller_arg_count: self.arg_count,
            caller_is_top_level: self.is_top_level,
            caller_this_val: self.this_val,
            caller_callee: self.callee,
            caller_invoke_type: self.invoke_type,
            caller_strict: self.strict,
            caller_try_base: self.try_base,
        };
        self.dispatch_callback_iteration(cf);
        CallOutcome::EnteredFrame
    }

    #[inline]
    fn pop_names_and_flags(&mut self, sp: &mut usize) {
        *sp -= 1;
        let count = self.stack[*sp].to_i32_fast() as usize;
        self.name_scratch.clear();
        self.flag_scratch.clear();
        for _ in 0..count {
            *sp -= 2;
            let name_val = self.stack[*sp];
            let var_type = self.stack[*sp + 1].to_i32_fast();
            self.name_scratch.push(name_val.as_str_unchecked());
            let flag = match var_type {
                VAR_TYPE_LET | VAR_TYPE_CONST => SLOT_TDZ | SLOT_LEXICAL,
                VAR_TYPE_PARAMETER => SLOT_TDZ,
                VAR_TYPE_VAR => SLOT_VAR,
                VAR_TYPE_FUNCTION => SLOT_VAR | SLOT_FUNC_DECL,
                _ => 0,
            };
            self.flag_scratch.push(flag);
        }
    }

    fn is_callable_ref(&self, r: GcRef) -> bool {
        match self.heap.get(r) {
            HeapObj::Fn(_)
            | HeapObj::NativeFn(_)
            | HeapObj::BoundFn(_)
            | HeapObj::PromiseResolver(_)
            | HeapObj::AutoAccessorFn(_) => true,
            HeapObj::Proxy(p) => self.is_callable_ref(p.target),
            _ => false,
        }
    }

    pub(crate) fn is_constructor_ref(&self, r: GcRef) -> bool {
        match self.heap.get(r) {
            HeapObj::Fn(f) => matches!(f.fn_type, 3 | 4 | 9 | FN_TYPE_DERIVED_CTOR),
            HeapObj::NativeFn(nf) => is_native_constructor(nf.id),
            HeapObj::BoundFn(bf) => self.is_constructor_ref(bf.target),
            HeapObj::Proxy(p) => self.is_constructor_ref(p.target),
            _ => false,
        }
    }

    pub(crate) fn is_constructor_val(&self, v: JsValue) -> bool {
        v.as_obj().map_or(false, |r| self.is_constructor_ref(r))
    }

    fn set_function_name_for_key(&mut self, fn_ref: GcRef, key: PropKey, prefix: &str) {
        let should_set = match self.heap.get(fn_ref) {
            HeapObj::Fn(f) => !prefix.is_empty() || f.name == self.wk.empty,
            HeapObj::NativeFn(nf) => nf.id == B_DEFAULT_CLASS_CTOR && (!prefix.is_empty() || nf.name == self.wk.empty),
            _ => false,
        };
        if !should_set {
            return;
        }
        let base = match key {
            PropKey::Str(sr) => self.strings.get(sr).to_rust_string(),
            PropKey::Sym(sid) => match self.symbols.description(sid) {
                Some(dsr) => {
                    let d = self.strings.get(dsr).to_rust_string();
                    format!("[{d}]")
                }
                None => String::new(),
            },
        };
        let full = if prefix.is_empty() { base } else { format!("{prefix}{base}") };
        let name_sr = self.strings.intern_str(&full);
        match self.heap.get_mut(fn_ref) {
            HeapObj::Fn(f) => f.name = name_sr,
            HeapObj::NativeFn(nf) => nf.name = name_sr,
            _ => {}
        }
        self.heap.define_own_str_prop(
            fn_ref,
            self.wk.name,
            PropDesc::readonly(JsValue::from_str(name_sr), false, true),
        );
    }

    fn is_unscopable(&self, wo: GcRef, name: StrRef) -> bool {
        if let Some(ud) = self.lookup_proto_prop(Some(wo), PropKey::Sym(SYM_UNSCOPABLES)) {
            if let PropKind::Data { value, .. } = ud.kind {
                if let Some(ur) = value.as_obj() {
                    if let Some(bd) = self.lookup_proto_prop(Some(ur), PropKey::Str(name)) {
                        if let PropKind::Data { value: bv, .. } = bd.kind {
                            return self.is_truthy(bv);
                        }
                    }
                }
            }
        }
        false
    }

    fn finish_proxy_call_trap(
        &mut self,
        p_target: GcRef,
        h: GcRef,
        invoke_type: u8,
        this_val: JsValue,
        args_vec: Vec<JsValue>,
        eff_new_target: JsValue,
        ret_dst: usize,
        tv: JsValue,
    ) -> CallOutcome {
        if !tv.is_nullish() {
            let Some(trap_ref) = tv.as_obj().filter(|&r| self.is_callable_ref(r)) else {
                return CallOutcome::Throw(make_error_obj(
                    &mut self.heap, &mut self.strings, &self.wk,
                    self.realm.type_error_proto, "TypeError",
                    "Proxy trap is not a function",
                ));
            };
            let args_arr = self.heap.alloc(HeapObj::Array(JsArray::from_vec(
                args_vec,
                Some(self.realm.array_proto),
            )));
            // Stage trap args at `self.sp` (NOT `ret_dst`) so live operands above `ret_dst` are never clobbered!
            let stage_base = self.sp.max(ret_dst + 1);
            self.ensure_stack(stage_base + 4);
            self.stack[stage_base] = JsValue::from_obj(p_target);
            if invoke_type == INVOKE_CONSTRUCT {
                self.stack[stage_base + 1] = JsValue::from_obj(args_arr);
                self.stack[stage_base + 2] = eff_new_target;
            } else {
                self.stack[stage_base + 1] = this_val;
                self.stack[stage_base + 2] = JsValue::from_obj(args_arr);
            }
            self.sp = stage_base + 3;
            let before_flen = self.frames.len();
            let outcome = self.invoke_callable(
                JsValue::from_obj(trap_ref),
                JsValue::from_obj(h),
                stage_base,
                3,
                ret_dst,
                INVOKE_APPLY,
                false,
            );
            if invoke_type == INVOKE_CONSTRUCT {
                match outcome {
                    CallOutcome::EnteredFrame => {
                        if let Some(f) = self.frames.get_mut(before_flen) {
                            if matches!(f.kind, FrameType::Normal) {
                                f.kind = FrameType::ProxyConstructCheck;
                            }
                        }
                    }
                    CallOutcome::Returned => {
                        if !self.stack[ret_dst].is_obj() {
                            return CallOutcome::Throw(make_error_obj(
                                &mut self.heap, &mut self.strings, &self.wk,
                                self.realm.type_error_proto, "TypeError",
                                "'construct' on proxy: trap returned non-object",
                            ));
                        }
                    }
                    _ => {}
                }
            }
            return outcome;
        }
        // Trap is null/undefined -> forward directly to `p_target` with staged args
        let stage_base = self.sp.max(ret_dst + 1);
        self.ensure_stack(stage_base + args_vec.len() + 2);
        for (i, &a) in args_vec.iter().enumerate() {
            self.stack[stage_base + i] = a;
        }
        self.sp = stage_base + args_vec.len();
        if invoke_type == INVOKE_CONSTRUCT {
            self.pending_new_target = Some(eff_new_target);
        }
        self.invoke_callable(
            JsValue::from_obj(p_target),
            this_val,
            stage_base,
            args_vec.len(),
            ret_dst,
            invoke_type,
            false,
        )
    }

    fn resume_proxy_call_trap(&mut self, pc: ProxyCallTrapCont, tv: JsValue) {
        self.prog_id = pc.caller_prog_id;
        self.pc = pc.caller_pc;
        self.scope = pc.caller_scope;
        self.arg_base = pc.caller_arg_base;
        self.arg_count = pc.caller_arg_count;
        self.is_top_level = pc.caller_is_top_level;
        self.is_eval = pc.caller_is_eval;
        self.this_val = pc.caller_this_val;
        self.callee = pc.caller_callee;
        self.invoke_type = pc.caller_invoke_type;
        self.strict = pc.caller_strict;
        self.try_base = pc.caller_try_base;
        let outcome = self.finish_proxy_call_trap(
            pc.p_target, pc.handler, pc.invoke_type, pc.this_val, pc.args, pc.new_target, pc.ret_dst, tv,
        );
        if let CallOutcome::Throw(err) = outcome {
            if !self.throw_value(err) {
                self.last_error = err;
            }
        }
    }

    /// Non-reentrant ES262 `ToPrimitive` for an object at `self.stack[slot]` using
    /// `FrameType::NativeContinuation(ToPrimitiveCont)` (100% composable under nesting & Proxy traps).
    fn coerce_object_at(&mut self, slot: usize, hint_str: &str, op_pc: usize) -> CoerceOutcome {
        let orig = self.stack[slot];
        if !orig.is_obj() {
            return CoerceOutcome::Ready;
        }
        let hint_kind: u8 = if hint_str == "string" {
            2
        } else if hint_str == "number" {
            1
        } else {
            0
        };
        let tp = ToPrimitiveCont {
            orig,
            hint_kind,
            stage: TP_STAGE_GET_EXOTIC,
            slot,
            op_pc,
            saved_sp: self.sp,
            caller_prog_id: self.prog_id,
            caller_scope: self.scope,
            caller_arg_base: self.arg_base,
            caller_arg_count: self.arg_count,
            caller_is_top_level: self.is_top_level,
            caller_is_eval: self.is_eval,
            caller_this_val: self.this_val,
            caller_callee: self.callee,
            caller_invoke_type: self.invoke_type,
            caller_strict: self.strict,
            caller_try_base: self.try_base,
            then_update: None,
        };
        self.drive_to_primitive_from_step(tp, TP_STAGE_GET_EXOTIC, None)
    }

    fn restore_to_primitive_caller(&mut self, tp: &ToPrimitiveCont) {
        self.prog_id = tp.caller_prog_id;
        self.pc = tp.op_pc;
        self.scope = tp.caller_scope;
        self.arg_base = tp.caller_arg_base;
        self.arg_count = tp.caller_arg_count;
        self.is_top_level = tp.caller_is_top_level;
        self.is_eval = tp.caller_is_eval;
        self.this_val = tp.caller_this_val;
        self.callee = tp.caller_callee;
        self.invoke_type = tp.caller_invoke_type;
        self.strict = tp.caller_strict;
        self.try_base = tp.caller_try_base;
        self.sp = tp.saved_sp;
    }

    fn resume_to_primitive(&mut self, tp: ToPrimitiveCont, ret_val: JsValue) {
        self.restore_to_primitive_caller(&tp);
        let stage = tp.stage;
        match self.drive_to_primitive_from_step(tp, stage, Some(ret_val)) {
            CoerceOutcome::Ready | CoerceOutcome::Called => {}
            CoerceOutcome::Throw(err) => {
                if !self.throw_value(err) {
                    self.last_error = err;
                }
            }
            _ => {}
        }
    }

    fn drive_to_primitive_from_step(
        &mut self,
        mut tp: ToPrimitiveCont,
        mut stage: u8,
        mut pending_ret: Option<JsValue>,
    ) -> CoerceOutcome {
        let hint_str = match tp.hint_kind {
            2 => "string",
            1 => "number",
            _ => "default",
        };
        let prefer_string = tp.hint_kind == 2;
        let first_key = if prefer_string { self.wk.to_string } else { self.wk.value_of };
        let second_key = if prefer_string { self.wk.value_of } else { self.wk.to_string };

        loop {
            match stage {
                TP_STAGE_GET_EXOTIC => {
                    let exotic_val = if let Some(v) = pending_ret.take() {
                        v
                    } else {
                        match self.get_property_or_env(tp.orig, JsValue::from_sym(SYM_TO_PRIMITIVE)) {
                            Ok(PropGet::Value(v)) => v,
                            Ok(PropGet::Getter(g, recv)) => {
                                tp.stage = TP_STAGE_GET_EXOTIC;
                                match self.call_to_primitive_helper(tp.clone(), JsValue::from_obj(g), recv, &[]) {
                                    Ok(Some(v)) => v,
                                    Ok(None) => return CoerceOutcome::Called,
                                    Err(o) => return o,
                                }
                            }
                            Ok(PropGet::ProxyTrap { trap, target, handler, key, receiver }) => {
                                tp.stage = TP_STAGE_GET_EXOTIC;
                                match self.call_to_primitive_helper(
                                    tp.clone(),
                                    JsValue::from_obj(trap),
                                    JsValue::from_obj(handler),
                                    &[JsValue::from_obj(target), key, receiver],
                                ) {
                                    Ok(Some(v)) => v,
                                    Ok(None) => return CoerceOutcome::Called,
                                    Err(o) => return o,
                                }
                            }
                            Err(err) => return CoerceOutcome::Throw(err),
                            _ => JsValue::UNDEFINED,
                        }
                    };
                    if !exotic_val.is_nullish() {
                        if !exotic_val.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Symbol.toPrimitive is not a function");
                            return CoerceOutcome::Throw(err);
                        }
                        let hs = JsValue::from_str(self.strings.intern_str(hint_str));
                        tp.stage = TP_STAGE_CALL_EXOTIC;
                        match self.call_to_primitive_helper(tp.clone(), exotic_val, tp.orig, &[hs]) {
                            Ok(Some(res)) => {
                                stage = TP_STAGE_CALL_EXOTIC;
                                pending_ret = Some(res);
                                continue;
                            }
                            Ok(None) => return CoerceOutcome::Called,
                            Err(o) => return o,
                        }
                    }
                    stage = TP_STAGE_GET_FIRST;
                }
                TP_STAGE_CALL_EXOTIC => {
                    let res = pending_ret.take().unwrap_or(JsValue::UNDEFINED);
                    if !res.is_obj() {
                        if let Some(uc) = tp.then_update.take() {
                            return self.finish_update_op_with_prim(*uc, res);
                        }
                        self.stack[tp.slot] = res;
                        self.sp = tp.saved_sp;
                        return CoerceOutcome::Ready;
                    }
                    let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot convert object to primitive value");
                    return CoerceOutcome::Throw(err);
                }
                TP_STAGE_GET_FIRST | TP_STAGE_GET_SECOND => {
                    let is_first = stage == TP_STAGE_GET_FIRST;
                    let key_sr = if is_first { first_key } else { second_key };
                    let method_val = if let Some(v) = pending_ret.take() {
                        v
                    } else {
                        match self.get_property_or_env(tp.orig, JsValue::from_str(key_sr)) {
                            Ok(PropGet::Value(v)) => v,
                            Ok(PropGet::Getter(g, recv)) => {
                                tp.stage = stage;
                                match self.call_to_primitive_helper(tp.clone(), JsValue::from_obj(g), recv, &[]) {
                                    Ok(Some(v)) => v,
                                    Ok(None) => return CoerceOutcome::Called,
                                    Err(o) => return o,
                                }
                            }
                            Ok(PropGet::ProxyTrap { trap, target, handler, key, receiver }) => {
                                tp.stage = stage;
                                match self.call_to_primitive_helper(
                                    tp.clone(),
                                    JsValue::from_obj(trap),
                                    JsValue::from_obj(handler),
                                    &[JsValue::from_obj(target), key, receiver],
                                ) {
                                    Ok(Some(v)) => v,
                                    Ok(None) => return CoerceOutcome::Called,
                                    Err(o) => return o,
                                }
                            }
                            Err(err) => return CoerceOutcome::Throw(err),
                            _ => JsValue::UNDEFINED,
                        }
                    };
                    let call_stage = if is_first { TP_STAGE_CALL_FIRST } else { TP_STAGE_CALL_SECOND };
                    if let Some(mr) = method_val.as_obj() {
                        let is_default_vo = matches!(self.heap.get(mr), HeapObj::NativeFn(nf) if nf.id == B_OBJECT_PROTO_VALUE_OF);
                        if self.is_callable_ref(mr) && !is_default_vo {
                            tp.stage = call_stage;
                            match self.call_to_primitive_helper(tp.clone(), method_val, tp.orig, &[]) {
                                Ok(Some(res)) => {
                                    stage = call_stage;
                                    pending_ret = Some(res);
                                    continue;
                                }
                                Ok(None) => return CoerceOutcome::Called,
                                Err(o) => return o,
                            }
                        }
                    }
                    if is_first {
                        stage = TP_STAGE_GET_SECOND;
                    } else {
                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot convert object to primitive value");
                        return CoerceOutcome::Throw(err);
                    }
                }
                TP_STAGE_CALL_FIRST | TP_STAGE_CALL_SECOND => {
                    let res = pending_ret.take().unwrap_or(JsValue::UNDEFINED);
                    if !res.is_obj() {
                        if let Some(uc) = tp.then_update.take() {
                            return self.finish_update_op_with_prim(*uc, res);
                        }
                        self.stack[tp.slot] = res;
                        self.sp = tp.saved_sp;
                        return CoerceOutcome::Ready;
                    }
                    if stage == TP_STAGE_CALL_FIRST {
                        stage = TP_STAGE_GET_SECOND;
                    } else {
                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot convert object to primitive value");
                        return CoerceOutcome::Throw(err);
                    }
                }
                _ => {
                    let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot convert object to primitive value");
                    return CoerceOutcome::Throw(err);
                }
            }
        }
    }

    fn finish_create_class(
        &mut self,
        ctor_val: JsValue,
        ctor_parent: Option<GcRef>,
        proto_parent: Option<GcRef>,
        name_val: JsValue,
        op_pc: usize,
    ) -> GcRef {
        let resolved_cname = if let Some(sr) = name_val.as_str() {
            sr
        } else if name_val.is_sym() {
            let sid = name_val.as_sym_unchecked();
            match self.symbols.description(sid) {
                Some(dsr) => {
                    let d = self.strings.get(dsr).to_rust_string();
                    self.strings.intern_str(&format!("[{d}]"))
                }
                None => self.wk.empty,
            }
        } else if !name_val.is_undefined() && !name_val.is_null() {
            self.to_str_key(name_val)
        } else {
            self.wk.empty
        };
        let class_ref = if let Some(cr) = ctor_val.as_obj() {
            if resolved_cname != self.wk.empty {
                let should_set = match self.heap.get(cr) {
                    HeapObj::Fn(f) => f.name == self.wk.empty,
                    _ => false,
                };
                if should_set {
                    if let HeapObj::Fn(f) = self.heap.get_mut(cr) {
                        f.name = resolved_cname;
                    }
                    self.heap.define_own_str_prop(
                        cr,
                        self.wk.name,
                        PropDesc::readonly(JsValue::from_str(resolved_cname), false, true),
                    );
                }
            }
            cr
        } else {
            let cname = resolved_cname;
            let mut props = Vec::with_capacity(3);
            prop_list_define(
                &mut props,
                PropKey::Str(self.wk.length),
                PropDesc::readonly(JsValue::from_i32(0), false, true),
            );
            prop_list_define(
                &mut props,
                PropKey::Str(self.wk.name),
                PropDesc::readonly(JsValue::from_str(cname), false, true),
            );
            let cr = self.heap.alloc(HeapObj::NativeFn(crate::heap::JsNativeFn {
                id: B_DEFAULT_CLASS_CTOR,
                realm_id: self.cur_realm_id,
                name: cname,
                length: 0,
                proto: ctor_parent,
                props: Some(Box::new(props)),
            }));
            self.default_ctor_sites.push((cr, self.prog_id, op_pc));
            cr
        };
        self.heap.set_proto(class_ref, ctor_parent);

        let class_proto = self.heap.alloc(HeapObj::Object(JsObject::new(proto_parent)));
        self.heap.define_own_str_prop(
            class_proto,
            self.wk.constructor,
            PropDesc::method(JsValue::from_obj(class_ref), false),
        );
        self.heap.define_own_str_prop(
            class_ref,
            self.wk.prototype,
            PropDesc::readonly(JsValue::from_obj(class_proto), false, false),
        );
        if let HeapObj::Fn(f) = self.heap.get_mut(class_ref) {
            f.home_object = Some(class_proto);
        }
        class_ref
    }

    fn resume_call_after_get(&mut self, cag: CallAfterGetCont, method_val: JsValue) {
        self.prog_id = cag.caller_prog_id;
        self.pc = cag.next_pc;
        self.scope = cag.caller_scope;
        self.arg_base = cag.caller_arg_base;
        self.arg_count = cag.caller_arg_count;
        self.is_top_level = cag.caller_is_top_level;
        self.is_eval = cag.caller_is_eval;
        self.this_val = cag.caller_this_val;
        self.callee = cag.caller_callee;
        self.invoke_type = cag.caller_invoke_type;
        self.strict = cag.caller_strict;
        self.try_base = cag.caller_try_base;
        self.sp = cag.ret_dst + 1;
        if cag.fallback_sync_iter && method_val.is_nullish() {
            let mut next_cag = cag;
            next_cag.fallback_sync_iter = false;
            match self.get_property_or_env(next_cag.receiver, JsValue::from_sym(SYM_ITERATOR)) {
                Ok(PropGet::Value(v)) => {
                    self.resume_call_after_get(next_cag, v);
                }
                Ok(PropGet::Getter(getter, recv)) => {
                    let arg_start = self.sp;
                    self.ensure_stack(arg_start + 2);
                    let saved_flen = self.frames.len();
                    let saved_glen = self.gen_callers.len();
                    match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, 0, arg_start, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame => {
                            let cidx = self.continuations.len();
                            self.continuations.push(NativeContinuation::CallAfterGet(next_cag));
                            self.attach_continuation(saved_flen, saved_glen, cidx);
                        }
                        CallOutcome::Returned => {
                            let v = self.stack[arg_start];
                            self.resume_call_after_get(next_cag, v);
                        }
                        CallOutcome::Throw(err) => {
                            if !self.throw_value(err) { self.last_error = err; }
                        }
                        _ => {}
                    }
                }
                Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
                    let arg_start = self.sp;
                    self.ensure_stack(arg_start + 4);
                    self.stack[arg_start] = JsValue::from_obj(target);
                    self.stack[arg_start + 1] = key;
                    self.stack[arg_start + 2] = receiver;
                    self.sp = arg_start + 3;
                    let saved_flen = self.frames.len();
                    let saved_glen = self.gen_callers.len();
                    match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, arg_start, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame => {
                            let cidx = self.continuations.len();
                            self.continuations.push(NativeContinuation::CallAfterGet(next_cag));
                            self.attach_continuation(saved_flen, saved_glen, cidx);
                        }
                        CallOutcome::Returned => {
                            let v = self.stack[arg_start];
                            self.resume_call_after_get(next_cag, v);
                        }
                        CallOutcome::Throw(err) => {
                            if !self.throw_value(err) { self.last_error = err; }
                        }
                        _ => {}
                    }
                }
                Err(err) => {
                    if !self.throw_value(err) { self.last_error = err; }
                }
                _ => {
                    self.resume_call_after_get(next_cag, JsValue::UNDEFINED);
                }
            }
            return;
        }
        if method_val.is_nullish() || !method_val.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
            let msg = match cag.err_kind {
                1 => "Value is not async iterable",
                2 => "Iterator next is not a function",
                _ => "Value is not iterable",
            };
            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", msg);
            if !self.throw_value(err) { self.last_error = err; }
            return;
        }
        if let Some(wr) = cag.cache_wrapper {
            if let HeapObj::Iterator(it) = self.heap.get_mut(wr) {
                if let JsIterKind::Custom(_, ref mut nf) = it.kind {
                    *nf = method_val;
                }
            }
        }
        let arg_start = self.sp;
        let saved_flen = self.frames.len();
        match self.invoke_callable(method_val, cag.receiver, arg_start, 0, cag.ret_dst, INVOKE_APPLY, false) {
            CallOutcome::EnteredFrame => {
                if cag.err_kind == 0 && self.frames.len() > saved_flen {
                    self.frames[saved_flen].kind = FrameType::WrapCustomIter;
                } else if cag.err_kind == 1 && !cag.fallback_sync_iter && self.frames.len() > saved_flen {
                    self.frames[saved_flen].kind = FrameType::WrapAsyncFromSyncIter;
                }
            }
            CallOutcome::Returned => {
                if cag.err_kind == 0 {
                    if let Some(ir) = self.stack[cag.ret_dst].as_obj() {
                        if !matches!(self.heap.get(ir), HeapObj::Iterator(_)) {
                            let wrapped = self.heap.alloc(HeapObj::Iterator(JsIterator {
                                kind: JsIterKind::Custom(ir, JsValue::EMPTY),
                                index: 0,
                                done: false,
                                proto: None,
                            }));
                            self.stack[cag.ret_dst] = JsValue::from_obj(wrapped);
                        }
                    }
                } else if cag.err_kind == 1 && !cag.fallback_sync_iter {
                    if let Some(ir) = self.stack[cag.ret_dst].as_obj() {
                        let wrapped = self.heap.alloc(HeapObj::Iterator(JsIterator {
                            kind: JsIterKind::AsyncFromSync(ir),
                            index: 0,
                            done: false,
                            proto: None,
                        }));
                        self.stack[cag.ret_dst] = JsValue::from_obj(wrapped);
                    }
                }
            }
            CallOutcome::Throw(err) => {
                if !self.throw_value(err) { self.last_error = err; }
            }
            _ => {}
        }
    }

    fn suspend_async_gen_await_return(&mut self, val: JsValue, op_pc: usize) -> Option<JsValue> {
        self.suspend_async_gen_await_return_kind(val, op_pc, 5, true)
    }

    fn suspend_async_gen_await_return_kind(&mut self, val: JsValue, op_pc: usize, ys_kind: u8, clear_delegate: bool) -> Option<JsValue> {
        let gc = self.gen_callers.pop()?;
        let (awaited_p, need_settle) = if let Some(r) = val.as_obj() {
            if matches!(self.heap.get(r), HeapObj::Promise(_)) {
                (r, false)
            } else {
                (self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED), true)
            }
        } else {
            (self.alloc_promise(PROMISE_FULFILLED, val), false)
        };
        let saved_stack = self.stack[gc.gen_sp_base..self.sp].to_vec();
        let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(gc.gen_try_base..).map(|mut tf| {
            tf.saved_sp = tf.saved_sp.saturating_sub(gc.gen_sp_base);
            tf
        }).collect();
        let async_p = match self.heap.get_mut(gc.gen_ref) {
            HeapObj::Generator(g) => {
                g.state = GEN_SUSPENDED_YIELD;
                g.prog_id = self.prog_id;
                g.pc = op_pc;
                g.scope = self.scope;
                g.strict = self.strict;
                g.saved_stack = saved_stack;
                g.saved_try_frames = saved_try_frames;
                g.awaiting_ys_kind = ys_kind;
                if clear_delegate {
                    g.delegate = None;
                    g.delegate_next = None;
                }
                g.async_promise.unwrap_or(awaited_p)
            }
            _ => awaited_p,
        };
        self.attach_promise_reaction(awaited_p, PromiseReaction::ResumeAsync { gen_ref: gc.gen_ref });
        self.prog_id = gc.caller_prog_id;
        self.pc = gc.caller_pc;
        self.scope = gc.caller_scope;
        self.arg_base = gc.caller_arg_base;
        self.arg_count = gc.caller_arg_count;
        self.is_top_level = gc.caller_is_top_level;
        self.is_eval = gc.caller_is_eval;
        self.this_val = gc.caller_this_val;
        self.callee = gc.caller_callee;
        self.invoke_type = gc.caller_invoke_type;
        self.strict = gc.caller_strict;
        self.try_base = gc.caller_try_base;
        let ret_val = JsValue::from_obj(async_p);
        if let Some(cidx) = gc.cont_idx {
            if need_settle {
                self.settle_promise(awaited_p, false, val);
            }
            self.resume_native_continuation(cidx, ret_val);
            return None;
        }
        self.sp = gc.ret_dst;
        self.ensure_stack(self.sp + 1);
        self.stack[self.sp] = ret_val;
        self.sp += 1;
        if need_settle {
            self.settle_promise(awaited_p, false, val);
        }
        if self.pc == usize::MAX { Some(ret_val) } else { None }
    }

    fn finish_await_on_promise(&mut self, awaited_p: GcRef) -> Option<JsValue> {
        if let Some(gc) = self.gen_callers.pop() {
            let saved_stack = self.stack[gc.gen_sp_base..self.sp].to_vec();
            let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(gc.gen_try_base..).map(|mut tf| {
                tf.saved_sp = tf.saved_sp.saturating_sub(gc.gen_sp_base);
                tf
            }).collect();
            let async_p = match self.heap.get_mut(gc.gen_ref) {
                HeapObj::Generator(g) => {
                    g.state = GEN_SUSPENDED_YIELD;
                    g.prog_id = self.prog_id;
                    g.pc = self.pc;
                    g.scope = self.scope;
                    g.strict = self.strict;
                    g.saved_stack = saved_stack;
                    g.saved_try_frames = saved_try_frames;
                    g.async_promise.unwrap_or(awaited_p)
                }
                _ => awaited_p,
            };
            self.attach_promise_reaction(awaited_p, PromiseReaction::ResumeAsync { gen_ref: gc.gen_ref });
            self.prog_id = gc.caller_prog_id;
            self.pc = gc.caller_pc;
            self.scope = gc.caller_scope;
            self.arg_base = gc.caller_arg_base;
            self.arg_count = gc.caller_arg_count;
            self.is_top_level = gc.caller_is_top_level;
            self.is_eval = gc.caller_is_eval;
            self.this_val = gc.caller_this_val;
            self.callee = gc.caller_callee;
            self.invoke_type = gc.caller_invoke_type;
            self.strict = gc.caller_strict;
            self.try_base = gc.caller_try_base;
            if let Some(cidx) = gc.cont_idx {
                self.resume_native_continuation(cidx, JsValue::from_obj(async_p));
                return if self.pc == usize::MAX { Some(self.last_result) } else { None };
            }
            self.sp = gc.ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = JsValue::from_obj(async_p);
            self.sp += 1;
            if self.pc == usize::MAX {
                self.last_result = JsValue::from_obj(async_p);
                return Some(JsValue::from_obj(async_p));
            }
            None
        } else {
            let saved_stack = self.stack[0..self.sp].to_vec();
            let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(..).collect();
            let gen_ref = self.heap.alloc(HeapObj::Generator(JsGenerator {
                state: GEN_SUSPENDED_YIELD,
                prog_id: self.prog_id,
                pc: self.pc,
                scope: self.scope,
                this_val: self.this_val,
                callee: self.callee,
                strict: self.strict,
                saved_args: Vec::new(),
                saved_stack,
                saved_try_frames,
                pending_resume_kind: GEN_RESUME_NEXT,
                pending_resume_val: JsValue::UNDEFINED,
                async_promise: None,
                async_queue: Vec::new(),
                delegate: None,
                delegate_next: None,
                is_async_gen: false,
                awaiting_ys_kind: 0,
                proto: Some(self.realm.generator_proto),
            }));
            self.attach_promise_reaction(awaited_p, PromiseReaction::ResumeAsync { gen_ref });
            self.last_result = JsValue::UNDEFINED;
            self.pc = usize::MAX;
            Some(JsValue::UNDEFINED)
        }
    }

    fn resume_promise_resolve_ctor(&mut self, prc: PromiseResolveCtorCont, ctor_val: JsValue) {
        self.prog_id = prc.caller_prog_id;
        self.pc = prc.next_pc;
        self.scope = prc.caller_scope;
        self.arg_base = prc.caller_arg_base;
        self.arg_count = prc.caller_arg_count;
        self.is_top_level = prc.caller_is_top_level;
        self.is_eval = prc.caller_is_eval;
        self.this_val = prc.caller_this_val;
        self.callee = prc.caller_callee;
        self.invoke_type = prc.caller_invoke_type;
        self.strict = prc.caller_strict;
        self.try_base = prc.caller_try_base;
        self.sp = prc.saved_sp;
        let awaited_p = if ctor_val == JsValue::from_obj(self.realm.promise_ctor) {
            prc.awaited.as_obj().unwrap()
        } else {
            let p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
            self.settle_promise(p, false, prc.awaited);
            p
        };
        if let Some((result_p, done, ret_dst)) = prc.async_from_sync {
            self.attach_promise_reaction(awaited_p, PromiseReaction::AsyncFromSyncWrap { result_p, done });
            self.sp = ret_dst;
            self.ensure_stack(self.sp + 1);
            self.stack[self.sp] = JsValue::from_obj(result_p);
            self.sp += 1;
        } else if let Some(done_val) = self.finish_await_on_promise(awaited_p) {
            self.last_result = done_val;
            self.pc = usize::MAX;
        }
    }

    fn is_coercible_key(&self, v: JsValue) -> bool {
        v.as_obj().map_or(false, |r| !matches!(self.heap.get(r), HeapObj::PrivateBrand(_)))
    }

    /// Invokes a JS helper for `ToPrimitiveCont` with arguments staged cleanly at `tp.saved_sp`.
    /// Returns `Ok(Some(val))` if synchronous, `Ok(None)` if a JS frame was entered (continuation attached),
    /// or `Err(CoerceOutcome)` on Throw/HostCall/CompileRequest.
    fn call_to_primitive_helper(
        &mut self,
        tp: ToPrimitiveCont,
        callee: JsValue,
        this_val: JsValue,
        args: &[JsValue],
    ) -> Result<Option<JsValue>, CoerceOutcome> {
        let arg_start = tp.saved_sp;
        let ret_tmp = tp.saved_sp;
        self.ensure_stack(arg_start + args.len() + 2);
        for (i, &a) in args.iter().enumerate() {
            self.stack[arg_start + i] = a;
        }
        let orig_pc = self.pc;
        self.sp = arg_start + args.len();
        self.pc = tp.op_pc;
        let saved_flen = self.frames.len();
        let saved_glen = self.gen_callers.len();
        match self.invoke_callable(callee, this_val, arg_start, args.len(), ret_tmp, INVOKE_APPLY, false) {
            CallOutcome::EnteredFrame => {
                let cidx = self.continuations.len();
                self.continuations.push(NativeContinuation::ToPrimitive(tp));
                self.attach_continuation(saved_flen, saved_glen, cidx);
                Ok(None)
            }
            CallOutcome::Returned => {
                let v = self.stack[ret_tmp];
                self.sp = tp.saved_sp;
                self.pc = orig_pc;
                Ok(Some(v))
            }
            CallOutcome::HostCall(id) => Err(CoerceOutcome::HostCall(id)),
            CallOutcome::CompileRequest => Err(CoerceOutcome::CompileRequest),
            CallOutcome::Throw(err) => {
                self.sp = tp.saved_sp;
                self.pc = orig_pc;
                Err(CoerceOutcome::Throw(err))
            }
        }
    }

    fn js_add(&mut self, a: JsValue, b: JsValue) -> Result<JsValue, JsValue> {
        if JsValue::both_int32(a, b) {
            return Ok(match a.as_i32_unchecked().checked_add(b.as_i32_unchecked()) {
                Some(sum) => JsValue::from_i32(sum),
                None => JsValue::from_f64(a.as_i32_unchecked() as f64 + b.as_i32_unchecked() as f64),
            });
        }
        if a.is_number() && b.is_number() {
            return Ok(JsValue::from_f64(a.to_f64() + b.to_f64()));
        }
        if a.is_str() || b.is_str() || a.is_obj() || b.is_obj() {
            if a.is_sym() || b.is_sym() {
                return Err(make_error_obj(
                    &mut self.heap,
                    &mut self.strings,
                    &self.wk,
                    self.realm.type_error_proto,
                    "TypeError",
                    "Cannot convert a Symbol value to a string",
                ));
            }
            let sa = value_to_string(a, &self.heap, &mut self.strings, &self.wk);
            let sb = value_to_string(b, &self.heap, &mut self.strings, &self.wk);
            return Ok(JsValue::from_str(self.strings.concat(sa, sb)));
        }
        if a.is_bigint() || b.is_bigint() {
            if let (Some(ar), Some(br)) = (a.as_bigint(), b.as_bigint()) {
                let sum = match (self.heap.get(ar), self.heap.get(br)) {
                    (HeapObj::BigInt(ab), HeapObj::BigInt(bb)) => ab.add(bb),
                    _ => JsBigInt::zero(),
                };
                return Ok(JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(sum))));
            }
            return Err(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Cannot mix BigInt and other types, use explicit conversions",
            ));
        }
        if a.is_sym() || b.is_sym() {
            return Err(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Cannot convert a Symbol value to a number",
            ));
        }
        Ok(JsValue::from_f64(value_to_f64(a, &self.strings) + value_to_f64(b, &self.strings)))
    }

    fn compare_bigint_f64(bi: &JsBigInt, f: f64) -> Option<core::cmp::Ordering> {
        use core::cmp::Ordering;
        if f.is_nan() { return None; }
        if f == f64::INFINITY { return Some(Ordering::Less); }
        if f == f64::NEG_INFINITY { return Some(Ordering::Greater); }
        let trunc = f.trunc();
        let frac = f - trunc;
        let fi = JsBigInt::from_finite_integer_f64(trunc);
        match bi.cmp(&fi) {
            Ordering::Equal => {
                if frac > 0.0 {
                    Some(Ordering::Less)
                } else if frac < 0.0 {
                    Some(Ordering::Greater)
                } else {
                    Some(Ordering::Equal)
                }
            }
            ord => Some(ord),
        }
    }

    fn relational_cmp(&mut self, a: JsValue, b: JsValue) -> Result<Option<core::cmp::Ordering>, JsValue> {
        use core::cmp::Ordering;
        if a.is_sym() || b.is_sym() {
            return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot convert a Symbol value to a number"));
        }
        if a.is_bigint() || b.is_bigint() {
            if let (Some(ar), Some(br)) = (a.as_bigint(), b.as_bigint()) {
                if let (HeapObj::BigInt(ab), HeapObj::BigInt(bb)) = (self.heap.get(ar), self.heap.get(br)) {
                    return Ok(Some(ab.cmp(bb)));
                }
            }
            if let Some(ar) = a.as_bigint() {
                let ab = match self.heap.get(ar) { HeapObj::BigInt(x) => x.clone(), _ => JsBigInt::zero() };
                if b.is_str() {
                    let s = self.strings.get(b.as_str_unchecked()).to_rust_string();
                    return Ok(JsBigInt::parse_str(&s).map(|bb| ab.cmp(&bb)));
                }
                if b.is_bool() {
                    return Ok(Some(ab.cmp(&JsBigInt::from_i64(b.as_bool_unchecked() as i64))));
                }
                return Ok(Self::compare_bigint_f64(&ab, value_to_f64(b, &self.strings)));
            }
            if let Some(br) = b.as_bigint() {
                let bb = match self.heap.get(br) { HeapObj::BigInt(x) => x.clone(), _ => JsBigInt::zero() };
                if a.is_str() {
                    let s = self.strings.get(a.as_str_unchecked()).to_rust_string();
                    return Ok(JsBigInt::parse_str(&s).map(|ab| ab.cmp(&bb)));
                }
                if a.is_bool() {
                    return Ok(Some(JsBigInt::from_i64(a.as_bool_unchecked() as i64).cmp(&bb)));
                }
                return Ok(Self::compare_bigint_f64(&bb, value_to_f64(a, &self.strings)).map(Ordering::reverse));
            }
        }
        if a.is_str() && b.is_str() {
            return Ok(Some(self.strings.get(a.as_str_unchecked()).cmp_utf16(self.strings.get(b.as_str_unchecked()))));
        }
        let af = value_to_f64(a, &self.strings);
        let bf = value_to_f64(b, &self.strings);
        Ok(af.partial_cmp(&bf))
    }

    fn bigint_binop(&mut self, a: JsValue, b: JsValue, op: i32) -> Result<JsValue, JsValue> {
        let (Some(ar), Some(br)) = (a.as_bigint(), b.as_bigint()) else {
            return Err(make_error_obj(
                &mut self.heap,
                &mut self.strings,
                &self.wk,
                self.realm.type_error_proto,
                "TypeError",
                "Cannot mix BigInt and other types, use explicit conversions",
            ));
        };
        let (ab, bb) = match (self.heap.get(ar), self.heap.get(br)) {
            (HeapObj::BigInt(x), HeapObj::BigInt(y)) => (x.clone(), y.clone()),
            _ => unreachable!(),
        };
        let res = match op {
            80 => ab.sub(&bb),
            81 => ab.bitxor(&bb),
            82 => ab.bitand(&bb),
            83 => ab.bitor(&bb),
            95 => ab.mul(&bb),
            96 => match ab.div_rem(&bb) {
                Some((q, _)) => q,
                None => return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.range_error_proto, "RangeError", "Division by zero")),
            },
            97 => match ab.div_rem(&bb) {
                Some((_, r)) => r,
                None => return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.range_error_proto, "RangeError", "Division by zero")),
            },
            98 => match ab.pow(&bb) {
                Some(p) => p,
                None => return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.range_error_proto, "RangeError", "Exponent must be positive")),
            },
            89 | 85 => {
                // `89` = `<<`, `85` = `>>`. Negative shift reverses direction.
                let is_right = (op == 85) ^ bb.neg;
                let shift = if bb.limbs.len() > 1 {
                    if is_right {
                        return Ok(JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(
                            if ab.neg { JsBigInt::from_i64(-1) } else { JsBigInt::zero() }
                        ))));
                    }
                    return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.range_error_proto, "RangeError", "Maximum BigInt size exceeded"));
                } else {
                    bb.limbs.first().copied().unwrap_or(0) as usize
                };
                if is_right {
                    ab.shr_arith(shift)
                } else {
                    if !ab.is_zero() && shift > 1_000_000 {
                        return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.range_error_proto, "RangeError", "Maximum BigInt size exceeded"));
                    }
                    ab.shl_bits(shift)
                }
            }
            86 => return Err(make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "BigInts have no unsigned right shift, use >> instead")),
            _ => JsBigInt::zero(),
        };
        Ok(JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(res))))
    }

    /// Execute up to `fuel` VM instructions in a flat non-reentrant dispatch loop.
    pub fn step(&mut self, mut fuel: u32) -> StepResult {
        let mut pc = self.pc;
        let mut sp = self.sp;
        let mut scope = self.scope;

        macro_rules! sync_to_self {
            () => {{
                self.pc = pc;
                self.sp = sp;
                self.scope = scope;
            }};
        }

        macro_rules! sync_from_self {
            () => {{
                pc = self.pc;
                sp = self.sp;
                scope = self.scope;
            }};
        }

        macro_rules! maybe_gc {
            () => {
                if self.heap.should_collect() {
                    sync_to_self!();
                    self.collect_garbage();
                }
            };
        }

        macro_rules! handle_throw {
            ($err:expr) => {{
                let err_val = $err;
                sync_to_self!();
                if self.throw_value(err_val) {
                    sync_from_self!();
                    continue;
                } else {
                    self.last_error = err_val;
                    return StepResult::Thrown(err_val);
                }
            }};
        }

        macro_rules! ensure_primitive {
            ($slot:expr, $hint:expr, $op_pc:expr) => {{
                if self.stack[$slot].is_obj() {
                    sync_to_self!();
                    match self.coerce_object_at($slot, $hint, $op_pc) {
                        CoerceOutcome::Ready => {
                            sp = self.sp;
                            scope = self.scope;
                            pc = $op_pc + 1;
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
        macro_rules! ensure_numeric {
            ($slot:expr, $op_pc:expr) => {{
                ensure_primitive!($slot, "number", $op_pc);
                if self.stack[$slot].is_sym() {
                    let err = make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "Cannot convert a Symbol value to a number",
                    );
                    handle_throw!(err);
                }
            }};
        }

        loop {
            if pc == usize::MAX {
                sync_to_self!();
                return StepResult::Done(if sp > 0 { self.stack[0] } else { JsValue::UNDEFINED });
            }
            if pc == self.stop_at_pc && self.frames.is_empty() {
                sync_to_self!();
                return StepResult::Done(JsValue::UNDEFINED);
            }
            if let Some(gc) = self.gen_callers.last().copied() {
                if gc.stop_at_pc != usize::MAX && gc.stop_at_pc == pc && self.frames.len() == gc.gen_frame_base {
                    self.gen_callers.pop();
                    let saved_stack = self.stack[gc.gen_sp_base..sp].to_vec();
                    let mut saved_trys = self.try_frames.split_off(gc.gen_try_base);
                    for tf in &mut saved_trys {
                        tf.saved_sp -= gc.gen_sp_base;
                    }
                    // ES262: Generator object's [[Prototype]] is read from callee.prototype AFTER
                    // parameter declaration instantiation (so mutations during param defaults apply).
                    let refreshed_proto = if let HeapObj::Generator(g) = self.heap.get(gc.gen_ref) {
                        let is_ag = g.is_async_gen;
                        let callee_obj = g.callee.as_obj();
                        let r_id = callee_obj.and_then(|cr| match self.heap.get(cr) {
                            HeapObj::Fn(f) => Some(f.realm_id),
                            _ => None,
                        });
                        let fn_realm = r_id.and_then(|id| self.realms.get(id as usize)).unwrap_or(&self.realm);
                        let default_p = if is_ag { fn_realm.async_generator_proto } else { fn_realm.generator_proto };
                        callee_obj
                            .and_then(|cr| self.lookup_proto_prop(Some(cr), PropKey::Str(self.wk.prototype)))
                            .and_then(|d| match d.kind {
                                PropKind::Data { value, .. } => value.as_obj(),
                                _ => None,
                            })
                            .or(Some(default_p))
                    } else {
                        None
                    };
                    if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
                        g.state = GEN_SUSPENDED_START;
                        g.pc = pc;
                        g.scope = scope;
                        g.strict = self.strict;
                        g.saved_args.clear();
                        g.saved_stack = saved_stack;
                        g.saved_try_frames = saved_trys;
                        if let Some(rp) = refreshed_proto {
                            g.proto = Some(rp);
                        }
                    }
                    self.prog_id = gc.caller_prog_id;
                    self.pc = gc.caller_pc;
                    self.scope = gc.caller_scope;
                    self.arg_base = gc.caller_arg_base;
                    self.arg_count = gc.caller_arg_count;
                    self.is_top_level = gc.caller_is_top_level;
                    self.is_eval = gc.caller_is_eval;
                    self.this_val = gc.caller_this_val;
                    self.callee = gc.caller_callee;
                    self.invoke_type = gc.caller_invoke_type;
                    self.strict = gc.caller_strict;
                    self.try_base = gc.caller_try_base;
                    if let Some(cidx) = gc.cont_idx {
                        sync_to_self!();
                        self.resume_native_continuation(cidx, JsValue::from_obj(gc.gen_ref));
                        sync_from_self!();
                        continue;
                    }
                    self.sp = gc.ret_dst;
                    self.ensure_stack(self.sp + 1);
                    self.stack[self.sp] = JsValue::from_obj(gc.gen_ref);
                    self.sp += 1;
                    sync_from_self!();
                    continue;
                }
            }
            if sp + 8 >= self.stack.len() {
                self.ensure_stack(sp + 64);
            }
            if fuel == 0 {
                sync_to_self!();
                return StepResult::Yielded;
            }
            fuel -= 1;

            let op_pc = pc;
            let op = if self.prog_id == 0 {
                self.code[pc]
            } else {
                self.extra_programs[self.prog_id - 1].code[pc]
            };
            pc += 1;

            match op {
                // 0: Nop
                0 => {}
                // 1: Literal
                1 => {
                    let v = if self.prog_id == 0 {
                        let word = self.code[pc];
                        if word >= 0 {
                            if word == 0 && self.negative_zero[pc] {
                                JsValue::from_f64(-0.0)
                            } else {
                                JsValue::from_i32(word)
                            }
                        } else {
                            let pos = (word & 0x7fff_ffff) as usize;
                            let cached = self.pool[pos];
                            if !cached.is_empty() {
                                cached
                            } else {
                                self.decode_pool_literal(0, pos)
                            }
                        }
                    } else {
                        let pid = self.prog_id;
                        let word = self.extra_programs[pid - 1].code[pc];
                        if word >= 0 {
                            if word == 0 && self.extra_programs[pid - 1].negative_zero[pc] {
                                JsValue::from_f64(-0.0)
                            } else {
                                JsValue::from_i32(word)
                            }
                        } else {
                            let pos = (word & 0x7fff_ffff) as usize;
                            let cached = self.extra_programs[pid - 1].pool[pos];
                            if !cached.is_empty() {
                                cached
                            } else {
                                self.decode_pool_literal(pid, pos)
                            }
                        }
                    };
                    pc += 1;
                    self.stack[sp] = v;
                    sp += 1;
                }
                // 2: NullLiteral
                2 => {
                    self.stack[sp] = JsValue::NULL;
                    sp += 1;
                }
                // 3: UndefinedLiteral
                3 => {
                    self.stack[sp] = JsValue::UNDEFINED;
                    sp += 1;
                }
                // 6: JumpIfNot
                6 => {
                    sp -= 2;
                    let cond = self.stack[sp + 1];
                    let addr = self.stack[sp].to_i32_fast() as usize;
                    if !self.is_truthy(cond) {
                        pc = addr;
                    }
                }
                // 7: JumpIf
                7 => {
                    sp -= 2;
                    let cond = self.stack[sp + 1];
                    let addr = self.stack[sp].to_i32_fast() as usize;
                    if self.is_truthy(cond) {
                        pc = addr;
                    }
                }
                // 8: Jump
                8 => {
                    sp -= 1;
                    pc = self.stack[sp].to_i32_fast() as usize;
                }
                // 9: JumpIfAndKeep
                9 => {
                    let cond = self.stack[sp - 1];
                    let addr = self.stack[sp - 2].to_i32_fast() as usize;
                    sp -= 1;
                    self.stack[sp - 1] = cond;
                    if self.is_truthy(cond) {
                        pc = addr;
                    }
                }
                // 10: JumpIfNotAndKeep
                10 => {
                    let cond = self.stack[sp - 1];
                    let addr = self.stack[sp - 2].to_i32_fast() as usize;
                    sp -= 1;
                    self.stack[sp - 1] = cond;
                    if !self.is_truthy(cond) {
                        pc = addr;
                    }
                }
                // 11: EnterFunction
                11 => {
                    sp -= 2;
                    let strict = self.is_truthy(self.stack[sp + 1]);
                    let fn_type = self.stack[sp].to_i32_fast() as u8;
                    self.strict = strict;

                    self.pop_names_and_flags(&mut sp);
                    sp -= 1;
                    let rest_idx = self.stack[sp].to_i32_fast();
                    sp -= 1;
                    let has_param_exprs = self.is_truthy(self.stack[sp]);
                    sp -= 1;
                    let simple_param_list = self.is_truthy(self.stack[sp]);
                    sp -= 1;
                    let param_count = self.stack[sp].to_i32_fast();
                    maybe_gc!();
                    let is_global_script = scope == self.root_env && ((self.is_top_level && !self.is_eval) || self.is_script_eval);
                    let new_scope = if is_global_script {
                        self.is_script_eval = false;
                        // ES262 16.1.7 GlobalDeclarationInstantiation validation pass
                        let global_extensible = match self.heap.get(self.realm.global_obj) {
                            HeapObj::Object(o) => o.extensible,
                            _ => true,
                        };
                        let mut gdi_err: Option<JsValue> = None;
                        for i in 0..self.name_scratch.len() {
                            let name = self.name_scratch[i];
                            let fl = self.flag_scratch[i];
                            if (fl & SLOT_LEXICAL) != 0 {
                                if self.global_lex_names.contains(&name) || self.global_var_names.contains(&name) {
                                    gdi_err = Some(make_error_obj(
                                        &mut self.heap, &mut self.strings, &self.wk,
                                        self.realm.syntax_error_proto, "SyntaxError",
                                        "Identifier has already been declared",
                                    ));
                                    break;
                                }
                                let non_cfg = self.heap.own_props(self.realm.global_obj)
                                    .and_then(|p| prop_list_get(p, PropKey::Str(name)))
                                    .map_or(false, |d| !d.configurable);
                                if non_cfg {
                                    gdi_err = Some(make_error_obj(
                                        &mut self.heap, &mut self.strings, &self.wk,
                                        self.realm.syntax_error_proto, "SyntaxError",
                                        "Cannot declare lexical binding for non-configurable global property",
                                    ));
                                    break;
                                }
                            } else if (fl & SLOT_VAR) != 0 {
                                if self.global_lex_names.contains(&name) {
                                    gdi_err = Some(make_error_obj(
                                        &mut self.heap, &mut self.strings, &self.wk,
                                        self.realm.syntax_error_proto, "SyntaxError",
                                        "Identifier has already been declared",
                                    ));
                                    break;
                                }
                                let existing = self.heap.own_props(self.realm.global_obj)
                                    .and_then(|p| prop_list_get(p, PropKey::Str(name)))
                                    .copied();
                                if (fl & SLOT_FUNC_DECL) != 0 {
                                    match existing {
                                        None => {
                                            if !global_extensible {
                                                gdi_err = Some(make_error_obj(
                                                    &mut self.heap, &mut self.strings, &self.wk,
                                                    self.realm.type_error_proto, "TypeError",
                                                    "Cannot declare global function on non-extensible global object",
                                                ));
                                                break;
                                            }
                                        }
                                        Some(d) if !d.configurable => {
                                            let bad = match d.kind {
                                                PropKind::Accessor { .. } => true,
                                                PropKind::Data { writable, .. } => !writable || !d.enumerable,
                                            };
                                            if bad {
                                                gdi_err = Some(make_error_obj(
                                                    &mut self.heap, &mut self.strings, &self.wk,
                                                    self.realm.type_error_proto, "TypeError",
                                                    "Cannot redeclare non-configurable global function",
                                                ));
                                                break;
                                            }
                                        }
                                        _ => {}
                                    }
                                } else if existing.is_none() && !global_extensible {
                                    gdi_err = Some(make_error_obj(
                                        &mut self.heap, &mut self.strings, &self.wk,
                                        self.realm.type_error_proto, "TypeError",
                                        "Cannot declare global variable on non-extensible global object",
                                    ));
                                    break;
                                }
                            }
                        }
                        if let Some(err) = gdi_err {
                            handle_throw!(err);
                        }
                        // Commit validated global bindings directly into `root_env` and `global_obj`
                        for i in 0..self.name_scratch.len() {
                            let name = self.name_scratch[i];
                            let fl = self.flag_scratch[i];
                            if (fl & SLOT_LEXICAL) != 0 {
                                if !self.global_lex_names.contains(&name) {
                                    self.global_lex_names.push(name);
                                }
                                self.heap.get_env_mut(self.root_env).push_binding(name, JsValue::UNDEFINED, fl);
                            } else if (fl & SLOT_VAR) != 0 {
                                if !self.global_var_names.contains(&name) {
                                    self.global_var_names.push(name);
                                }
                                let existing_val = self.heap.own_props(self.realm.global_obj)
                                    .and_then(|p| prop_list_get(p, PropKey::Str(name)))
                                    .and_then(|d| match d.kind {
                                        PropKind::Data { value, .. } => Some(value),
                                        _ => None,
                                    });
                                if existing_val.is_none() {
                                    self.heap.define_own_str_prop(
                                        self.realm.global_obj,
                                        name,
                                        PropDesc {
                                            kind: PropKind::Data { value: JsValue::UNDEFINED, writable: true },
                                            enumerable: true,
                                            configurable: false,
                                        },
                                    );
                                } else if (fl & SLOT_FUNC_DECL) != 0 {
                                    let is_cfg = self.heap.own_props(self.realm.global_obj)
                                        .and_then(|p| prop_list_get(p, PropKey::Str(name)))
                                        .map_or(false, |d| d.configurable);
                                    if is_cfg {
                                        self.heap.define_own_str_prop(
                                            self.realm.global_obj,
                                            name,
                                            PropDesc {
                                                kind: PropKind::Data { value: JsValue::UNDEFINED, writable: true },
                                                enumerable: true,
                                                configurable: false,
                                            },
                                        );
                                    }
                                }
                                self.heap.get_env_mut(self.root_env).push_binding(name, existing_val.unwrap_or(JsValue::UNDEFINED), fl);
                            } else {
                                self.heap.get_env_mut(self.root_env).push_binding(name, JsValue::UNDEFINED, fl);
                            }
                        }
                        self.root_env
                    } else {
                        // ES262 19.2.1.3 EvalDeclarationInstantiation for non-strict eval
                        if self.is_eval && !strict {
                            // Find enclosing varEnv (ENV_VAR, ENV_PARAM, or ENV_GLOBAL)
                            let mut var_env = self.root_env;
                            let mut cur = Some(scope);
                            while let Some(er) = cur {
                                let ek = self.heap.get_env(er).env_kind;
                                if ek == ENV_VAR || ek == ENV_PARAM || ek == ENV_GLOBAL {
                                    var_env = er;
                                    break;
                                }
                                cur = self.heap.get_env(er).parent;
                            }
                            let var_env_kind = self.heap.get_env(var_env).env_kind;
                            let global_extensible = match self.heap.get(self.realm.global_obj) {
                                HeapObj::Object(o) => o.extensible,
                                _ => true,
                            };
                            let mut edi_err: Option<JsValue> = None;
                            for i in 0..self.name_scratch.len() {
                                let name = self.name_scratch[i];
                                let fl = self.flag_scratch[i];
                                if (fl & SLOT_VAR) == 0 {
                                    continue;
                                }
                                // Step 5.d: check intervening non-object lexical envs
                                let mut walk = Some(scope);
                                while let Some(er) = walk {
                                    if er == var_env {
                                        break;
                                    }
                                    let e = self.heap.get_env(er);
                                    if e.with_obj.is_none() && e.resolve_index(name).is_some() {
                                        edi_err = Some(make_error_obj(
                                            &mut self.heap, &mut self.strings, &self.wk,
                                            self.realm.syntax_error_proto, "SyntaxError",
                                            "Identifier has already been declared",
                                        ));
                                        break;
                                    }
                                    walk = e.parent;
                                }
                                if edi_err.is_some() {
                                    break;
                                }
                                // ES262 19.2.1.3 step 5.d: check top-level lexical declarations in var_env itself
                                if var_env != self.root_env {
                                    if let Some(slot) = self.heap.get_env(var_env).resolve_index(name) {
                                        if (self.heap.get_env(var_env).get_flag(slot) & SLOT_LEXICAL) != 0 {
                                            edi_err = Some(make_error_obj(
                                                &mut self.heap, &mut self.strings, &self.wk,
                                                self.realm.syntax_error_proto, "SyntaxError",
                                                "Identifier has already been declared",
                                            ));
                                            break;
                                        }
                                    }
                                }
                                // In a parameter initializer (ENV_PARAM), var cannot shadow any parameter or `arguments` binding
                                let param_conflict = var_env_kind == ENV_PARAM
                                    && (self.heap.get_env(var_env).resolve_index(name).is_some()
                                        || (name == self.wk.arguments
                                            && self.heap.get_env(var_env).parent.map_or(false, |p| self.heap.get_env(p).resolve_index(name).is_some())));
                                if param_conflict {
                                    edi_err = Some(make_error_obj(
                                        &mut self.heap, &mut self.strings, &self.wk,
                                        self.realm.syntax_error_proto, "SyntaxError",
                                        "Identifier has already been declared",
                                    ));
                                    break;
                                }
                                // Global eval: check global lexical conflicts & CanDeclareGlobalVar/Function
                                if var_env == self.root_env {
                                    if self.global_lex_names.contains(&name) {
                                        edi_err = Some(make_error_obj(
                                            &mut self.heap, &mut self.strings, &self.wk,
                                            self.realm.syntax_error_proto, "SyntaxError",
                                            "Identifier has already been declared",
                                        ));
                                        break;
                                    }
                                    let existing = self.heap.own_props(self.realm.global_obj)
                                        .and_then(|p| prop_list_get(p, PropKey::Str(name)))
                                        .copied();
                                    if (fl & SLOT_FUNC_DECL) != 0 {
                                        match existing {
                                            None => {
                                                if !global_extensible {
                                                    edi_err = Some(make_error_obj(
                                                        &mut self.heap, &mut self.strings, &self.wk,
                                                        self.realm.type_error_proto, "TypeError",
                                                        "Cannot declare global function on non-extensible global object",
                                                    ));
                                                    break;
                                                }
                                            }
                                            Some(d) if !d.configurable => {
                                                let bad = match d.kind {
                                                    PropKind::Accessor { .. } => true,
                                                    PropKind::Data { writable, .. } => !writable || !d.enumerable,
                                                };
                                                if bad {
                                                    edi_err = Some(make_error_obj(
                                                        &mut self.heap, &mut self.strings, &self.wk,
                                                        self.realm.type_error_proto, "TypeError",
                                                        "Cannot redeclare non-configurable global function",
                                                    ));
                                                    break;
                                                }
                                            }
                                            _ => {}
                                        }
                                    } else if existing.is_none() && !global_extensible {
                                        edi_err = Some(make_error_obj(
                                            &mut self.heap, &mut self.strings, &self.wk,
                                            self.realm.type_error_proto, "TypeError",
                                            "Cannot declare global variable on non-extensible global object",
                                        ));
                                        break;
                                    }
                                }
                            }
                            if let Some(err) = edi_err {
                                handle_throw!(err);
                            }
                            // Hoist validated var/function declarations into `var_env` (and `global_obj`)
                            for i in 0..self.name_scratch.len() {
                                let name = self.name_scratch[i];
                                let fl = self.flag_scratch[i];
                                if (fl & SLOT_VAR) == 0 {
                                    continue;
                                }
                                if var_env == self.root_env {
                                    let existing_val = self.heap.own_props(self.realm.global_obj)
                                        .and_then(|p| prop_list_get(p, PropKey::Str(name)))
                                        .and_then(|d| match d.kind {
                                            PropKind::Data { value, .. } => Some(value),
                                            _ => None,
                                        });
                                    if existing_val.is_none() {
                                        self.heap.define_own_str_prop(
                                            self.realm.global_obj,
                                            name,
                                            PropDesc {
                                                kind: PropKind::Data { value: JsValue::UNDEFINED, writable: true },
                                                enumerable: true,
                                                configurable: true,
                                            },
                                        );
                                    } else if (fl & SLOT_FUNC_DECL) != 0 {
                                        let is_cfg = self.heap.own_props(self.realm.global_obj)
                                            .and_then(|p| prop_list_get(p, PropKey::Str(name)))
                                            .map_or(false, |d| d.configurable);
                                        if is_cfg {
                                            self.heap.define_own_str_prop(
                                                self.realm.global_obj,
                                                name,
                                                PropDesc {
                                                    kind: PropKind::Data { value: JsValue::UNDEFINED, writable: true },
                                                    enumerable: true,
                                                    configurable: true,
                                                },
                                            );
                                        }
                                    }
                                    if self.heap.get_env(self.root_env).resolve_index(name).is_none() {
                                        self.heap.get_env_mut(self.root_env).push_binding(
                                            name,
                                            existing_val.unwrap_or(JsValue::UNDEFINED),
                                            SLOT_VAR | SLOT_DELETABLE,
                                        );
                                    }
                                } else if self.heap.get_env(var_env).resolve_index(name).is_none() {
                                    self.heap.get_env_mut(var_env).push_binding(name, JsValue::UNDEFINED, SLOT_DELETABLE);
                                }
                            }
                            // Put ONLY lexical (`let`/`const`/`class`) bindings on eval's own lexical JsEnv;
                            // `var`/`function` bindings live exclusively on `var_env` (and `global_obj` when global).
                            let mut lex_names = Vec::new();
                            let mut lex_flags = Vec::new();
                            for i in 0..self.name_scratch.len() {
                                if (self.flag_scratch[i] & SLOT_VAR) == 0 {
                                    lex_names.push(self.name_scratch[i]);
                                    lex_flags.push(self.flag_scratch[i]);
                                }
                            }
                            self.heap.alloc(HeapObj::Env(JsEnv::new_with_flags(
                                Some(scope),
                                &lex_names,
                                &lex_flags,
                            )))
                        } else {
                            let parent_for_binding = if !self.is_eval && has_param_exprs {
                                let mut act = JsEnv::new(Some(scope), &[]);
                                act.env_kind = ENV_VAR;
                                self.heap.alloc(HeapObj::Env(act))
                            } else {
                                scope
                            };
                            let mut env = JsEnv::new_with_flags(
                                Some(parent_for_binding),
                                &self.name_scratch,
                                &self.flag_scratch,
                            );
                            if self.is_eval && strict {
                                env.env_kind = ENV_VAR;
                            } else if !self.is_eval && fn_type >= 3 {
                                env.env_kind = if has_param_exprs { ENV_PARAM } else { ENV_VAR };
                            }
                            self.heap.alloc(HeapObj::Env(env))
                        }
                    };
                    let activation_scope = if !is_global_script && !self.is_eval && has_param_exprs {
                        self.heap.get_env(new_scope).parent.unwrap_or(new_scope)
                    } else {
                        new_scope
                    };
                    scope = new_scope;

                    let arg_base = self.arg_base;
                    let arg_count = self.arg_count;

                    let mut param_keys: Vec<StrRef> = Vec::new();
                    let mut param_slots: Vec<usize> = Vec::new();
                    for i in 0..param_count {
                        sp -= 1;
                        let key = self.stack[sp].as_str_unchecked();
                        let val = if rest_idx >= 0 && i == rest_idx {
                            let mut rest_arr = JsArray::new(Some(self.realm.array_proto));
                            let start = rest_idx as usize;
                            if start < arg_count {
                                rest_arr
                                    .elements
                                    .extend_from_slice(&self.stack[arg_base + start..arg_base + arg_count]);
                            }
                            JsValue::from_obj(self.heap.alloc(HeapObj::Array(rest_arr)))
                        } else if (i as usize) < arg_count {
                            self.stack[arg_base + i as usize]
                        } else {
                            JsValue::UNDEFINED
                        };
                        let slot_idx = self.heap.get_env_mut(scope).push_binding(key, val, 0);
                        if simple_param_list && !strict {
                            param_keys.push(key);
                            param_slots.push(slot_idx);
                        }
                    }

                    // Bind immutable self-name for named function expressions (`FunctionExpression`,
                    // `GeneratorExpression`, `AsyncGeneratorExpression`, `AsyncFunctionExpression`).
                    if matches!(
                        fn_type,
                        4 | FN_TYPE_GEN_EXPR | FN_TYPE_ASYNC_GEN_EXPR | FN_TYPE_ASYNC_EXPR
                    ) {
                        if let Some(cr) = self.callee.as_obj() {
                            if let HeapObj::Fn(f) = self.heap.get(cr) {
                                let self_name = f.name;
                                if self_name != self.wk.empty {
                                    let existing_val = self.heap.get_env(scope).resolve_index(self_name)
                                        .map(|idx| self.heap.get_env(scope).get_slot(idx));
                                    if existing_val.is_none() || existing_val == Some(JsValue::UNDEFINED) {
                                        self.heap.get_env_mut(scope).push_binding(self_name, self.callee, SLOT_FN_NAME);
                                    }
                                }
                            }
                        }
                    }

                    // Bind `[this]`, `[newTarget]`, `[super]` (for derived ctors), and `arguments`
                    if fn_type != FN_TYPE_ARROW && fn_type != FN_TYPE_ASYNC_ARROW {
                        let effective_this = if strict {
                            self.this_val
                        } else if self.this_val.is_nullish() {
                            JsValue::from_obj(self.realm.global_obj)
                        } else if self.this_val.is_obj() {
                            self.this_val
                        } else {
                            let proto = if self.this_val.is_str() {
                                self.realm.string_proto
                            } else if self.this_val.is_number() {
                                self.realm.number_proto
                            } else if self.this_val.is_bool() {
                                self.realm.boolean_proto
                            } else if self.this_val.is_sym() {
                                self.realm.symbol_proto
                            } else if self.this_val.is_bigint() {
                                self.realm.bigint_proto
                            } else {
                                self.realm.object_proto
                            };
                            JsValue::from_obj(self.heap.alloc(HeapObj::Object(JsObject::new_boxed(Some(proto), self.this_val))))
                        };
                        let this_key = self.wk.special_this;
                        let nt_key = self.wk.special_new_target;
                        let nt_val = if self.invoke_type == INVOKE_CONSTRUCT {
                            if self.new_target.is_obj() { self.new_target } else { self.callee }
                        } else {
                            JsValue::UNDEFINED
                        };
                        let super_val = if fn_type == FN_TYPE_DERIVED_CTOR {
                            self.callee
                                .as_obj()
                                .and_then(|r| self.heap.proto_of(r))
                                .map_or(JsValue::NULL, JsValue::from_obj)
                        } else {
                            JsValue::UNDEFINED
                        };
                        let super_key = self.wk.special_super;
                        let args_key = self.wk.arguments;
                        let args_needed = fn_type >= 3
                            && !param_keys.contains(&args_key)
                            && !(!has_param_exprs
                                && self.name_scratch.iter().zip(self.flag_scratch.iter()).any(|(&n, &fl)| {
                                    n == args_key && ((fl & SLOT_FUNC_DECL) != 0 || (fl & SLOT_LEXICAL) != 0)
                                }));
                        // Bind spec-compliant `arguments` object for real functions when not shadowed
                        if args_needed {
                            let mut args_obj = JsObject::new(Some(self.realm.object_proto));
                            for i in 0..arg_count {
                                let idx_k = self.strings.intern_str(&i.to_string());
                                prop_list_define(
                                    &mut args_obj.props,
                                    PropKey::Str(idx_k),
                                    PropDesc::data(self.stack[arg_base + i]),
                                );
                            }
                            prop_list_define(
                                &mut args_obj.props,
                                PropKey::Str(self.wk.length),
                                PropDesc::method(JsValue::from_i32(arg_count as i32), false),
                            );
                            let tag_s = self.strings.intern_str("Arguments");
                            prop_list_define(
                                &mut args_obj.props,
                                PropKey::Sym(SYM_TO_STRING_TAG),
                                PropDesc::readonly(JsValue::from_str(tag_s), false, true),
                            );
                            if let Some(iter_fn) = self.lookup_proto_prop(Some(self.realm.array_proto), PropKey::Sym(SYM_ITERATOR)) {
                                if let PropKind::Data { value: iv, .. } = iter_fn.kind {
                                    prop_list_define(
                                        &mut args_obj.props,
                                        PropKey::Sym(SYM_ITERATOR),
                                        PropDesc::method(iv, false),
                                    );
                                }
                            }
                            let callee_k = self.strings.intern_str("callee");
                            if !strict && simple_param_list {
                                prop_list_define(
                                    &mut args_obj.props,
                                    PropKey::Str(callee_k),
                                    PropDesc::method(self.callee, false),
                                );
                                let mapped_len = (param_keys.len()).min(arg_count);
                                if mapped_len > 0 {
                                    let mut seen: Vec<StrRef> = Vec::with_capacity(mapped_len);
                                    let mut map: Vec<(PropKey, usize)> = Vec::with_capacity(mapped_len);
                                    for i in (0..mapped_len).rev() {
                                        let pk = param_keys[i];
                                        if !seen.contains(&pk) {
                                            seen.push(pk);
                                            let idx_k = self.strings.intern_str(&i.to_string());
                                            map.push((PropKey::Str(idx_k), param_slots[i]));
                                        }
                                    }
                                    args_obj.mapped_args = Some(Box::new((scope, map)));
                                }
                            } else {
                                let tte = self.realm.throw_type_error;
                                prop_list_define(
                                    &mut args_obj.props,
                                    PropKey::Str(callee_k),
                                    PropDesc {
                                        kind: PropKind::Accessor { get: Some(tte), set: Some(tte) },
                                        enumerable: false,
                                        configurable: false,
                                    },
                                );
                            }
                            let args_ref = self.heap.alloc(HeapObj::Object(args_obj));
                            self.heap.get_env_mut(activation_scope).push_binding(args_key, JsValue::from_obj(args_ref), 0);
                        }
                        let super_home_val = self.callee.as_obj().and_then(|r| match self.heap.get(r) {
                            HeapObj::Fn(f) => f.home_object,
                            _ => None,
                        });
                        let callee_in_class_init = self.callee.as_obj().map_or(false, |r| match self.heap.get(r) {
                            HeapObj::Fn(f) => f.in_class_init,
                            _ => false,
                        });
                        let k_ici = self.strings.intern_str("[inClassInit]");
                        let super_home_key = self.wk.special_super_home;
                        let inherit_eval_this = self.is_eval && self.heap.env_resolve_opt(scope, this_key).is_some();
                        let env = self.heap.get_env_mut(activation_scope);
                        if !inherit_eval_this {
                            let init_this = if fn_type == FN_TYPE_DERIVED_CTOR {
                                JsValue::EMPTY
                            } else {
                                effective_this
                            };
                            env.push_binding(this_key, init_this, 0);
                        }
                        env.push_binding(nt_key, nt_val, 0);
                        env.push_binding(k_ici, if callee_in_class_init { JsValue::TRUE } else { JsValue::FALSE }, 0);
                        if fn_type == FN_TYPE_DERIVED_CTOR {
                            env.push_binding(super_key, super_val, 0);
                        }
                        if let Some(sh) = super_home_val {
                            env.push_binding(super_home_key, JsValue::from_obj(sh), 0);
                        }
                    }
                }
                // 12: EnterScope | 13: EnterBodyScope
                12 | 13 => {
                    self.pop_names_and_flags(&mut sp);
                    maybe_gc!();
                    let mut env = JsEnv::new_with_flags(
                        Some(scope),
                        &self.name_scratch,
                        &self.flag_scratch,
                    );
                    if op == 13 {
                        env.env_kind = ENV_VAR;
                    }
                    scope = self.heap.alloc(HeapObj::Env(env));
                }
                // 14: EnterWith
                14 => {
                    sp -= 1;
                    let val = self.stack[sp];
                    if val.is_nullish() {
                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Cannot convert undefined or null to object");
                        handle_throw!(err);
                    }
                    let obj_ref = if let Some(r) = val.as_obj() {
                        r
                    } else {
                        self.heap.alloc(HeapObj::Object(JsObject::new_boxed(Some(self.realm.object_proto), val)))
                    };
                    scope = self.heap.alloc(HeapObj::Env(JsEnv::new_with_obj(Some(scope), obj_ref)));
                }
                // 15: LeaveScope
                15 => {
                    scope = self.heap.get_env(scope).parent.expect("no parent scope");
                }
                // 16: Pop
                16 => {
                    sp -= 1;
                }
                // 17: SetEvalResult
                17 => {
                    self.eval_result = self.stack[sp - 1];
                }
                // 18: Duplicate
                18 => {
                    let top = self.stack[sp - 1];
                    self.stack[sp] = top;
                    sp += 1;
                }
                // 19: DuplicateSecond
                19 => {
                    let second = self.stack[sp - 2];
                    self.stack[sp] = second;
                    sp += 1;
                }
                // 20: Swap
                20 => {
                    self.stack.swap(sp - 1, sp - 2);
                }
                // 21: GetRecord
                21 => {
                    self.stack[sp] = JsValue::from_obj(scope);
                    sp += 1;
                }
                // 22: GetStatic | 23: GetStaticKeepCtx | 24: GetStaticUnchecked | 25: GetStaticUncheckedKeepCtx
                22 | 23 | 24 | 25 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    let env_ref = if depth == 0 {
                        scope
                    } else {
                        self.heap.env_outer(scope, depth)
                    };
                    let env = self.heap.get_env(env_ref);
                    if (op == 22 || op == 23) && (env.get_flag(idx) & SLOT_TDZ) != 0 {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.reference_error_proto,
                            "ReferenceError",
                            "Cannot access variable before initialization",
                        );
                        handle_throw!(err);
                    }
                    let val = env.get_slot(idx);
                    if (op == 22 || op == 23) && val.is_empty() {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.reference_error_proto,
                            "ReferenceError",
                            "Must call super constructor in derived class before accessing 'this' or returning from derived constructor",
                        );
                        handle_throw!(err);
                    }
                    if op == 22 || op == 24 {
                        sp -= 2;
                    }
                    self.stack[sp] = val;
                    sp += 1;
                }
                // 26: SetInitialized
                26 => {
                    sp -= 3;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let val = self.stack[sp + 2];
                    if let Err(err) = self.set_property_or_env(target, key, val, true) {
                        handle_throw!(err);
                    }
                    self.stack[sp] = val;
                    sp += 1;
                }
                // 27: SetInitializedStatic | 29: SetStatic | 30: SetStaticUnchecked
                27 | 29 | 30 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    sp -= 2;
                    let val = self.stack[sp - 1];
                    let env_ref = if depth == 0 {
                        scope
                    } else {
                        self.heap.env_outer(scope, depth)
                    };
                    let env = self.heap.get_env_mut(env_ref);
                    let mut sync_global_name: Option<StrRef> = None;
                    if op == 27 {
                        env.set_flag(idx, env.get_flag(idx) & !SLOT_TDZ);
                        env.set_slot(idx, val);
                        if env_ref == self.root_env && (env.get_flag(idx) & SLOT_VAR) != 0 {
                            sync_global_name = Some(env.names()[idx]);
                        }
                    } else if op == 29 {
                        let f = env.get_flag(idx);
                        if (f & SLOT_TDZ) != 0 {
                            let err = make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.reference_error_proto,
                                "ReferenceError",
                                "Cannot access variable before initialization",
                            );
                            handle_throw!(err);
                        }
                        if (f & SLOT_FROZEN) != 0 {
                            let err = make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.type_error_proto,
                                "TypeError",
                                "Assignment to constant variable.",
                            );
                            handle_throw!(err);
                        }
                        if (f & SLOT_FN_NAME) != 0 {
                            if self.strict {
                                let err = make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.type_error_proto,
                                    "TypeError",
                                    "Assignment to constant variable.",
                                );
                                handle_throw!(err);
                            }
                        } else {
                            env.set_slot(idx, val);
                            if env_ref == self.root_env && (f & SLOT_VAR) != 0 {
                                sync_global_name = Some(env.names()[idx]);
                            }
                        }
                    } else {
                        env.set_slot(idx, val);
                        if env_ref == self.root_env && (env.get_flag(idx) & SLOT_VAR) != 0 {
                            sync_global_name = Some(env.names()[idx]);
                        }
                    }
                    if let Some(gname) = sync_global_name {
                        if let Some(props) = self.heap.own_props_mut(self.realm.global_obj) {
                            prop_list_set_data(props, PropKey::Str(gname), val);
                        }
                    }
                }
                // 28: Set | 31: SetKeepCtx
                28 | 31 => {
                    if !self.stack[sp - 3].is_nullish() && self.is_coercible_key(self.stack[sp - 2]) {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 2, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 3;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let val = self.stack[sp + 2];
                    if op == 28 && target.as_obj().map_or(false, |r| matches!(self.heap.get(r), HeapObj::Proxy(_))) {
                        let hook_name = self.strings.intern_str("[proxySet]");
                        let hook_fn = self
                            .heap
                            .env_resolve_opt(self.root_env, hook_name)
                            .map(|(er, slot)| self.heap.get_env(er).get_slot(slot))
                            .unwrap_or(JsValue::UNDEFINED);
                        if hook_fn.is_obj() {
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 5);
                            self.stack[arg_start] = target;
                            self.stack[arg_start + 1] = key;
                            self.stack[arg_start + 2] = val;
                            self.stack[arg_start + 3] = JsValue::from_bool(self.strict);
                            sp = arg_start + 4;
                            sync_to_self!();
                            match self.invoke_callable(hook_fn, JsValue::UNDEFINED, arg_start, 4, arg_start, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                            continue;
                        }
                    }
                    let result_val = if op == 28 { val } else { target };
                    match self.set_property_or_env(target, key, val, false) {
                        Ok(PropSet::Done) => {
                            self.stack[sp] = result_val;
                            sp += 1;
                        }
                        Ok(PropSet::Setter(setter, recv, sval)) => {
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 2);
                            self.stack[arg_start] = sval;
                            sp = arg_start + 1;
                            let saved_flen = self.frames.len();
                            sync_to_self!();
                            match self.invoke_callable(
                                JsValue::from_obj(setter),
                                recv,
                                arg_start,
                                1,
                                arg_start,
                                INVOKE_APPLY,
                                false,
                            ) {
                                CallOutcome::EnteredFrame => {
                                    if let Some(f) = self.frames.get_mut(saved_flen) {
                                        if f.kind == FrameType::Normal {
                                            f.kind = FrameType::OverrideReturn(result_val);
                                        }
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    self.stack[arg_start] = result_val;
                                    self.sp = arg_start + 1;
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropSet::ProxyTrap { trap, handler, target: pt, key: pk, val: pv, receiver }) => {
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 5);
                            self.stack[arg_start] = JsValue::from_obj(pt);
                            self.stack[arg_start + 1] = pk;
                            self.stack[arg_start + 2] = pv;
                            self.stack[arg_start + 3] = receiver;
                            sp = arg_start + 4;
                            let saved_flen = self.frames.len();
                            sync_to_self!();
                            match self.invoke_callable(
                                JsValue::from_obj(trap),
                                JsValue::from_obj(handler),
                                arg_start,
                                4,
                                arg_start,
                                INVOKE_APPLY,
                                false,
                            ) {
                                CallOutcome::EnteredFrame => {
                                    if let Some(f) = self.frames.get_mut(saved_flen) {
                                        if f.kind == FrameType::Normal {
                                            f.kind = FrameType::OverrideReturn(result_val);
                                        }
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    self.stack[arg_start] = result_val;
                                    self.sp = arg_start + 1;
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropSet::WithProxyHas { wo, name, has_hook, val }) => {
                            let ret_dst = sp;
                            let wu = WithUnscopablesCont {
                                wo,
                                name,
                                env_parent: None,
                                stage: 4,
                                resolve_mode: 3,
                                update_op: 0,
                                set_val: val,
                                set_result_val: result_val,
                                ret_dst,
                                next_pc: pc,
                                caller_prog_id: self.prog_id,
                                caller_scope: scope,
                                caller_arg_base: self.arg_base,
                                caller_arg_count: self.arg_count,
                                caller_is_top_level: self.is_top_level,
                                caller_is_eval: self.is_eval,
                                caller_this_val: self.this_val,
                                caller_callee: self.callee,
                                caller_invoke_type: self.invoke_type,
                                caller_strict: self.strict,
                                caller_try_base: self.try_base,
                            };
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 3);
                            self.stack[arg_start] = JsValue::from_obj(wo);
                            self.stack[arg_start + 1] = JsValue::from_str(name);
                            sp = arg_start + 2;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(has_hook), JsValue::UNDEFINED, arg_start, 2, ret_dst, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let gv = self.stack[ret_dst];
                                    self.resume_with_unscopables_cont(wu, gv);
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Err(err) => handle_throw!(err),
                    }
                }
                // 32: SetMultiple
                32 => {
                    sp -= 1;
                    let env_val = self.stack[sp];
                    sp -= 1;
                    let count = self.stack[sp].to_i32_fast() as usize;
                    let env_ref = env_val.as_obj_unchecked();
                    for _ in 0..count {
                        sp -= 3;
                        let name = self.stack[sp].as_str_unchecked();
                        let val = self.stack[sp + 1];
                        let flag = self.stack[sp + 2].to_i32_fast();
                        let env = self.heap.get_env_mut(env_ref);
                        let mut sync_global_var = false;
                        if let Some(slot) = env.resolve_index(name) {
                            env.set_slot(slot, val);
                            let mut f = env.get_flag(slot);
                            if (flag & 1) != 0 { f &= !SLOT_TDZ; }
                            if (flag & 2) != 0 { f |= SLOT_FROZEN; }
                            env.set_flag(slot, f);
                            if env_ref == self.root_env && (f & SLOT_VAR) != 0 {
                                sync_global_var = true;
                            }
                        }
                        if sync_global_var {
                            if let Some(props) = self.heap.own_props_mut(self.realm.global_obj) {
                                prop_list_set_data(props, PropKey::Str(name), val);
                            }
                        }
                    }
                }
                // 33: DefineKeepCtx
                33 => {
                    if !self.stack[sp - 3].is_nullish() && self.is_coercible_key(self.stack[sp - 2]) {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 2, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 3;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let val = self.stack[sp + 2];
                    if let Some(r) = target.as_obj() {
                        if matches!(self.heap.get(r), HeapObj::Proxy(_)) {
                            let k_obj = self.strings.intern_str("Object");
                            let k_def = self.strings.intern_str("defineProperty");
                            let obj_ctor_ref = self
                                .lookup_proto_prop(Some(self.realm.global_obj), PropKey::Str(k_obj))
                                .and_then(|d| match d.kind { PropKind::Data { value, .. } => value.as_obj(), _ => None });
                            if let Some(oc) = obj_ctor_ref {
                                if let Some(PropDesc { kind: PropKind::Data { value: def_fn, .. }, .. }) =
                                    self.lookup_proto_prop(Some(oc), PropKey::Str(k_def))
                                {
                                    let mut desc_obj = JsObject::new(Some(self.realm.object_proto));
                                    let kw = self.strings.intern_str("writable");
                                    let ke = self.strings.intern_str("enumerable");
                                    let kc = self.strings.intern_str("configurable");
                                    prop_list_define(&mut desc_obj.props, PropKey::Str(self.wk.value), PropDesc::data(val));
                                    prop_list_define(&mut desc_obj.props, PropKey::Str(kw), PropDesc::data(JsValue::TRUE));
                                    prop_list_define(&mut desc_obj.props, PropKey::Str(ke), PropDesc::data(JsValue::TRUE));
                                    prop_list_define(&mut desc_obj.props, PropKey::Str(kc), PropDesc::data(JsValue::TRUE));
                                    let desc_ref = self.heap.alloc(HeapObj::Object(desc_obj));
                                    let ret_dst = sp;
                                    let arg_start = sp;
                                    self.ensure_stack(arg_start + 4);
                                    self.stack[arg_start] = target;
                                    self.stack[arg_start + 1] = key;
                                    self.stack[arg_start + 2] = JsValue::from_obj(desc_ref);
                                    sp = arg_start + 3;
                                    sync_to_self!();
                                    match self.invoke_callable(
                                        def_fn,
                                        JsValue::from_obj(oc),
                                        arg_start,
                                        3,
                                        ret_dst,
                                        INVOKE_APPLY,
                                        false,
                                    ) {
                                        CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => handle_throw!(err),
                                    }
                                    continue;
                                }
                            }
                        }
                        match self.heap.get(r) {
                            HeapObj::Array(_) => {
                                if let Some(idx) = self.parse_array_index(key) {
                                    if let HeapObj::Array(arr) = self.heap.get_mut(r) {
                                        arr.set(idx, val);
                                    }
                                } else {
                                    let k = self.to_property_key(key);
                                    self.heap.define_own_prop(r, k, PropDesc::data(val));
                                }
                            }
                            HeapObj::Env(_) => {
                                let k = self.to_str_key(key);
                                if let Some((er, slot)) = self.heap.env_resolve_opt(r, k) {
                                    let env = self.heap.get_env_mut(er);
                                    env.set_slot(slot, val);
                                    let is_gvar = er == self.root_env && (env.get_flag(slot) & SLOT_VAR) != 0;
                                    if is_gvar {
                                        if let Some(props) = self.heap.own_props_mut(self.realm.global_obj) {
                                            prop_list_set_data(props, PropKey::Str(k), val);
                                        }
                                    }
                                }
                            }
                            _ => {
                                let k = self.to_property_key(key);
                                if let Some(fr) = val.as_obj() {
                                    if matches!(self.heap.get(fr), HeapObj::NativeFn(nf) if nf.id == B_DEFAULT_CLASS_CTOR) {
                                        self.set_function_name_for_key(fr, k, "");
                                    }
                                }
                                self.heap.define_own_prop(r, k, PropDesc::data(val));
                            }
                        }
                    }
                    self.stack[sp] = target;
                    sp += 1;
                }
                // 34: SetPrototypeKeepCtx
                34 => {
                    sp -= 2;
                    let target = self.stack[sp];
                    let proto_v = self.stack[sp + 1];
                    if let Some(r) = target.as_obj() {
                        if proto_v.is_null() {
                            self.heap.set_proto(r, None);
                        } else if let Some(pr) = proto_v.as_obj() {
                            self.heap.set_proto(r, Some(pr));
                        }
                    }
                    self.stack[sp] = target;
                    sp += 1;
                }
                // 35: Get | 36: GetKeepCtx
                35 | 36 => {
                    if !self.stack[sp - 2].is_nullish() && self.is_coercible_key(self.stack[sp - 1]) {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 1, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    let key = self.stack[sp - 1];
                    let target = self.stack[sp - 2];
                    if op == 35 {
                        sp -= 2;
                    }
                    match self.get_property_or_env(target, key) {
                        Ok(PropGet::Value(val)) => {
                            self.stack[sp] = val;
                            sp += 1;
                        }
                        Ok(PropGet::Getter(getter, recv)) => {
                            let ret_dst = sp;
                            sync_to_self!();
                            match self.invoke_callable(
                                JsValue::from_obj(getter),
                                recv,
                                ret_dst,
                                0,
                                ret_dst,
                                INVOKE_APPLY,
                                false,
                            ) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => {
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target: pt, key: pk, receiver }) => {
                            let ret_dst = sp;
                            self.ensure_stack(ret_dst + 4);
                            self.stack[ret_dst] = JsValue::from_obj(pt);
                            self.stack[ret_dst + 1] = pk;
                            self.stack[ret_dst + 2] = receiver;
                            sp = ret_dst + 3;
                            sync_to_self!();
                            match self.invoke_callable(
                                JsValue::from_obj(trap),
                                JsValue::from_obj(handler),
                                ret_dst,
                                3,
                                ret_dst,
                                INVOKE_APPLY,
                                false,
                            ) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => {
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::WithUnscopables { wo, name, env_parent, getter, recv, stage }) => {
                            let ret_dst = sp;
                            let wu = WithUnscopablesCont {
                                wo,
                                name,
                                env_parent,
                                stage,
                                resolve_mode: 0,
                                update_op: 0,
                                set_val: JsValue::UNDEFINED,
                                set_result_val: JsValue::UNDEFINED,
                                ret_dst,
                                next_pc: pc,
                                caller_prog_id: self.prog_id,
                                caller_scope: scope,
                                caller_arg_base: self.arg_base,
                                caller_arg_count: self.arg_count,
                                caller_is_top_level: self.is_top_level,
                                caller_is_eval: self.is_eval,
                                caller_this_val: self.this_val,
                                caller_callee: self.callee,
                                caller_invoke_type: self.invoke_type,
                                caller_strict: self.strict,
                                caller_try_base: self.try_base,
                            };
                            let arg_start = sp;
                            let argc = if stage == 2 || stage == 3 {
                                self.ensure_stack(arg_start + 3);
                                self.stack[arg_start] = JsValue::from_obj(wo);
                                self.stack[arg_start + 1] = JsValue::from_str(name);
                                sp = arg_start + 2;
                                2
                            } else {
                                0
                            };
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, argc, ret_dst, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let gv = self.stack[ret_dst];
                                    self.resume_with_unscopables_cont(wu, gv);
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Err(err) => handle_throw!(err),
                    }
                }
                // 37: ResolveScope | 38: ResolveScopeGetValue
                37 | 38 => {
                    let key = self.stack[sp - 1];
                    let target = self.stack[sp - 2];
                    if let Some(r) = target.as_obj() {
                        if matches!(self.heap.get(r), HeapObj::Env(_)) {
                            let name = self.to_str_key(key);
                            let base_slot = sp - 2;
                            let wu = WithUnscopablesCont {
                                wo: r,
                                name,
                                env_parent: None,
                                stage: 0,
                                resolve_mode: if op == 37 { 1 } else { 2 },
                                update_op: 0,
                                set_val: JsValue::UNDEFINED,
                                set_result_val: JsValue::UNDEFINED,
                                ret_dst: base_slot,
                                next_pc: pc,
                                caller_prog_id: self.prog_id,
                                caller_scope: scope,
                                caller_arg_base: self.arg_base,
                                caller_arg_count: self.arg_count,
                                caller_is_top_level: self.is_top_level,
                                caller_is_eval: self.is_eval,
                                caller_this_val: self.this_val,
                                caller_callee: self.callee,
                                caller_invoke_type: self.invoke_type,
                                caller_strict: self.strict,
                                caller_try_base: self.try_base,
                            };
                            sync_to_self!();
                            self.continue_resolve_scope(Some(r), wu);
                            sync_from_self!();
                            if !self.last_error.is_undefined() {
                                let err = self.last_error;
                                self.last_error = JsValue::UNDEFINED;
                                return StepResult::Thrown(err);
                            }
                            continue;
                        }
                    }
                    let resolved = target;
                    self.stack[sp - 2] = resolved;
                    if op == 38 {
                        match self.get_property_or_env(resolved, key) {
                            Ok(PropGet::Value(val)) => {
                                self.stack[sp] = val;
                                sp += 1;
                            }
                            Ok(PropGet::Getter(getter, recv)) => {
                                let ret_dst = sp;
                                sync_to_self!();
                                match self.invoke_callable(
                                    JsValue::from_obj(getter),
                                    recv,
                                    ret_dst,
                                    0,
                                    ret_dst,
                                    INVOKE_APPLY,
                                    false,
                                ) {
                                    CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                }
                            }
                            Ok(PropGet::ProxyTrap { trap, handler, target: pt, key: pk, receiver }) => {
                                let ret_dst = sp;
                                self.ensure_stack(ret_dst + 4);
                                self.stack[ret_dst] = JsValue::from_obj(pt);
                                self.stack[ret_dst + 1] = pk;
                                self.stack[ret_dst + 2] = receiver;
                                sp = ret_dst + 3;
                                sync_to_self!();
                                match self.invoke_callable(
                                    JsValue::from_obj(trap),
                                    JsValue::from_obj(handler),
                                    ret_dst,
                                    3,
                                    ret_dst,
                                    INVOKE_APPLY,
                                    false,
                                ) {
                                    CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                }
                            }
                            Ok(PropGet::WithUnscopables { wo, name, env_parent, getter, recv, stage }) => {
                                let ret_dst = sp;
                                let wu = WithUnscopablesCont {
                                    wo,
                                    name,
                                    env_parent,
                                    stage,
                                    resolve_mode: 0,
                                    update_op: 0,
                                    set_val: JsValue::UNDEFINED,
                                    set_result_val: JsValue::UNDEFINED,
                                    ret_dst,
                                    next_pc: pc,
                                    caller_prog_id: self.prog_id,
                                    caller_scope: scope,
                                    caller_arg_base: self.arg_base,
                                    caller_arg_count: self.arg_count,
                                    caller_is_top_level: self.is_top_level,
                                    caller_is_eval: self.is_eval,
                                    caller_this_val: self.this_val,
                                    caller_callee: self.callee,
                                    caller_invoke_type: self.invoke_type,
                                    caller_strict: self.strict,
                                    caller_try_base: self.try_base,
                                };
                                let arg_start = sp;
                                let argc = if stage == 2 || stage == 3 {
                                    self.ensure_stack(arg_start + 3);
                                    self.stack[arg_start] = JsValue::from_obj(wo);
                                    self.stack[arg_start + 1] = JsValue::from_str(name);
                                    sp = arg_start + 2;
                                    2
                                } else {
                                    0
                                };
                                sync_to_self!();
                                let saved_flen = self.frames.len();
                                let saved_glen = self.gen_callers.len();
                                match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, argc, ret_dst, INVOKE_APPLY, false) {
                                    CallOutcome::EnteredFrame => {
                                        let cidx = self.continuations.len();
                                        self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                        self.attach_continuation(saved_flen, saved_glen, cidx);
                                        sync_from_self!();
                                    }
                                    CallOutcome::Returned => {
                                        let gv = self.stack[ret_dst];
                                        self.resume_with_unscopables_cont(wu, gv);
                                        sync_from_self!();
                                    }
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                }
                            }
                            Err(err) => handle_throw!(err),
                        }
                    }
                }
                // 39: DeTDZ
                39 => {
                    let key = self.stack[sp - 1];
                    let target = self.stack[sp - 2];
                    if let Some(r) = target.as_obj() {
                        if matches!(self.heap.get(r), HeapObj::Env(_)) {
                            let name = self.to_str_key(key);
                            if let Some((er, slot)) = self.heap.env_resolve_opt(r, name) {
                                let env = self.heap.get_env_mut(er);
                                env.set_flag(slot, env.get_flag(slot) & !SLOT_TDZ);
                            }
                        }
                    }
                }
                // 40: DeTDZStatic
                40 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    sp -= 2;
                    let er = self.heap.env_outer(scope, depth);
                    let env = self.heap.get_env_mut(er);
                    env.set_flag(idx, env.get_flag(idx) & !SLOT_TDZ);
                }
                // 41: FreezeVariable
                41 => {
                    let key = self.stack[sp - 1];
                    let target = self.stack[sp - 2];
                    if let Some(r) = target.as_obj() {
                        if matches!(self.heap.get(r), HeapObj::Env(_)) {
                            let name = self.to_str_key(key);
                            if let Some((er, slot)) = self.heap.env_resolve_opt(r, name) {
                                let env = self.heap.get_env_mut(er);
                                env.set_flag(slot, env.get_flag(slot) | SLOT_FROZEN);
                            }
                        }
                    }
                }
                // 42: FreezeVariableStatic
                42 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    sp -= 2;
                    let er = self.heap.env_outer(scope, depth);
                    let env = self.heap.get_env_mut(er);
                    env.set_flag(idx, env.get_flag(idx) | SLOT_FROZEN);
                }
                // 43: DefineFunction
                43 => {
                    // Stack: [..., name, expectedArgCount, entry, bodyOffset, fnType]
                    let fn_type = self.stack[sp - 1].to_i32_fast() as u8;
                    let body_offset = self.stack[sp - 2].to_i32_fast() as usize;
                    let entry = self.stack[sp - 3].to_i32_fast() as usize;
                    let length = self.stack[sp - 4].to_i32_fast().max(0) as u32;
                    let name_val = self.stack[sp - 5];
                    sp -= 5;
                    let name = if name_val.is_str() {
                        name_val.as_str_unchecked()
                    } else if name_val.is_sym() {
                        let sid = name_val.as_sym_unchecked();
                        match self.symbols.description(sid) {
                            Some(dsr) => {
                                let d = self.strings.get(dsr).to_rust_string();
                                self.strings.intern_str(&format!("[{d}]"))
                            }
                            None => self.wk.empty,
                        }
                    } else if !name_val.is_undefined() && !name_val.is_null() {
                        self.to_str_key(name_val)
                    } else {
                        self.wk.empty
                    };
                    maybe_gc!();
                    let mut fn_props = Vec::with_capacity(3);
                    prop_list_define(
                        &mut fn_props,
                        PropKey::Str(self.wk.length),
                        PropDesc::readonly(JsValue::from_i32(length as i32), false, true),
                    );
                    prop_list_define(
                        &mut fn_props,
                        PropKey::Str(self.wk.name),
                        PropDesc::readonly(JsValue::from_str(name), false, true),
                    );
                    let is_builtin = self.prog_id > 0 && self.prog_id <= self.stdlib_prog_count;
                    let is_gen = matches!(
                        fn_type,
                        FN_TYPE_GEN_DECL | FN_TYPE_GEN_EXPR | FN_TYPE_GEN_METHOD
                    );
                    let is_async_gen = matches!(
                        fn_type,
                        FN_TYPE_ASYNC_GEN_DECL | FN_TYPE_ASYNC_GEN_EXPR | FN_TYPE_ASYNC_GEN_METHOD
                    );
                    let is_async = matches!(
                        fn_type,
                        FN_TYPE_ASYNC_DECL | FN_TYPE_ASYNC_EXPR | FN_TYPE_ASYNC_ARROW | FN_TYPE_ASYNC_METHOD
                    );
                    let fn_obj_proto = if is_gen {
                        self.realm.generator_function_proto
                    } else if is_async_gen {
                        self.realm.async_generator_function_proto
                    } else if is_async {
                        self.realm.async_function_proto
                    } else {
                        self.realm.function_proto
                    };
                    let synth_key = self.strings.intern_str("[syntheticScope]");
                    let mut capture_scope = scope;
                    while let Some(p) = self.heap.get_env(capture_scope).parent {
                        if self.heap.get_env(capture_scope).resolve_index(synth_key).is_some() {
                            capture_scope = p;
                        } else {
                            break;
                        }
                    }
                    let fn_ref = self.heap.alloc(HeapObj::Fn(JsFn {
                        prog_id: self.prog_id,
                        entry,
                        body_offset,
                        capture: capture_scope,
                        fn_type,
                        is_builtin,
                        in_class_init: false,
                        realm_id: 0,
                        name,
                        length,
                        proto: Some(fn_obj_proto),
                        home_object: None,
                        props: Some(Box::new(fn_props)),
                    }));
                    // Create `.prototype` for constructible functions & generators
                    if is_gen || is_async_gen {
                        let parent_proto = if is_async_gen {
                            self.realm.async_generator_proto
                        } else {
                            self.realm.generator_proto
                        };
                        let fn_proto = self
                            .heap
                            .alloc(HeapObj::Object(JsObject::new(Some(parent_proto))));
                        self.heap.define_own_str_prop(
                            fn_ref,
                            self.wk.prototype,
                            PropDesc {
                                kind: PropKind::Data {
                                    value: JsValue::from_obj(fn_proto),
                                    writable: true,
                                },
                                enumerable: false,
                                configurable: false,
                            },
                        );
                    } else if matches!(fn_type, 3 | 4 | 9 | FN_TYPE_DERIVED_CTOR) {
                        let fn_proto = self
                            .heap
                            .alloc(HeapObj::Object(JsObject::new(Some(self.realm.object_proto))));
                        self.heap.define_own_str_prop(
                            fn_proto,
                            self.wk.constructor,
                            PropDesc::method(JsValue::from_obj(fn_ref), false),
                        );
                        self.heap.define_own_str_prop(
                            fn_ref,
                            self.wk.prototype,
                            PropDesc {
                                kind: PropKind::Data {
                                    value: JsValue::from_obj(fn_proto),
                                    writable: true,
                                },
                                enumerable: false,
                                configurable: false,
                            },
                        );
                    }
                    self.stack[sp] = JsValue::from_obj(fn_ref);
                    sp += 1;
                }
                // 44: Return | 45: ReturnInTryCatchFinally
                44 | 45 => {
                    sp -= 1;
                    let ret_val = self.stack[sp];
                    sync_to_self!();
                    if let Some(final_val) = self.execute_return(ret_val) {
                        return StepResult::Done(final_val);
                    }
                    sync_from_self!();
                }
                // 46: Throw | 47: ThrowInTryCatchFinally
                46 | 47 => {
                    sp -= 1;
                    let err_val = self.stack[sp];
                    handle_throw!(err_val);
                }
                // 48: BreakInTryCatchFinally
                48 => {
                    sp -= 2;
                    let depth = self.stack[sp].to_i32_fast();
                    let break_addr = self.stack[sp + 1].to_i32_fast() as usize;
                    sync_to_self!();
                    if let Some(tf) = self.try_frames.last_mut() {
                        tf.break_addr = break_addr;
                        tf.break_depth = depth;
                        let finally_addr = tf.finally_addr;
                        self.scope = tf.saved_scope;
                        self.sp = tf.saved_sp;
                        if finally_addr >= 0 && matches!(tf.state, TryState::Try | TryState::Catch) {
                            tf.state = TryState::Finally;
                            tf.resolve_kind = ResolveKind::Break;
                            tf.saved_eval_result = self.eval_result;
                            self.pc = finally_addr as usize;
                        } else {
                            self.execute_break();
                        }
                    } else {
                        self.pc = break_addr;
                    }
                    sync_from_self!();
                }
                // 49: ExitTryCatchFinally
                49 => {
                    sync_to_self!();
                    let tf = *self.try_frames.last().expect("ExitTryCatchFinally without TryFrame");
                    self.scope = tf.saved_scope;
                    self.sp = tf.saved_sp;
                    match tf.state {
                        TryState::Finally => {
                            self.eval_result = tf.saved_eval_result;
                            match tf.resolve_kind {
                                ResolveKind::Normal => {
                                    self.try_frames.pop();
                                    self.pc = tf.exit_addr;
                                }
                                ResolveKind::Throw => {
                                    self.try_frames.pop();
                                    if !self.throw_value(tf.value) {
                                        self.last_error = tf.value;
                                        return StepResult::Thrown(tf.value);
                                    }
                                }
                                ResolveKind::Return => {
                                    self.try_frames.pop();
                                    if let Some(final_val) = self.execute_return(tf.value) {
                                        return StepResult::Done(final_val);
                                    }
                                }
                                ResolveKind::Break => {
                                    self.execute_break();
                                }
                            }
                        }
                        TryState::Try | TryState::Catch => {
                            if tf.finally_addr >= 0 {
                                let last = self.try_frames.last_mut().unwrap();
                                last.state = TryState::Finally;
                                last.resolve_kind = ResolveKind::Normal;
                                last.value = JsValue::UNDEFINED;
                                last.saved_eval_result = self.eval_result;
                                self.pc = tf.finally_addr as usize;
                            } else {
                                self.try_frames.pop();
                                self.pc = tf.exit_addr;
                            }
                        }
                    }
                    sync_from_self!();
                }
                // 50: InitTryCatch
                50 => {
                    sp -= 4;
                    let exit_addr = self.stack[sp].to_i32_fast() as usize;
                    let catch_addr = self.stack[sp + 1].to_i32_fast();
                    let finally_addr = self.stack[sp + 2].to_i32_fast();
                    let catch_name = self.stack[sp + 3].as_str();
                    self.try_frames.push(TryFrame {
                        saved_scope: scope,
                        saved_sp: sp,
                        state: TryState::Try,
                        resolve_kind: ResolveKind::Normal,
                        value: JsValue::UNDEFINED,
                        exit_addr,
                        catch_addr,
                        finally_addr,
                        catch_var: catch_name,
                        break_addr: 0,
                        break_depth: 0,
                        saved_eval_result: JsValue::UNDEFINED,
                        disposables_id: 0,
                        awaiting_disposal: false,
                    });
                }
                // 51: Call | 53: CallAsEval
                51 | 53 => {
                    sp -= 1;
                    let count = self.stack[sp].to_i32_fast() as usize;
                    let arg_start = sp - count;
                    let key = self.stack[arg_start - 1];
                    let target = self.stack[arg_start - 2];
                    let ret_dst = arg_start - 2;
                    let callee = match self.get_property_or_env(target, key) {
                        Ok(PropGet::Value(v)) => v,
                        Ok(PropGet::Getter(_, _)) | Ok(PropGet::ProxyTrap { .. }) | Ok(PropGet::WithUnscopables { .. }) => JsValue::UNDEFINED,
                        Err(err) => handle_throw!(err),
                    };
                    let this_for_call = if target.as_obj().map_or(false, |r| matches!(self.heap.get(r), HeapObj::Env(_))) {
                        JsValue::UNDEFINED
                    } else if let Some(r) = target.as_obj() {
                        if let HeapObj::SuperRef(sr) = self.heap.get(r) {
                            sr.receiver
                        } else {
                            target
                        }
                    } else {
                        target
                    };
                    sync_to_self!();
                    match self.invoke_callable(callee, this_for_call, arg_start, count, ret_dst, INVOKE_APPLY, op == 53) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                // 52: CallResolved | 54: CallAsEvalResolved
                52 | 54 => {
                    let count = self.stack[sp - 1].to_i32_fast() as usize;
                    let arg_start = sp - 1 - count;
                    let callee = self.stack[arg_start - 1];
                    if count > 0 && self.stack[arg_start].is_obj() {
                        if let Some(cr) = callee.as_obj() {
                            if let HeapObj::NativeFn(nf) = self.heap.get(cr) {
                                let hint = match nf.id {
                                    B_NUMBER_CTOR | B_BIGINT_CTOR => Some("number"),
                                    B_STRING_CTOR | B_SYMBOL_CTOR | B_SYMBOL_FOR => Some("string"),
                                    _ => None,
                                };
                                if let Some(h) = hint {
                                    sync_to_self!();
                                    match self.coerce_object_at(arg_start, h, op_pc) {
                                        CoerceOutcome::Ready => {}
                                        CoerceOutcome::Called => { sync_from_self!(); continue; }
                                        CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                                    }
                                }
                            }
                        }
                    }
                    sp -= 1;
                    let target = self.stack[arg_start - 3];
                    let ret_dst = arg_start - 3;
                    let this_for_call = if target.as_obj().map_or(false, |r| matches!(self.heap.get(r), HeapObj::Env(_))) {
                        JsValue::UNDEFINED
                    } else if let Some(r) = target.as_obj() {
                        if let HeapObj::SuperRef(sr) = self.heap.get(r) {
                            sr.receiver
                        } else {
                            target
                        }
                    } else {
                        target
                    };
                    sync_to_self!();
                    match self.invoke_callable(callee, this_for_call, arg_start, count, ret_dst, INVOKE_APPLY, op == 54) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                // 55: New
                55 => {
                    let count = self.stack[sp - 1].to_i32_fast() as usize;
                    let arg_start = sp - 1 - count;
                    let callee = self.stack[arg_start - 1];
                    if count > 0 && self.stack[arg_start].is_obj() {
                        if let Some(cr) = callee.as_obj() {
                            if let HeapObj::NativeFn(nf) = self.heap.get(cr) {
                                let hint = match nf.id {
                                    B_NUMBER_CTOR => Some("number"),
                                    B_STRING_CTOR => Some("string"),
                                    _ => None,
                                };
                                if let Some(h) = hint {
                                    sync_to_self!();
                                    match self.coerce_object_at(arg_start, h, op_pc) {
                                        CoerceOutcome::Ready => {}
                                        CoerceOutcome::Called => { sync_from_self!(); continue; }
                                        CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                                    }
                                }
                            }
                        }
                    }
                    sp -= 1;
                    let ret_dst = arg_start - 1;
                    sync_to_self!();
                    match self.invoke_callable(callee, JsValue::UNDEFINED, arg_start, count, ret_dst, INVOKE_CONSTRUCT, false) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                // 56: CallValue
                56 => {
                    let count = self.stack[sp - 1].to_i32_fast() as usize;
                    let arg_start = sp - 1 - count;
                    let callee = self.stack[arg_start - 1];
                    if count > 0 && self.stack[arg_start].is_obj() {
                        if let Some(cr) = callee.as_obj() {
                            if let HeapObj::NativeFn(nf) = self.heap.get(cr) {
                                let hint = match nf.id {
                                    B_NUMBER_CTOR | B_BIGINT_CTOR => Some("number"),
                                    B_STRING_CTOR | B_SYMBOL_CTOR | B_SYMBOL_FOR => Some("string"),
                                    _ => None,
                                };
                                if let Some(h) = hint {
                                    sync_to_self!();
                                    match self.coerce_object_at(arg_start, h, op_pc) {
                                        CoerceOutcome::Ready => {}
                                        CoerceOutcome::Called => { sync_from_self!(); continue; }
                                        CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                                    }
                                }
                            }
                        }
                    }
                    sp -= 1;
                    let ret_dst = arg_start - 1;
                    sync_to_self!();
                    match self.invoke_callable(callee, JsValue::UNDEFINED, arg_start, count, ret_dst, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                // 57: ExpandArgumentArray
                57 => {
                    sp -= 1;
                    let arr_val = self.stack[sp];
                    if let Some(ar) = arr_val.as_obj() {
                        if let HeapObj::Array(arr) = self.heap.get(ar) {
                            let elems = arr.elements.clone();
                            let len = elems.len();
                            self.ensure_stack(sp + len + 1);
                            for e in elems {
                                self.stack[sp] = if e.is_empty() { JsValue::UNDEFINED } else { e };
                                sp += 1;
                            }
                            self.stack[sp] = JsValue::from_i32(len as i32);
                            sp += 1;
                            continue;
                        }
                    }
                    let err = make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.type_error_proto,
                        "TypeError",
                        "ExpandArgumentArray expects an array",
                    );
                    handle_throw!(err);
                }
                // 58: Typeof
                58 => {
                    let v = self.stack[sp - 1];
                    self.stack[sp - 1] = JsValue::from_str(self.typeof_val(v));
                }
                // 59: ToPropertyKey
                59 => {
                    if self.stack[sp - 1].is_obj() {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 1, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    let v = self.stack[sp - 1];
                    if !v.is_sym() {
                        let k = self.to_str_key(v);
                        self.stack[sp - 1] = JsValue::from_str(k);
                    }
                }
                // 60: TypeofReference
                60 => {
                    let target_peek = self.stack[sp - 2];
                    let is_env = target_peek.as_obj().map_or(false, |r| matches!(self.heap.get(r), HeapObj::Env(_)));
                    if !target_peek.is_nullish() && !is_env && self.is_coercible_key(self.stack[sp - 1]) {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 1, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 2;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    if let Some(tr) = target.as_obj() {
                        if matches!(self.heap.get(tr), HeapObj::Env(_)) {
                            let k = self.to_str_key(key);
                            let is_tdz = self
                                .heap
                                .env_resolve_opt(tr, k)
                                .map_or(false, |(er, slot)| (self.heap.get_env(er).get_flag(slot) & SLOT_TDZ) != 0);
                            if is_tdz {
                                let err = make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.reference_error_proto,
                                    "ReferenceError",
                                    "Cannot access variable before initialization",
                                );
                                handle_throw!(err);
                            }
                        }
                    }
                    match self.get_property_or_env(target, key) {
                        Ok(PropGet::Value(val)) => {
                            self.stack[sp] = JsValue::from_str(self.typeof_val(val));
                            sp += 1;
                        }
                        Ok(PropGet::Getter(getter, recv)) => {
                            let ret_dst = sp;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            match self.invoke_callable(JsValue::from_obj(getter), recv, ret_dst, 0, ret_dst, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    if self.frames.len() > saved_flen {
                                        self.frames[saved_flen].kind = FrameType::TypeofResult;
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let val = self.stack[ret_dst];
                                    self.stack[ret_dst] = JsValue::from_str(self.typeof_val(val));
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target: pt, key: pk, receiver }) => {
                            let ret_dst = sp;
                            self.ensure_stack(ret_dst + 4);
                            self.stack[ret_dst] = JsValue::from_obj(pt);
                            self.stack[ret_dst + 1] = pk;
                            self.stack[ret_dst + 2] = receiver;
                            sp = ret_dst + 3;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), ret_dst, 3, ret_dst, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    if self.frames.len() > saved_flen {
                                        self.frames[saved_flen].kind = FrameType::TypeofResult;
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let val = self.stack[ret_dst];
                                    self.stack[ret_dst] = JsValue::from_str(self.typeof_val(val));
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::WithUnscopables { .. }) => {
                            self.stack[sp] = JsValue::from_str(self.wk.typeof_undefined);
                            sp += 1;
                        }
                        Err(err) => {
                            if is_env {
                                self.stack[sp] = JsValue::from_str(self.wk.typeof_undefined);
                                sp += 1;
                            } else {
                                handle_throw!(err);
                            }
                        }
                    }
                }
                // 61: TypeofStaticReference | 62: TypeofStaticReferenceUnchecked
                61 | 62 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    sp -= 2;
                    let er = self.heap.env_outer(scope, depth);
                    let env = self.heap.get_env(er);
                    if op == 61 && (env.get_flag(idx) & SLOT_TDZ) != 0 {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.reference_error_proto,
                            "ReferenceError",
                            "Cannot access variable before initialization",
                        );
                        handle_throw!(err);
                    }
                    let val = env.get_slot(idx);
                    self.stack[sp] = JsValue::from_str(self.typeof_val(val));
                    sp += 1;
                }
                // 63: InstanceOf
                63 => {
                    sp -= 1;
                    let right = self.stack[sp];
                    let left = self.stack[sp - 1];
                    let Some(rr) = right.as_obj() else {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Right-hand side of 'instanceof' is not an object",
                        );
                        handle_throw!(err);
                    };
                    let ic = InstanceOfCont {
                        left,
                        right,
                        calling_method: false,
                        ret_slot: sp - 1,
                        next_pc: pc,
                        caller_prog_id: self.prog_id,
                        caller_scope: scope,
                        caller_arg_base: self.arg_base,
                        caller_arg_count: self.arg_count,
                        caller_is_top_level: self.is_top_level,
                        caller_is_eval: self.is_eval,
                        caller_this_val: self.this_val,
                        caller_callee: self.callee,
                        caller_invoke_type: self.invoke_type,
                        caller_strict: self.strict,
                        caller_try_base: self.try_base,
                    };
                    match self.get_property_or_env(right, JsValue::from_sym(SYM_HAS_INSTANCE)) {
                        Err(err) => handle_throw!(err),
                        Ok(PropGet::Getter(getter, recv)) => {
                            sync_to_self!();
                            let slot = sp - 1;
                            self.sp = slot;
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::InstanceOfCheck(ic));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::Returned => {
                                    let handler = self.stack[slot];
                                    self.advance_instanceof(ic, handler);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::Throw(err) => handle_throw!(err),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                            }
                        }
                        Ok(PropGet::Value(handler)) if !handler.is_nullish() => {
                            sync_to_self!();
                            self.advance_instanceof(ic, handler);
                            sync_from_self!();
                            continue;
                        }
                        _ => {
                            match self.ordinary_has_instance(left, rr) {
                                Ok(found) => self.stack[sp - 1] = JsValue::from_bool(found),
                                Err(err) => handle_throw!(err),
                            }
                        }
                    }
                }
                // 64: GetPropertyIterator (for..in)
                64 => {
                    let target = self.stack[sp - 1];
                    let mut keys: Vec<StrRef> = Vec::new();
                    let mut seen: Vec<StrRef> = Vec::new();
                    let mut mns_tdz_err: Option<StrRef> = None;
                    if target.is_str() {
                        let slen = self.strings.get(target.as_str_unchecked()).len();
                        for i in 0..slen {
                            let ks = self.strings.intern_str(&i.to_string());
                            seen.push(ks);
                            keys.push(ks);
                        }
                    } else if let Some(mut cur) = target.as_obj() {
                        for _ in 0..64 {
                            if let HeapObj::Object(o) = self.heap.get(cur) {
                                if let Some(mns) = &o.module_ns {
                                    for &(_, tenv, tname) in mns.iter() {
                                        let te = self.heap.get_env(tenv);
                                        if let Some(slot) = te.resolve_index(tname) {
                                            if (te.get_flag(slot) & SLOT_TDZ) != 0 {
                                                mns_tdz_err = Some(tname);
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                            if mns_tdz_err.is_some() {
                                break;
                            }
                            let mut idx_keys: Vec<(u32, StrRef)> = Vec::new();
                            let mut str_keys: Vec<StrRef> = Vec::new();
                            match self.heap.get(cur) {
                                HeapObj::Array(arr) => {
                                    let alen = arr.elements.len();
                                    let present: Vec<u32> = (0..alen)
                                        .filter(|&i| !arr.elements[i].is_empty())
                                        .map(|i| i as u32)
                                        .collect();
                                    for i in present {
                                        let ks = self.strings.intern_str(&i.to_string());
                                        if !seen.contains(&ks) {
                                            seen.push(ks);
                                            idx_keys.push((i, ks));
                                        }
                                    }
                                }
                                HeapObj::TypedArray(ta) => {
                                    let live_len = ta.effective_length(&self.heap).unwrap_or(0);
                                    for i in 0..live_len {
                                        let ks = self.strings.intern_str(&i.to_string());
                                        if !seen.contains(&ks) {
                                            seen.push(ks);
                                            idx_keys.push((i as u32, ks));
                                        }
                                    }
                                }
                                HeapObj::Object(o) => {
                                    if let Some(pv) = o.primitive {
                                        if pv.is_str() {
                                            let slen = self.strings.get(pv.as_str_unchecked()).len();
                                            for i in 0..slen {
                                                let ks = self.strings.intern_str(&i.to_string());
                                                if !seen.contains(&ks) {
                                                    seen.push(ks);
                                                    idx_keys.push((i as u32, ks));
                                                }
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                            let is_mns = matches!(self.heap.get(cur), HeapObj::Object(o) if o.module_ns.is_some());
                            if let Some(props) = self.heap.own_props(cur) {
                                for (k, d) in props {
                                    if let PropKey::Str(sr) = k {
                                        if seen.contains(sr) {
                                            continue;
                                        }
                                        seen.push(*sr);
                                        if !d.enumerable {
                                            continue;
                                        }
                                        if !is_mns {
                                            let s = self.strings.get(*sr).to_rust_string();
                                            if let Ok(n) = s.parse::<u32>() {
                                                if n < u32::MAX && n.to_string() == s {
                                                    idx_keys.push((n, *sr));
                                                    continue;
                                                }
                                            }
                                        }
                                        str_keys.push(*sr);
                                    }
                                }
                            }
                            if is_mns {
                                str_keys.sort_by(|a, b| self.strings.get(*a).to_utf16().cmp(&self.strings.get(*b).to_utf16()));
                            } else {
                                idx_keys.sort_by_key(|&(n, _)| n);
                                for (_, ks) in idx_keys {
                                    keys.push(ks);
                                }
                            }
                            keys.extend(str_keys);
                            match self.heap.proto_of(cur) {
                                Some(next) => cur = next,
                                None => break,
                            }
                        }
                    }
                    if let Some(tname) = mns_tdz_err {
                        let nstr = self.strings.get(tname).to_rust_string();
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.reference_error_proto,
                            "ReferenceError",
                            &format!("Cannot access '{nstr}' before initialization"),
                        );
                        handle_throw!(err);
                    }
                    let it = self.heap.alloc(HeapObj::Iterator(JsIterator {
                        kind: JsIterKind::Keys(target.as_obj(), keys),
                        index: 0,
                        done: false,
                        proto: Some(self.realm.array_iterator_proto),
                    }));
                    self.stack[sp - 1] = JsValue::from_obj(it);
                }
                // 65: GetIterator (for..of — supports custom `[Symbol.iterator]` + built-ins + getters/Proxies)
                65 => {
                    let iterable = self.stack[sp - 1];
                    let slot = sp - 1;
                    let make_cag = |this: &Self, scope: GcRef, pc: usize| CallAfterGetCont {
                        receiver: iterable,
                        ret_dst: slot,
                        fallback_sync_iter: false,
                        err_kind: 0,
                        cache_wrapper: None,
                        next_pc: pc,
                        caller_prog_id: this.prog_id,
                        caller_scope: scope,
                        caller_arg_base: this.arg_base,
                        caller_arg_count: this.arg_count,
                        caller_is_top_level: this.is_top_level,
                        caller_is_eval: this.is_eval,
                        caller_this_val: this.this_val,
                        caller_callee: this.callee,
                        caller_invoke_type: this.invoke_type,
                        caller_strict: this.strict,
                        caller_try_base: this.try_base,
                    };
                    let iter_method = match self.get_property_or_env(iterable, JsValue::from_sym(SYM_ITERATOR)) {
                        Ok(PropGet::Value(v)) => v,
                        Ok(PropGet::Getter(getter, recv)) => {
                            let cag = make_cag(self, scope, pc);
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 2);
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, 0, arg_start, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::CallAfterGet(cag));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::Returned => {
                                    let v = self.stack[arg_start];
                                    self.resume_call_after_get(cag, v);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
                            let cag = make_cag(self, scope, pc);
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 4);
                            self.stack[arg_start] = JsValue::from_obj(target);
                            self.stack[arg_start + 1] = key;
                            self.stack[arg_start + 2] = receiver;
                            sp = arg_start + 3;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, arg_start, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::CallAfterGet(cag));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::Returned => {
                                    let v = self.stack[arg_start];
                                    self.resume_call_after_get(cag, v);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::WithUnscopables { .. }) => JsValue::UNDEFINED,
                        Err(err) => handle_throw!(err),
                    };
                    if iter_method.is_nullish() || !iter_method.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Value is not iterable",
                        );
                        handle_throw!(err);
                    }
                    sync_to_self!();
                    let saved_flen = self.frames.len();
                    match self.invoke_callable(iter_method, iterable, sp, 0, slot, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame => {
                            if self.frames.len() > saved_flen {
                                self.frames[saved_flen].kind = FrameType::WrapCustomIter;
                            }
                            sync_from_self!();
                        }
                        CallOutcome::Returned => {
                            if let Some(ir) = self.stack[slot].as_obj() {
                                if !matches!(self.heap.get(ir), HeapObj::Iterator(_)) {
                                    let wrapped = self.heap.alloc(HeapObj::Iterator(JsIterator {
                                        kind: JsIterKind::Custom(ir, JsValue::EMPTY),
                                        index: 0,
                                        done: false,
                                        proto: None,
                                    }));
                                    self.stack[slot] = JsValue::from_obj(wrapped);
                                }
                            }
                            sync_from_self!();
                        }
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                // 66: GetAsyncIterator (for await..of — checks `[Symbol.asyncIterator]`, falls back to `[Symbol.iterator]`)
                66 => {
                    let iterable = self.stack[sp - 1];
                    let slot = sp - 1;
                    let make_cag = |this: &Self, scope: GcRef, pc: usize, fb: bool| CallAfterGetCont {
                        receiver: iterable,
                        ret_dst: slot,
                        fallback_sync_iter: fb,
                        cache_wrapper: None,
                        err_kind: 1,
                        next_pc: pc,
                        caller_prog_id: this.prog_id,
                        caller_scope: scope,
                        caller_arg_base: this.arg_base,
                        caller_arg_count: this.arg_count,
                        caller_is_top_level: this.is_top_level,
                        caller_is_eval: this.is_eval,
                        caller_this_val: this.this_val,
                        caller_callee: this.callee,
                        caller_invoke_type: this.invoke_type,
                        caller_strict: this.strict,
                        caller_try_base: this.try_base,
                    };
                    let async_m = match self.get_property_or_env(iterable, JsValue::from_sym(SYM_ASYNC_ITERATOR)) {
                        Ok(PropGet::Value(v)) => v,
                        Ok(PropGet::Getter(getter, recv)) => {
                            let cag = make_cag(self, scope, pc, true);
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 2);
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, 0, arg_start, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::CallAfterGet(cag));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::Returned => {
                                    let v = self.stack[arg_start];
                                    self.resume_call_after_get(cag, v);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
                            let cag = make_cag(self, scope, pc, true);
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 4);
                            self.stack[arg_start] = JsValue::from_obj(target);
                            self.stack[arg_start + 1] = key;
                            self.stack[arg_start + 2] = receiver;
                            sp = arg_start + 3;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, arg_start, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::CallAfterGet(cag));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::Returned => {
                                    let v = self.stack[arg_start];
                                    self.resume_call_after_get(cag, v);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Err(err) => handle_throw!(err),
                        _ => JsValue::UNDEFINED,
                    };
                    let is_sync_fallback = async_m.is_nullish();
                    let iter_method = if !is_sync_fallback {
                        async_m
                    } else {
                        match self.get_property_or_env(iterable, JsValue::from_sym(SYM_ITERATOR)) {
                            Ok(PropGet::Value(v)) => v,
                            Ok(PropGet::Getter(getter, recv)) => {
                                let cag = make_cag(self, scope, pc, false);
                                let arg_start = sp;
                                self.ensure_stack(arg_start + 2);
                                sync_to_self!();
                                let saved_flen = self.frames.len();
                                let saved_glen = self.gen_callers.len();
                                match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, 0, arg_start, INVOKE_APPLY, false) {
                                    CallOutcome::EnteredFrame => {
                                        let cidx = self.continuations.len();
                                        self.continuations.push(NativeContinuation::CallAfterGet(cag));
                                        self.attach_continuation(saved_flen, saved_glen, cidx);
                                        sync_from_self!();
                                        continue;
                                    }
                                    CallOutcome::Returned => {
                                        let v = self.stack[arg_start];
                                        self.resume_call_after_get(cag, v);
                                        sync_from_self!();
                                        continue;
                                    }
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                }
                            }
                            Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
                                let cag = make_cag(self, scope, pc, false);
                                let arg_start = sp;
                                self.ensure_stack(arg_start + 4);
                                self.stack[arg_start] = JsValue::from_obj(target);
                                self.stack[arg_start + 1] = key;
                                self.stack[arg_start + 2] = receiver;
                                sp = arg_start + 3;
                                sync_to_self!();
                                let saved_flen = self.frames.len();
                                let saved_glen = self.gen_callers.len();
                                match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, arg_start, INVOKE_APPLY, false) {
                                    CallOutcome::EnteredFrame => {
                                        let cidx = self.continuations.len();
                                        self.continuations.push(NativeContinuation::CallAfterGet(cag));
                                        self.attach_continuation(saved_flen, saved_glen, cidx);
                                        sync_from_self!();
                                        continue;
                                    }
                                    CallOutcome::Returned => {
                                        let v = self.stack[arg_start];
                                        self.resume_call_after_get(cag, v);
                                        sync_from_self!();
                                        continue;
                                    }
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                }
                            }
                            Err(err) => handle_throw!(err),
                            _ => JsValue::UNDEFINED,
                        }
                    };
                    if iter_method.is_nullish() || !iter_method.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                        let err = make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError", "Value is not async iterable",
                        );
                        handle_throw!(err);
                    }
                    sync_to_self!();
                    let saved_flen = self.frames.len();
                    match self.invoke_callable(iter_method, iterable, sp, 0, slot, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame => {
                            if is_sync_fallback && self.frames.len() > saved_flen {
                                self.frames[saved_flen].kind = FrameType::WrapAsyncFromSyncIter;
                            }
                            sync_from_self!();
                        }
                        CallOutcome::Returned => {
                            if is_sync_fallback {
                                if let Some(ir) = self.stack[slot].as_obj() {
                                    let wrapped = self.heap.alloc(HeapObj::Iterator(JsIterator {
                                        kind: JsIterKind::AsyncFromSync(ir),
                                        index: 0,
                                        done: false,
                                        proto: None,
                                    }));
                                    self.stack[slot] = JsValue::from_obj(wrapped);
                                }
                            }
                            sync_from_self!();
                        }
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                // 67: IteratorNext | 68: AsyncIteratorNext | 70: NextEntry
                67 | 68 | 70 => {
                    let mut iter_val = self.stack[sp - 1];
                    let mut cache_wrapper: Option<GcRef> = None;
                    let mut cached_next_fn: Option<JsValue> = None;
                    let mut is_async_from_sync = false;
                    // Fast path for built-in JsIterator (no frame push!)
                    if let Some(ir) = iter_val.as_obj() {
                        let iter_target = match self.heap.get(ir) {
                            HeapObj::Iterator(it) => match it.kind {
                                JsIterKind::Custom(inner, nf) => {
                                    iter_val = JsValue::from_obj(inner);
                                    if !nf.is_empty() {
                                        cached_next_fn = Some(nf);
                                    } else {
                                        cache_wrapper = Some(ir);
                                    }
                                    None
                                }
                                JsIterKind::AsyncFromSync(inner) => {
                                    is_async_from_sync = true;
                                    if matches!(self.heap.get(inner), HeapObj::Iterator(_)) {
                                        Some(inner)
                                    } else {
                                        iter_val = JsValue::from_obj(inner);
                                        None
                                    }
                                }
                                _ => Some(ir),
                            },
                            _ => None,
                        };
                        if let Some(builtin_ir) = iter_target {
                            if let Some((done, val)) = advance_builtin_iterator(builtin_ir, &mut self.heap, &mut self.strings, &self.realm) {
                                if op == 68 && is_async_from_sync {
                                    let result_p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                                    let ret_dst = sp - 1;
                                    if let Some(pr) = val.as_obj().filter(|&r| matches!(self.heap.get(r), HeapObj::Promise(_))) {
                                        let ctor_key = JsValue::from_str(self.wk.constructor);
                                        match self.get_property_or_env(val, ctor_key) {
                                            Ok(PropGet::Value(cv)) => {
                                                let wp = if cv == JsValue::from_obj(self.realm.promise_ctor) {
                                                    pr
                                                } else {
                                                    let p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                                                    self.settle_promise(p, false, val);
                                                    p
                                                };
                                                self.attach_promise_reaction(wp, PromiseReaction::AsyncFromSyncWrap { result_p, done });
                                                self.stack[ret_dst] = JsValue::from_obj(result_p);
                                            }
                                            Ok(PropGet::Getter(getter, recv)) => {
                                                let prc = PromiseResolveCtorCont {
                                                    awaited: val,
                                                    async_from_sync: Some((result_p, done, ret_dst)),
                                                    saved_sp: sp,
                                                    next_pc: pc,
                                                    caller_prog_id: self.prog_id,
                                                    caller_scope: scope,
                                                    caller_arg_base: self.arg_base,
                                                    caller_arg_count: self.arg_count,
                                                    caller_is_top_level: self.is_top_level,
                                                    caller_is_eval: self.is_eval,
                                                    caller_this_val: self.this_val,
                                                    caller_callee: self.callee,
                                                    caller_invoke_type: self.invoke_type,
                                                    caller_strict: self.strict,
                                                    caller_try_base: self.try_base,
                                                };
                                                let arg_start = sp;
                                                self.ensure_stack(arg_start + 2);
                                                sync_to_self!();
                                                let saved_flen = self.frames.len();
                                                let saved_glen = self.gen_callers.len();
                                                match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, 0, arg_start, INVOKE_APPLY, false) {
                                                    CallOutcome::EnteredFrame => {
                                                        let cidx = self.continuations.len();
                                                        self.continuations.push(NativeContinuation::PromiseResolveCtor(prc));
                                                        self.attach_continuation(saved_flen, saved_glen, cidx);
                                                        sync_from_self!();
                                                        continue;
                                                    }
                                                    CallOutcome::Returned => {
                                                        let cv = self.stack[arg_start];
                                                        self.resume_promise_resolve_ctor(prc, cv);
                                                        sync_from_self!();
                                                        continue;
                                                    }
                                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                                    CallOutcome::Throw(err) => {
                                                        self.settle_promise(result_p, true, err);
                                                        self.stack[ret_dst] = JsValue::from_obj(result_p);
                                                        sync_from_self!();
                                                        continue;
                                                    }
                                                }
                                            }
                                            Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
                                                let prc = PromiseResolveCtorCont {
                                                    awaited: val,
                                                    async_from_sync: Some((result_p, done, ret_dst)),
                                                    saved_sp: sp,
                                                    next_pc: pc,
                                                    caller_prog_id: self.prog_id,
                                                    caller_scope: scope,
                                                    caller_arg_base: self.arg_base,
                                                    caller_arg_count: self.arg_count,
                                                    caller_is_top_level: self.is_top_level,
                                                    caller_is_eval: self.is_eval,
                                                    caller_this_val: self.this_val,
                                                    caller_callee: self.callee,
                                                    caller_invoke_type: self.invoke_type,
                                                    caller_strict: self.strict,
                                                    caller_try_base: self.try_base,
                                                };
                                                let arg_start = sp;
                                                self.ensure_stack(arg_start + 4);
                                                self.stack[arg_start] = JsValue::from_obj(target);
                                                self.stack[arg_start + 1] = key;
                                                self.stack[arg_start + 2] = receiver;
                                                sp = arg_start + 3;
                                                sync_to_self!();
                                                let saved_flen = self.frames.len();
                                                let saved_glen = self.gen_callers.len();
                                                match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, arg_start, INVOKE_APPLY, false) {
                                                    CallOutcome::EnteredFrame => {
                                                        let cidx = self.continuations.len();
                                                        self.continuations.push(NativeContinuation::PromiseResolveCtor(prc));
                                                        self.attach_continuation(saved_flen, saved_glen, cidx);
                                                        sync_from_self!();
                                                        continue;
                                                    }
                                                    CallOutcome::Returned => {
                                                        let cv = self.stack[arg_start];
                                                        self.resume_promise_resolve_ctor(prc, cv);
                                                        sync_from_self!();
                                                        continue;
                                                    }
                                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                                    CallOutcome::Throw(err) => {
                                                        self.settle_promise(result_p, true, err);
                                                        self.stack[ret_dst] = JsValue::from_obj(result_p);
                                                        sync_from_self!();
                                                        continue;
                                                    }
                                                }
                                            }
                                            Err(err) => {
                                                self.settle_promise(result_p, true, err);
                                                self.stack[ret_dst] = JsValue::from_obj(result_p);
                                            }
                                            _ => {
                                                let p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                                                self.settle_promise(p, false, val);
                                                self.attach_promise_reaction(p, PromiseReaction::AsyncFromSyncWrap { result_p, done });
                                                self.stack[ret_dst] = JsValue::from_obj(result_p);
                                            }
                                        }
                                    } else {
                                        let wp = if val.is_obj() {
                                            let p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                                            self.settle_promise(p, false, val);
                                            p
                                        } else {
                                            self.alloc_promise(PROMISE_FULFILLED, val)
                                        };
                                        self.attach_promise_reaction(wp, PromiseReaction::AsyncFromSyncWrap { result_p, done });
                                        self.stack[ret_dst] = JsValue::from_obj(result_p);
                                    }
                                    continue;
                                }
                                self.stack[sp - 1] = self.make_iter_result(val, done);
                                continue;
                            }
                        }
                    }
                    let slot = sp - 1;
                    if let Some(nf) = cached_next_fn {
                        sync_to_self!();
                        match self.invoke_callable(nf, iter_val, sp, 0, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                            CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CallOutcome::CompileRequest => return StepResult::CompileRequest,
                            CallOutcome::Throw(err) => handle_throw!(err),
                        }
                        continue;
                    }
                    let make_cag = |this: &Self, scope: GcRef, pc: usize| CallAfterGetCont {
                        receiver: iter_val,
                        ret_dst: slot,
                        fallback_sync_iter: false,
                        err_kind: 2,
                        cache_wrapper,
                        next_pc: pc,
                        caller_prog_id: this.prog_id,
                        caller_scope: scope,
                        caller_arg_base: this.arg_base,
                        caller_arg_count: this.arg_count,
                        caller_is_top_level: this.is_top_level,
                        caller_is_eval: this.is_eval,
                        caller_this_val: this.this_val,
                        caller_callee: this.callee,
                        caller_invoke_type: this.invoke_type,
                        caller_strict: this.strict,
                        caller_try_base: this.try_base,
                    };
                    // General path: invoke `iter.next()` non-reentrantly (covers Generators, custom iterators, getters & Proxies!)
                    let next_fn = match self.get_property_or_env(iter_val, JsValue::from_str(self.wk.next)) {
                        Ok(PropGet::Value(v)) => v,
                        Ok(PropGet::Getter(getter, recv)) => {
                            let cag = make_cag(self, scope, pc);
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 2);
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, 0, arg_start, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::CallAfterGet(cag));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::Returned => {
                                    let v = self.stack[arg_start];
                                    self.resume_call_after_get(cag, v);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
                            let cag = make_cag(self, scope, pc);
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 4);
                            self.stack[arg_start] = JsValue::from_obj(target);
                            self.stack[arg_start + 1] = key;
                            self.stack[arg_start + 2] = receiver;
                            sp = arg_start + 3;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, arg_start, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::CallAfterGet(cag));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::Returned => {
                                    let v = self.stack[arg_start];
                                    self.resume_call_after_get(cag, v);
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::WithUnscopables { .. }) => JsValue::UNDEFINED,
                        Err(err) => handle_throw!(err),
                    };
                    if let Some(wr) = cache_wrapper {
                        if let HeapObj::Iterator(it) = self.heap.get_mut(wr) {
                            if let JsIterKind::Custom(_, ref mut nf) = it.kind {
                                *nf = next_fn;
                            }
                        }
                    }
                    sync_to_self!();
                    match self.invoke_callable(next_fn, iter_val, sp, 0, slot, INVOKE_APPLY, false) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                // 69: IteratorClose
                69 => {
                    sp -= 2; // iteratorRecord, suppressErrors
                    let mut iter_val = self.stack[sp];
                    if let Some(ir) = iter_val.as_obj() {
                        if let HeapObj::Iterator(it) = self.heap.get(ir) {
                            if let JsIterKind::Custom(inner, _) | JsIterKind::AsyncFromSync(inner) = it.kind {
                                iter_val = JsValue::from_obj(inner);
                            }
                        }
                    }
                    let suppress = self.is_truthy(self.stack[sp + 1]);
                    let ret_key = JsValue::from_str(self.strings.intern_str("return"));
                    let saved_sp = sp;
                    match self.get_property_or_env(iter_val, ret_key) {
                        Ok(PropGet::Value(ret_fn)) => {
                            if !ret_fn.is_nullish() {
                                if !ret_fn.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                                    if !suppress {
                                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Iterator return is not a function");
                                        handle_throw!(err);
                                    }
                                } else {
                                    let ic = IterCloseCont {
                                        stage: 1,
                                        iter_val,
                                        suppress,
                                        saved_sp,
                                        next_pc: pc,
                                        caller_prog_id: self.prog_id,
                                        caller_scope: scope,
                                        caller_arg_base: self.arg_base,
                                        caller_arg_count: self.arg_count,
                                        caller_is_top_level: self.is_top_level,
                                        caller_is_eval: self.is_eval,
                                        caller_this_val: self.this_val,
                                        caller_callee: self.callee,
                                        caller_invoke_type: self.invoke_type,
                                        caller_strict: self.strict,
                                        caller_try_base: self.try_base,
                                    };
                                    sync_to_self!();
                                    let saved_flen = self.frames.len();
                                    let saved_glen = self.gen_callers.len();
                                    match self.invoke_callable(ret_fn, iter_val, saved_sp, 0, saved_sp, INVOKE_APPLY, false) {
                                        CallOutcome::EnteredFrame => {
                                            let cidx = self.continuations.len();
                                            self.continuations.push(NativeContinuation::IterClose(ic));
                                            self.attach_continuation(saved_flen, saved_glen, cidx);
                                            sync_from_self!();
                                        }
                                        CallOutcome::Returned => {
                                            let res = self.stack[saved_sp];
                                            self.sp = saved_sp;
                                            sync_from_self!();
                                            if !suppress && !res.is_obj() {
                                                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Iterator result is not an object");
                                                handle_throw!(err);
                                            }
                                        }
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => {
                                            if !suppress {
                                                handle_throw!(err);
                                            }
                                            sync_from_self!();
                                        }
                                    }
                                }
                            }
                        }
                        Ok(PropGet::Getter(getter, recv)) => {
                            let ic = IterCloseCont {
                                stage: 0,
                                iter_val,
                                suppress,
                                saved_sp,
                                next_pc: pc,
                                caller_prog_id: self.prog_id,
                                caller_scope: scope,
                                caller_arg_base: self.arg_base,
                                caller_arg_count: self.arg_count,
                                caller_is_top_level: self.is_top_level,
                                caller_is_eval: self.is_eval,
                                caller_this_val: self.this_val,
                                caller_callee: self.callee,
                                caller_invoke_type: self.invoke_type,
                                caller_strict: self.strict,
                                caller_try_base: self.try_base,
                            };
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(getter), recv, saved_sp, 0, saved_sp, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::IterClose(ic));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let ret_fn = self.stack[saved_sp];
                                    self.sp = saved_sp;
                                    self.resume_native_continuation_iter_close_from_getter(ic, ret_fn);
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => {
                                    if !suppress {
                                        handle_throw!(err);
                                    }
                                    sync_from_self!();
                                }
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, target, handler, .. }) => {
                            let ic = IterCloseCont {
                                stage: 0,
                                iter_val,
                                suppress,
                                saved_sp,
                                next_pc: pc,
                                caller_prog_id: self.prog_id,
                                caller_scope: scope,
                                caller_arg_base: self.arg_base,
                                caller_arg_count: self.arg_count,
                                caller_is_top_level: self.is_top_level,
                                caller_is_eval: self.is_eval,
                                caller_this_val: self.this_val,
                                caller_callee: self.callee,
                                caller_invoke_type: self.invoke_type,
                                caller_strict: self.strict,
                                caller_try_base: self.try_base,
                            };
                            self.ensure_stack(saved_sp + 4);
                            self.stack[saved_sp] = JsValue::from_obj(target);
                            self.stack[saved_sp + 1] = ret_key;
                            self.stack[saved_sp + 2] = iter_val;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), saved_sp, 3, saved_sp, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::IterClose(ic));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let ret_fn = self.stack[saved_sp];
                                    self.sp = saved_sp;
                                    self.resume_native_continuation_iter_close_from_getter(ic, ret_fn);
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => {
                                    if !suppress {
                                        handle_throw!(err);
                                    }
                                    sync_from_self!();
                                }
                            }
                        }
                        Err(err) => {
                            if !suppress {
                                handle_throw!(err);
                            }
                        }
                        _ => {}
                    }
                }
                // 71: EntryIsDone
                71 => {
                    let entry = self.stack[sp - 1];
                    if !entry.is_obj() {
                        let err = make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Iterator result is not an object",
                        );
                        handle_throw!(err);
                    }
                    match self.get_property_or_env(entry, JsValue::from_str(self.wk.done)) {
                        Ok(PropGet::Value(v)) => {
                            self.stack[sp - 1] = JsValue::from_bool(self.is_truthy(v));
                        }
                        Ok(PropGet::Getter(getter, recv)) => {
                            let slot = sp - 1;
                            sync_to_self!();
                            match self.invoke_callable(JsValue::from_obj(getter), recv, sp, 0, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
                            let slot = sp - 1;
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 4);
                            self.stack[arg_start] = JsValue::from_obj(target);
                            self.stack[arg_start + 1] = key;
                            self.stack[arg_start + 2] = receiver;
                            sp = arg_start + 3;
                            sync_to_self!();
                            match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::WithUnscopables { .. }) => {
                            self.stack[sp - 1] = JsValue::FALSE;
                        }
                        Err(err) => handle_throw!(err),
                    }
                }
                // 72: EntryGetValue
                72 => {
                    let entry = self.stack[sp - 1];
                    match self.get_property_or_env(entry, JsValue::from_str(self.wk.value)) {
                        Ok(PropGet::Value(v)) => {
                            self.stack[sp - 1] = v;
                        }
                        Ok(PropGet::Getter(getter, recv)) => {
                            let slot = sp - 1;
                            sync_to_self!();
                            match self.invoke_callable(JsValue::from_obj(getter), recv, sp, 0, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
                            let slot = sp - 1;
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 4);
                            self.stack[arg_start] = JsValue::from_obj(target);
                            self.stack[arg_start + 1] = key;
                            self.stack[arg_start + 2] = receiver;
                            sp = arg_start + 3;
                            sync_to_self!();
                            match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropGet::WithUnscopables { .. }) => {
                            self.stack[sp - 1] = JsValue::UNDEFINED;
                        }
                        Err(err) => handle_throw!(err),
                    }
                }
                // 73: ArrayLiteral
                73 => {
                    maybe_gc!();
                    let arr_ref = self.heap.alloc(HeapObj::Array(JsArray::new(Some(self.realm.array_proto))));
                    self.stack[sp] = JsValue::from_obj(arr_ref);
                    sp += 1;
                }
                // 74: ObjectLiteral
                74 => {
                    maybe_gc!();
                    let obj_ref = self.heap.alloc(HeapObj::Object(JsObject::new(Some(self.realm.object_proto))));
                    self.stack[sp] = JsValue::from_obj(obj_ref);
                    sp += 1;
                }
                // 75: ObjectRest
                75 => {
                    sp -= 1;
                    let excl_count = self.stack[sp].to_i32_fast() as usize;
                    let mut excluded = Vec::with_capacity(excl_count);
                    for _ in 0..excl_count {
                        sp -= 1;
                        excluded.push(self.to_property_key(self.stack[sp]));
                    }
                    let src = self.stack[sp - 1];
                    let mut out = JsObject::new(Some(self.realm.object_proto));
                    let mut pending_getters: Vec<(PropKey, GcRef)> = Vec::new();
                    if src.is_str() {
                        let sr = src.as_str_unchecked();
                        let units: Vec<u16> = self.strings.get(sr).to_utf16();
                        for (i, u) in units.into_iter().enumerate() {
                            let k = PropKey::Str(self.strings.intern_str(&i.to_string()));
                            if !excluded.contains(&k) {
                                let ch = JsValue::from_str(self.strings.intern_utf16(&[u]));
                                prop_list_set_data(&mut out.props, k, ch);
                            }
                        }
                    } else if let Some(sr) = src.as_obj() {
                        if let HeapObj::Proxy(px) = self.heap.get(sr) {
                            let (pt, ph) = (px.target, px.handler);
                            let out_ref = self.heap.alloc(HeapObj::Object(out));
                            let slot = sp - 1;
                            let orc = ObjectRestCont {
                                src,
                                out: out_ref,
                                pending: Vec::new(),
                                index: 0,
                                slot,
                                next_pc: pc,
                                caller_prog_id: self.prog_id,
                                caller_scope: scope,
                                caller_arg_base: self.arg_base,
                                caller_arg_count: self.arg_count,
                                caller_is_top_level: self.is_top_level,
                                caller_is_eval: self.is_eval,
                                caller_this_val: self.this_val,
                                caller_callee: self.callee,
                                caller_invoke_type: self.invoke_type,
                                caller_strict: self.strict,
                                caller_try_base: self.try_base,
                                proxy_stage: 1,
                                proxy_target: Some(pt),
                                proxy_handler: ph,
                                excluded,
                                proxy_keys: Vec::new(),
                                proxy_key_idx: 0,
                            };
                            sync_to_self!();
                            self.drive_object_rest_proxy(orc);
                            sync_from_self!();
                            continue;
                        }
                        if let Some(mut props) = self.heap.own_props(sr).cloned() {
                            // ES262 OrdinaryOwnPropertyKeys: ascending canonical array indices -> string keys -> symbol keys
                            let mut idx_props: Vec<(u32, PropKey, PropDesc)> = Vec::new();
                            let mut str_props: Vec<(PropKey, PropDesc)> = Vec::new();
                            let mut sym_props: Vec<(PropKey, PropDesc)> = Vec::new();
                            for (k, d) in props.drain(..) {
                                match k {
                                    PropKey::Str(ksr) => {
                                        let s = self.strings.get(ksr).to_rust_string();
                                        if let Ok(n) = s.parse::<u32>() {
                                            if n < u32::MAX && n.to_string() == s {
                                                idx_props.push((n, k, d));
                                                continue;
                                            }
                                        }
                                        str_props.push((k, d));
                                    }
                                    PropKey::Sym(_) => sym_props.push((k, d)),
                                }
                            }
                            idx_props.sort_by_key(|(n, _, _)| *n);
                            for (_, k, d) in idx_props { props.push((k, d)); }
                            props.extend(str_props);
                            props.extend(sym_props);
                            for (k, d) in props {
                                if d.enumerable && !excluded.contains(&k) {
                                    match d.kind {
                                        PropKind::Data { value, .. } => {
                                            prop_list_set_data(&mut out.props, k, value);
                                        }
                                        PropKind::Accessor { get, .. } => {
                                            if let Some(g) = get {
                                                pending_getters.push((k, g));
                                            } else {
                                                prop_list_set_data(&mut out.props, k, JsValue::UNDEFINED);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let out_ref = self.heap.alloc(HeapObj::Object(out));
                    if !pending_getters.is_empty() {
                        let slot = sp - 1;
                        let orc = ObjectRestCont {
                            src,
                            out: out_ref,
                            pending: pending_getters,
                            index: 0,
                            slot,
                            next_pc: pc,
                            caller_prog_id: self.prog_id,
                            caller_scope: scope,
                            caller_arg_base: self.arg_base,
                            caller_arg_count: self.arg_count,
                            caller_is_top_level: self.is_top_level,
                            caller_is_eval: self.is_eval,
                            caller_this_val: self.this_val,
                            caller_callee: self.callee,
                            caller_invoke_type: self.invoke_type,
                            caller_strict: self.strict,
                            caller_try_base: self.try_base,
                            proxy_stage: 0,
                            proxy_target: None,
                            proxy_handler: None,
                            excluded: Vec::new(),
                            proxy_keys: Vec::new(),
                            proxy_key_idx: 0,
                        };
                        sync_to_self!();
                        self.drive_object_rest(orc);
                        sync_from_self!();
                        continue;
                    }
                    self.stack[sp - 1] = JsValue::from_obj(out_ref);
                }
                // 76: ObjectSpread
                76 => {
                    sp -= 1;
                    let src = self.stack[sp];
                    let target = self.stack[sp - 1];
                    if !src.is_nullish() {
                        let fast_plain = src.as_obj().map_or(false, |sr| match self.heap.get(sr) {
                            HeapObj::Object(o) => o
                                .props
                                .iter()
                                .all(|(_, d)| !d.enumerable || matches!(d.kind, PropKind::Data { .. })),
                            _ => false,
                        });
                        if fast_plain {
                            if let (Some(tr), Some(sr)) = (target.as_obj(), src.as_obj()) {
                                let copied: Vec<(PropKey, JsValue)> = match self.heap.get(sr) {
                                    HeapObj::Object(o) => o
                                        .props
                                        .iter()
                                        .filter(|(_, d)| d.enumerable)
                                        .filter_map(|(k, d)| match d.kind {
                                            PropKind::Data { value, .. } => Some((*k, value)),
                                            _ => None,
                                        })
                                        .collect(),
                                    _ => Vec::new(),
                                };
                                if let Some(props) = self.heap.own_props_mut(tr) {
                                    for (k, v) in copied {
                                        prop_list_define(props, k, PropDesc::data(v));
                                    }
                                }
                            }
                        } else {
                            let hook_name = self.strings.intern_str("[copyDataProps]");
                            let hook_fn = self
                                .heap
                                .env_resolve_opt(self.root_env, hook_name)
                                .map(|(er, slot)| self.heap.get_env(er).get_slot(slot))
                                .unwrap_or(JsValue::UNDEFINED);
                            if hook_fn.is_obj() {
                                let ret_dst = sp - 1;
                                let arg_start = sp;
                                self.ensure_stack(arg_start + 3);
                                self.stack[arg_start] = target;
                                self.stack[arg_start + 1] = src;
                                sp = arg_start + 2;
                                sync_to_self!();
                                match self.invoke_callable(hook_fn, JsValue::UNDEFINED, arg_start, 2, ret_dst, INVOKE_APPLY, false) {
                                    CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                }
                            }
                        }
                    }
                }
                // 77: RegexpLiteral
                77 => {
                    sp -= 2;
                    let src_sr = value_to_string(self.stack[sp], &self.heap, &mut self.strings, &self.wk);
                    let flg_sr = value_to_string(self.stack[sp + 1], &self.heap, &mut self.strings, &self.wk);
                    let src_s = self.strings.get(src_sr).to_rust_string();
                    let flg_s = self.strings.get(flg_sr).to_rust_string();
                    match JsRegExp::compile(&src_s, &flg_s, &mut self.strings, Some(self.realm.regexp_proto)) {
                        Ok(re) => {
                            let r = self.heap.alloc(HeapObj::RegExp(re));
                            self.stack[sp] = JsValue::from_obj(r);
                            sp += 1;
                        }
                        Err(msg) => {
                            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.syntax_error_proto, "SyntaxError", &msg);
                            handle_throw!(err);
                        }
                    }
                }
                // 78: BIn
                78 => {
                    let right = self.stack[sp - 1];
                    let left = self.stack[sp - 2];
                    let Some(rr) = right.as_obj() else {
                        sp -= 2;
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Cannot use 'in' operator to search in non-object",
                        );
                        handle_throw!(err);
                    };
                    if let Some(br) = left.as_obj() {
                        if let HeapObj::PrivateBrand(pb) = self.heap.get(br) {
                            sp -= 1;
                            let has = pb.entries.iter().any(|(k, _)| *k == rr);
                            self.stack[sp - 1] = JsValue::from_bool(has);
                            continue;
                        }
                        sync_to_self!();
                        match self.coerce_object_at(sp - 2, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 1;
                    let left = self.stack[sp - 1];
                    let proxy_in_target = if matches!(self.heap.get(rr), HeapObj::Proxy(_)) {
                        Some(rr)
                    } else {
                        let k_probe = self.to_property_key(left);
                        let has_own = self.heap.own_props(rr).map_or(false, |p| prop_list_get(p, k_probe).is_some());
                        if !has_own { self.find_proto_proxy(rr, k_probe) } else { None }
                    };
                    if let Some(pr) = proxy_in_target {
                        let hook_name = self.strings.intern_str("[proxyHas]");
                        let hook_fn = self
                            .heap
                            .env_resolve_opt(self.root_env, hook_name)
                            .map(|(er, slot)| self.heap.get_env(er).get_slot(slot))
                            .unwrap_or(JsValue::UNDEFINED);
                        if hook_fn.is_obj() {
                            let ret_dst = sp - 1;
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 3);
                            self.stack[arg_start] = JsValue::from_obj(pr);
                            self.stack[arg_start + 1] = left;
                            sp = arg_start + 2;
                            sync_to_self!();
                            match self.invoke_callable(hook_fn, JsValue::UNDEFINED, arg_start, 2, ret_dst, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                            continue;
                        }
                    }
                    let has = match self.heap.get(rr) {
                        HeapObj::Array(a) => {
                            if let Some(idx) = self.parse_array_index(left) {
                                if idx < a.elements.len() && !a.elements[idx].is_empty() {
                                    true
                                } else {
                                    let k = self.to_property_key(left);
                                    self.lookup_proto_prop(Some(rr), k).is_some()
                                }
                            } else {
                                let k = self.to_property_key(left);
                                k == PropKey::Str(self.wk.length) || self.lookup_proto_prop(Some(rr), k).is_some()
                            }
                        }
                        HeapObj::TypedArray(t) => {
                            if let Some(idx) = self.parse_array_index(left) {
                                // ES262 10.4.5.2 IntegerIndexedExoticObject.[[HasProperty]]
                                t.effective_length(&self.heap).map_or(false, |len| idx < len)
                            } else {
                                let k = self.to_property_key(left);
                                self.lookup_proto_prop(Some(rr), k).is_some()
                            }
                        }
                        HeapObj::Object(o) if o.primitive.and_then(|pv| pv.as_str()).is_some() => {
                            let sr = o.primitive.unwrap().as_str().unwrap();
                            if let Some(idx) = self.parse_array_index(left) {
                                if idx < self.strings.get(sr).len() {
                                    true
                                } else {
                                    let k = self.to_property_key(left);
                                    self.lookup_proto_prop(Some(rr), k).is_some()
                                }
                            } else {
                                let k = self.to_property_key(left);
                                k == PropKey::Str(self.wk.length) || self.lookup_proto_prop(Some(rr), k).is_some()
                            }
                        }
                        _ => {
                            let k = self.to_property_key(left);
                            let mns_has = if let PropKey::Str(ksr) = k {
                                match self.heap.get(rr) {
                                    HeapObj::Object(o) => o.module_ns.as_ref().map_or(false, |mns| mns.iter().any(|(en, _, _)| *en == ksr)),
                                    _ => false,
                                }
                            } else {
                                false
                            };
                            mns_has || self.lookup_proto_prop(Some(rr), k).is_some()
                        }
                    };
                    self.stack[sp - 1] = JsValue::from_bool(has);
                }
                // 79: BPlus
                79 => {
                    ensure_primitive!(sp - 2, "default", op_pc);
                    ensure_primitive!(sp - 1, "default", op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    match self.js_add(a, b) {
                        Ok(v) => self.stack[sp - 1] = v,
                        Err(err) => handle_throw!(err),
                    }
                }
                // 80: BMinus
                80 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 80) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            match a.as_i32_unchecked().checked_sub(b.as_i32_unchecked()) {
                                Some(diff) => JsValue::from_i32(diff),
                                None => JsValue::from_f64(a.as_i32_unchecked() as f64 - b.as_i32_unchecked() as f64),
                            }
                        } else {
                            JsValue::from_f64(value_to_f64(a, &self.strings) - value_to_f64(b, &self.strings))
                        };
                    }
                }
                // 81: BCaret (^)
                81 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 81) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            JsValue::from_i32(a.as_i32_unchecked() ^ b.as_i32_unchecked())
                        } else {
                            JsValue::from_i32(to_int32_f64(value_to_f64(a, &self.strings)) ^ to_int32_f64(value_to_f64(b, &self.strings)))
                        };
                    }
                }
                // 82: BAmpersand (&)
                82 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 82) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            JsValue::from_i32(a.as_i32_unchecked() & b.as_i32_unchecked())
                        } else {
                            JsValue::from_i32(to_int32_f64(value_to_f64(a, &self.strings)) & to_int32_f64(value_to_f64(b, &self.strings)))
                        };
                    }
                }
                // 83: BBar (|)
                83 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 83) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            JsValue::from_i32(a.as_i32_unchecked() | b.as_i32_unchecked())
                        } else {
                            JsValue::from_i32(to_int32_f64(value_to_f64(a, &self.strings)) | to_int32_f64(value_to_f64(b, &self.strings)))
                        };
                    }
                }
                // 84: BGreaterThan (>)
                84 => {
                    ensure_primitive!(sp - 2, "number", op_pc);
                    ensure_primitive!(sp - 1, "number", op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    let res = if JsValue::both_int32(a, b) {
                        a.as_i32_unchecked() > b.as_i32_unchecked()
                    } else {
                        match self.relational_cmp(a, b) {
                            Ok(ord) => ord == Some(core::cmp::Ordering::Greater),
                            Err(err) => handle_throw!(err),
                        }
                    };
                    self.stack[sp - 1] = JsValue::from_bool(res);
                }
                // 85: BGreaterThanGreaterThan (>>)
                85 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 85) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        let ai = if a.is_int32() { a.as_i32_unchecked() } else { to_int32_f64(value_to_f64(a, &self.strings)) };
                        let bi = (if b.is_int32() { b.as_i32_unchecked() } else { to_int32_f64(value_to_f64(b, &self.strings)) } as u32) & 0x1F;
                        self.stack[sp - 1] = JsValue::from_i32(ai >> bi);
                    }
                }
                // 86: BGreaterThanGreaterThanGreaterThan (>>>)
                86 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 86) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        let au = (if a.is_int32() { a.as_i32_unchecked() } else { to_int32_f64(value_to_f64(a, &self.strings)) }) as u32;
                        let bi = (if b.is_int32() { b.as_i32_unchecked() } else { to_int32_f64(value_to_f64(b, &self.strings)) } as u32) & 0x1F;
                        self.stack[sp - 1] = JsValue::from_number((au >> bi) as f64);
                    }
                }
                // 87: BGreaterThanEquals (>=)
                87 => {
                    ensure_primitive!(sp - 2, "number", op_pc);
                    ensure_primitive!(sp - 1, "number", op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    let res = if JsValue::both_int32(a, b) {
                        a.as_i32_unchecked() >= b.as_i32_unchecked()
                    } else {
                        match self.relational_cmp(a, b) {
                            Ok(ord) => matches!(ord, Some(core::cmp::Ordering::Greater | core::cmp::Ordering::Equal)),
                            Err(err) => handle_throw!(err),
                        }
                    };
                    self.stack[sp - 1] = JsValue::from_bool(res);
                }
                // 88: BLessThan (<)
                88 => {
                    ensure_primitive!(sp - 2, "number", op_pc);
                    ensure_primitive!(sp - 1, "number", op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    let res = if JsValue::both_int32(a, b) {
                        a.as_i32_unchecked() < b.as_i32_unchecked()
                    } else {
                        match self.relational_cmp(a, b) {
                            Ok(ord) => ord == Some(core::cmp::Ordering::Less),
                            Err(err) => handle_throw!(err),
                        }
                    };
                    self.stack[sp - 1] = JsValue::from_bool(res);
                }
                // 89: BLessThanLessThan (<<)
                89 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 89) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        let ai = if a.is_int32() { a.as_i32_unchecked() } else { to_int32_f64(value_to_f64(a, &self.strings)) };
                        let bi = (if b.is_int32() { b.as_i32_unchecked() } else { to_int32_f64(value_to_f64(b, &self.strings)) } as u32) & 0x1F;
                        self.stack[sp - 1] = JsValue::from_i32(ai << bi);
                    }
                }
                // 90: BLessThanEquals (<=)
                90 => {
                    ensure_primitive!(sp - 2, "number", op_pc);
                    ensure_primitive!(sp - 1, "number", op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    let res = if JsValue::both_int32(a, b) {
                        a.as_i32_unchecked() <= b.as_i32_unchecked()
                    } else {
                        match self.relational_cmp(a, b) {
                            Ok(ord) => matches!(ord, Some(core::cmp::Ordering::Less | core::cmp::Ordering::Equal)),
                            Err(err) => handle_throw!(err),
                        }
                    };
                    self.stack[sp - 1] = JsValue::from_bool(res);
                }
                // 91: BEqualsEquals (==) | 93: BExclamationEquals (!=)
                91 | 93 => {
                    let a0 = self.stack[sp - 2];
                    let b0 = self.stack[sp - 1];
                    if a0.is_obj() && !b0.is_obj() && !b0.is_nullish() {
                        ensure_primitive!(sp - 2, "default", op_pc);
                    } else if b0.is_obj() && !a0.is_obj() && !a0.is_nullish() {
                        ensure_primitive!(sp - 1, "default", op_pc);
                    }
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    let eq = self.abstract_eq(a, b);
                    self.stack[sp - 1] = JsValue::from_bool(eq == (op == 91));
                }
                // 92: BEqualsEqualsEquals (===) | 94: BExclamationEqualsEquals (!==)
                92 | 94 => {
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    let same = self.strict_eq_val(a, b);
                    self.stack[sp - 1] = JsValue::from_bool(same == (op == 92));
                }
                // 95: BAsterisk (*)
                95 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 95) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            let ai = a.as_i32_unchecked();
                            let bi = b.as_i32_unchecked();
                            if (ai == 0 && bi < 0) || (bi == 0 && ai < 0) {
                                JsValue::from_f64(-0.0)
                            } else {
                                match ai.checked_mul(bi) {
                                    Some(prod) => JsValue::from_i32(prod),
                                    None => JsValue::from_f64(ai as f64 * bi as f64),
                                }
                            }
                        } else {
                            JsValue::from_f64(value_to_f64(a, &self.strings) * value_to_f64(b, &self.strings))
                        };
                    }
                }
                // 96: BSlash (/)
                96 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 96) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = JsValue::from_f64(value_to_f64(a, &self.strings) / value_to_f64(b, &self.strings));
                    }
                }
                // 97: BPercent (%)
                97 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 97) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        self.stack[sp - 1] = if JsValue::both_int32(a, b) {
                            let ai = a.as_i32_unchecked();
                            let bi = b.as_i32_unchecked();
                            if bi != 0 && !(ai == i32::MIN && bi == -1) && !(ai < 0 && ai % bi == 0) {
                                JsValue::from_i32(ai % bi)
                            } else {
                                JsValue::from_f64((ai as f64) % (bi as f64))
                            }
                        } else {
                            JsValue::from_f64(value_to_f64(a, &self.strings) % value_to_f64(b, &self.strings))
                        };
                    }
                }
                // 98: BAsteriskAsterisk (**)
                98 => {
                    ensure_numeric!(sp - 2, op_pc);
                    ensure_numeric!(sp - 1, op_pc);
                    sp -= 1;
                    let b = self.stack[sp];
                    let a = self.stack[sp - 1];
                    if a.is_bigint() || b.is_bigint() {
                        match self.bigint_binop(a, b, 98) {
                            Ok(v) => self.stack[sp - 1] = v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        let af = value_to_f64(a, &self.strings);
                        let bf = value_to_f64(b, &self.strings);
                        let r = if bf == 0.0 {
                            1.0
                        } else if af.abs() == 1.0 && bf.is_infinite() {
                            f64::NAN
                        } else {
                            af.powf(bf)
                        };
                        self.stack[sp - 1] = JsValue::from_number(r);
                    }
                }
                // 99, 102, 105, 108, 111: Dynamic compound assignments
                99 | 102 | 105 | 108 | 111 => {
                    if op == 99 {
                        ensure_primitive!(sp - 2, "default", op_pc);
                        ensure_primitive!(sp - 1, "default", op_pc);
                    } else {
                        ensure_numeric!(sp - 2, op_pc);
                        ensure_numeric!(sp - 1, op_pc);
                    }
                    sp -= 4;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let a = self.stack[sp + 2];
                    let b = self.stack[sp + 3];
                    let res = if op == 99 {
                        match self.js_add(a, b) {
                            Ok(v) => v,
                            Err(err) => handle_throw!(err),
                        }
                    } else if a.is_bigint() || b.is_bigint() {
                        let bi_op = match op {
                            102 => 80,
                            105 => 96,
                            108 => 95,
                            111 => {
                                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "BigInts have no unsigned right shift, use >> instead");
                                handle_throw!(err);
                            }
                            _ => unreachable!(),
                        };
                        match self.bigint_binop(a, b, bi_op) {
                            Ok(v) => v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        match op {
                            102 => JsValue::from_f64(value_to_f64(a, &self.strings) - value_to_f64(b, &self.strings)),
                            105 => JsValue::from_f64(value_to_f64(a, &self.strings) / value_to_f64(b, &self.strings)),
                            108 => JsValue::from_f64(value_to_f64(a, &self.strings) * value_to_f64(b, &self.strings)),
                            111 => {
                                let au = to_uint32_f64(value_to_f64(a, &self.strings));
                                let bu = to_uint32_f64(value_to_f64(b, &self.strings)) & 0x1F;
                                JsValue::from_number((au >> bu) as f64)
                            }
                            _ => unreachable!(),
                        }
                    };
                    match self.set_property_or_env(target, key, res, false) {
                        Ok(PropSet::Done) => {
                            self.stack[sp] = res;
                            sp += 1;
                        }
                        Ok(PropSet::Setter(setter, recv, sval)) => {
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 2);
                            self.stack[arg_start] = sval;
                            sp = arg_start + 1;
                            let saved_flen = self.frames.len();
                            sync_to_self!();
                            match self.invoke_callable(
                                JsValue::from_obj(setter),
                                recv,
                                arg_start,
                                1,
                                arg_start,
                                INVOKE_APPLY,
                                false,
                            ) {
                                CallOutcome::EnteredFrame => {
                                    if let Some(f) = self.frames.get_mut(saved_flen) {
                                        if f.kind == FrameType::Normal {
                                            f.kind = FrameType::OverrideReturn(res);
                                        }
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    self.stack[arg_start] = res;
                                    self.sp = arg_start + 1;
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropSet::ProxyTrap { trap, handler, target: pt, key: pk, val: pv, receiver }) => {
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 5);
                            self.stack[arg_start] = JsValue::from_obj(pt);
                            self.stack[arg_start + 1] = pk;
                            self.stack[arg_start + 2] = pv;
                            self.stack[arg_start + 3] = receiver;
                            sp = arg_start + 4;
                            let saved_flen = self.frames.len();
                            sync_to_self!();
                            match self.invoke_callable(
                                JsValue::from_obj(trap),
                                JsValue::from_obj(handler),
                                arg_start,
                                4,
                                arg_start,
                                INVOKE_APPLY,
                                false,
                            ) {
                                CallOutcome::EnteredFrame => {
                                    if let Some(f) = self.frames.get_mut(saved_flen) {
                                        if f.kind == FrameType::Normal {
                                            f.kind = FrameType::OverrideReturn(res);
                                        }
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    self.stack[arg_start] = res;
                                    self.sp = arg_start + 1;
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Ok(PropSet::WithProxyHas { wo, name, has_hook, val }) => {
                            let ret_dst = sp;
                            let wu = WithUnscopablesCont {
                                wo,
                                name,
                                env_parent: None,
                                stage: 4,
                                resolve_mode: 3,
                                update_op: 0,
                                set_val: val,
                                set_result_val: res,
                                ret_dst,
                                next_pc: pc,
                                caller_prog_id: self.prog_id,
                                caller_scope: scope,
                                caller_arg_base: self.arg_base,
                                caller_arg_count: self.arg_count,
                                caller_is_top_level: self.is_top_level,
                                caller_is_eval: self.is_eval,
                                caller_this_val: self.this_val,
                                caller_callee: self.callee,
                                caller_invoke_type: self.invoke_type,
                                caller_strict: self.strict,
                                caller_try_base: self.try_base,
                            };
                            let arg_start = sp;
                            self.ensure_stack(arg_start + 3);
                            self.stack[arg_start] = JsValue::from_obj(wo);
                            self.stack[arg_start + 1] = JsValue::from_str(name);
                            sp = arg_start + 2;
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(has_hook), JsValue::UNDEFINED, arg_start, 2, ret_dst, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::WithUnscopables(wu));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let gv = self.stack[ret_dst];
                                    self.resume_with_unscopables_cont(wu, gv);
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                        Err(err) => handle_throw!(err),
                    }
                }
                // 100, 101, 103, 104, 106, 107, 109, 110, 112, 113: Static compound assignments
                100 | 101 | 103 | 104 | 106 | 107 | 109 | 110 | 112 | 113 => {
                    if matches!(op, 100 | 101) {
                        ensure_primitive!(sp - 2, "default", op_pc);
                        ensure_primitive!(sp - 1, "default", op_pc);
                    } else {
                        ensure_numeric!(sp - 2, op_pc);
                        ensure_numeric!(sp - 1, op_pc);
                    }
                    let b = self.stack[sp - 1];
                    let a = self.stack[sp - 2];
                    let idx = self.stack[sp - 3].to_i32_fast() as usize;
                    let depth = self.stack[sp - 4].to_i32_fast() as u32;
                    sp -= 4;

                    let res = if matches!(op, 100 | 101) {
                        match self.js_add(a, b) {
                            Ok(v) => v,
                            Err(err) => handle_throw!(err),
                        }
                    } else if a.is_bigint() || b.is_bigint() {
                        let bi_op = match op {
                            103 | 104 => 80,
                            106 | 107 => 96,
                            109 | 110 => 95,
                            112 | 113 => {
                                let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "BigInts have no unsigned right shift, use >> instead");
                                handle_throw!(err);
                            }
                            _ => unreachable!(),
                        };
                        match self.bigint_binop(a, b, bi_op) {
                            Ok(v) => v,
                            Err(err) => handle_throw!(err),
                        }
                    } else {
                        match op {
                            103 | 104 => {
                                if JsValue::both_int32(a, b) {
                                    match a.as_i32_unchecked().checked_sub(b.as_i32_unchecked()) {
                                        Some(v) => JsValue::from_i32(v),
                                        None => JsValue::from_f64(a.as_i32_unchecked() as f64 - b.as_i32_unchecked() as f64),
                                    }
                                } else {
                                    JsValue::from_f64(value_to_f64(a, &self.strings) - value_to_f64(b, &self.strings))
                                }
                            }
                            106 | 107 => JsValue::from_f64(value_to_f64(a, &self.strings) / value_to_f64(b, &self.strings)),
                            109 | 110 => JsValue::from_f64(value_to_f64(a, &self.strings) * value_to_f64(b, &self.strings)),
                            112 | 113 => {
                                let au = to_uint32_f64(value_to_f64(a, &self.strings));
                                let bu = to_uint32_f64(value_to_f64(b, &self.strings)) & 0x1F;
                                JsValue::from_number((au >> bu) as f64)
                            }
                            _ => unreachable!(),
                        }
                    };

                    let env_ref = if depth == 0 { scope } else { self.heap.env_outer(scope, depth) };
                    let checked = matches!(op, 100 | 103 | 106 | 109 | 112);
                    let env = self.heap.get_env_mut(env_ref);
                    if checked && (env.get_flag(idx) & SLOT_FROZEN) != 0 {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Assignment to constant variable.",
                        );
                        handle_throw!(err);
                    }
                    env.set_slot(idx, res);
                    self.stack[sp] = res;
                    sp += 1;
                }
                // 114: Delete
                114 => {
                    let target_peek = self.stack[sp - 2];
                    if target_peek.is_nullish() {
                        sp -= 2;
                        let err = make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Cannot convert undefined or null to object",
                        );
                        handle_throw!(err);
                    }
                    if target_peek.as_obj().map_or(false, |r| matches!(self.heap.get(r), HeapObj::SuperRef(_))) {
                        sp -= 2;
                        let err = make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.reference_error_proto, "ReferenceError",
                            "Unsupported reference to 'super'",
                        );
                        handle_throw!(err);
                    }
                    let is_env = target_peek.as_obj().map_or(false, |r| matches!(self.heap.get(r), HeapObj::Env(_)));
                    if !is_env && self.is_coercible_key(self.stack[sp - 1]) {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 1, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 2;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let mut ok = true;
                    if let Some(mut r) = target.as_obj() {
                        if matches!(self.heap.get(r), HeapObj::SuperRef(_)) {
                            let err = make_error_obj(
                                &mut self.heap, &mut self.strings, &self.wk,
                                self.realm.reference_error_proto, "ReferenceError",
                                "Unsupported reference to 'super'",
                            );
                            handle_throw!(err);
                        }
                        if matches!(self.heap.get(r), HeapObj::Proxy(_)) {
                            let hook_name = self.strings.intern_str("[proxyDelete]");
                            let hook_fn = self
                                .heap
                                .env_resolve_opt(self.root_env, hook_name)
                                .map(|(er, slot)| self.heap.get_env(er).get_slot(slot))
                                .unwrap_or(JsValue::UNDEFINED);
                            if hook_fn.is_obj() {
                                let arg_start = sp;
                                self.ensure_stack(arg_start + 4);
                                self.stack[arg_start] = target;
                                self.stack[arg_start + 1] = key;
                                self.stack[arg_start + 2] = JsValue::from_bool(self.strict);
                                sp = arg_start + 3;
                                sync_to_self!();
                                match self.invoke_callable(hook_fn, JsValue::UNDEFINED, arg_start, 3, arg_start, INVOKE_APPLY, false) {
                                    CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                }
                                continue;
                            }
                        }
                        if let HeapObj::Proxy(px) = self.heap.get(r) {
                            let (pt, ph_opt) = (px.target, px.handler);
                            let Some(ph) = ph_opt else {
                                let err = make_error_obj(
                                    &mut self.heap, &mut self.strings, &self.wk,
                                    self.realm.type_error_proto, "TypeError",
                                    "Cannot perform 'deleteProperty' on a proxy that has been revoked",
                                );
                                handle_throw!(err);
                            };
                            let k_del = self.strings.intern_str("deleteProperty");
                            let trap_opt = self.lookup_proto_prop(Some(ph), PropKey::Str(k_del)).and_then(|d| match d.kind {
                                PropKind::Data { value, .. } if !value.is_nullish() => value.as_obj(),
                                _ => None,
                            });
                            if let Some(trap) = trap_opt {
                                let pk = if key.is_sym() { key } else { JsValue::from_str(self.to_str_key(key)) };
                                let arg_start = sp;
                                self.ensure_stack(arg_start + 3);
                                self.stack[arg_start] = JsValue::from_obj(pt);
                                self.stack[arg_start + 1] = pk;
                                sp = arg_start + 2;
                                sync_to_self!();
                                match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(ph), arg_start, 2, arg_start, INVOKE_APPLY, false) {
                                    CallOutcome::EnteredFrame | CallOutcome::Returned => {
                                        sync_from_self!();
                                        continue;
                                    }
                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                    CallOutcome::Throw(err) => handle_throw!(err),
                                }
                            }
                            r = pt;
                        }
                        match self.heap.get(r) {
                            HeapObj::Env(_) => {
                                let name = self.to_str_key(key);
                                let mut cur = Some(r);
                                let mut resolved = false;
                                while let Some(er) = cur {
                                    let env_with = self.heap.get_env(er).with_obj;
                                    if let Some(wo) = env_with {
                                        if self.lookup_proto_prop(Some(wo), PropKey::Str(name)).is_some()
                                            && !self.is_unscopable(wo, name)
                                        {
                                            if let Some(props) = self.heap.own_props_mut(wo) {
                                                ok = prop_list_delete(props, PropKey::Str(name));
                                            }
                                            resolved = true;
                                            break;
                                        }
                                    }
                                    if let Some(ind) = &self.heap.get_env(er).indirect {
                                        if ind.iter().any(|(ln, _, _)| *ln == name) {
                                            ok = false;
                                            resolved = true;
                                            break;
                                        }
                                    }
                                    if let Some(slot) = self.heap.get_env(er).resolve_index(name) {
                                        let flags = self.heap.get_env(er).get_flag(slot);
                                        if (flags & SLOT_DELETABLE) != 0 {
                                            self.heap.get_env_mut(er).delete_slot(slot);
                                            ok = true;
                                        } else if er == self.realm.root_env
                                            && (flags & (SLOT_VAR | SLOT_LEXICAL | SLOT_FUNC_DECL)) == 0
                                        {
                                            if let Some(props) = self.heap.own_props_mut(self.realm.global_obj) {
                                                ok = prop_list_delete(props, PropKey::Str(name));
                                            }
                                        } else {
                                            ok = false;
                                        }
                                        resolved = true;
                                        break;
                                    }
                                    cur = self.heap.get_env(er).parent;
                                }
                                if !resolved {
                                    if let Some(props) = self.heap.own_props_mut(self.realm.global_obj) {
                                        ok = prop_list_delete(props, PropKey::Str(name));
                                    } else {
                                        ok = true;
                                    }
                                }
                            }
                            HeapObj::Array(_) => {
                                if let Some(idx) = self.parse_array_index(key) {
                                    let k_idx = PropKey::Str(self.strings.intern_str(&idx.to_string()));
                                    if let Some(props) = self.heap.own_props_mut(r) {
                                        ok = prop_list_delete(props, k_idx);
                                    }
                                    if ok {
                                        if let HeapObj::Array(arr) = self.heap.get_mut(r) {
                                            if idx < arr.elements.len() {
                                                arr.elements[idx] = JsValue::EMPTY;
                                            }
                                        }
                                    }
                                } else {
                                    let k = self.to_property_key(key);
                                    if k == PropKey::Str(self.wk.length) {
                                        ok = false;
                                    } else if let Some(props) = self.heap.own_props_mut(r) {
                                        ok = prop_list_delete(props, k);
                                    }
                                }
                            }
                            _ => {
                                let k = self.to_property_key(key);
                                let mns_del = if let PropKey::Str(ksr) = k {
                                    match self.heap.get(r) {
                                        HeapObj::Object(o) => o.module_ns.as_ref().map(|mns| !mns.iter().any(|(en, _, _)| *en == ksr)),
                                        _ => None,
                                    }
                                } else {
                                    None
                                };
                                if let Some(mns_ok) = mns_del {
                                    ok = mns_ok;
                                } else {
                                    if let Some(props) = self.heap.own_props_mut(r) {
                                        ok = prop_list_delete(props, k);
                                    }
                                    if ok {
                                        if let HeapObj::Object(o) = self.heap.get_mut(r) {
                                            if let Some(ma) = &mut o.mapped_args {
                                                ma.1.retain(|(pk, _)| *pk != k);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if !ok && self.strict {
                        let err = make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Cannot delete property",
                        );
                        handle_throw!(err);
                    }
                    self.stack[sp] = JsValue::from_bool(ok);
                    sp += 1;
                }
                // 115: ThrowReferenceError
                115 => {
                    sp -= 1;
                    let msg_sr = value_to_string(self.stack[sp], &self.heap, &mut self.strings, &self.wk);
                    let msg = self.strings.get(msg_sr).to_rust_string();
                    let err = make_error_obj(
                        &mut self.heap,
                        &mut self.strings,
                        &self.wk,
                        self.realm.reference_error_proto,
                        "ReferenceError",
                        &msg,
                    );
                    handle_throw!(err);
                }
                // 116, 119, 126, 129: Dynamic ++ / -- (postfix & prefix)
                116 | 119 | 126 | 129 => {
                    let target_peek = self.stack[sp - 2];
                    let is_env = target_peek.as_obj().map_or(false, |r| matches!(self.heap.get(r), HeapObj::Env(_)));
                    if !target_peek.is_nullish() && !is_env && self.is_coercible_key(self.stack[sp - 1]) {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 1, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 2;
                    let target = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let uc = UpdateOpCont {
                        is_static: false,
                        is_inc: op == 119 || op == 126,
                        is_post: op == 116 || op == 119,
                        checked: false,
                        stage: 0,
                        target,
                        key,
                        result_val: JsValue::UNDEFINED,
                        ret_dst: sp,
                        next_pc: pc,
                        caller_prog_id: self.prog_id,
                        caller_scope: scope,
                        caller_arg_base: self.arg_base,
                        caller_arg_count: self.arg_count,
                        caller_is_top_level: self.is_top_level,
                        caller_is_eval: self.is_eval,
                        caller_this_val: self.this_val,
                        caller_callee: self.callee,
                        caller_invoke_type: self.invoke_type,
                        caller_strict: self.strict,
                        caller_try_base: self.try_base,
                    };
                    sync_to_self!();
                    match self.start_dynamic_update_op(uc) {
                        CoerceOutcome::Ready | CoerceOutcome::Called => {
                            sync_from_self!();
                            continue;
                        }
                        CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                        CoerceOutcome::Throw(err) => {
                            sync_from_self!();
                            handle_throw!(err);
                        }
                    }
                }
                // 117, 118, 120, 121, 127, 128, 130, 131: Static ++ / -- (postfix & prefix)
                117 | 118 | 120 | 121 | 127 | 128 | 130 | 131 => {
                    let idx = self.stack[sp - 1].to_i32_fast() as usize;
                    let depth = self.stack[sp - 2].to_i32_fast() as u32;
                    sp -= 2;
                    let env_ref = if depth == 0 { scope } else { self.heap.env_outer(scope, depth) };
                    let checked = matches!(op, 117 | 120 | 127 | 130);
                    let is_inc = matches!(op, 120 | 121 | 127 | 128);
                    let is_post = matches!(op, 117 | 118 | 120 | 121);

                    let old = self.heap.get_env(env_ref).get_slot(idx);
                    if old.is_empty() {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.reference_error_proto,
                            "ReferenceError",
                            "Cannot access variable before initialization",
                        );
                        handle_throw!(err);
                    }
                    if old.is_int32() {
                        let env = self.heap.get_env_mut(env_ref);
                        if checked && (env.get_flag(idx) & SLOT_FROZEN) != 0 {
                            let err = make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.type_error_proto,
                                "TypeError",
                                "Assignment to constant variable.",
                            );
                            handle_throw!(err);
                        }
                        let oi = old.as_i32_unchecked();
                        let next = if is_inc {
                            oi.checked_add(1).map_or_else(|| JsValue::from_f64(oi as f64 + 1.0), JsValue::from_i32)
                        } else {
                            oi.checked_sub(1).map_or_else(|| JsValue::from_f64(oi as f64 - 1.0), JsValue::from_i32)
                        };
                        env.set_slot(idx, next);
                        self.stack[sp] = if is_post { old } else { next };
                        sp += 1;
                    } else {
                        let uc = UpdateOpCont {
                            is_static: true,
                            is_inc,
                            is_post,
                            checked,
                            stage: 0,
                            target: JsValue::from_obj(env_ref),
                            key: JsValue::from_i32(idx as i32),
                            result_val: JsValue::UNDEFINED,
                            ret_dst: sp,
                            next_pc: pc,
                            caller_prog_id: self.prog_id,
                            caller_scope: scope,
                            caller_arg_base: self.arg_base,
                            caller_arg_count: self.arg_count,
                            caller_is_top_level: self.is_top_level,
                            caller_is_eval: self.is_eval,
                            caller_this_val: self.this_val,
                            caller_callee: self.callee,
                            caller_invoke_type: self.invoke_type,
                            caller_strict: self.strict,
                            caller_try_base: self.try_base,
                        };
                        sync_to_self!();
                        match self.drive_update_op_with_old(uc, old) {
                            CoerceOutcome::Ready | CoerceOutcome::Called => {
                                sync_from_self!();
                                continue;
                            }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => {
                                sync_from_self!();
                                handle_throw!(err);
                            }
                        }
                    }
                }
                // 122: PrefixUnaryPlus (+)
                122 => {
                    ensure_primitive!(sp - 1, "number", op_pc);
                    let v = self.stack[sp - 1];
                    if v.is_bigint() || v.is_sym() {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Cannot convert a BigInt or Symbol value to a number",
                        );
                        handle_throw!(err);
                    }
                    if !v.is_number() {
                        self.stack[sp - 1] = JsValue::from_number(value_to_f64(v, &self.strings));
                    }
                }
                // 123: PrefixUnaryMinus (-)
                123 => {
                    ensure_primitive!(sp - 1, "number", op_pc);
                    let v = self.stack[sp - 1];
                    if let Some(br) = v.as_bigint() {
                        let neg = match self.heap.get(br) {
                            HeapObj::BigInt(bi) => bi.neg(),
                            _ => JsBigInt::zero(),
                        };
                        self.stack[sp - 1] = JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(neg)));
                    } else if v.is_sym() {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Cannot convert a Symbol value to a number",
                        );
                        handle_throw!(err);
                    } else {
                        self.stack[sp - 1] = if v.is_int32() {
                            let i = v.as_i32_unchecked();
                            if i == 0 {
                                JsValue::from_f64(-0.0)
                            } else if i == i32::MIN {
                                JsValue::from_f64(-(i as f64))
                            } else {
                                JsValue::from_i32(-i)
                            }
                        } else {
                            JsValue::from_f64(-value_to_f64(v, &self.strings))
                        };
                    }
                }
                // 124: PrefixExclamation (!)
                124 => {
                    let v = self.stack[sp - 1];
                    self.stack[sp - 1] = JsValue::from_bool(!self.is_truthy(v));
                }
                // 125: PrefixTilde (~)
                125 => {
                    ensure_primitive!(sp - 1, "number", op_pc);
                    let v = self.stack[sp - 1];
                    if let Some(br) = v.as_bigint() {
                        let not = match self.heap.get(br) {
                            HeapObj::BigInt(bi) => bi.bitnot(),
                            _ => JsBigInt::zero(),
                        };
                        self.stack[sp - 1] = JsValue::from_bigint(self.heap.alloc(HeapObj::BigInt(not)));
                    } else if v.is_sym() {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Cannot convert a Symbol value to a number",
                        );
                        handle_throw!(err);
                    } else {
                        let i = if v.is_int32() { v.as_i32_unchecked() } else { to_int32_f64(value_to_f64(v, &self.strings)) };
                        self.stack[sp - 1] = JsValue::from_i32(!i);
                    }
                }
                // 132: Debugger
                132 => {
                    if self.debug_enabled {
                        self.pc = pc;
                        self.sp = sp;
                        self.scope = scope;
                        return StepResult::DebuggerPause;
                    }
                }
                // 133: CreateClass
                133 => {
                    sp -= 3;
                    let ctor_val = self.stack[sp];
                    let super_val = self.stack[sp + 1];
                    let name_val = self.stack[sp + 2];

                    let has_heritage = !super_val.is_undefined();
                    let mut proto_parent = Some(self.realm.object_proto);
                    let mut ctor_parent = Some(self.realm.function_proto);

                    if has_heritage {
                        if super_val.is_null() {
                            proto_parent = None;
                        } else if self.is_constructor_val(super_val) {
                            let sr = super_val.as_obj().unwrap();
                            let make_cc = |this: &Self, scope: GcRef, pc: usize, ret_dst: usize| CreateClassProtoCont {
                                ctor_val,
                                super_ref: sr,
                                name_val,
                                op_pc,
                                next_pc: pc,
                                ret_dst,
                                caller_prog_id: this.prog_id,
                                caller_scope: scope,
                                caller_arg_base: this.arg_base,
                                caller_arg_count: this.arg_count,
                                caller_is_top_level: this.is_top_level,
                                caller_is_eval: this.is_eval,
                                caller_this_val: this.this_val,
                                caller_callee: this.callee,
                                caller_invoke_type: this.invoke_type,
                                caller_strict: this.strict,
                                caller_try_base: this.try_base,
                            };
                            let proto_val = match self.get_property_or_env(super_val, JsValue::from_str(self.wk.prototype)) {
                                Ok(PropGet::Value(v)) => v,
                                Ok(PropGet::Getter(getter, recv)) => {
                                    let cc = make_cc(self, scope, pc, sp);
                                    let arg_start = sp;
                                    self.ensure_stack(arg_start + 2);
                                    sync_to_self!();
                                    let saved_flen = self.frames.len();
                                    let saved_glen = self.gen_callers.len();
                                    match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, 0, arg_start, INVOKE_APPLY, false) {
                                        CallOutcome::EnteredFrame => {
                                            let cidx = self.continuations.len();
                                            self.continuations.push(NativeContinuation::CreateClassProto(cc));
                                            self.attach_continuation(saved_flen, saved_glen, cidx);
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::Returned => {
                                            let pv = self.stack[arg_start];
                                            sync_from_self!();
                                            pv
                                        }
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => handle_throw!(err),
                                    }
                                }
                                Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
                                    let cc = make_cc(self, scope, pc, sp);
                                    let arg_start = sp;
                                    self.ensure_stack(arg_start + 4);
                                    self.stack[arg_start] = JsValue::from_obj(target);
                                    self.stack[arg_start + 1] = key;
                                    self.stack[arg_start + 2] = receiver;
                                    sp = arg_start + 3;
                                    sync_to_self!();
                                    let saved_flen = self.frames.len();
                                    let saved_glen = self.gen_callers.len();
                                    match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, arg_start, INVOKE_APPLY, false) {
                                        CallOutcome::EnteredFrame => {
                                            let cidx = self.continuations.len();
                                            self.continuations.push(NativeContinuation::CreateClassProto(cc));
                                            self.attach_continuation(saved_flen, saved_glen, cidx);
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::Returned => {
                                            let pv = self.stack[arg_start];
                                            self.sp = arg_start;
                                            sync_from_self!();
                                            pv
                                        }
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => handle_throw!(err),
                                    }
                                }
                                Err(err) => {
                                    handle_throw!(err);
                                }
                                _ => JsValue::UNDEFINED,
                            };
                            if proto_val.is_null() {
                                proto_parent = None;
                            } else if let Some(pr) = proto_val.as_obj() {
                                proto_parent = Some(pr);
                            } else {
                                let err = make_error_obj(
                                    &mut self.heap,
                                    &mut self.strings,
                                    &self.wk,
                                    self.realm.type_error_proto,
                                    "TypeError",
                                    "Class extends value does not have valid prototype property",
                                );
                                handle_throw!(err);
                            }
                            ctor_parent = Some(sr);
                        } else {
                            let err = make_error_obj(
                                &mut self.heap,
                                &mut self.strings,
                                &self.wk,
                                self.realm.type_error_proto,
                                "TypeError",
                                "Class extends value is not a constructor or null",
                            );
                            handle_throw!(err);
                        }
                    }

                    let class_ref = self.finish_create_class(ctor_val, ctor_parent, proto_parent, name_val, op_pc);
                    self.stack[sp] = JsValue::from_obj(class_ref);
                    sp += 1;
                }
                // 134: DefineMethod
                134 => {
                    if self.stack[sp - 3].is_obj() {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 3, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 4;
                    let obj = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let fn_val = self.stack[sp + 2];
                    let enumerable = self.is_truthy(self.stack[sp + 3]);
                    if let Some(or) = obj.as_obj() {
                        let k = self.to_property_key(key);
                        if let Some(props) = self.heap.own_props(or) {
                            if let Some(existing) = prop_list_get(props, k) {
                                if !existing.configurable {
                                    let err = make_error_obj(
                                        &mut self.heap,
                                        &mut self.strings,
                                        &self.wk,
                                        self.realm.type_error_proto,
                                        "TypeError",
                                        "Cannot redefine non-configurable property",
                                    );
                                    handle_throw!(err);
                                }
                            }
                        }
                        if let Some(fr) = fn_val.as_obj() {
                            if let HeapObj::Fn(f) = self.heap.get_mut(fr) {
                                f.home_object = Some(or);
                            }
                            self.set_function_name_for_key(fr, k, "");
                        }
                        self.heap.define_own_prop(or, k, PropDesc::method(fn_val, enumerable));
                    }
                    self.stack[sp] = obj;
                    sp += 1;
                }
                // 135: DefineGetter | 136: DefineSetter
                135 | 136 => {
                    if self.stack[sp - 3].is_obj() {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 3, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 4;
                    let obj = self.stack[sp];
                    let key = self.stack[sp + 1];
                    let fn_val = self.stack[sp + 2];
                    let enumerable = self.is_truthy(self.stack[sp + 3]);
                    if let Some(or) = obj.as_obj() {
                        let k = self.to_property_key(key);
                        if let Some(fr) = fn_val.as_obj() {
                            if let HeapObj::Fn(f) = self.heap.get_mut(fr) {
                                f.home_object = Some(or);
                            }
                            self.set_function_name_for_key(fr, k, if op == 135 { "get " } else { "set " });
                        }
                        let (mut get_fn, mut set_fn) = (None, None);
                        if let Some(props) = self.heap.own_props(or) {
                            if let Some(existing) = prop_list_get(props, k) {
                                if !existing.configurable {
                                    let err = make_error_obj(
                                        &mut self.heap,
                                        &mut self.strings,
                                        &self.wk,
                                        self.realm.type_error_proto,
                                        "TypeError",
                                        "Cannot redefine non-configurable property",
                                    );
                                    handle_throw!(err);
                                }
                                if let PropKind::Accessor { get, set } = existing.kind {
                                    get_fn = get;
                                    set_fn = set;
                                }
                            }
                        }
                        if op == 135 {
                            get_fn = fn_val.as_obj();
                        } else {
                            set_fn = fn_val.as_obj();
                        }
                        self.heap.define_own_prop(
                            or,
                            k,
                            PropDesc {
                                kind: PropKind::Accessor { get: get_fn, set: set_fn },
                                enumerable,
                                configurable: true,
                            },
                        );
                    }
                    self.stack[sp] = obj;
                    sp += 1;
                }
                // 137: Yield
                137 => {
                    sp -= 1;
                    let yielded_val = self.stack[sp];
                    let gc = self.gen_callers.pop().expect("yield outside generator");
                    let saved_stack = self.stack[gc.gen_sp_base..sp].to_vec();
                    let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(gc.gen_try_base..).map(|mut tf| {
                        tf.saved_sp = tf.saved_sp.saturating_sub(gc.gen_sp_base);
                        tf
                    }).collect();
                    let (is_ag, was_await_yield, resume_kind_after_await) = match self.heap.get_mut(gc.gen_ref) {
                        HeapObj::Generator(g) => {
                            let w = g.awaiting_ys_kind == 4;
                            let rk = g.pending_resume_kind;
                            if w {
                                g.awaiting_ys_kind = 0;
                                g.pending_resume_kind = GEN_RESUME_NEXT;
                            }
                            (g.is_async_gen, w, rk)
                        }
                        _ => (false, false, GEN_RESUME_NEXT),
                    };
                    if was_await_yield && resume_kind_after_await == GEN_RESUME_THROW {
                        self.gen_callers.push(gc);
                        handle_throw!(yielded_val);
                    }
                    if is_ag && !was_await_yield {
                        // ES262 27.6.3.8 AsyncGeneratorYield step 5: Set value to ? Await(value).
                        let (awaited_p, need_settle) = if let Some(pr) = yielded_val.as_obj() {
                            if matches!(self.heap.get(pr), HeapObj::Promise(_)) {
                                (pr, false)
                            } else {
                                (self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED), true)
                            }
                        } else {
                            (self.alloc_promise(PROMISE_FULFILLED, yielded_val), false)
                        };
                        let async_p = match self.heap.get_mut(gc.gen_ref) {
                            HeapObj::Generator(g) => {
                                g.state = GEN_SUSPENDED_YIELD;
                                g.prog_id = self.prog_id;
                                g.pc = op_pc;
                                g.scope = scope;
                                g.strict = self.strict;
                                g.saved_stack = saved_stack;
                                g.saved_try_frames = saved_try_frames;
                                g.awaiting_ys_kind = 4;
                                g.async_promise.unwrap_or(awaited_p)
                            }
                            _ => awaited_p,
                        };
                        self.attach_promise_reaction(awaited_p, PromiseReaction::ResumeAsync { gen_ref: gc.gen_ref });
                        self.prog_id = gc.caller_prog_id;
                        pc = gc.caller_pc;
                        scope = gc.caller_scope;
                        self.arg_base = gc.caller_arg_base;
                        self.arg_count = gc.caller_arg_count;
                        self.is_top_level = gc.caller_is_top_level;
                        self.is_eval = gc.caller_is_eval;
                        self.this_val = gc.caller_this_val;
                        self.callee = gc.caller_callee;
                        self.invoke_type = gc.caller_invoke_type;
                        self.strict = gc.caller_strict;
                        self.try_base = gc.caller_try_base;
                        let ret_val = JsValue::from_obj(async_p);
                        if let Some(cidx) = gc.cont_idx {
                            sync_to_self!();
                            if need_settle {
                                self.settle_promise(awaited_p, false, yielded_val);
                            }
                            self.resume_native_continuation(cidx, ret_val);
                            sync_from_self!();
                            continue;
                        }
                        sp = gc.ret_dst;
                        self.ensure_stack(sp + 1);
                        self.stack[sp] = ret_val;
                        sp += 1;
                        if need_settle {
                            sync_to_self!();
                            self.settle_promise(awaited_p, false, yielded_val);
                            sync_from_self!();
                        }
                        if pc == usize::MAX {
                            sync_to_self!();
                            return StepResult::Done(ret_val);
                        }
                        continue;
                    }
                    let async_gen_p = match self.heap.get_mut(gc.gen_ref) {
                        HeapObj::Generator(g) => {
                            g.state = GEN_SUSPENDED_YIELD;
                            g.prog_id = self.prog_id;
                            g.pc = pc;
                            g.scope = scope;
                            g.strict = self.strict;
                            g.saved_stack = saved_stack;
                            g.saved_try_frames = saved_try_frames;
                            if g.is_async_gen { g.async_promise.take() } else { None }
                        }
                        _ => None,
                    };
                    let res_obj = self.make_iter_result(yielded_val, false);
                    let ret_val = if let Some(ap) = async_gen_p {
                        self.settle_promise(ap, false, res_obj);
                        self.enqueue_async_gen_drain_if_needed(gc.gen_ref);
                        JsValue::from_obj(ap)
                    } else {
                        res_obj
                    };
                    self.prog_id = gc.caller_prog_id;
                    pc = gc.caller_pc;
                    scope = gc.caller_scope;
                    self.arg_base = gc.caller_arg_base;
                    self.arg_count = gc.caller_arg_count;
                    self.is_top_level = gc.caller_is_top_level;
                    self.is_eval = gc.caller_is_eval;
                    self.this_val = gc.caller_this_val;
                    self.callee = gc.caller_callee;
                    self.invoke_type = gc.caller_invoke_type;
                    self.strict = gc.caller_strict;
                    self.try_base = gc.caller_try_base;
                    if let Some(cidx) = gc.cont_idx {
                        sync_to_self!();
                        self.resume_native_continuation(cidx, ret_val);
                        sync_from_self!();
                        continue;
                    }
                    sp = gc.ret_dst;
                    self.ensure_stack(sp + 1);
                    self.stack[sp] = ret_val;
                    sp += 1;
                    if pc == usize::MAX {
                        sync_to_self!();
                        return StepResult::Done(ret_val);
                    }
                }
                // 138: YieldResume
                138 => {
                    if let Some(gc) = self.gen_callers.last().copied() {
                        let (kind, val, is_ag, saved_aw) = match self.heap.get_mut(gc.gen_ref) {
                            HeapObj::Generator(g) => {
                                let k = g.pending_resume_kind;
                                let v = g.pending_resume_val;
                                let aw = g.awaiting_ys_kind;
                                g.pending_resume_kind = GEN_RESUME_NEXT;
                                if aw == 5 { g.awaiting_ys_kind = 0; }
                                (k, v, g.is_async_gen, aw)
                            }
                            _ => (GEN_RESUME_NEXT, JsValue::UNDEFINED, false, 0),
                        };
                        if saved_aw == 5 {
                            let awaited_val = if sp > gc.gen_sp_base { sp -= 1; self.stack[sp] } else { val };
                            if kind == GEN_RESUME_THROW {
                                handle_throw!(val);
                            } else {
                                sync_to_self!();
                                if let Some(final_val) = self.execute_return(awaited_val) {
                                    return StepResult::Done(final_val);
                                }
                                sync_from_self!();
                            }
                        } else if kind == GEN_RESUME_THROW {
                            sp -= 1;
                            handle_throw!(val);
                        } else if kind == GEN_RESUME_RETURN {
                            sp -= 1;
                            sync_to_self!();
                            if is_ag {
                                if let Some(final_val) = self.suspend_async_gen_await_return(val, op_pc) {
                                    return StepResult::Done(final_val);
                                }
                                sync_from_self!();
                            } else {
                                if let Some(final_val) = self.execute_return(val) {
                                    return StepResult::Done(final_val);
                                }
                                sync_from_self!();
                            }
                        }
                    }
                }
                // 139: YieldStar (`yield* iterable`)
                139 => {
                    let gc = *self.gen_callers.last().expect("yield* outside generator");
                    let (existing_del, saved_ys_kind) = match self.heap.get_mut(gc.gen_ref) {
                        HeapObj::Generator(g) => {
                            let aw = g.awaiting_ys_kind;
                            g.awaiting_ys_kind = 0;
                            (g.delegate, aw)
                        }
                        _ => (None, 0),
                    };
                    if saved_ys_kind == 5 {
                        let (r_kind, r_val) = match self.heap.get_mut(gc.gen_ref) {
                            HeapObj::Generator(g) => {
                                let k = g.pending_resume_kind;
                                let v = g.pending_resume_val;
                                g.pending_resume_kind = GEN_RESUME_NEXT;
                                g.pending_resume_val = JsValue::UNDEFINED;
                                (k, v)
                            }
                            _ => (GEN_RESUME_NEXT, JsValue::UNDEFINED),
                        };
                        let awaited_val = if sp > gc.gen_sp_base { sp -= 1; self.stack[sp] } else { r_val };
                        if r_kind == GEN_RESUME_THROW {
                            handle_throw!(r_val);
                        } else {
                            sync_to_self!();
                            if let Some(final_val) = self.execute_return(awaited_val) {
                                return StepResult::Done(final_val);
                            }
                            sync_from_self!();
                            continue;
                        }
                    }
                    if saved_ys_kind == 6 {
                        let (r_kind, r_val) = match self.heap.get_mut(gc.gen_ref) {
                            HeapObj::Generator(g) => {
                                let k = g.pending_resume_kind;
                                let v = g.pending_resume_val;
                                (k, v)
                            }
                            _ => (GEN_RESUME_NEXT, JsValue::UNDEFINED),
                        };
                        let awaited_val = if sp > gc.gen_sp_base { sp -= 1; self.stack[sp] } else { r_val };
                        if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
                            if r_kind == GEN_RESUME_THROW {
                                g.pending_resume_kind = GEN_RESUME_THROW;
                                g.pending_resume_val = r_val;
                            } else {
                                g.pending_resume_kind = GEN_RESUME_RETURN;
                                g.pending_resume_val = awaited_val;
                            }
                        }
                    }
                    if saved_ys_kind >= 1 && saved_ys_kind <= 3 {
                        let (r_kind, r_val) = match self.heap.get_mut(gc.gen_ref) {
                            HeapObj::Generator(g) => {
                                let k = g.pending_resume_kind;
                                let v = g.pending_resume_val;
                                g.pending_resume_kind = GEN_RESUME_NEXT;
                                g.pending_resume_val = JsValue::UNDEFINED;
                                (k, v)
                            }
                            _ => (GEN_RESUME_NEXT, JsValue::UNDEFINED),
                        };
                        let mut awaited_val = JsValue::UNDEFINED;
                        if sp > gc.gen_sp_base {
                            sp -= 1;
                            awaited_val = self.stack[sp];
                        }
                        if r_kind == GEN_RESUME_THROW {
                            if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
                                g.delegate = None;
                            }
                            handle_throw!(r_val);
                        }
                        let slot = sp;
                        let ys = YieldStarCont {
                            gen_ref: gc.gen_ref,
                            stage: YS_STAGE_AWAITED,
                            target: awaited_val,
                            resume_kind: saved_ys_kind - 1,
                            resume_val: JsValue::UNDEFINED,
                            has_arg: false,
                            done_flag: false,
                            op_pc,
                            next_pc: pc,
                            slot,
                            caller_prog_id: self.prog_id,
                            caller_scope: scope,
                            caller_arg_base: self.arg_base,
                            caller_arg_count: self.arg_count,
                            caller_is_top_level: self.is_top_level,
                            caller_is_eval: self.is_eval,
                            caller_this_val: self.this_val,
                            caller_callee: self.callee,
                            caller_invoke_type: self.invoke_type,
                            caller_strict: self.strict,
                            caller_try_base: self.try_base,
                        };
                        sync_to_self!();
                        self.finish_yield_star_step(ys, awaited_val);
                        sync_from_self!();
                        continue;
                    }
                    let mut sent_val = JsValue::UNDEFINED;
                    let del_ref = if let Some(dr) = existing_del {
                        // Pop sent value pushed on resume (if any, and not already popped by saved_ys_kind == 6)
                        if saved_ys_kind != 6 && sp > gc.gen_sp_base {
                            sp -= 1;
                            sent_val = self.stack[sp];
                        }
                        dr
                    } else {
                        sp -= 1;
                        let iterable = self.stack[sp];
                        let iter_obj = if let Some(sr) = iterable.as_str() {
                            self.heap.alloc(HeapObj::Iterator(JsIterator {
                                kind: JsIterKind::String(sr),
                                index: 0,
                                done: false,
                                proto: Some(self.realm.iterator_proto),
                            }))
                        } else if !iterable.is_nullish() {
                            let fast_obj = iterable.as_obj().and_then(|ir| match self.heap.get(ir) {
                                HeapObj::Array(_) => Some(self.heap.alloc(HeapObj::Iterator(JsIterator {
                                    kind: JsIterKind::Array(ir),
                                    index: 0,
                                    done: false,
                                    proto: Some(self.realm.iterator_proto),
                                }))),
                                HeapObj::Set(_) => Some(self.heap.alloc(HeapObj::Iterator(JsIterator {
                                    kind: JsIterKind::Set(ir),
                                    index: 0,
                                    done: false,
                                    proto: Some(self.realm.iterator_proto),
                                }))),
                                HeapObj::Map(_) => Some(self.heap.alloc(HeapObj::Iterator(JsIterator {
                                    kind: JsIterKind::Map(ir),
                                    index: 0,
                                    done: false,
                                    proto: Some(self.realm.iterator_proto),
                                }))),
                                HeapObj::Generator(_) | HeapObj::Iterator(_) => Some(ir),
                                _ => None,
                            });
                            match fast_obj {
                                Some(f_ir) => f_ir,
                                None => {
                                    // Get & call custom `[Symbol.asyncIterator]()` (for async gen) or `[Symbol.iterator]()`
                                    // supporting both data properties and getters non-reentrantly!
                                    let is_ag = match self.heap.get(gc.gen_ref) { HeapObj::Generator(g) => g.is_async_gen, _ => false };
                                    let slot = sp;
                                    self.ensure_stack(slot + 1);
                                    let base_ys = YieldStarCont {
                                        gen_ref: gc.gen_ref,
                                        stage: YS_STAGE_GET_ITER,
                                        target: iterable,
                                        resume_kind: GEN_RESUME_NEXT,
                                        resume_val: JsValue::UNDEFINED,
                                        has_arg: false,
                                        done_flag: false,
                                        op_pc,
                                        next_pc: pc,
                                        slot,
                                        caller_prog_id: self.prog_id,
                                        caller_scope: scope,
                                        caller_arg_base: self.arg_base,
                                        caller_arg_count: self.arg_count,
                                        caller_is_top_level: self.is_top_level,
                                        caller_is_eval: self.is_eval,
                                        caller_this_val: self.this_val,
                                        caller_callee: self.callee,
                                        caller_invoke_type: self.invoke_type,
                                        caller_strict: self.strict,
                                        caller_try_base: self.try_base,
                                    };
                                    let mut im = JsValue::UNDEFINED;
                                    if is_ag {
                                        match self.get_property_or_env(iterable, JsValue::from_sym(SYM_ASYNC_ITERATOR)) {
                                            Ok(PropGet::Value(v)) => { im = v; }
                                            Ok(PropGet::Getter(getter, recv)) => {
                                                let mut ys = base_ys.clone();
                                                ys.stage = YS_STAGE_GET_ASYNC_ITER_GETTER;
                                                sync_to_self!();
                                                let saved_flen = self.frames.len();
                                                let saved_glen = self.gen_callers.len();
                                                match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                                                    CallOutcome::EnteredFrame => {
                                                        let cidx = self.continuations.len();
                                                        self.continuations.push(NativeContinuation::YieldStarNext(ys));
                                                        self.attach_continuation(saved_flen, saved_glen, cidx);
                                                        sync_from_self!();
                                                        continue;
                                                    }
                                                    CallOutcome::Returned => {
                                                        let gv = self.stack[slot];
                                                        self.finish_yield_star_step(ys, gv);
                                                        sync_from_self!();
                                                        continue;
                                                    }
                                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                                    CallOutcome::Throw(err) => handle_throw!(err),
                                                }
                                            }
                                            Err(err) => handle_throw!(err),
                                            _ => {}
                                        }
                                    }
                                    if im.is_nullish() {
                                        match self.get_property_or_env(iterable, JsValue::from_sym(SYM_ITERATOR)) {
                                            Ok(PropGet::Value(v)) => { im = v; }
                                            Ok(PropGet::Getter(getter, recv)) => {
                                                let mut ys = base_ys.clone();
                                                ys.stage = YS_STAGE_GET_SYNC_ITER_GETTER;
                                                sync_to_self!();
                                                let saved_flen = self.frames.len();
                                                let saved_glen = self.gen_callers.len();
                                                match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                                                    CallOutcome::EnteredFrame => {
                                                        let cidx = self.continuations.len();
                                                        self.continuations.push(NativeContinuation::YieldStarNext(ys));
                                                        self.attach_continuation(saved_flen, saved_glen, cidx);
                                                        sync_from_self!();
                                                        continue;
                                                    }
                                                    CallOutcome::Returned => {
                                                        let gv = self.stack[slot];
                                                        self.finish_yield_star_step(ys, gv);
                                                        sync_from_self!();
                                                        continue;
                                                    }
                                                    CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                                    CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                                    CallOutcome::Throw(err) => handle_throw!(err),
                                                }
                                            }
                                            Err(err) => handle_throw!(err),
                                            _ => {}
                                        }
                                    }
                                    if !im.as_obj().map_or(false, |r| self.is_callable_ref(r)) {
                                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Value is not iterable");
                                        handle_throw!(err);
                                    }
                                    let ys = base_ys;
                                    sync_to_self!();
                                    let saved_flen = self.frames.len();
                                    let saved_glen = self.gen_callers.len();
                                    match self.invoke_callable(im, iterable, slot, 0, slot, INVOKE_APPLY, false) {
                                        CallOutcome::EnteredFrame => {
                                            let cidx = self.continuations.len();
                                            self.continuations.push(NativeContinuation::YieldStarNext(ys));
                                            self.attach_continuation(saved_flen, saved_glen, cidx);
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::Returned => {
                                            let iter_res = self.stack[slot];
                                            self.finish_yield_star_step(ys, iter_res);
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => handle_throw!(err),
                                    }
                                }
                            }
                        } else {
                            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Value is not iterable");
                            handle_throw!(err);
                        };
                        if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
                            g.delegate = Some(iter_obj);
                        }
                        iter_obj
                    };
                    // ES262 27.6.3.7 AsyncGeneratorUnwrapYieldResumption: await return value before GetMethod(iterator, "return")
                    if saved_ys_kind == 0 && existing_del.is_some() {
                        let ag_ret_val = match self.heap.get_mut(gc.gen_ref) {
                            HeapObj::Generator(g) if g.is_async_gen && g.pending_resume_kind == GEN_RESUME_RETURN => {
                                let v = g.pending_resume_val;
                                g.pending_resume_kind = GEN_RESUME_NEXT;
                                g.pending_resume_val = JsValue::UNDEFINED;
                                Some(v)
                            }
                            _ => None,
                        };
                        if let Some(rv) = ag_ret_val {
                            sync_to_self!();
                            if let Some(final_val) = self.suspend_async_gen_await_return_kind(rv, op_pc, 6, false) {
                                return StepResult::Done(final_val);
                            }
                            sync_from_self!();
                            continue;
                        }
                    }
                    // Advance built-in iterator directly (fast path for dense elements when resuming normally)
                    let is_normal_resume = matches!(self.heap.get(gc.gen_ref), HeapObj::Generator(g) if g.pending_resume_kind == GEN_RESUME_NEXT);
                    let fast_iter = if is_normal_resume && matches!(self.heap.get(del_ref), HeapObj::Iterator(_)) {
                        advance_builtin_iterator(del_ref, &mut self.heap, &mut self.strings, &self.realm)
                    } else {
                        None
                    };
                    if let Some((done, val)) = fast_iter {
                        if done {
                            if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
                                g.delegate = None;
                            }
                            self.stack[sp] = val;
                            sp += 1;
                        } else {
                            let mut yield_v = val;
                            let is_ag_cur = matches!(self.heap.get(gc.gen_ref), HeapObj::Generator(g) if g.is_async_gen);
                            if is_ag_cur {
                                if let Some(pr) = yield_v.as_obj() {
                                    if let HeapObj::Promise(p) = self.heap.get(pr) {
                                        if p.state == PROMISE_REJECTED {
                                            let reason = p.result;
                                            if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
                                                g.delegate = None;
                                            }
                                            handle_throw!(reason);
                                        } else if p.state == PROMISE_FULFILLED {
                                            yield_v = p.result;
                                        }
                                    }
                                }
                            }
                            // Suspend outer generator at `op_pc` so next `.next()` re-enters `YieldStar`!
                            let gc = self.gen_callers.pop().unwrap();
                            let saved_stack = self.stack[gc.gen_sp_base..sp].to_vec();
                            let saved_try_frames: Vec<TryFrame> = self.try_frames.drain(gc.gen_try_base..).map(|mut tf| {
                                tf.saved_sp = tf.saved_sp.saturating_sub(gc.gen_sp_base);
                                tf
                            }).collect();
                            let async_gen_p = match self.heap.get_mut(gc.gen_ref) {
                                HeapObj::Generator(g) => {
                                    g.state = GEN_SUSPENDED_YIELD;
                                    g.prog_id = self.prog_id;
                                    g.pc = op_pc;
                                    g.scope = scope;
                                    g.strict = self.strict;
                                    g.saved_stack = saved_stack;
                                    g.saved_try_frames = saved_try_frames;
                                    if g.is_async_gen { g.async_promise.take() } else { None }
                                }
                                _ => None,
                            };
                            let res_obj = self.make_iter_result(yield_v, false);
                            let ret_val = if let Some(ap) = async_gen_p {
                                self.settle_promise(ap, false, res_obj);
                                self.enqueue_async_gen_drain_if_needed(gc.gen_ref);
                                JsValue::from_obj(ap)
                            } else {
                                res_obj
                            };
                            self.prog_id = gc.caller_prog_id;
                            pc = gc.caller_pc;
                            scope = gc.caller_scope;
                            self.arg_base = gc.caller_arg_base;
                            self.arg_count = gc.caller_arg_count;
                            self.is_top_level = gc.caller_is_top_level;
                            self.is_eval = gc.caller_is_eval;
                            self.this_val = gc.caller_this_val;
                            self.callee = gc.caller_callee;
                            self.invoke_type = gc.caller_invoke_type;
                            self.strict = gc.caller_strict;
                            self.try_base = gc.caller_try_base;
                            if let Some(cidx) = gc.cont_idx {
                                sync_to_self!();
                                self.resume_native_continuation(cidx, ret_val);
                                sync_from_self!();
                                continue;
                            }
                            sp = gc.ret_dst;
                            self.ensure_stack(sp + 1);
                            self.stack[sp] = ret_val;
                            sp += 1;
                            if pc == usize::MAX {
                                sync_to_self!();
                                return StepResult::Done(ret_val);
                            }
                        }
                    } else {
                        // General delegate (nested Generator or custom iterator): forward next/throw/return
                        let (r_kind, r_val_raw) = match self.heap.get_mut(gc.gen_ref) {
                            HeapObj::Generator(g) => {
                                let k = g.pending_resume_kind;
                                let v = g.pending_resume_val;
                                g.pending_resume_kind = GEN_RESUME_NEXT;
                                g.pending_resume_val = JsValue::UNDEFINED;
                                (k, v)
                            }
                            _ => (GEN_RESUME_NEXT, JsValue::UNDEFINED),
                        };
                        let r_val = if r_kind == GEN_RESUME_NEXT { sent_val } else { r_val_raw };
                        let method_key = if r_kind == GEN_RESUME_THROW {
                            JsValue::from_str(self.strings.intern_str("throw"))
                        } else if r_kind == GEN_RESUME_RETURN {
                            JsValue::from_str(self.strings.intern_str("return"))
                        } else {
                            JsValue::from_str(self.wk.next)
                        };
                        let slot = sp;
                        let has_arg = existing_del.is_some() || r_kind != GEN_RESUME_NEXT;
                        let cached_next = if r_kind == GEN_RESUME_NEXT {
                            match self.heap.get(gc.gen_ref) {
                                HeapObj::Generator(g) => g.delegate_next,
                                _ => None,
                            }
                        } else {
                            None
                        };
                        let step_fn = if let Some(cn) = cached_next {
                            cn
                        } else {
                            let resolved_fn = match self.get_property_or_env(JsValue::from_obj(del_ref), method_key) {
                                Ok(PropGet::Value(v)) => v,
                                Ok(PropGet::Getter(getter, recv)) => {
                                    self.ensure_stack(slot + 3);
                                    let ys = YieldStarCont {
                                        gen_ref: gc.gen_ref,
                                        stage: YS_STAGE_GET_METHOD_GETTER,
                                        target: JsValue::from_obj(del_ref),
                                        resume_kind: r_kind,
                                        resume_val: r_val,
                                        has_arg,
                                        done_flag: false,
                                        op_pc,
                                        next_pc: pc,
                                        slot,
                                        caller_prog_id: self.prog_id,
                                        caller_scope: scope,
                                        caller_arg_base: self.arg_base,
                                        caller_arg_count: self.arg_count,
                                        caller_is_top_level: self.is_top_level,
                                        caller_is_eval: self.is_eval,
                                        caller_this_val: self.this_val,
                                        caller_callee: self.callee,
                                        caller_invoke_type: self.invoke_type,
                                        caller_strict: self.strict,
                                        caller_try_base: self.try_base,
                                    };
                                    sync_to_self!();
                                    let saved_flen = self.frames.len();
                                    let saved_glen = self.gen_callers.len();
                                    match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                                        CallOutcome::EnteredFrame => {
                                            let cidx = self.continuations.len();
                                            self.continuations.push(NativeContinuation::YieldStarNext(ys));
                                            self.attach_continuation(saved_flen, saved_glen, cidx);
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::Returned => {
                                            let gv = self.stack[slot];
                                            self.finish_yield_star_step(ys, gv);
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => handle_throw!(err),
                                    }
                                }
                                Err(err) => handle_throw!(err),
                                _ => JsValue::UNDEFINED,
                            };
                            if r_kind == GEN_RESUME_NEXT {
                                if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
                                    g.delegate_next = Some(resolved_fn);
                                }
                            }
                            resolved_fn
                        };
                        if r_kind == GEN_RESUME_THROW && step_fn.is_nullish() {
                            let ys = YieldStarCont {
                                gen_ref: gc.gen_ref,
                                stage: YS_STAGE_CLOSE_GET_RETURN,
                                target: JsValue::from_obj(del_ref),
                                resume_kind: r_kind,
                                resume_val: r_val,
                                has_arg,
                                done_flag: false,
                                op_pc,
                                next_pc: pc,
                                slot,
                                caller_prog_id: self.prog_id,
                                caller_scope: scope,
                                caller_arg_base: self.arg_base,
                                caller_arg_count: self.arg_count,
                                caller_is_top_level: self.is_top_level,
                                caller_is_eval: self.is_eval,
                                caller_this_val: self.this_val,
                                caller_callee: self.callee,
                                caller_invoke_type: self.invoke_type,
                                caller_strict: self.strict,
                                caller_try_base: self.try_base,
                            };
                            sync_to_self!();
                            self.start_yield_star_throw_close(ys);
                            sync_from_self!();
                            continue;
                        }
                        if r_kind == GEN_RESUME_RETURN && step_fn.is_nullish() {
                            let is_ag = matches!(self.heap.get(gc.gen_ref), HeapObj::Generator(g) if g.is_async_gen);
                            if let HeapObj::Generator(g) = self.heap.get_mut(gc.gen_ref) {
                                g.delegate = None;
                                g.delegate_next = None;
                            }
                            sync_to_self!();
                            if is_ag {
                                if let Some(final_val) = self.suspend_async_gen_await_return(r_val, op_pc) {
                                    return StepResult::Done(final_val);
                                }
                                sync_from_self!();
                                continue;
                            }
                            if let Some(final_val) = self.execute_return(r_val) {
                                return StepResult::Done(final_val);
                            }
                            sync_from_self!();
                            continue;
                        }
                        self.ensure_stack(slot + 3);
                        let call_argc = if has_arg {
                            self.stack[slot] = r_val;
                            1
                        } else {
                            0
                        };
                        sp = slot + call_argc;
                        let ys = YieldStarCont {
                            gen_ref: gc.gen_ref,
                            stage: YS_STAGE_STEP,
                            target: JsValue::from_obj(del_ref),
                            resume_kind: r_kind,
                            resume_val: r_val,
                            has_arg,
                            done_flag: false,
                            op_pc,
                            next_pc: pc,
                            slot,
                            caller_prog_id: self.prog_id,
                            caller_scope: scope,
                            caller_arg_base: self.arg_base,
                            caller_arg_count: self.arg_count,
                            caller_is_top_level: self.is_top_level,
                            caller_is_eval: self.is_eval,
                            caller_this_val: self.this_val,
                            caller_callee: self.callee,
                            caller_invoke_type: self.invoke_type,
                            caller_strict: self.strict,
                            caller_try_base: self.try_base,
                        };
                        sync_to_self!();
                        let saved_flen = self.frames.len();
                        let saved_glen = self.gen_callers.len();
                        match self.invoke_callable(step_fn, JsValue::from_obj(del_ref), slot, call_argc, slot, INVOKE_APPLY, false) {
                            CallOutcome::EnteredFrame => {
                                let cidx = self.continuations.len();
                                self.continuations.push(NativeContinuation::YieldStarNext(ys));
                                self.attach_continuation(saved_flen, saved_glen, cidx);
                                sync_from_self!();
                                continue;
                            }
                            CallOutcome::Returned => {
                                let iter_res = self.stack[slot];
                                self.finish_yield_star_step(ys, iter_res);
                                sync_from_self!();
                                continue;
                            }
                            CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CallOutcome::CompileRequest => return StepResult::CompileRequest,
                            CallOutcome::Throw(err) => handle_throw!(err),
                        }
                    }
                }
                // 140: Await (supports both async functions/generators AND module top-level await!)
                140 => {
                    sp -= 1;
                    let awaited = self.stack[sp];
                    let awaited_p = if let Some(r) = awaited.as_obj() {
                        if matches!(self.heap.get(r), HeapObj::Promise(_)) {
                            // ES262 27.2.4.7.1 PromiseResolve(%Promise%, x): check x.constructor
                            let ctor_key = JsValue::from_str(self.wk.constructor);
                            match self.get_property_or_env(awaited, ctor_key) {
                                Ok(PropGet::Value(cv)) => {
                                    if cv == JsValue::from_obj(self.realm.promise_ctor) {
                                        r
                                    } else {
                                        let p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                                        self.settle_promise(p, false, awaited);
                                        p
                                    }
                                }
                                Ok(PropGet::Getter(getter, recv)) => {
                                    let prc = PromiseResolveCtorCont {
                                        awaited,
                                        async_from_sync: None,
                                        saved_sp: sp,
                                        next_pc: pc,
                                        caller_prog_id: self.prog_id,
                                        caller_scope: scope,
                                        caller_arg_base: self.arg_base,
                                        caller_arg_count: self.arg_count,
                                        caller_is_top_level: self.is_top_level,
                                        caller_is_eval: self.is_eval,
                                        caller_this_val: self.this_val,
                                        caller_callee: self.callee,
                                        caller_invoke_type: self.invoke_type,
                                        caller_strict: self.strict,
                                        caller_try_base: self.try_base,
                                    };
                                    let arg_start = sp;
                                    self.ensure_stack(arg_start + 2);
                                    sync_to_self!();
                                    let saved_flen = self.frames.len();
                                    let saved_glen = self.gen_callers.len();
                                    match self.invoke_callable(JsValue::from_obj(getter), recv, arg_start, 0, arg_start, INVOKE_APPLY, false) {
                                        CallOutcome::EnteredFrame => {
                                            let cidx = self.continuations.len();
                                            self.continuations.push(NativeContinuation::PromiseResolveCtor(prc));
                                            self.attach_continuation(saved_flen, saved_glen, cidx);
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::Returned => {
                                            let cv = self.stack[arg_start];
                                            self.resume_promise_resolve_ctor(prc, cv);
                                            if self.pc == usize::MAX {
                                                return StepResult::Done(self.last_result);
                                            }
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => handle_throw!(err),
                                    }
                                }
                                Ok(PropGet::ProxyTrap { trap, handler, target, key, receiver }) => {
                                    let prc = PromiseResolveCtorCont {
                                        awaited,
                                        async_from_sync: None,
                                        saved_sp: sp,
                                        next_pc: pc,
                                        caller_prog_id: self.prog_id,
                                        caller_scope: scope,
                                        caller_arg_base: self.arg_base,
                                        caller_arg_count: self.arg_count,
                                        caller_is_top_level: self.is_top_level,
                                        caller_is_eval: self.is_eval,
                                        caller_this_val: self.this_val,
                                        caller_callee: self.callee,
                                        caller_invoke_type: self.invoke_type,
                                        caller_strict: self.strict,
                                        caller_try_base: self.try_base,
                                    };
                                    let arg_start = sp;
                                    self.ensure_stack(arg_start + 4);
                                    self.stack[arg_start] = JsValue::from_obj(target);
                                    self.stack[arg_start + 1] = key;
                                    self.stack[arg_start + 2] = receiver;
                                    sp = arg_start + 3;
                                    sync_to_self!();
                                    let saved_flen = self.frames.len();
                                    let saved_glen = self.gen_callers.len();
                                    match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), arg_start, 3, arg_start, INVOKE_APPLY, false) {
                                        CallOutcome::EnteredFrame => {
                                            let cidx = self.continuations.len();
                                            self.continuations.push(NativeContinuation::PromiseResolveCtor(prc));
                                            self.attach_continuation(saved_flen, saved_glen, cidx);
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::Returned => {
                                            let cv = self.stack[arg_start];
                                            self.resume_promise_resolve_ctor(prc, cv);
                                            if self.pc == usize::MAX {
                                                return StepResult::Done(self.last_result);
                                            }
                                            sync_from_self!();
                                            continue;
                                        }
                                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        CallOutcome::Throw(err) => handle_throw!(err),
                                    }
                                }
                                Err(err) => handle_throw!(err),
                                _ => {
                                    let p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                                    self.settle_promise(p, false, awaited);
                                    p
                                }
                            }
                        } else {
                            let p = self.alloc_promise(PROMISE_PENDING, JsValue::UNDEFINED);
                            self.settle_promise(p, false, awaited);
                            p
                        }
                    } else {
                        self.alloc_promise(PROMISE_FULFILLED, awaited)
                    };
                    sync_to_self!();
                    if let Some(done_val) = self.finish_await_on_promise(awaited_p) {
                        return StepResult::Done(done_val);
                    }
                    sync_from_self!();
                }
                // 141: SuperCall
                141 => {
                    sp -= 1;
                    let count = self.stack[sp].to_i32_fast() as usize;
                    let arg_start = sp - count;
                    let super_fn = self.stack[arg_start - 1];
                    let ret_dst = arg_start - 2;
                    if !self.is_constructor_val(super_fn) {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Super constructor is not a constructor",
                        );
                        handle_throw!(err);
                    }
                    let cur_this = self.this_val;
                    let cur_ctor = self.callee.as_obj();
                    let cur_nt = self.heap
                        .env_resolve_opt(scope, self.wk.special_new_target)
                        .map(|(er, slot)| self.heap.get_env(er).get_slot(slot))
                        .unwrap_or(JsValue::UNDEFINED);
                    if cur_nt.is_obj() {
                        self.pending_new_target = Some(cur_nt);
                    }
                    sync_to_self!();
                    let before_frames = self.frames.len();
                    // Call super constructor on the derived instance
                    let super_invoke_type = match super_fn.as_obj().map(|r| self.heap.get(r)) {
                        Some(HeapObj::NativeFn(_)) | Some(HeapObj::Proxy(_)) | Some(HeapObj::BoundFn(_)) => INVOKE_CONSTRUCT,
                        Some(HeapObj::Fn(f)) if f.is_builtin => INVOKE_CONSTRUCT,
                        _ => INVOKE_APPLY,
                    };
                    match self.invoke_callable(super_fn, cur_this, arg_start, count, ret_dst, super_invoke_type, false) {
                        CallOutcome::EnteredFrame | CallOutcome::Returned => {
                            if self.pc == pc {
                                // Native returned immediately; return cur_this if not object
                                if !self.stack[ret_dst].is_obj() {
                                    self.stack[ret_dst] = cur_this;
                                } else if let Some(inst) = self.stack[ret_dst].as_obj() {
                                    // Builtin super() returned a new exotic/builtin instance (e.g. Temporal, Promise, Array, Map):
                                    // bind `self.this_val = inst` and set `inst`'s [[Prototype]] to `new.target.prototype`!
                                    if let Some(nt_proto) = self.heap
                                        .env_resolve_opt(scope, self.wk.special_new_target)
                                        .and_then(|(er, slot)| self.heap.get_env(er).get_slot(slot).as_obj())
                                        .and_then(|nt| {
                                            self.lookup_proto_prop(Some(nt), PropKey::Str(self.wk.prototype))
                                                .and_then(|d| match d.kind {
                                                    PropKind::Data { value, .. } => value.as_obj(),
                                                    _ => None,
                                                })
                                        })
                                    {
                                        self.heap.set_proto(inst, Some(nt_proto));
                                    }
                                    self.this_val = JsValue::from_obj(inst);
                                }
                                let bound_val = self.stack[ret_dst];
                                if let Some((er, slot)) = self.heap.env_resolve_opt(scope, self.wk.special_this) {
                                    if !self.heap.get_env(er).get_slot(slot).is_empty() {
                                        let err = make_error_obj(
                                            &mut self.heap,
                                            &mut self.strings,
                                            &self.wk,
                                            self.realm.reference_error_proto,
                                            "ReferenceError",
                                            "Super constructor may only be called once",
                                        );
                                        handle_throw!(err);
                                    }
                                    self.heap.get_env_mut(er).set_slot(slot, bound_val);
                                }
                                if let (Some(inst), Some(ctor_ref)) = (self.stack[ret_dst].as_obj(), cur_ctor) {
                                    let inst_inits = self.clone_class_instance_inits(ctor_ref);
                                    if !inst_inits.is_empty() {
                                        let cif = ClassInitFrame {
                                            receiver: inst,
                                            items: inst_inits,
                                            index: 0,
                                            skip_finalize: false,
                                            ret_dst,
                                            restore_sp: ret_dst + 1,
                                            push_receiver: true,
                                            caller_prog_id: self.prog_id,
                                            caller_pc: self.pc,
                                            caller_scope: self.scope,
                                            caller_arg_base: self.arg_base,
                                            caller_arg_count: self.arg_count,
                                            caller_is_top_level: self.is_top_level,
                                            caller_is_eval: self.is_eval,
                                            caller_this_val: self.this_val,
                                            caller_callee: self.callee,
                                            caller_invoke_type: self.invoke_type,
                                            caller_strict: self.strict,
                                            caller_try_base: self.try_base,
                                        };
                                        match self.drive_class_init_frame(cif) {
                                            CallOutcome::Throw(err) => handle_throw!(err),
                                            CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                            CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                            _ => {}
                                        }
                                    }
                                }
                            } else {
                                // Ensure derived constructor receives `cur_this` on return
                                self.invoke_type = INVOKE_CONSTRUCT;
                                self.this_val = cur_this;
                                if cur_nt.is_obj() {
                                    self.new_target = cur_nt;
                                }
                                if let Some(f) = self.frames.get_mut(before_frames) {
                                    if f.kind == FrameType::Normal {
                                        f.kind = FrameType::DerivedClassInit { proto: None, ctor: cur_ctor, bind_this: true };
                                    }
                                }
                            }
                            sync_from_self!();
                        }
                        CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                        CallOutcome::CompileRequest => return StepResult::CompileRequest,
                        CallOutcome::Throw(err) => handle_throw!(err),
                    }
                }
                // 142: ArraySpread (supports String, Array, Set, TypedArray, and custom `[Symbol.iterator]`!)
                142 => {
                    sp -= 1;
                    let iterable = self.stack[sp];
                    let arr_val = self.stack[sp - 1];
                    if let Some(ar) = arr_val.as_obj() {
                        if iterable.is_str() {
                            let sr = iterable.as_str_unchecked();
                            let s = self.strings.get(sr).to_rust_string();
                            let mut chars = Vec::new();
                            for ch in s.chars() {
                                let mut buf = [0u8; 4];
                                chars.push(JsValue::from_str(self.strings.intern_str(ch.encode_utf8(&mut buf))));
                            }
                            if let HeapObj::Array(dst) = self.heap.get_mut(ar) {
                                dst.elements.extend(chars);
                            }
                        } else if let Some(ir) = iterable.as_obj() {
                            let fast_items: Option<Vec<JsValue>> = match self.heap.get(ir) {
                                HeapObj::Array(src) => Some(src.elements.clone()),
                                HeapObj::Set(s) => Some(s.entries.clone()),
                                HeapObj::TypedArray(t) => {
                                    let len = t.effective_length(&self.heap).unwrap_or(0);
                                    let mut v = Vec::with_capacity(len);
                                    for i in 0..len { v.push(self.read_typed_array(ir, i)); }
                                    Some(v)
                                }
                                _ => None,
                            };
                            if let Some(items) = fast_items {
                                if let HeapObj::Array(dst) = self.heap.get_mut(ar) {
                                    dst.elements.extend(items);
                                }
                            } else {
                                // Custom `[Symbol.iterator]()` protocol
                                let slot = sp;
                                let sc = ArraySpreadCont {
                                    dst_arr: ar,
                                    iterable,
                                    iter_obj: JsValue::UNDEFINED,
                                    step_res: JsValue::UNDEFINED,
                                    stage: 0,
                                    slot,
                                    next_pc: pc,
                                    saved_sp: sp,
                                    caller_prog_id: self.prog_id,
                                    caller_scope: scope,
                                    caller_arg_base: self.arg_base,
                                    caller_arg_count: self.arg_count,
                                    caller_is_top_level: self.is_top_level,
                                    caller_is_eval: self.is_eval,
                                    caller_this_val: self.this_val,
                                    caller_callee: self.callee,
                                    caller_invoke_type: self.invoke_type,
                                    caller_strict: self.strict,
                                    caller_try_base: self.try_base,
                                };
                                match self.get_property_or_env(iterable, JsValue::from_sym(SYM_ITERATOR)) {
                                    Ok(PropGet::Value(im)) => {
                                        sync_to_self!();
                                        self.start_array_spread_with_method(sc, im);
                                        sync_from_self!();
                                        if !self.last_error.is_undefined() {
                                            let err = self.last_error;
                                            self.last_error = JsValue::UNDEFINED;
                                            handle_throw!(err);
                                        }
                                        continue;
                                    }
                                    Ok(PropGet::Getter(getter, recv)) => {
                                        let mut sc = sc;
                                        sc.stage = 4;
                                        sync_to_self!();
                                        self.ensure_stack(slot + 2);
                                        let saved_flen = self.frames.len();
                                        let saved_glen = self.gen_callers.len();
                                        match self.invoke_callable(JsValue::from_obj(getter), recv, slot, 0, slot, INVOKE_APPLY, false) {
                                            CallOutcome::EnteredFrame => {
                                                let cidx = self.continuations.len();
                                                self.continuations.push(NativeContinuation::ArraySpread(sc));
                                                self.attach_continuation(saved_flen, saved_glen, cidx);
                                                sync_from_self!();
                                                continue;
                                            }
                                            CallOutcome::Returned => {
                                                let im = self.stack[slot];
                                                self.start_array_spread_with_method(sc, im);
                                                sync_from_self!();
                                                continue;
                                            }
                                            CallOutcome::Throw(err) => handle_throw!(err),
                                            CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                            CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        }
                                    }
                                    Ok(PropGet::ProxyTrap { handler, trap, target: pt, key, receiver }) => {
                                        let mut sc = sc;
                                        sc.stage = 4;
                                        sync_to_self!();
                                        self.ensure_stack(slot + 5);
                                        self.stack[slot] = JsValue::from_obj(pt);
                                        self.stack[slot + 1] = key;
                                        self.stack[slot + 2] = receiver;
                                        let saved_flen = self.frames.len();
                                        let saved_glen = self.gen_callers.len();
                                        match self.invoke_callable(JsValue::from_obj(trap), JsValue::from_obj(handler), slot, 3, slot, INVOKE_APPLY, false) {
                                            CallOutcome::EnteredFrame => {
                                                let cidx = self.continuations.len();
                                                self.continuations.push(NativeContinuation::ArraySpread(sc));
                                                self.attach_continuation(saved_flen, saved_glen, cidx);
                                                sync_from_self!();
                                                continue;
                                            }
                                            CallOutcome::Returned => {
                                                let im = self.stack[slot];
                                                self.start_array_spread_with_method(sc, im);
                                                sync_from_self!();
                                                continue;
                                            }
                                            CallOutcome::Throw(err) => handle_throw!(err),
                                            CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                            CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                        }
                                    }
                                    Err(err) => handle_throw!(err),
                                    _ => {
                                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Value is not iterable");
                                        handle_throw!(err);
                                    }
                                }
                            }
                        } else {
                            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Value is not iterable");
                            handle_throw!(err);
                        }
                    }
                }
                // 143: TemplateObject (ES262 GetTemplateObject: per-realm cached, deeply frozen!)
                143 => {
                    sp -= 1;
                    let count = self.stack[sp].to_i32_fast() as usize;
                    let cooked_start = sp - count;
                    let raw_start = cooked_start - count;
                    if let Some(&(_, _, _, cached_ref)) = self
                        .template_cache
                        .iter()
                        .find(|&&(rid, pid, opc, _)| rid == self.cur_realm_id && pid == self.prog_id && opc == op_pc)
                    {
                        sp = raw_start;
                        self.stack[sp] = JsValue::from_obj(cached_ref);
                        sp += 1;
                        continue;
                    }
                    let mut cooked = JsArray::new(Some(self.realm.array_proto));
                    let mut raw = JsArray::new(Some(self.realm.array_proto));
                    cooked.extensible = false;
                    raw.extensible = false;
                    let mut cooked_props = Vec::with_capacity(count + 2);
                    let mut raw_props = Vec::with_capacity(count + 1);
                    for i in 0..count {
                        let cv = self.stack[cooked_start + i];
                        let rv = self.stack[raw_start + i];
                        cooked.elements.push(cv);
                        raw.elements.push(rv);
                        let ik = PropKey::Str(self.strings.intern_str(&i.to_string()));
                        prop_list_define(&mut cooked_props, ik, PropDesc::readonly(cv, true, false));
                        prop_list_define(&mut raw_props, ik, PropDesc::readonly(rv, true, false));
                    }
                    let len_val = JsValue::from_i32(count as i32);
                    prop_list_define(&mut cooked_props, PropKey::Str(self.wk.length), PropDesc::readonly(len_val, false, false));
                    prop_list_define(&mut raw_props, PropKey::Str(self.wk.length), PropDesc::readonly(len_val, false, false));
                    raw.props = Some(Box::new(raw_props));
                    let raw_ref = self.heap.alloc(HeapObj::Array(raw));
                    let raw_key = self.strings.intern_str("raw");
                    prop_list_define(&mut cooked_props, PropKey::Str(raw_key), PropDesc::readonly(JsValue::from_obj(raw_ref), false, false));
                    cooked.props = Some(Box::new(cooked_props));
                    let cooked_ref = self.heap.alloc(HeapObj::Array(cooked));
                    self.template_cache.push((self.cur_realm_id, self.prog_id, op_pc, cooked_ref));
                    sp = raw_start;
                    self.stack[sp] = JsValue::from_obj(cooked_ref);
                    sp += 1;
                }
                // 144: MakeSuperReference
                144 => {
                    let prop_key = self.stack[sp - 1];
                    let actual_this = self.stack[sp - 2];
                    let home_obj = self
                        .callee
                        .as_obj()
                        .and_then(|r| match self.heap.get(r) {
                            HeapObj::Fn(f) => f.home_object,
                            _ => None,
                        })
                        .or_else(|| {
                            self.heap
                                .env_resolve_opt(scope, self.wk.special_super_home)
                                .and_then(|(er, slot)| self.heap.get_env(er).get_slot(slot).as_obj())
                        });
                    let home_proto = home_obj.and_then(|h| self.heap.proto_of(h));
                    let sr = self.heap.alloc(HeapObj::SuperRef(JsSuperRef {
                        receiver: actual_this,
                        proto: home_proto,
                    }));
                    self.stack[sp - 2] = JsValue::from_obj(sr);
                    self.stack[sp - 1] = prop_key;
                }
                // 145: DefineClassField | 153: DefineAutoAccessor
                145 | 153 => {
                    if !self.is_truthy(self.stack[sp - 3]) && self.stack[sp - 4].is_obj() {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 4, "string", op_pc) {
                            CoerceOutcome::Ready => { sync_from_self!(); }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    }
                    sp -= 4;
                    let name = self.stack[sp];
                    let is_private = self.is_truthy(self.stack[sp + 1]);
                    let init_fn = self.stack[sp + 2];
                    let is_static = self.is_truthy(self.stack[sp + 3]);
                    let ctor_val = self.stack[sp - 1];
                    let (Some(ctor_ref), Some(init_ref)) = (ctor_val.as_obj(), init_fn.as_obj()) else {
                        continue;
                    };
                    let brand: Option<GcRef> = if is_private {
                        let nstr = self.to_str_key(name);
                        self.heap.env_resolve_opt(scope, nstr)
                            .and_then(|(er, slot)| self.heap.get_env(er).get_slot(slot).as_obj())
                    } else {
                        None
                    };
                    // Set homeObject on initializer
                    let home = if is_static {
                        Some(ctor_ref)
                    } else {
                        self.lookup_proto_prop(Some(ctor_ref), PropKey::Str(self.wk.prototype))
                            .and_then(|d| match d.kind {
                                PropKind::Data { value, .. } => value.as_obj(),
                                _ => None,
                            })
                    };
                    if is_static && !is_private && self.to_property_key(name) == PropKey::Str(self.wk.prototype) {
                        let err = make_error_obj(
                            &mut self.heap,
                            &mut self.strings,
                            &self.wk,
                            self.realm.type_error_proto,
                            "TypeError",
                            "Classes may not have a static property named 'prototype'",
                        );
                        handle_throw!(err);
                    }
                    if let HeapObj::Fn(f) = self.heap.get_mut(init_ref) {
                        f.home_object = home;
                        f.in_class_init = true;
                    }
                    let storage = if op == 153 {
                        // DefineAutoAccessor: allocate private storage + getter/setter pair
                        let slots = self.heap.alloc(HeapObj::PrivateBrand(JsPrivateBrand {
                            entries: Vec::new(),
                            is_method_or_accessor: false,
                            method: None,
                            get: None,
                            set: None,
                        }));
                        let getter = self.heap.alloc(HeapObj::AutoAccessorFn(JsAutoAccessorFn {
                            storage: slots,
                            is_setter: false,
                            proto: Some(self.realm.function_proto),
                        }));
                        let setter = self.heap.alloc(HeapObj::AutoAccessorFn(JsAutoAccessorFn {
                            storage: slots,
                            is_setter: true,
                            proto: Some(self.realm.function_proto),
                        }));
                        if let Some(br) = brand {
                            if let HeapObj::PrivateBrand(pb) = self.heap.get_mut(br) {
                                pb.is_method_or_accessor = true;
                                pb.get = Some(getter);
                                pb.set = Some(setter);
                            }
                            if is_static {
                                if let HeapObj::PrivateBrand(pb) = self.heap.get_mut(br) {
                                    pb.entries.push((ctor_ref, JsValue::UNDEFINED));
                                }
                            } else {
                                self.register_class_init(ctor_ref, false, ClassInitItem::PrivateBrandInstall { brand: br }, true);
                            }
                        } else if let Some(target_obj) = home {
                            let pk = self.to_property_key(name);
                            self.heap.define_own_prop(
                                target_obj,
                                pk,
                                PropDesc {
                                    kind: PropKind::Accessor { get: Some(getter), set: Some(setter) },
                                    enumerable: false,
                                    configurable: true,
                                },
                            );
                        }
                        Some(slots)
                    } else {
                        brand
                    };
                    self.register_class_init(
                        ctor_ref,
                        is_static,
                        ClassInitItem::Field {
                            name,
                            storage,
                            initializer: init_ref,
                        },
                        false,
                    );
                }
                // 146: InitializeStaticElements
                146 => {
                    let ctor_val = self.stack[sp - 1];
                    if let Some(ctor_ref) = ctor_val.as_obj() {
                        let items = self.take_class_static_inits(ctor_ref);
                        if !items.is_empty() {
                            sync_to_self!();
                            let cif = ClassInitFrame {
                                receiver: ctor_ref,
                                items,
                                index: 0,
                                skip_finalize: false,
                                ret_dst: sp,
                                restore_sp: sp,
                                push_receiver: false,
                                caller_prog_id: self.prog_id,
                                caller_pc: self.pc,
                                caller_scope: self.scope,
                                caller_arg_base: self.arg_base,
                                caller_arg_count: self.arg_count,
                                caller_is_top_level: self.is_top_level,
                                caller_is_eval: self.is_eval,
                                caller_this_val: self.this_val,
                                caller_callee: self.callee,
                                caller_invoke_type: self.invoke_type,
                                caller_strict: self.strict,
                                caller_try_base: self.try_base,
                            };
                            match self.drive_class_init_frame(cif) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => sync_from_self!(),
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                    }
                }
                // 147: DefineStaticBlock
                147 => {
                    sp -= 1;
                    let block_val = self.stack[sp];
                    let ctor_val = self.stack[sp - 1];
                    if let (Some(ctor_ref), Some(block_ref)) = (ctor_val.as_obj(), block_val.as_obj()) {
                        if let HeapObj::Fn(f) = self.heap.get_mut(block_ref) {
                            f.home_object = Some(ctor_ref);
                            f.in_class_init = true;
                        }
                        self.register_class_init(
                            ctor_ref,
                            true,
                            ClassInitItem::StaticBlock { block_fn: block_ref },
                            false,
                        );
                    }
                }
                // 148: CreatePrivateName
                148 => {
                    sp -= 1;
                    let name = self.to_str_key(self.stack[sp]);
                    let brand = self.heap.alloc(HeapObj::PrivateBrand(JsPrivateBrand {
                        entries: Vec::new(),
                        is_method_or_accessor: false,
                        method: None,
                        get: None,
                        set: None,
                    }));
                    if let Some((er, slot)) = self.heap.env_resolve_opt(scope, name) {
                        let env = self.heap.get_env_mut(er);
                        env.set_flag(slot, env.get_flag(slot) & !SLOT_TDZ);
                        env.set_slot(slot, JsValue::from_obj(brand));
                    } else {
                        self.heap.get_env_mut(scope).push_binding(name, JsValue::from_obj(brand), 0);
                    }
                }
                // 149: DefinePrivateMethod
                149 => {
                    sp -= 3;
                    let name_val = self.stack[sp];
                    let fn_val = self.stack[sp + 1];
                    let is_static = self.is_truthy(self.stack[sp + 2]);
                    let ctor_val = self.stack[sp - 1];
                    if let (Some(ctor_ref), Some(fn_ref)) = (ctor_val.as_obj(), fn_val.as_obj()) {
                        let nstr = self.to_str_key(name_val);
                        let raw_name = self.strings.get(nstr).to_rust_string();
                        let bracket_name = self.strings.intern_str(&format!("[{raw_name}]"));
                        let brand_opt = self.heap.env_resolve_opt(scope, bracket_name)
                            .and_then(|(er, slot)| self.heap.get_env(er).get_slot(slot).as_obj());
                        let fn_type = match self.heap.get(fn_ref) {
                            HeapObj::Fn(f) => f.fn_type,
                            _ => 0,
                        };
                        let home = if is_static {
                            Some(ctor_ref)
                        } else {
                            self.lookup_proto_prop(Some(ctor_ref), PropKey::Str(self.wk.prototype))
                                .and_then(|d| match d.kind {
                                    PropKind::Data { value, .. } => value.as_obj(),
                                    _ => None,
                                })
                        };
                        if let HeapObj::Fn(f) = self.heap.get_mut(fn_ref) {
                            f.home_object = home;
                        }
                        if let Some(br) = brand_opt {
                            let already_installed = match self.heap.get_mut(br) {
                                HeapObj::PrivateBrand(pb) => {
                                    let was = pb.is_method_or_accessor;
                                    pb.is_method_or_accessor = true;
                                    if fn_type == FN_TYPE_GETTER {
                                        pb.get = Some(fn_ref);
                                    } else if fn_type == FN_TYPE_SETTER {
                                        pb.set = Some(fn_ref);
                                    } else {
                                        pb.method = Some(fn_ref);
                                    }
                                    was
                                }
                                _ => true,
                            };
                            if !already_installed {
                                if is_static {
                                    if let HeapObj::PrivateBrand(pb) = self.heap.get_mut(br) {
                                        pb.entries.push((ctor_ref, JsValue::UNDEFINED));
                                    }
                                } else {
                                    self.register_class_init(
                                        ctor_ref,
                                        false,
                                        ClassInitItem::PrivateBrandInstall { brand: br },
                                        true,
                                    );
                                }
                            }
                        }
                    }
                }
                // 150: AddDisposableResource (`using x = res` / `await using x = res`)
                150 => {
                    sp -= 1;
                    let is_async = self.is_truthy(self.stack[sp]);
                    let val = self.stack[sp - 1]; // peek, leave on stack
                    if val.is_nullish() {
                        if !is_async { continue; }
                        let disp_id = self.ensure_try_frame_disposables_id();
                        if let Some((_, list)) = self.disposables.iter_mut().find(|(i, _)| *i == disp_id) {
                            list.push((val, None, true, false));
                        } else {
                            self.disposables.push((disp_id, vec![(val, None, true, false)]));
                        }
                        continue;
                    }
                    if !val.is_obj() {
                        let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Invalid disposable resource");
                        handle_throw!(err);
                    }
                    let disposables_id = self.ensure_try_frame_disposables_id();
                    let dm = DisposableMethodCont {
                        val,
                        is_async,
                        stage: if is_async { 0 } else { 1 },
                        disposables_id,
                        slot: sp,
                        next_pc: pc,
                        saved_sp: sp,
                        caller_prog_id: self.prog_id,
                        caller_scope: scope,
                        caller_arg_base: self.arg_base,
                        caller_arg_count: self.arg_count,
                        caller_is_top_level: self.is_top_level,
                        caller_is_eval: self.is_eval,
                        caller_this_val: self.this_val,
                        caller_callee: self.callee,
                        caller_invoke_type: self.invoke_type,
                        caller_strict: self.strict,
                        caller_try_base: self.try_base,
                    };
                    sync_to_self!();
                    if is_async {
                        self.lookup_disposable_sym(dm, SYM_ASYNC_DISPOSE, 0);
                    } else {
                        self.lookup_disposable_sym(dm, SYM_DISPOSE, 1);
                    }
                    sync_from_self!();
                    if !self.last_error.is_undefined() {
                        let err = self.last_error;
                        self.last_error = JsValue::UNDEFINED;
                        handle_throw!(err);
                    }
                    continue;
                }
                // 151: DisposeResources
                151 => {
                    let disp_id = self.try_frames.last().map_or(0, |tf| tf.disposables_id);
                    let next_res = if disp_id != 0 {
                        self.disposables
                            .iter_mut()
                            .find(|(i, _)| *i == disp_id)
                            .and_then(|(_, list)| list.pop())
                    } else {
                        None
                    };
                    if let Some((val, method_opt, is_async, is_fallback)) = next_res {
                        if let Some(m_ref) = method_opt {
                            pc = op_pc;
                            let slot = sp;
                            self.ensure_stack(slot + 1);
                            let dc = DisposeResourceCont {
                                is_async,
                                is_fallback,
                                op_pc,
                                saved_sp: slot,
                                caller_prog_id: self.prog_id,
                                caller_scope: scope,
                                caller_arg_base: self.arg_base,
                                caller_arg_count: self.arg_count,
                                caller_is_top_level: self.is_top_level,
                                caller_is_eval: self.is_eval,
                                caller_this_val: self.this_val,
                                caller_callee: self.callee,
                                caller_invoke_type: self.invoke_type,
                                caller_strict: self.strict,
                                caller_try_base: self.try_base,
                            };
                            sync_to_self!();
                            let saved_flen = self.frames.len();
                            let saved_glen = self.gen_callers.len();
                            match self.invoke_callable(JsValue::from_obj(m_ref), val, slot, 0, slot, INVOKE_APPLY, false) {
                                CallOutcome::EnteredFrame => {
                                    let cidx = self.continuations.len();
                                    self.continuations.push(NativeContinuation::DisposeResource(dc));
                                    self.attach_continuation(saved_flen, saved_glen, cidx);
                                    sync_from_self!();
                                }
                                CallOutcome::Returned => {
                                    let ret_v = self.stack[slot];
                                    self.sp = slot;
                                    if is_async {
                                        let await_val = if is_fallback { JsValue::UNDEFINED } else { ret_v };
                                        if let Some(done_v) = self.suspend_for_disposal_await(await_val, op_pc) {
                                            return StepResult::Done(done_v);
                                        }
                                    }
                                    sync_from_self!();
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => {
                                    self.sp = slot;
                                    if is_async && is_fallback {
                                        let rej_p = self.alloc_promise(PROMISE_REJECTED, err);
                                        if let Some(done_v) = self.suspend_for_disposal_await(JsValue::from_obj(rej_p), op_pc) {
                                            return StepResult::Done(done_v);
                                        }
                                    } else {
                                        self.record_disposal_error(err);
                                    }
                                    sync_from_self!();
                                }
                            }
                        } else if is_async {
                            pc = op_pc;
                            sync_to_self!();
                            if let Some(done_v) = self.suspend_for_disposal_await(JsValue::UNDEFINED, op_pc) {
                                return StepResult::Done(done_v);
                            }
                            sync_from_self!();
                        } else {
                            pc = op_pc;
                        }
                    } else if disp_id != 0 {
                        self.disposables.retain(|(i, _)| *i != disp_id);
                        if let Some(tf) = self.try_frames.last_mut() {
                            tf.disposables_id = 0;
                        }
                    }
                }
                // 152: CloseResourceIterator
                152 => {
                    sp -= 1; // abruptOnly
                    self.ensure_stack(sp + 1);
                    self.stack[sp] = JsValue::UNDEFINED;
                    sp += 1;
                }
                // 154: CollectDecorators
                154 => {
                    sp -= 2;
                    let count = self.stack[sp].to_i32_fast().max(0) as usize;
                    let is_class = self.is_truthy(self.stack[sp + 1]);
                    let mut decs = Vec::with_capacity(count);
                    for _ in 0..count {
                        sp -= 2;
                        let recv = self.stack[sp];
                        let fn_val = self.stack[sp + 1];
                        let Some(fn_ref) = fn_val.as_obj() else {
                            let err = make_error_obj(&mut self.heap, &mut self.strings, &self.wk, self.realm.type_error_proto, "TypeError", "Decorator is not a function");
                            handle_throw!(err);
                        };
                        decs.push((recv, fn_ref));
                    }
                    if is_class {
                        let dl = self.heap.alloc(HeapObj::DecoratorList(decs));
                        self.ensure_stack(sp + 1);
                        self.stack[sp] = JsValue::from_obj(dl);
                        sp += 1;
                    } else if let Some(ctor_ref) = self.stack[sp - 1].as_obj() {
                        if let Some((_, ds)) = self.decorations.iter_mut().find(|(c, _)| *c == ctor_ref) {
                            ds.pending = decs;
                        }
                    }
                }
                // 155: BeginDecorators
                155 => {
                    sp -= 2;
                    let ctor_val = self.stack[sp];
                    let named = self.is_truthy(self.stack[sp + 1]);
                    let key_val = if named { sp -= 1; Some(self.stack[sp]) } else { None };
                    sp -= 1;
                    let dl_val = self.stack[sp];
                    let class_decorators = dl_val.as_obj().and_then(|r| match self.heap.get(r) {
                        HeapObj::DecoratorList(v) => Some(v.clone()),
                        _ => None,
                    }).unwrap_or_default();
                    if let Some(ctor_ref) = ctor_val.as_obj() {
                        let super_meta = self.heap.proto_of(ctor_ref).and_then(|sp_ref| {
                            self.lookup_proto_prop(Some(sp_ref), PropKey::Sym(SYM_METADATA))
                                .and_then(|d| match d.kind { PropKind::Data { value, .. } => value.as_obj(), _ => None })
                        });
                        let metadata = self.heap.alloc(HeapObj::Object(JsObject::new(super_meta)));
                        self.decorations.push((ctor_ref, DecorationState {
                            class_decorators,
                            pending: Vec::new(),
                            elements: Vec::new(),
                            metadata,
                            result_ctor: ctor_ref,
                        }));
                    }
                    if let Some(kv) = key_val {
                        self.stack[sp] = kv;
                        sp += 1;
                    }
                    self.stack[sp] = ctor_val;
                    sp += 1;
                }
                // 156: DefineDecoratedMethod
                156 => {
                    sp -= 3;
                    let name_val = self.stack[sp];
                    let fn_val = self.stack[sp + 1];
                    let is_static = self.is_truthy(self.stack[sp + 2]);
                    let ctor_val = self.stack[sp - 1];
                    if let (Some(ctor_ref), Some(fn_ref)) = (ctor_val.as_obj(), fn_val.as_obj()) {
                        let fn_type = match self.heap.get(fn_ref) { HeapObj::Fn(f) => f.fn_type, _ => 0 };
                        let kind = if fn_type == FN_TYPE_GETTER { 1 } else if fn_type == FN_TYPE_SETTER { 2 } else { 0 };
                        let home = if is_static {
                            Some(ctor_ref)
                        } else {
                            self.lookup_proto_prop(Some(ctor_ref), PropKey::Str(self.wk.prototype))
                                .and_then(|d| match d.kind { PropKind::Data { value, .. } => value.as_obj(), _ => None })
                        };
                        if let HeapObj::Fn(f) = self.heap.get_mut(fn_ref) { f.home_object = home; }
                        let decs = if let Some((_, ds)) = self.decorations.iter_mut().find(|(c, _)| *c == ctor_ref) {
                            core::mem::take(&mut ds.pending)
                        } else { Vec::new() };
                        if decs.is_empty() {
                            if let Some(target_obj) = home {
                                let pk = self.to_property_key(name_val);
                                let desc = match kind {
                                    1 => PropDesc { kind: PropKind::Accessor { get: Some(fn_ref), set: None }, enumerable: false, configurable: true },
                                    2 => PropDesc { kind: PropKind::Accessor { get: None, set: Some(fn_ref) }, enumerable: false, configurable: true },
                                    _ => PropDesc::method(JsValue::from_obj(fn_ref), false),
                                };
                                self.heap.define_own_prop(target_obj, pk, desc);
                            }
                        } else if let Some((_, ds)) = self.decorations.iter_mut().find(|(c, _)| *c == ctor_ref) {
                            ds.elements.push(DecoratedElement { name: name_val, kind, is_static, fn_ref, decorators: decs });
                        }
                    }
                }
                // 157: ApplyDecorators
                157 => {
                    let ctor_val = self.stack[sp - 1];
                    let Some(ctor_ref) = ctor_val.as_obj() else {
                        self.stack[sp] = ctor_val;
                        sp += 1;
                        continue;
                    };
                    let ds_opt = self.decorations.iter().position(|(c, _)| *c == ctor_ref).map(|i| self.decorations[i].1.clone());
                    let Some(ds) = ds_opt else {
                        self.stack[sp] = ctor_val;
                        sp += 1;
                        continue;
                    };
                    let result_ctor = ctor_ref;
                    // 1. Apply element decorators
                    let cname = match self.heap.get(ctor_ref) {
                        HeapObj::Fn(f) => JsValue::from_str(f.name),
                        HeapObj::NativeFn(f) => JsValue::from_str(f.name),
                        _ => JsValue::UNDEFINED,
                    };
                    let cur_el_fn = ds.elements.first().map_or(ctor_ref, |e| e.fn_ref);
                    let dc = ApplyDecoratorsCont {
                        ctor_ref,
                        result_ctor,
                        metadata: ds.metadata,
                        elements: ds.elements,
                        el_idx: 0,
                        el_dec_idx: 0,
                        cur_el_fn,
                        class_decorators: ds.class_decorators,
                        cls_dec_idx: 0,
                        cname,
                        slot: sp,
                        next_pc: pc,
                        saved_sp: sp,
                        caller_prog_id: self.prog_id,
                        caller_scope: scope,
                        caller_arg_base: self.arg_base,
                        caller_arg_count: self.arg_count,
                        caller_is_top_level: self.is_top_level,
                        caller_is_eval: self.is_eval,
                        caller_this_val: self.this_val,
                        caller_callee: self.callee,
                        caller_invoke_type: self.invoke_type,
                        caller_strict: self.strict,
                        caller_try_base: self.try_base,
                    };
                    sync_to_self!();
                    self.drive_apply_decorators(dc);
                    sync_from_self!();
                    continue;
                }
                // 158: FinishDecorators
                158 => {
                    sp -= 2;
                    let ctor_val = self.stack[sp];
                    let result_val = self.stack[sp + 1];
                    if let (Some(ctor_ref), Some(res_ref)) = (ctor_val.as_obj(), result_val.as_obj()) {
                        self.decorations.retain(|(c, _)| *c != ctor_ref);
                        let items = self.take_class_static_inits(ctor_ref);
                        if !items.is_empty() {
                            sync_to_self!();
                            let cif = ClassInitFrame {
                                receiver: res_ref,
                                items,
                                index: 0,
                                skip_finalize: false,
                                ret_dst: sp,
                                restore_sp: sp + 1,
                                push_receiver: true,
                                caller_prog_id: self.prog_id,
                                caller_pc: self.pc,
                                caller_scope: self.scope,
                                caller_arg_base: self.arg_base,
                                caller_arg_count: self.arg_count,
                                caller_is_top_level: self.is_top_level,
                                caller_is_eval: self.is_eval,
                                caller_this_val: self.this_val,
                                caller_callee: self.callee,
                                caller_invoke_type: self.invoke_type,
                                caller_strict: self.strict,
                                caller_try_base: self.try_base,
                            };
                            match self.drive_class_init_frame(cif) {
                                CallOutcome::EnteredFrame | CallOutcome::Returned => {
                                    sync_from_self!();
                                    continue;
                                }
                                CallOutcome::HostCall(id) => return StepResult::HostCall(id),
                                CallOutcome::CompileRequest => return StepResult::CompileRequest,
                                CallOutcome::Throw(err) => handle_throw!(err),
                            }
                        }
                    }
                    self.ensure_stack(sp + 1);
                    self.stack[sp] = result_val;
                    sp += 1;
                }
                // 159: ToString (ES262 ToString for template literal substitutions: ToPrimitive(..., "string"))
                159 => {
                    let v = self.stack[sp - 1];
                    if v.is_obj() {
                        sync_to_self!();
                        match self.coerce_object_at(sp - 1, "string", op_pc) {
                            CoerceOutcome::Ready => {
                                sync_from_self!();
                                let p = self.stack[sp - 1];
                                if p.is_sym() {
                                    let err = make_error_obj(
                                        &mut self.heap, &mut self.strings, &self.wk,
                                        self.realm.type_error_proto, "TypeError",
                                        "Cannot convert a Symbol value to a string",
                                    );
                                    handle_throw!(err);
                                }
                                let sr = value_to_string(p, &self.heap, &mut self.strings, &self.wk);
                                self.stack[sp - 1] = JsValue::from_str(sr);
                            }
                            CoerceOutcome::Called => { sync_from_self!(); continue; }
                            CoerceOutcome::HostCall(id) => return StepResult::HostCall(id),
                            CoerceOutcome::CompileRequest => return StepResult::CompileRequest,
                            CoerceOutcome::Throw(err) => { sync_from_self!(); handle_throw!(err); }
                        }
                    } else if v.is_sym() {
                        let err = make_error_obj(
                            &mut self.heap, &mut self.strings, &self.wk,
                            self.realm.type_error_proto, "TypeError",
                            "Cannot convert a Symbol value to a string",
                        );
                        handle_throw!(err);
                    } else if !v.is_str() {
                        let sr = value_to_string(v, &self.heap, &mut self.strings, &self.wk);
                        self.stack[sp - 1] = JsValue::from_str(sr);
                    }
                }
                other => {
                    sync_to_self!();
                    let err = VmError::UnsupportedOpcode(other);
                    self.last_vm_error = Some(err);
                    return StepResult::Error(err);
                }
            }
        }
    }
}

enum PropGet {
    Value(JsValue),
    Getter(GcRef, JsValue),
    ProxyTrap {
        trap: GcRef,
        handler: GcRef,
        target: GcRef,
        key: JsValue,
        receiver: JsValue,
    },
    WithUnscopables {
        wo: GcRef,
        name: StrRef,
        env_parent: Option<GcRef>,
        getter: GcRef,
        recv: JsValue,
        stage: u8,
    },
}

enum PropSet {
    Done,
    Setter(GcRef, JsValue, JsValue),
    ProxyTrap {
        trap: GcRef,
        handler: GcRef,
        target: GcRef,
        key: JsValue,
        val: JsValue,
        receiver: JsValue,
    },
    WithProxyHas {
        wo: GcRef,
        name: StrRef,
        has_hook: GcRef,
        val: JsValue,
    },
}

enum CoerceOutcome {
    Ready,
    Called,
    HostCall(u32),
    CompileRequest,
    Throw(JsValue),
}

enum CallOutcome {
    EnteredFrame,
    Returned,
    HostCall(u32),
    CompileRequest,
    Throw(JsValue),
}

impl Default for Vm {
    fn default() -> Self {
        Self::new()
    }
}
