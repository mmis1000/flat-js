//! Non-reentrant flat-dispatch VM with explicit call frames, try/catch/finally
//! unwinding, callback continuations, host-call trampoline, fuel metering,
//! and precise GC safepoints.

mod array_callbacks;
mod calls;
mod classes;
mod coercion;
mod continuations;
mod disposal;
mod fast_paths;
mod generators;
mod host;
mod iterators;
mod memory;
mod modules;
mod native;
mod operators;
mod ops;
mod program;
mod promises;
mod properties;
mod scopes;
mod schema;
mod setup;
mod step;
mod unwind;
mod update_ops;
mod tail_calls;

use self::scopes::InWith;
use std::collections::VecDeque;

use crate::bigint::JsBigInt;
use crate::bytecode::{
    eval_flag, fn_type, literal_kind, op, resolve_type, set_flag, var_type, PROGRAM_EVAL, PROGRAM_EXTRA, PROGRAM_MAIN,
};
use crate::builtins::{
    advance_builtin_iterator, call_leaf_builtin, f16_bits_to_f64, write_ta_elem_f64, init_realm, is_native_constructor, make_error_obj,
    value_to_f64, value_to_string, Realm, WellKnownStrings, B_ARRAY_EVERY, B_ARRAY_FILTER, B_ARRAY_FIND,
    B_ARRAY_FIND_INDEX, B_ARRAY_FOR_EACH, B_ARRAY_MAP, B_ARRAY_REDUCE, B_ARRAY_SOME,
    B_BIGINT_CTOR, B_BOOLEAN_CTOR, B_DEFAULT_CLASS_CTOR, B_VM_COMPILE_INFO, B_VM_NEW_REALM, B_VM_REALM_HOOK, B_FN_APPLY, B_FN_CALL, B_FN_PROTO_TO_STRING, B_FUNCTION_CTOR,
    B_ASYNC_FUNCTION_CTOR, B_ASYNC_GENERATOR_FUNCTION_CTOR, B_GENERATOR_FUNCTION_CTOR,
    B_ASYNC_GEN_NEXT, B_ASYNC_GEN_RETURN, B_ASYNC_GEN_THROW, B_GEN_NEXT, B_GEN_RETURN, B_GEN_THROW, B_GLOBAL_EVAL, B_ITER_NEXT, B_NUMBER_CTOR, B_OBJECT_PROTO_VALUE_OF,
    B_PROMISE_CTOR, B_PROMISE_THEN, B_PROXY_CTOR, B_PROXY_REVOCABLE, B_REFLECT_APPLY,
    B_REFLECT_CONSTRUCT, B_REFLECT_GET, B_REFLECT_SET, B_REGEXP_CTOR, B_STRING_CTOR, B_SYMBOL_CTOR,
    B_AGGREGATE_ERROR_CTOR, B_ERROR_CTOR, B_VM_CALL, B_VM_MOD_SET_DEFERRED_NS, B_VM_EXEC_MOD_BODY, B_VM_CALLER_NAME, B_VM_MOD_INFO, B_VM_MOD_SET_STATUS,
};
use crate::heap::{
    is_plain_array, prop_list_define, prop_list_delete, prop_list_get, prop_list_get_mut, prop_list_set_data, ENV_CATCH, ENV_GLOBAL,
    ENV_PARAM, ENV_VAR, Heap, HeapObj, JsArray,
    JsAutoAccessorFn, JsEnv, JsFn, JsGenerator, JsIterKind, JsIterator, JsObject, JsPrivateBrand,
    JsPromise, JsPromiseResolver, JsProxy, JsRegExp, JsSuperRef,
    PromiseReaction, PropDesc, PropKey, PropKind, PropList, StringPool, SymbolTable, ProgramMarks, Tracer, TypedArrayKind, MAX_STRING_LEN,
    GEN_COMPLETED, GEN_EXECUTING,
    GEN_RESUME_NEXT, GEN_RESUME_RETURN, GEN_RESUME_THROW, GEN_SUSPENDED_START,
    GEN_SUSPENDED_YIELD, PROMISE_FULFILLED, PROMISE_PENDING, PROMISE_REJECTED, SLOT_FN_NAME,
    SLOT_BLOCK_FUNC, SLOT_DELETABLE, SLOT_FROZEN, SLOT_FUNC_DECL, SLOT_LEXICAL, SLOT_TDZ, SLOT_VAR, SYM_ASYNC_DISPOSE, SYM_DISPOSE, SYM_HAS_INSTANCE,
    SYM_ITERATOR, SYM_METADATA,
    SYM_TO_PRIMITIVE, SYM_UNSCOPABLES,
};
pub(crate) use crate::heap::{ResolveKind, TryFrame, TryState};
use crate::value::{
    js_string_to_number, to_int32_f64, to_uint32_f64, GcRef, JsValue, StrRef,
};

const INITIAL_STACK_CAP: usize = 4096;
const INITIAL_CODE_CAP: usize = 16384;

pub(crate) const INVOKE_APPLY: u8 = 0;
const INVOKE_CONSTRUCT: u8 = 1;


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

/// What runs, without the position in its code. Code that enters a function and has work left after it keeps one of these.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Caller {
    pub prog_id: usize,
    pub scope: GcRef,
    arg_base: usize,
    arg_count: usize,
    pub is_top_level: bool,
    is_eval: bool,
    this_val: JsValue,
    pub callee: JsValue,
    invoke_type: u8,
    strict: bool,
    try_base: usize,
    pub realm_id: u16,
}

impl Caller {
    fn trace(&self, t: &mut Tracer) {
        t.program(self.prog_id);
        t.obj(self.scope);
        t.val(self.this_val);
        t.val(self.callee);
    }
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
    caller_pc: usize,
    caller: Caller,
}

impl ClassInitFrame {
    fn without_items(&self) -> Self {
        Self { items: Vec::new(), ..*self }
    }
}

/// What a decorated class member is
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MemberKind {
    Method,
    Getter,
    Setter,
}

#[derive(Clone, Debug)]
pub(crate) struct DecoratedElement {
    name: JsValue,
    kind: MemberKind,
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
    /// The program that is active while no function runs in the job
    script: usize,
    /// The realm of the function that the job calls
    realm_id: u16,
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct GenCallerFrame {
    pub(crate) gen_ref: GcRef,
    gen_sp_base: usize,
    /// How many frames are under the generator
    pub(crate) gen_frame_base: usize,
    gen_try_base: usize,
    ret_dst: usize,
    pub(crate) caller_pc: usize,
    pub(crate) caller: Caller,
    stop_at_pc: usize,
    pub(crate) cont_idx: Option<usize>,
}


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

/// In the module of a namespace entry: the namespace of a deferred import
const DEFERRED: u32 = 1 << 31;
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
    /// Modules to evaluate first, in order. For a deferred import these are its `async_deps`.
    pub eager_deps: Vec<u32>,
    /// The modules with top-level `await` among this module and what it needs: a deferred import can not defer them
    pub async_deps: Vec<u32>,
}

pub struct CompiledProgram {
    pub code: Vec<i32>,
    pub negative_zero: Vec<bool>,
    pub pool: Vec<JsValue>,
    pub source_utf16: Vec<u16>,
    pub fn_spans: Vec<(usize, u32, u32)>,
    /// Shown in error stacks and given to the host as the referrer of `import()`
    pub(crate) name: String,
    /// The referrer of the code that called `eval` or `Function`, for a program of these
    pub(crate) referrer: String,
    /// Ascending (pc, line, column); empty hides the program from error stacks
    pub(crate) lines: Vec<(u32, u32, u32)>,
    /// Strings and GC references held by `pool`, so root collection need not walk every pool word.
    pub(crate) pool_refs: Vec<JsValue>,
    /// Lazily computed by `analyze_arguments_use`; empty until then.
    pub(crate) args_unused: Vec<bool>,
    pub(crate) templates: Vec<Template>,
}

/// The object that a tagged template passes: realm, position in the program, object
type Template = (u16, usize, GcRef);

impl CompiledProgram {
    fn new(code: Vec<i32>, negative_zero: Vec<bool>) -> Self {
        Self {
            pool: vec![JsValue::EMPTY; code.len()],
            code,
            negative_zero,
            source_utf16: Vec::new(),
            fn_spans: Vec::new(),
            name: String::new(),
            referrer: String::new(),
            lines: Vec::new(),
            pool_refs: Vec::new(),
            args_unused: Vec::new(),
            templates: Vec::new(),
        }
    }

    pub(crate) fn trace(&self, t: &mut Tracer) {
        t.vals(&self.pool_refs);
        for &(_, _, template) in &self.templates {
            t.obj(template);
        }
    }
}

/// Find every `EnterFunction` whose activation can skip its implicit `arguments` binding.
///
/// The result is indexed by pc and is `true` only when no code that could resolve `arguments` to
/// that binding exists: the function and all nested functions without an `arguments` binding of
/// their own (arrows) neither mention the name `"arguments"` nor contain a direct `eval`. All
/// non-static name accesses carry their name as a string literal, and the compiler never resolves
/// the implicit binding to a static slot, so the literal scan is exhaustive.
fn analyze_arguments_use(code: &[i32]) -> Vec<bool> {
    let word = |i: usize| (code[i] as u32 ^ Vm::literal_pool_word_mask(i)) as i32;
    let pool_str_is = |pos: usize, want: &[u8]| {
        pos + 2 + want.len() <= code.len()
            && word(pos) == 3
            && word(pos + 1) as usize == want.len()
            && want.iter().enumerate().all(|(j, &c)| word(pos + 2 + j) == c as i32)
    };

    let mut enters: Vec<usize> = Vec::new();
    let mut uses: Vec<usize> = Vec::new();
    let mut defs: Vec<(usize, usize, u8)> = Vec::new(); // (site pc, entry, fn_type)
    // Literal operands immediately preceding the current op (entry, body offset, fn type).
    let mut lits = [None::<i32>; 3];
    // The literal pool directly follows the code, so its lowest referenced position ends the scan.
    let mut end = code.len();
    let mut pc = 0;
    while pc < end {
        let op = code[pc];
        if op == op::LITERAL {
            let Some(&w) = code.get(pc + 1) else { break };
            if w < 0 {
                let pos = (w & 0x7fff_ffff) as usize;
                end = end.min(pos);
                if pool_str_is(pos, b"arguments") || pool_str_is(pos, b"eval") {
                    uses.push(pc);
                }
                lits = [lits[1], lits[2], None];
            } else {
                lits = [lits[1], lits[2], Some(w)];
            }
            pc += 2;
            continue;
        }
        match op {
            op::ENTER_FUNCTION => enters.push(pc),
            op::CALL_AS_EVAL | op::CALL_AS_EVAL_RESOLVED => uses.push(pc),
            op::DEFINE_FUNCTION => match lits {
                [Some(entry), Some(_), Some(ty)] => defs.push((pc, entry as usize, ty as u8)),
                // Unknown producer: keep every `arguments` binding.
                _ => return vec![false; code.len()],
            },
            _ => {}
        }
        lits = [None; 3];
        pc += 1;
    }

    // Each function is one contiguous segment starting at its entry.
    let mut entries: Vec<usize> = defs.iter().map(|d| d.1).collect();
    entries.push(0);
    entries.sort_unstable();
    entries.dedup();
    let owner = |pc: usize| entries.partition_point(|&e| e <= pc) - 1;
    let mut needs = vec![false; entries.len()];
    for &u in &uses {
        needs[owner(u)] = true;
    }
    loop {
        let mut changed = false;
        for &(site, entry, ty) in &defs {
            let binds_own = ty >= fn_type::FUNCTION_DECLARATION && ty != fn_type::ARROW_FUNCTION && ty != fn_type::ASYNC_ARROW_FUNCTION;
            let parent = owner(site);
            if !binds_own && needs[owner(entry)] && !needs[parent] {
                needs[parent] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut unused = vec![false; code.len()];
    for &e in &enters {
        unused[e] = !needs[owner(e)];
    }
    unused
}

#[derive(Clone, Debug)]
pub struct PendingCompile {
    /// WTF-8
    pub source: Vec<u8>,
    pub direct: bool,
    /// `eval_flag`
    pub compile_flags: u32,
    /// Where the body of a function made by `Function` starts in the source, in code units; 0 for `eval`
    pub body_start: u32,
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
    /// A limit from `limits` ended the run. The script cannot catch this.
    LimitExceeded(crate::limits::Exceeded),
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
    /// The promise and its reject function
    PromiseExecutor(GcRef, GcRef),
    /// The `get` trap of a proxy: the target and the key, which the result is compared with
    ProxyGet(GcRef, JsValue),
}

/// `JsGenerator::awaiting`: what an async generator that is suspended waits for, if that isn't a plain `await`.
/// For a step of the delegate of `yield*` it is `AWAIT_DELEGATE` plus the `GEN_RESUME_*` that caused the step.
const AWAIT_NONE: u8 = 0;
const AWAIT_DELEGATE: u8 = 1;
const AWAIT_DELEGATE_LAST: u8 = AWAIT_DELEGATE + 2;
/// The operand of `yield`
const AWAIT_YIELD: u8 = 4;
/// The value of `return()`, which then finishes the generator
const AWAIT_RETURN: u8 = 5;
/// The value of `return()`, which then goes to the delegate
const AWAIT_RETURN_TO_DELEGATE: u8 = 6;
/// The result of `return()` of a delegate that has no `throw`
const AWAIT_DELEGATE_CLOSE: u8 = 7;
/// The result of a method of `await using`. This is in the `try` frame, not in the generator.
const AWAIT_DISPOSAL: u8 = 8;

/// What `[arrayStep]` in the JS built-ins gives for each item
const ARRAY_STEP_VALUES: i32 = 0;
const ARRAY_STEP_KEYS: i32 = 1;
const ARRAY_STEP_ENTRIES: i32 = 2;

const YS_STAGE_STEP: u8 = 0;
const YS_STAGE_GET_ITER: u8 = 1;
const YS_STAGE_GET_SYNC_ITER_GETTER: u8 = 3;
const YS_STAGE_GET_METHOD_GETTER: u8 = 4;
const YS_STAGE_GET_DONE_GETTER: u8 = 5;
const YS_STAGE_GET_VALUE_GETTER: u8 = 6;
const YS_STAGE_CLOSE_GET_RETURN: u8 = 7;
const YS_STAGE_CLOSE_CALL_RETURN: u8 = 8;
const YS_STAGE_AWAITED: u8 = 9;
const YS_STAGE_GET_CONSTRUCTOR: u8 = 10;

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
    pub caller: Caller,
}

impl YieldStarCont {
    /// What the generator waits for when it awaits the result of the call at this stage
    fn awaiting(&self) -> u8 {
        if self.stage == YS_STAGE_CLOSE_CALL_RETURN { AWAIT_DELEGATE_CLOSE } else { AWAIT_DELEGATE + self.resume_kind }
    }
}

/// What an array spread waits for
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SpreadStage {
    /// `[Symbol.iterator]()`
    Iterator,
    /// `next()`
    Next,
    /// The getter of `done`
    Done,
    /// The getter of `value`
    Value,
    /// The getter of `[Symbol.iterator]`, or a proxy trap
    IteratorMethod,
    /// The getter of `next`
    NextMethod,
}

#[derive(Clone, Debug)]
pub(crate) struct ArraySpreadCont {
    pub dst_arr: GcRef,
    pub iterable: JsValue,
    pub iter_obj: JsValue,
    /// The `next` method, read once; EMPTY before that
    pub next_fn: JsValue,
    pub step_res: JsValue,
    pub stage: SpreadStage,
    pub slot: usize,
    pub next_pc: usize,
    pub saved_sp: usize,
    pub caller: Caller,
}

/// Which method of a resource is being read
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DisposableStage {
    /// `[Symbol.asyncDispose]`
    Async,
    /// `[Symbol.dispose]`
    Sync,
}

#[derive(Clone, Debug)]
pub(crate) struct DisposableMethodCont {
    pub val: JsValue,
    pub is_async: bool,
    pub stage: DisposableStage,
    pub disposables_id: u32,
    pub slot: usize,
    pub next_pc: usize,
    pub saved_sp: usize,
    pub caller: Caller,
}

#[derive(Clone, Debug)]
pub(crate) struct DisposeResourceCont {
    pub is_async: bool,
    pub is_fallback: bool,
    pub op_pc: usize,
    pub saved_sp: usize,
    pub caller: Caller,
}

#[derive(Clone, Debug)]
pub(crate) struct InstanceOfCont {
    pub left: JsValue,
    pub right: JsValue,
    /// false = waiting for @@hasInstance getter, true = waiting for @@hasInstance(left) call
    pub calling_method: bool,
    pub ret_slot: usize,
    pub next_pc: usize,
    pub caller: Caller,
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
    pub caller: Caller,
}

/// What the lookup of a name in a `with` object waits for
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WithStage {
    /// Whether the object has the name, and does not hide it
    HasBinding,
    /// The trap `has`, asked once more before reading
    HasBeforeGet,
    /// The trap `has`, asked once more before writing
    HasBeforeSet,
}

/// What a name in a `with` object is looked up for
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WithUse {
    /// To read it, or for `++` and `--`
    Get,
    ResolveScope,
    ResolveScopeGetValue,
    Set,
    /// Like `Get`, but the result is the type, also of a name that does not exist
    Typeof,
}

#[derive(Clone, Debug)]
pub(crate) struct WithUnscopablesCont {
    pub wo: GcRef,
    pub name: StrRef,
    pub env_parent: Option<GcRef>,
    pub stage: WithStage,
    pub lookup_for: WithUse,
    /// The instruction, if this is `++` or `--`
    pub update_op: Option<i32>,
    pub set_val: JsValue,
    pub set_result_val: JsValue,
    pub ret_dst: usize,
    pub next_pc: usize,
    pub caller: Caller,
}

/// What `Reflect.set` waits for
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ReflectSetStage {
    /// The trap `getOwnPropertyDescriptor` of the receiver
    GetOwnProperty,
    /// The trap `defineProperty` of the receiver
    DefineOwnProperty,
}

#[derive(Clone, Debug)]
pub(crate) struct ReflectSetCont {
    pub stage: ReflectSetStage,
    pub receiver_proxy: GcRef,
    pub key: JsValue,
    pub val: JsValue,
    pub ret_dst: usize,
    pub caller_pc: usize,
    pub caller: Caller,
}

/// What closing an iterator waits for
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum IterCloseStage {
    /// The getter of `return`
    GetReturn,
    /// `return()`
    CallReturn,
}

#[derive(Clone, Debug)]
pub(crate) struct IterCloseCont {
    pub stage: IterCloseStage,
    pub iter_val: JsValue,
    pub suppress: bool,
    pub saved_sp: usize,
    pub next_pc: usize,
    pub caller: Caller,
}

const TP_STAGE_GET_EXOTIC: u8 = 0;
const TP_STAGE_CALL_EXOTIC: u8 = 1;
const TP_STAGE_GET_FIRST: u8 = 2;
const TP_STAGE_CALL_FIRST: u8 = 3;
const TP_STAGE_GET_SECOND: u8 = 4;
const TP_STAGE_CALL_SECOND: u8 = 5;

/// The argument of `[Symbol.toPrimitive]`
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Hint {
    Default,
    Number,
    String,
}

#[derive(Clone, Debug)]
pub(crate) struct ToPrimitiveCont {
    pub orig: JsValue,
    pub hint: Hint,
    pub stage: u8,
    pub slot: usize,
    pub op_pc: usize,
    pub saved_sp: usize,
    pub caller: Caller,
    pub then_update: Option<Box<UpdateOpCont>>,
}

/// What `++` or `--` on a property waits for
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum UpdateStage {
    /// The old value
    Get,
    /// The setter
    Set,
    /// The trap `set`
    ProxySet,
}

#[derive(Clone, Debug)]
pub(crate) struct UpdateOpCont {
    pub is_static: bool,
    pub is_inc: bool,
    pub is_post: bool,
    pub checked: bool,
    pub stage: UpdateStage,
    pub target: JsValue,
    pub key: JsValue,
    pub result_val: JsValue,
    pub ret_dst: usize,
    pub next_pc: usize,
    pub caller: Caller,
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
    pub caller_pc: usize,
    pub caller: Caller,
}

#[derive(Clone, Debug)]
pub(crate) struct CreateClassProtoCont {
    pub ctor_val: JsValue,
    pub super_ref: GcRef,
    pub name_val: JsValue,
    pub op_pc: usize,
    pub next_pc: usize,
    pub ret_dst: usize,
    pub caller: Caller,
}

/// The method that is being read
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum IterMethod {
    /// `[Symbol.iterator]`
    Iterator,
    /// `next`
    Next,
    /// `next`, to keep it without a call
    OnlyNext,
}

#[derive(Clone, Debug)]
pub(crate) struct CallAfterGetCont {
    pub receiver: JsValue,
    pub ret_dst: usize,
    pub method: IterMethod,
    pub cache_wrapper: Option<GcRef>,
    pub next_pc: usize,
    pub caller: Caller,
}

#[derive(Clone, Debug)]
pub(crate) struct SettleThenGetterCont {
    pub promise_ref: GcRef,
    pub thenable: GcRef,
    pub saved_sp: usize,
    pub caller_pc: usize,
    pub caller: Caller,
}

#[derive(Clone, Debug)]
pub(crate) struct PromiseResolveCtorCont {
    pub awaited: JsValue,
    pub saved_sp: usize,
    pub next_pc: usize,
    pub awaiting: u8,
    pub caller: Caller,
}

#[derive(Clone, Debug)]
pub(crate) enum NativeContinuation {
    ArrayCallback(ArrayCallbackFrame),
    ClassInit(ClassInitFrame),
    YieldStarNext(YieldStarCont),
    ArraySpread(ArraySpreadCont),
    ApplyDecorators(ApplyDecoratorsCont),
    InstanceOfCheck(InstanceOfCont),
    WithUnscopables(WithUnscopablesCont),
    ReflectSet(ReflectSetCont),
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
    pub caller: Caller,
}

/// `PendingHostCall::host_id` when the VM needs the current time. The host replies with epoch milliseconds.
pub const HOST_ID_TIME: u32 = u32::MAX;
/// The same when the VM waits for another one
pub const HOST_ID_WAIT: u32 = u32::MAX - 1;

#[derive(Clone, Debug)]
pub struct PendingHostCall {
    pub host_id: u32,
    pub this_val: JsValue,
    pub args: Vec<JsValue>,
    pub ret_dst: usize,
}

const DEFAULT_MAX_DEPTH: usize = 200_000;
const MAX_NATIVE_DEPTH: u32 = 200;
/// How many proxies a lookup goes through, which may lead back to where it started
const MAX_PROXY_CHAIN: u32 = 10_000;

/// Entries in `Vm::global_cache`.
const GLOBAL_CACHE_LEN: usize = 64;

/// Where a global name was last seen; see `Vm::fast_get_global`.
#[derive(Copy, Clone, Default)]
struct GlobalHint {
    /// Position in `root_env`.
    slot: u32,
    /// Position in the global object's property list.
    prop: u32,
    /// `(root_env, name, root_env.len())` when the name was last found to be unbound there.
    absent: Option<(GcRef, StrRef, usize)>,
}

/// Binary operator `op`, except equality and `**`, on two numbers. `None` means the operands need
/// conversion, which `step_slow` does.
#[inline(always)]
fn fast_number_binop(op: i32, a: JsValue, b: JsValue) -> Option<JsValue> {
    if JsValue::both_int32(a, b) {
        let (x, y) = (a.as_i32_unchecked(), b.as_i32_unchecked());
        let exact = match op {
            op::B_PLUS => x.checked_add(y),
            op::B_MINUS => x.checked_sub(y),
            op::B_CARET => Some(x ^ y),
            op::B_AMPERSAND => Some(x & y),
            op::B_BAR => Some(x | y),
            op::B_GREATER_THAN => return Some(JsValue::from_bool(x > y)),
            op::B_GREATER_THAN_GREATER_THAN => Some(x >> (y & 31)),
            op::B_GREATER_THAN_GREATER_THAN_GREATER_THAN => return Some(JsValue::from_number(((x as u32) >> (y & 31)) as f64)),
            op::B_GREATER_THAN_EQUALS => return Some(JsValue::from_bool(x >= y)),
            op::B_LESS_THAN => return Some(JsValue::from_bool(x < y)),
            op::B_LESS_THAN_LESS_THAN => Some(x << (y & 31)),
            op::B_LESS_THAN_EQUALS => return Some(JsValue::from_bool(x <= y)),
            // Leave results that may be -0 to the f64 path.
            op::B_ASTERISK if x != 0 && y != 0 => x.checked_mul(y),
            op::B_PERCENT if x >= 0 && y > 0 => Some(x % y),
            _ => None,
        };
        if let Some(v) = exact {
            return Some(JsValue::from_i32(v));
        }
    } else if !a.is_number() || !b.is_number() {
        return None;
    }
    let (x, y) = (a.to_f64(), b.to_f64());
    Some(match op {
        op::B_PLUS => JsValue::from_f64(x + y),
        op::B_MINUS => JsValue::from_f64(x - y),
        op::B_GREATER_THAN => JsValue::from_bool(x > y),
        op::B_GREATER_THAN_EQUALS => JsValue::from_bool(x >= y),
        op::B_LESS_THAN => JsValue::from_bool(x < y),
        op::B_LESS_THAN_EQUALS => JsValue::from_bool(x <= y),
        op::B_ASTERISK => JsValue::from_f64(x * y),
        op::B_SLASH => JsValue::from_f64(x / y),
        op::B_PERCENT => JsValue::from_f64(x % y),
        _ => return None,
    })
}

pub struct Vm {
    /// Number of compile requests so far, and the last of them that failed
    pub(crate) compile_requests: u32,
    pub(crate) compile_failed: u32,
    pub(crate) code: Vec<i32>,
    pub(crate) negative_zero: Vec<bool>,
    pub(crate) code_len: usize,
    pub(crate) pool: Vec<JsValue>,
    /// Main-program counterparts of `CompiledProgram::{pool_refs, args_unused}`.
    pub(crate) pool_refs: Vec<JsValue>,
    args_unused: Vec<bool>,
    pub(crate) main_source_utf16: Vec<u16>,
    pub(crate) main_fn_spans: Vec<(usize, u32, u32)>,
    /// Those of the main program
    templates: Vec<Template>,
    pub(crate) modules: Vec<VmModuleRecord>,
    pub(crate) stop_at_pc: usize,
    /// Program `n` is at `n - 1`
    pub(crate) extra_programs: Vec<CompiledProgram>,
    /// Numbers of freed programs, for the next ones
    free_programs: Vec<usize>,
    staging_extra_code: Vec<i32>,
    staging_extra_neg_zero: Vec<bool>,
    stdlib_prog_count: usize,
    pub(crate) prog_id: usize,
    pub(crate) is_eval: bool,
    pub(crate) next_eval_is_script: bool,
    pub(crate) is_script_eval: bool,
    pub(crate) global_lex_names: Vec<StrRef>,
    pub(crate) global_var_names: Vec<StrRef>,
    /// `global_lex_names` and `global_var_names` of the realms that are not current
    pub(crate) other_global_names: Vec<[Vec<StrRef>; 2]>,
    pub(crate) pending_compile: Option<PendingCompile>,
    pub(crate) last_vm_error: Option<VmError>,
    pub(crate) pending_new_target: Option<JsValue>,
    /// The prototype for the instance that the next construct call creates, if user code supplied it
    pub(crate) pending_instance_proto: Option<GcRef>,
    pub(crate) new_target: JsValue,
    pub strings: StringPool,
    pub symbols: SymbolTable,
    pub wk: WellKnownStrings,
    pub heap: Heap,
    pub realm: Realm,
    /// The state in which Array.prototype and Object.prototype had no indexed property: the array prototype,
    /// the lengths of both property lists and `REMOVED_PROPS`
    no_index_state: std::cell::Cell<Option<(GcRef, usize, usize, u32)>>,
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
    pub(crate) active_microtask_target: Option<GcRef>,
    /// The reject function for a thenable job that was interrupted
    pub(crate) active_thenable_reject: Option<GcRef>,
    pub(crate) active_microtask_running: bool,
    /// `script` of the job that runs or ran last
    pub(crate) job_script: usize,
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
    /// The `__vm__` object of the built-ins
    pub(crate) internals: GcRef,
    /// See `vm_install_bridge`
    pub(crate) dispatcher: JsValue,
    /// Scope between the globals and the script that starts next, with names that only this script sees
    pub(crate) private_scope: Option<GcRef>,
    /// Record error stacks and unhandled rejections.
    pub track_errors: bool,
    pub(crate) rejections: VecDeque<GcRef>,
    /// Calls may nest this deep.
    pub(crate) max_depth: usize,
    /// How deep `invoke_callable` is nested, for bound functions and proxies that wrap each other
    pub(crate) native_depth: u32,
    /// What `step` left of its fuel when it last finished
    fuel_left: u32,
    pub(crate) pending_host_call: Option<PendingHostCall>,
    pub(crate) last_result: JsValue,
    pub(crate) last_error: JsValue,
    /// An error that `throw_value` found no handler for. The code that resumes an operation after a call can't return
    /// it, so `step` looks here.
    uncaught: Option<JsValue>,
    pub(crate) debug_enabled: bool,
    /// What waits while the host runs other code; see `set_aside`
    pub(crate) outer_calls: Vec<crate::nested::OuterCall>,

    // Reusable scratch buffers
    name_scratch: Vec<StrRef>,
    flag_scratch: Vec<u8>,
    pub(crate) root_refs_scratch: Vec<GcRef>,
    #[cfg(feature = "gc-stress")]
    gc_stress_tick: u32,
    arg_scratch: Vec<JsValue>,
    global_cache: [GlobalHint; GLOBAL_CACHE_LEN],
}

/// Trace execution state that a running or debugger-suspended VM keeps outside its registers.
pub(crate) fn trace_suspended_state(
    t: &mut Tracer,
    frames: &[CallFrame],
    try_frames: &[TryFrame],
    conts: &[NativeContinuation],
    gen_callers: &[GenCallerFrame],
    microtasks: &VecDeque<Microtask>,
    host_call: Option<&PendingHostCall>,
) {
    for f in frames {
        t.program(f.prog_id);
        t.obj(f.scope);
        if let FrameType::CompileSetProto(p) = f.kind {
            t.obj(p);
        } else if let FrameType::PromiseExecutor(p, reject) = f.kind {
            t.obj(p);
            t.obj(reject);
        } else if let FrameType::OverrideReturn(v) = f.kind {
            t.val(v);
        } else if let FrameType::ProxyGet(target, key) = f.kind {
            t.obj(target);
            t.val(key);
        } else if let FrameType::DerivedClassInit { proto, ctor, .. } = f.kind {
            t.opt(proto);
            t.opt(ctor);
        }
        t.val(f.saved_eval_result);
        t.val(f.this_val);
        t.val(f.callee);
    }
    for tf in try_frames {
        t.try_frame(tf);
    }
    for cont in conts {
        match cont {
            NativeContinuation::ArrayCallback(cf) => {
                t.obj(cf.array_ref);
                t.obj(cf.callback);
                cf.caller.trace(t);
                t.opt(cf.result_arr);
                t.val(cf.this_arg);
                t.val(cf.acc);
            }
            NativeContinuation::ClassInit(cif) => {
                t.obj(cif.receiver);
                cif.caller.trace(t);
                for item in &cif.items {
                    t.class_init(item);
                }
            }
            NativeContinuation::YieldStarNext(ys) => {
                t.obj(ys.gen_ref);
                ys.caller.trace(t);
                t.val(ys.target);
                t.val(ys.resume_val);
            }
            NativeContinuation::ArraySpread(sc) => {
                t.obj(sc.dst_arr);
                sc.caller.trace(t);
                t.val(sc.iterable);
                t.val(sc.iter_obj);
                t.val(sc.next_fn);
                t.val(sc.step_res);
            }
            NativeContinuation::DisposableMethod(dm) => {
                dm.caller.trace(t);
                t.val(dm.val);
            }
            NativeContinuation::DisposeResource(dc) => {
                dc.caller.trace(t);
            }
            NativeContinuation::InstanceOfCheck(ic) => {
                ic.caller.trace(t);
                t.val(ic.left);
                t.val(ic.right);
            }
            NativeContinuation::WithUnscopables(wu) => {
                t.obj(wu.wo);
                t.str(wu.name);
                t.opt(wu.env_parent);
                t.val(wu.set_val);
                t.val(wu.set_result_val);
                wu.caller.trace(t);
            }
            NativeContinuation::ReflectSet(rs) => {
                t.obj(rs.receiver_proxy);
                t.val(rs.key);
                t.val(rs.val);
                rs.caller.trace(t);
            }
            NativeContinuation::IterClose(ic) => {
                t.val(ic.iter_val);
                ic.caller.trace(t);
            }
            NativeContinuation::ToPrimitive(tp) => {
                t.val(tp.orig);
                tp.caller.trace(t);
                if let Some(uc) = &tp.then_update {
                    t.val(uc.target);
                    t.val(uc.key);
                    t.val(uc.result_val);
                    uc.caller.trace(t);
                }
            }
            NativeContinuation::UpdateOp(uc) => {
                t.val(uc.target);
                t.val(uc.key);
                t.val(uc.result_val);
                uc.caller.trace(t);
            }
            NativeContinuation::ProxyCallTrap(pc) => {
                t.obj(pc.p_target);
                t.obj(pc.handler);
                pc.caller.trace(t);
                t.val(pc.this_val);
                t.val(pc.new_target);
                t.vals(&pc.args);
            }
            NativeContinuation::CreateClassProto(cc) => {
                t.val(cc.ctor_val);
                t.obj(cc.super_ref);
                t.val(cc.name_val);
                cc.caller.trace(t);
            }
            NativeContinuation::CallAfterGet(cag) => {
                t.val(cag.receiver);
                t.opt(cag.cache_wrapper);
                cag.caller.trace(t);
            }
            NativeContinuation::SettleThenGetter(stg) => {
                t.obj(stg.promise_ref);
                t.obj(stg.thenable);
                stg.caller.trace(t);
            }
            NativeContinuation::PromiseResolveCtor(prc) => {
                t.val(prc.awaited);
                prc.caller.trace(t);
            }
            NativeContinuation::ApplyDecorators(dc) => {
                t.obj(dc.ctor_ref);
                t.obj(dc.result_ctor);
                t.obj(dc.metadata);
                t.obj(dc.cur_el_fn);
                dc.caller.trace(t);
                t.val(dc.cname);
                for &(recv, f) in &dc.class_decorators {
                    t.val(recv);
                    t.obj(f);
                }
                for el in &dc.elements {
                    t.val(el.name);
                    t.obj(el.fn_ref);
                    for &(recv, f) in &el.decorators {
                        t.val(recv);
                        t.obj(f);
                    }
                }
            }
        }
    }
    for gc in gen_callers {
        t.obj(gc.gen_ref);
        gc.caller.trace(t);
    }
    for mt in microtasks {
        t.val(mt.value);
        t.reaction(&mt.reaction);
    }
    if let Some(hc) = host_call {
        t.val(hc.this_val);
        for &a in &hc.args {
            t.val(a);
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
        /// The function of the user and the target of the proxy, if `trap` is the built-in that compares the result with the target.
        /// Code that enters the function with `FrameType::ProxyGet` can do without that built-in.
        direct: Option<(GcRef, GcRef)>,
    },
    WithUnscopables {
        wo: GcRef,
        name: StrRef,
        env_parent: Option<GcRef>,
        getter: GcRef,
        stage: WithStage,
    },
}

impl PropGet {
    /// The same lookup, for a property that `receiver` inherits
    fn with_receiver(self, receiver: JsValue) -> Self {
        match self {
            PropGet::Getter(getter, _) => PropGet::Getter(getter, receiver),
            PropGet::ProxyTrap { trap, handler, target, key, direct, .. } => PropGet::ProxyTrap { trap, handler, target, key, receiver, direct },
            other => other,
        }
    }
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

pub(crate) enum CallOutcome {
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
