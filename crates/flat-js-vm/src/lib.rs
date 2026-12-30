//! Linear-memory WebAssembly / Rust execution backend for `flat-js`.

pub mod agents;
#[cfg(feature="parallel")]
mod arena;
#[cfg(feature="parallel")]
mod mem1;
#[cfg(feature="parallel")]
mod parallel;
pub mod bigint;
mod bridge;
mod text;
pub mod builtins;
pub mod bytecode;
#[cfg(feature = "compiler")]
pub use flat_js_compiler as compiler;
pub mod debug;
pub mod heap;
mod index;
mod inspect;
pub mod limits;
pub mod intl_data;
pub mod locale;
pub mod locale_data;
mod nested;
mod portable;
pub mod regexp;
mod sort;
pub mod temporal;
pub mod time_data;
pub mod value;
pub mod vm;
mod weak;

use std::cell::UnsafeCell;

use value::JsValue;
use vm::{StepResult, Vm};

// Status codes returned by `vm_step` across the Wasm ABI.
pub const STATUS_DONE: i32 = 0;
pub const STATUS_YIELD_FUEL: i32 = 1;
pub const STATUS_HOST_CALL: i32 = 2;
pub const STATUS_THROWN: i32 = 3;
pub const STATUS_COMPILE_REQUEST: i32 = 4;
pub const STATUS_DEBUGGER_PAUSE: i32 = 5;
/// JS read the clock (`Date.now()`, `new Date()`, `Temporal.Now`). Reply with `vm_host_return_f64` in epoch milliseconds.
pub const STATUS_TIME_REQUEST: i32 = 6;
/// `Atomics.wait` waits for another VM of the instance. `vm_step` goes on once that is over.
pub const STATUS_WAITING: i32 = 7;
pub const STATUS_ERROR: i32 = -1;

// --- Multi-VM Session, Host Trampoline, & Snapshot ABI ---

struct VmSlot {
    vm: Vm,
    io_buf: Vec<u8>,
    debug_steps: u32,
    #[cfg(feature = "compiler")]
    compiler_limit: Option<usize>,
    /// See `vm_portable`
    inputs: Vec<Vec<u8>>,
}

struct VmTable(UnsafeCell<Vec<Option<VmSlot>>>);
unsafe impl Sync for VmTable {}

static VM_TABLE: VmTable = VmTable(UnsafeCell::new(Vec::new()));

unsafe fn get_slot_mut(handle: u32) -> Option<&'static mut VmSlot> {
    let table = &mut *VM_TABLE.0.get();
    table.get_mut(handle as usize).and_then(|s| s.as_mut())
}

#[no_mangle]
pub extern "C" fn vm_new() -> u32 {
    unsafe {
        #[cfg(all(feature="parallel",target_arch="wasm32"))]
        if !parallel::active() || get_slot_mut(0).is_some() { return u32::MAX; }
        // Another VM of this instance may have left work behind
        limits::start_slice();
        let table = &mut *VM_TABLE.0.get();
        let entry = VmSlot {
            vm: Vm::new(),
            io_buf: Vec::new(),
            debug_steps: 0,
            #[cfg(feature = "compiler")]
            compiler_limit: Some(5_000_000),
            inputs: Vec::new(),
        };
        let id = table.iter().position(Option::is_none).unwrap_or(table.len());
        if id == table.len() {
            table.push(None);
        }
        table[id] = Some(entry);
        if let Some(slot) = &mut table[id] {
            slot.vm.heap.agent = id as u32;
        }
        id as u32
    }
}

#[no_mangle]
pub extern "C" fn vm_free(handle: u32) {
    unsafe {
        let table = &mut *VM_TABLE.0.get();
        if let Some(slot) = table.get_mut(handle as usize) {
            *slot = None;
            agents::leave(handle);
        }
    }
}

// --- Several VMs that share memory ---

/// Let `Atomics.wait` stop a VM. The host then runs the others in turns.
#[no_mangle]
pub extern "C" fn vm_set_can_block(handle: u32, enabled: u32) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            slot.vm.heap.can_block = enabled != 0;
        }
    }
}

/// When the next `Atomics.wait` or `waitAsync` of a VM times out, by the clock that the host supplies.
/// Infinity if only another VM can end them, and -1 if there are none.
#[no_mangle]
pub extern "C" fn vm_wait_deadline(handle: u32) -> f64 {
    agents::deadline(handle)
}

/// End the waits whose time is over. If there are any, the promises of `waitAsync` settle in the next `vm_drain_microtasks`.
#[no_mangle]
pub extern "C" fn vm_expire_waits(handle: u32, now: f64) -> u32 {
    agents::expire(handle, now)
}

/// Whether another VM or the time ended a wait of this one, so that it can go on
#[no_mangle]
pub extern "C" fn vm_has_ended_waits(handle: u32) -> u32 {
    agents::has_ended(handle) as u32
}

/// Take the memory of a `SharedArrayBuffer` that is an argument of the pending host call. Returns a number for `vm_host_return_shared`, or -1.
#[no_mangle]
pub extern "C" fn vm_host_call_arg_shared(handle: u32, idx: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return -1; };
        let buffer = slot.vm.pending_host_call().and_then(|p| p.args.get(idx as usize)).and_then(|v| v.as_obj());
        match buffer.map(|r| slot.vm.heap.get(r)) {
            Some(heap::HeapObj::ArrayBuffer(b)) => agents::send(&b.data, b.max_byte_length).map_or(-1, |id| id as i32),
            _ => -1,
        }
    }
}

/// Return a `SharedArrayBuffer` for memory from another VM as the result of the pending host call.
#[no_mangle]
pub extern "C" fn vm_host_return_shared(handle: u32, id: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return -1; };
        #[cfg(feature = "parallel")]
        let received = if parallel::active() {
            parallel::receive_with_gc(id, || slot.vm.collect_garbage())
        } else {
            agents::receive(id)
        };
        #[cfg(not(feature = "parallel"))]
        let received = agents::receive(id);
        let Some((data, max)) = received else { return -1; };
        let buffer = slot.vm.shared_buffer(data, max);
        slot.vm.resume_host_return(buffer).map_or(-1, |_| 0)
    }
}

/// The host does not need this memory any more.
#[no_mangle]
pub extern "C" fn vm_release_shared(id: u32) {
    agents::drop_parcel(id);
}

/// Take a program of `count` words, which are doubles in `io_buf` because a word can be -0. `target` is one of
/// `PROGRAM_*` in `bytecode.rs`. Returns 0, or -1 if it can't be taken.
#[no_mangle]
pub extern "C" fn vm_put_words(handle: u32, target: u32, count: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return STATUS_ERROR };
        let Some(bytes) = slot.io_buf.get(..count as usize * 8) else { return STATUS_ERROR };
        let words = bytes.chunks_exact(8).map(|b| f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]));
        if slot.vm.put_words(target, words) { STATUS_DONE } else { STATUS_ERROR }
    }
}

#[no_mangle]
pub extern "C" fn vm_prepare(handle: u32, end: u32) -> i32 {
    unsafe {
        match get_slot_mut(handle) {
            Some(slot) => match slot.vm.prepare(end as usize) {
                Ok(()) => 0,
                Err(_) => -1,
            },
            None => -1,
        }
    }
}

#[no_mangle]
pub extern "C" fn vm_prepare_extra(handle: u32, end: u32) -> i32 {
    unsafe {
        match get_slot_mut(handle) {
            Some(slot) => match slot.vm.prepare_extra(end as usize) {
                Ok(()) => 0,
                Err(_) => -1,
            },
            None => -1,
        }
    }
}

/// Like `vm_prepare_extra`, with constants that only this script sees. They are the last result:
/// `[name, value, ...]`.
#[no_mangle]
pub extern "C" fn vm_prepare_private(handle: u32, end: u32) -> i32 {
    unsafe {
        match get_slot_mut(handle) {
            Some(slot) => if slot.vm.prepare_private(end as usize) { 0 } else { -1 },
            None => -1,
        }
    }
}

/// Attaches UTF-8 source text and static `(bytecode_offset, utf16_start, utf16_end)` triples
/// Attaches source text and function spans from `io_buf` to the specified `prog_id`
/// for lazy `Function.prototype.toString()`.
#[no_mangle]
pub extern "C" fn vm_set_program_source(handle: u32, prog_id: u32, src_len: u32, span_count: u32) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            let slen = src_len as usize;
            let scount = span_count as usize;
            let total = slen + scount * 12;
            if total <= slot.io_buf.len() {
                let src_utf16 = crate::bridge::decode_source(&slot.io_buf[..slen]);
                let mut spans = Vec::with_capacity(scount);
                let mut off = slen;
                for _ in 0..scount {
                    let pc = u32::from_le_bytes([
                        slot.io_buf[off],
                        slot.io_buf[off + 1],
                        slot.io_buf[off + 2],
                        slot.io_buf[off + 3],
                    ]) as usize;
                    let s = u32::from_le_bytes([
                        slot.io_buf[off + 4],
                        slot.io_buf[off + 5],
                        slot.io_buf[off + 6],
                        slot.io_buf[off + 7],
                    ]);
                    let e = u32::from_le_bytes([
                        slot.io_buf[off + 8],
                        slot.io_buf[off + 9],
                        slot.io_buf[off + 10],
                        slot.io_buf[off + 11],
                    ]);
                    spans.push((pc, s, e));
                    off += 12;
                }
                slot.vm.set_program_source(prog_id as usize, src_utf16, spans);
            }
        }
    }
}

/// Seed `Math.random`. The same seed gives the same sequence.
/// Set the time zone of `Date`, `Intl` and `Temporal.Now`, whose name is in `io_buf[..length]`. Returns -1 if there is
/// no such zone.
#[no_mangle]
pub extern "C" fn vm_set_time_zone(handle: u32, length: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return STATUS_ERROR };
        let name = slot.io_buf.get(..length as usize).and_then(|bytes| core::str::from_utf8(bytes).ok());
        let Some(index) = name.and_then(temporal::find_zone) else { return STATUS_ERROR };
        // The own zone of a system has a primary name
        let index = time_data::ZONE_NAMES[index].1 as usize;
        slot.vm.heap.time_zone = Some(index).filter(|&i| time_data::ZONE_NAMES[i].0 != "UTC");
        STATUS_DONE
    }
}

#[no_mangle]
pub extern "C" fn vm_seed_random(handle: u32, seed: u64) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            slot.vm.heap.random_state = seed;
        }
    }
}

#[no_mangle]
pub extern "C" fn vm_step(handle: u32, fuel: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return STATUS_ERROR };
        limits::start_slice();
        if !slot.vm.resume_wait() { return STATUS_WAITING; }
        let result = slot.vm.step(fuel);
        step_status(slot, result)
    }
}

#[cfg(feature = "compiler")]
#[no_mangle]
pub extern "C" fn vm_internal_compiler(handle: u32, enabled: u32, max_units: u32) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            slot.compiler_limit = (enabled != 0).then_some(max_units as usize);
        }
    }
}

#[cfg(feature = "compiler")]
fn complete_compile(slot: &mut VmSlot, result: StepResult) -> StepResult {
    if let (Some(limit), StepResult::CompileRequest) = (slot.compiler_limit, &result) {
        return slot.vm.compile_pending(limit);
    }
    result
}

fn step_status(slot: &mut VmSlot, result: StepResult) -> i32 {
    #[cfg(feature = "compiler")]
    let result = complete_compile(slot, result);
    match result {
        StepResult::Done(v) => {
            slot.vm.last_result = v;
            STATUS_DONE
        }
        StepResult::Yielded => STATUS_YIELD_FUEL,
        StepResult::HostCall(vm::HOST_ID_TIME) => STATUS_TIME_REQUEST,
        StepResult::HostCall(vm::HOST_ID_WAIT) => STATUS_WAITING,
        StepResult::HostCall(_) => STATUS_HOST_CALL,
        StepResult::CompileRequest => STATUS_COMPILE_REQUEST,
        StepResult::DebuggerPause => STATUS_DEBUGGER_PAUSE,
        StepResult::Thrown(_) => STATUS_THROWN,
        StepResult::Error(_) => STATUS_ERROR,
    }
}

/// Return the raw NaN-boxed 64-bit bits of the last `Done` result.
#[no_mangle]
pub extern "C" fn vm_result_bits(handle: u32) -> u64 {
    unsafe {
        get_slot_mut(handle).map_or(JsValue::UNDEFINED.0, |s| s.vm.last_result().0)
    }
}

/// Return the last `Done` result as `f64` (convenience for numeric results).
#[no_mangle]
pub extern "C" fn vm_result_f64(handle: u32) -> f64 {
    unsafe {
        get_slot_mut(handle).map_or(f64::NAN, |s| s.vm.last_result().to_f64())
    }
}

/// Format the last `Done` result as UTF-8 into the VM's I/O buffer and return its byte length.
#[no_mangle]
pub extern "C" fn vm_format_result(handle: u32) -> u32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return 0; };
        let val = slot.vm.last_result();
        let s = slot.vm.format_value(val);
        slot.io_buf.clear();
        slot.io_buf.extend_from_slice(s.as_bytes());
        slot.io_buf.len() as u32
    }
}

/// Format the last uncaught thrown value as UTF-8 into the VM's I/O buffer and return its byte length.
#[no_mangle]
pub extern "C" fn vm_format_error(handle: u32) -> u32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return 0; };
        let val = slot.vm.last_error();
        let s = slot.vm.format_value(val);
        slot.io_buf.clear();
        slot.io_buf.extend_from_slice(s.as_bytes());
        slot.io_buf.len() as u32
    }
}

/// Text for a value as the console of a browser shows it. No code of the program runs for it.
unsafe fn inspect(handle: u32, is_plain: bool, value_of: impl FnOnce(&vm::Vm) -> JsValue) -> u32 {
    let Some(slot) = get_slot_mut(handle) else { return 0 };
    let value = value_of(&slot.vm);
    let text = slot.vm.inspect_value(value, is_plain);
    slot.io_buf.clear();
    slot.io_buf.extend_from_slice(text.as_bytes());
    slot.io_buf.len() as u32
}

/// As `vm_format_result`, with the text of `inspect`
#[no_mangle]
pub extern "C" fn vm_inspect_result(handle: u32) -> u32 {
    unsafe { inspect(handle, false, |vm| vm.last_result()) }
}

/// As `vm_format_error`, with the text of `inspect`
#[no_mangle]
pub extern "C" fn vm_inspect_error(handle: u32) -> u32 {
    unsafe { inspect(handle, false, |vm| vm.last_error()) }
}

/// As `vm_host_call_arg_string`, with the text of `inspect`. Only strings inside of objects have quotes.
#[no_mangle]
pub extern "C" fn vm_inspect_arg(handle: u32, idx: u32) -> u32 {
    unsafe {
        inspect(handle, true, |vm| vm.pending_host_call().and_then(|hc| hc.args.get(idx as usize).copied()).unwrap_or(JsValue::UNDEFINED))
    }
}

/// Format the last internal `VmError` (e.g. `UnsupportedOpcode(77)`) into `io_buf`.
#[no_mangle]
pub extern "C" fn vm_format_vm_error(handle: u32) -> u32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return 0; };
        let s = match slot.vm.last_vm_error() {
            Some(e) => format!("{e:?}"),
            None => "VmError".to_string(),
        };
        slot.io_buf.clear();
        slot.io_buf.extend_from_slice(s.as_bytes());
        slot.io_buf.len() as u32
    }
}

/// Copy pending `eval`/`Function` source string into `io_buf` and return its byte length. It is UTF-8,
/// except that lone surrogates are encoded as well.
#[no_mangle]
pub extern "C" fn vm_compile_source(handle: u32) -> u32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return 0; };
        let bytes = match slot.vm.pending_compile_source() {
            Some(s) => s.to_vec(),
            None => return 0,
        };
        slot.io_buf.clear();
        slot.io_buf.extend_from_slice(&bytes);
        slot.io_buf.len() as u32
    }
}

#[no_mangle]
pub extern "C" fn vm_compile_flags(handle: u32) -> u32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return 0; };
        slot.vm.pending_compile_flags()
    }
}

/// Where the body starts in the source, in UTF-16 code units, if it is for `Function` and its relatives; else 0.
/// Such a function needs parameters and a body that are each valid alone, and does not bind its own name.
#[no_mangle]
pub extern "C" fn vm_compile_body_start(handle: u32) -> u32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return 0; };
        slot.vm.pending_body_start()
    }
}

#[no_mangle]
pub extern "C" fn vm_has_private_name(handle: u32, len: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return 0; };
        let l = (len as usize).min(slot.io_buf.len());
        let Ok(name) = core::str::from_utf8(&slot.io_buf[..l]) else { return 0; };
        slot.vm.has_private_name(slot.vm.scope, name) as i32
    }
}

#[no_mangle]
pub extern "C" fn vm_compile_finish(handle: u32, end: u32) -> i32 {
    unsafe {
        match get_slot_mut(handle) {
            Some(slot) => match slot.vm.compile_finish(end as usize) {
                Ok(()) => 0,
                Err(_) => -1,
            },
            None => -1,
        }
    }
}

#[no_mangle]
pub extern "C" fn vm_set_next_eval_script(handle: u32, flag: u32) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            slot.vm.next_eval_is_script = flag != 0;
        }
    }
}

#[no_mangle]
pub extern "C" fn vm_compile_fail(handle: u32, msg_len: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return STATUS_ERROR; };
        let msg = core::str::from_utf8(&slot.io_buf[..msg_len as usize])
            .unwrap_or("SyntaxError")
            .to_string();
        match slot.vm.compile_fail(&msg) {
            StepResult::Yielded => STATUS_YIELD_FUEL,
            StepResult::Thrown(_) => STATUS_THROWN,
            _ => STATUS_ERROR,
        }
    }
}

#[no_mangle]
pub extern "C" fn vm_io_buf_ptr(handle: u32) -> *const u8 {
    unsafe {
        get_slot_mut(handle).map_or(core::ptr::null(), |s| s.io_buf.as_ptr())
    }
}

/// Allocate/resize the VM's I/O buffer so the host can write UTF-8 or binary bytes into it.
#[no_mangle]
pub extern "C" fn vm_io_buf_alloc(handle: u32, len: u32) -> *mut u8 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return core::ptr::null_mut(); };
        slot.io_buf.resize(len as usize, 0);
        slot.io_buf.as_mut_ptr()
    }
}

/// Register a host capability global whose UTF-8 name is in `io_buf[0..name_len]`.
#[no_mangle]
pub extern "C" fn vm_define_host_global(handle: u32, name_len: u32, host_id: u32) {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return; };
        if let Ok(name) = core::str::from_utf8(&slot.io_buf[..name_len as usize]) {
            let owned = name.to_string();
            slot.vm.define_global(&owned, JsValue::from_host(host_id));
        }
    }
}

/// Define a global function that gives an object the [[IsHTMLDDA]] slot, like `document.all` of browsers.
/// Trusted code should take it and delete the global before other code runs.
#[no_mangle]
pub extern "C" fn vm_define_htmldda_marker(handle: u32, name_len: u32) {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return };
        if let Ok(name) = core::str::from_utf8(&slot.io_buf[..name_len as usize]) {
            let owned = name.to_string();
            slot.vm.define_htmldda_marker(&owned);
        }
    }
}

/// Define a global function (target, handler) that makes a proxy whose traps may contradict the target.
/// Trusted code should take it and delete the global before other code runs.
#[no_mangle]
pub extern "C" fn vm_define_unchecked_proxy(handle: u32, name_len: u32) {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return };
        if let Ok(name) = core::str::from_utf8(&slot.io_buf[..name_len as usize]) {
            let owned = name.to_string();
            slot.vm.define_unchecked_proxy(&owned);
        }
    }
}

/// Define the global object `io_buf[0..name_len]` with the functions for text encoding; see `make_text_tools`.
#[no_mangle]
pub extern "C" fn vm_define_text_tools(handle: u32, name_len: u32) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            let n = (name_len as usize).min(slot.io_buf.len());
            let name = String::from_utf8_lossy(&slot.io_buf[..n]).into_owned();
            slot.vm.define_text_tools(&name);
        }
    }
}

#[no_mangle]
pub extern "C" fn vm_host_call_id(handle: u32) -> u32 {
    unsafe {
        get_slot_mut(handle)
            .and_then(|s| s.vm.pending_host_call())
            .map_or(u32::MAX, |hc| hc.host_id)
    }
}

#[no_mangle]
pub extern "C" fn vm_host_call_argc(handle: u32) -> u32 {
    unsafe {
        get_slot_mut(handle)
            .and_then(|s| s.vm.pending_host_call())
            .map_or(0, |hc| hc.args.len() as u32)
    }
}

#[no_mangle]
pub extern "C" fn vm_host_call_arg_bits(handle: u32, idx: u32) -> u64 {
    unsafe {
        get_slot_mut(handle)
            .and_then(|s| s.vm.pending_host_call())
            .and_then(|hc| hc.args.get(idx as usize))
            .map_or(JsValue::UNDEFINED.0, |v| v.0)
    }
}

/// Format host-call argument `idx` as UTF-8 into `io_buf` and return its byte length.
#[no_mangle]
pub extern "C" fn vm_host_call_arg_string(handle: u32, idx: u32) -> u32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return 0; };
        let val = slot
            .vm
            .pending_host_call()
            .and_then(|hc| hc.args.get(idx as usize).copied())
            .unwrap_or(JsValue::UNDEFINED);
        let s = slot.vm.format_value(val);
        slot.io_buf.clear();
        slot.io_buf.extend_from_slice(s.as_bytes());
        slot.io_buf.len() as u32
    }
}

#[no_mangle]
pub extern "C" fn vm_host_return_bits(handle: u32, bits: u64) -> i32 {
    unsafe {
        match get_slot_mut(handle) {
            Some(slot) => match slot.vm.resume_host_return(JsValue(bits)) {
                Ok(()) => 0,
                Err(_) => -1,
            },
            None => -1,
        }
    }
}

/// Copy the bytes of host-call argument `idx`, a typed array, into `io_buf` and return their number.
#[no_mangle]
pub extern "C" fn vm_host_call_arg_bytes(handle: u32, idx: u32) -> u32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return 0 };
        slot.io_buf.clear();
        let value = slot.vm.pending_host_call().and_then(|hc| hc.args.get(idx as usize).copied());
        if let Some(bytes) = value.and_then(|v| builtins::bytes_of(v, &slot.vm.heap)) {
            slot.io_buf.extend_from_slice(&bytes);
        }
        slot.io_buf.len() as u32
    }
}

/// Take the bytes in `io_buf` for the message that the host sends next. The first one has the index 0.
#[no_mangle]
pub extern "C" fn vm_attach_bytes(handle: u32, index: u32) {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return };
        slot.vm.heap.received.truncate(index as usize);
        slot.vm.heap.received.push(core::mem::take(&mut slot.io_buf));
    }
}

/// Return a UTF-8 string stored in `io_buf[0..len]` as the result of the pending host call.
#[no_mangle]
pub extern "C" fn vm_host_return_string(handle: u32, len: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return -1; };
        let Ok(s) = core::str::from_utf8(&slot.io_buf[..len as usize]) else { return -1; };
        let owned = s.to_string();
        let sr = slot.vm.strings.intern_str(&owned);
        match slot.vm.resume_host_return(JsValue::from_str(sr)) {
            Ok(()) => 0,
            Err(_) => -1,
        }
    }
}

#[no_mangle]
pub extern "C" fn vm_host_return_f64(handle: u32, v: f64) -> i32 {
    vm_host_return_bits(handle, JsValue::from_number(v).0)
}

#[no_mangle]
pub extern "C" fn vm_host_return_new_realm_global(handle: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return -1; };
        let global_val = slot.vm.create_realm();
        match slot.vm.resume_host_return(global_val) {
            Ok(()) => 0,
            Err(_) => -1,
        }
    }
}

/// Limit how deep calls nest, how many bytes the instance allocates, and how much native work one operation does
/// (see `limits`).
#[no_mangle]
pub extern "C" fn vm_set_limits(handle: u32, max_depth: u32, memory_bytes: f64, operation_units: f64) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            slot.vm.set_limits(max_depth as usize, memory_bytes as usize, operation_units as u64);
        }
    }
}

/// Bytes in use in this instance
#[no_mangle]
pub extern "C" fn vm_memory_used() -> f64 {
    limits::live() as f64
}

/// Whether the instance ran out of memory. If so, the trap that followed was that.
/// Drop garbage and clear freed memory, so that an image of the memory has little to store. Only call this when the
/// VM is not running, and not between a call that fills `io_buf` and reading it.
#[no_mangle]
pub extern "C" fn vm_compact(handle: u32) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            slot.io_buf = Vec::new();
            slot.vm.compact();
            limits::clear_free_memory();
        }
    }
}

#[no_mangle]
pub extern "C" fn vm_allocation_failed() -> i32 {
    limits::allocation_failed() as i32
}

/// Whether an operation did too much work. If so, the trap that followed was that.
#[no_mangle]
pub extern "C" fn vm_work_exceeded() -> i32 {
    (limits::take_exceeded() == Some(limits::Exceeded::Work)) as i32
}

/// Give errors a `stack` and collect rejected promises for `vm_take_rejection`.
#[no_mangle]
pub extern "C" fn vm_track_errors(handle: u32, enabled: u32) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            slot.vm.track_errors = enabled != 0;
        }
    }
}

/// Take the next promise that was rejected without a handler. If there is one, its reason becomes the last error.
#[no_mangle]
pub extern "C" fn vm_take_rejection(handle: u32) -> i32 {
    unsafe { get_slot_mut(handle).map_or(0, |slot| slot.vm.take_rejection() as i32) }
}

/// Name a program and give its positions, for error stacks. `io_buf` holds the UTF-8 name, then `count`
/// ascending `(bytecode offset, line, column)` triples of u32.
#[no_mangle]
pub extern "C" fn vm_set_program_lines(handle: u32, prog_id: u32, name_len: u32, count: u32) {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return };
        let (name_len, count) = (name_len as usize, count as usize);
        if slot.io_buf.len() < name_len + count * 12 {
            return;
        }
        let name = String::from_utf8_lossy(&slot.io_buf[..name_len]).into_owned();
        let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let lines = slot.io_buf[name_len..name_len + count * 12]
            .chunks_exact(12)
            .map(|c| (word(c), word(&c[4..]), word(&c[8..])))
            .collect();
        slot.vm.set_program_lines(prog_id as usize, name, lines);
    }
}

/// Take the last result, an array of two functions, as the bridge between host and guest: the dispatcher that
/// `vm_call_dispatcher` runs, and the function that `import()` calls to load a module.
#[no_mangle]
pub extern "C" fn vm_install_bridge(handle: u32) -> i32 {
    unsafe { get_slot_mut(handle).map_or(-1, |slot| if slot.vm.install_bridge() { 0 } else { -1 }) }
}

// --- Snapshots that do not depend on the build ---

/// Remember which objects exist now. Call this once, after booting.
#[no_mangle]
pub extern "C" fn vm_mark_boot(handle: u32) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            slot.vm.mark_boot();
        }
    }
}

/// Put a text about the boot objects into `io_buf` and return its length. `what` is 0 for a hash of each object, 1 for the
/// paths, 2 for the fields of the one whose name is in `io_buf[..len]`, or 3 for the name of the one at that path.
#[no_mangle]
pub extern "C" fn vm_boot_info(handle: u32, what: u32, len: u32) -> u32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return 0 };
        let input = String::from_utf8_lossy(&slot.io_buf[..(len as usize).min(slot.io_buf.len())]).into_owned();
        let text = match what {
            0 => slot.vm.boot_table(),
            1 => slot.vm.path_table(),
            2 => slot.vm.field_table(&input),
            _ => slot.vm.boot_name_at(&input),
        };
        slot.io_buf = text.into_bytes();
        slot.io_buf.len() as u32
    }
}

/// Keep `io_buf[..len]` as the next input of `vm_portable`.
#[no_mangle]
pub extern "C" fn vm_portable_input(handle: u32, len: u32) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            let mut input = core::mem::take(&mut slot.io_buf);
            input.truncate(len as usize);
            slot.inputs.push(input);
        }
    }
}

/// Snapshots that do not depend on the build. `what` and its inputs:
///
/// - 0: make the groups of boot objects whose names are in the input, one in each line, and describe the VM, which must be new
/// - 1 or 2: save the session, while code is paused or while nothing runs: that description, the functions of the kernel, and
///   a text of the host
/// - 3: restore in a new VM: the snapshot, and the functions of the kernel. Gives the text of the host.
/// - 4: the names of the groups, one in each line
/// - 5: for tests, the functions that the functions of the kernel, which are the input, or our own describe in a wrong way
///
/// The result is in `io_buf`. Returns its length, or if the result is a reason why this is impossible, minus one minus that.
#[no_mangle]
pub extern "C" fn vm_portable(handle: u32, what: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return -1 };
        let inputs = core::mem::take(&mut slot.inputs);
        #[cfg(feature="parallel")]
        if parallel::active() {
            slot.io_buf = b"Parallel sessions cannot be snapshotted or restored".to_vec();
            return -1 - slot.io_buf.len() as i32;
        }
        let input = |i: usize| inputs.get(i).map_or(&[][..], |input| &input[..]);
        let text = |i: usize| core::str::from_utf8(input(i)).unwrap_or_default();
        let host = |i| portable::Host { kernel_functions: text(i) };
        let result = match what {
            0 => slot.vm.describe_new(text(0)),
            1 | 2 => slot.vm.save_portable(input(0), host(1), what == 2, text(2)),
            4 => Ok(slot.vm.boot_group_names().join("\n").into_bytes()),
            5 => Ok(slot.vm.check_function_tables(host(0)).into_bytes()),
            _ => slot.vm.load_portable(input(0), host(1)).map(String::into_bytes),
        };
        let is_done = result.is_ok();
        slot.io_buf = result.unwrap_or_else(String::into_bytes);
        let length = slot.io_buf.len() as i32;
        if is_done { length } else { -1 - length }
    }
}

/// Prepare a call of the dispatcher with the string in `io_buf[..len]`, the last result and the last error.
/// Only call this when nothing runs, and run it with `vm_step`.
#[no_mangle]
pub extern "C" fn vm_call_dispatcher(handle: u32, len: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return -1 };
        let message = String::from_utf8_lossy(&slot.io_buf[..(len as usize).min(slot.io_buf.len())]).into_owned();
        if slot.vm.call_dispatcher(&message) { 0 } else { -1 }
    }
}

/// Run other code before answering the pending host call: call this, run it, then call `vm_leave_nested`. It must not
/// drain the promise jobs. Returns -1 if there is no pending host call.
#[no_mangle]
pub extern "C" fn vm_enter_nested(handle: u32) -> i32 {
    unsafe { get_slot_mut(handle).map_or(-1, |slot| if slot.vm.enter_nested() { 0 } else { -1 }) }
}

#[no_mangle]
pub extern "C" fn vm_leave_nested(handle: u32) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            slot.vm.leave_nested();
        }
    }
}

/// Answer the pending host call by throwing an error. `io_buf` holds its class and then its message.
#[no_mangle]
pub extern "C" fn vm_host_throw(handle: u32, class_len: u32, message_len: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return STATUS_ERROR };
        let (class_len, end) = (class_len as usize, (class_len + message_len) as usize);
        if slot.io_buf.len() < end {
            return STATUS_ERROR;
        }
        let class = String::from_utf8_lossy(&slot.io_buf[..class_len]).into_owned();
        let message = String::from_utf8_lossy(&slot.io_buf[class_len..end]).into_owned();
        match slot.vm.throw_into_host_call(&class, &message) {
            StepResult::Yielded => STATUS_YIELD_FUEL,
            StepResult::Thrown(_) => STATUS_THROWN,
            _ => STATUS_ERROR,
        }
    }
}

#[no_mangle]
pub extern "C" fn vm_gc_live_count(handle: u32) -> u32 {
    unsafe {
        get_slot_mut(handle).map_or(0, |s| s.vm.heap.live_count() as u32)
    }
}

#[no_mangle]
pub extern "C" fn vm_drain_microtasks(handle: u32, fuel: u32) -> i32 {
    unsafe {
        match get_slot_mut(handle) {
            Some(slot) => match {
                limits::start_slice();
                if !slot.vm.resume_wait() { return STATUS_WAITING; }
                let result = slot.vm.drain_microtasks(fuel);
                #[cfg(feature = "compiler")]
                let result = complete_compile(slot, result);
                result
            } {
                StepResult::Done(_) => STATUS_DONE,
                StepResult::Yielded => STATUS_YIELD_FUEL,
                StepResult::HostCall(vm::HOST_ID_TIME) => STATUS_TIME_REQUEST,
                StepResult::HostCall(vm::HOST_ID_WAIT) => STATUS_WAITING,
                StepResult::HostCall(_) => STATUS_HOST_CALL,
                StepResult::CompileRequest => STATUS_COMPILE_REQUEST,
                StepResult::DebuggerPause => STATUS_DEBUGGER_PAUSE,
                StepResult::Thrown(_) => STATUS_THROWN,
                StepResult::Error(_) => STATUS_ERROR,
            },
            None => STATUS_ERROR,
        }
    }
}

/// Stop a script half way. The VM can run others afterwards.
#[no_mangle]
pub extern "C" fn vm_stop(handle: u32) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            slot.vm.stop();
        }
    }
}

/// Make a realm current, so that modules can be put into it. Returns the realm to switch back to.
#[no_mangle]
pub extern "C" fn vm_switch_realm(handle: u32, realm: u32) -> u32 {
    unsafe { get_slot_mut(handle).map_or(0, |slot| slot.vm.switch_realm(realm as u16) as u32) }
}

/// Allocate a new ES Module record with its own `module_env` and `import.meta` (url in `io_buf[..url_len]`).
#[no_mangle]
pub extern "C" fn vm_module_alloc(handle: u32, url_len: u32) -> u32 {
    unsafe {
        match get_slot_mut(handle) {
            Some(slot) => {
                let n = (url_len as usize).min(slot.io_buf.len());
                let url = String::from_utf8_lossy(&slot.io_buf[..n]).into_owned();
                slot.vm.module_alloc(&url)
            }
            None => u32::MAX,
        }
    }
}

/// Load staged extra bytecode for `mod_id` and instantiate its bindings up to `body_offset`.
#[no_mangle]
pub extern "C" fn vm_module_load_bytecode(handle: u32, mod_id: u32, body_offset: u32, end: u32) -> i32 {
    unsafe {
        match get_slot_mut(handle) {
            Some(slot) => match slot.vm.module_load_bytecode(mod_id, body_offset as usize, end as usize) {
                Ok(0) => STATUS_DONE,
                Ok(STATUS_THROWN) => STATUS_THROWN,
                _ => STATUS_ERROR,
            },
            None => STATUS_ERROR,
        }
    }
}

/// Give a module, before its bytecode is loaded, the constant `__value__` from `io_buf[..length]`.
/// `kind` is one of `MODULE_VALUE_*` in `bytecode.rs`. Returns 0, or -1 if the data can't be read.
#[no_mangle]
pub extern "C" fn vm_module_set_value(handle: u32, mod_id: u32, kind: u32, length: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return STATUS_ERROR };
        let data = core::mem::take(&mut slot.io_buf);
        let Some(data) = data.get(..length as usize) else { return STATUS_ERROR };
        if slot.vm.module_set_value(mod_id, kind, data) { STATUS_DONE } else { STATUS_ERROR }
    }
}

/// Return the VM's `prog_id` assigned to `mod_id` after `vm_module_load_bytecode`.
#[no_mangle]
pub extern "C" fn vm_module_prog_id(handle: u32, mod_id: u32) -> u32 {
    unsafe {
        get_slot_mut(handle).map_or(0, |s| s.vm.module_prog_id(mod_id) as u32)
    }
}

/// Bind an imported identifier on `mod_id`'s `module_env` to `(target_mod_id, export_name)`.
/// Names are in `io_buf[0..local_len]` and `io_buf[local_len..local_len+export_len]`.
/// If `export_len == 0`, binds `local_name` to `target_mod_id`'s namespace object.
#[no_mangle]
pub extern "C" fn vm_module_bind_import(
    handle: u32,
    mod_id: u32,
    target_mod_id: u32,
    local_len: u32,
    export_len: u32,
) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            let ll = local_len as usize;
            let el = export_len as usize;
            if ll + el <= slot.io_buf.len() {
                let local_name = String::from_utf8_lossy(&slot.io_buf[..ll]).into_owned();
                let export_name = if el == 0 {
                    None
                } else {
                    Some(String::from_utf8_lossy(&slot.io_buf[ll..ll + el]).into_owned())
                };
                slot.vm.module_bind_import(mod_id, target_mod_id, &local_name, export_name.as_deref());
            }
        }
    }
}

/// Build the exotic Module Namespace object for `mod_id`.
/// `io_buf` contains `count` records: `[export_len:u32, target_mod_id:u32, target_local_len:u32, export_bytes, target_local_bytes]`.
#[no_mangle]
pub extern "C" fn vm_module_finish_namespace(handle: u32, mod_id: u32, count: u32) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            let mut entries = Vec::with_capacity(count as usize);
            let mut off = 0usize;
            let buf = &slot.io_buf;
            for _ in 0..count {
                if off + 12 > buf.len() { break; }
                let el = u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]) as usize;
                let tmod = u32::from_le_bytes([buf[off + 4], buf[off + 5], buf[off + 6], buf[off + 7]]);
                let tl = u32::from_le_bytes([buf[off + 8], buf[off + 9], buf[off + 10], buf[off + 11]]) as usize;
                off += 12;
                if off + el + tl > buf.len() { break; }
                let ename = String::from_utf8_lossy(&buf[off..off + el]).into_owned();
                off += el;
                let tname = String::from_utf8_lossy(&buf[off..off + tl]).into_owned();
                off += tl;
                entries.push((ename, tmod, tname));
            }
            slot.vm.module_finish_namespace(mod_id, &entries);
        }
    }
}

/// Prepare VM execution state to evaluate `mod_id` from `body_offset` via normal `vm_step()`.
#[no_mangle]
pub extern "C" fn vm_module_start_evaluate(handle: u32, mod_id: u32) -> i32 {
    unsafe {
        match get_slot_mut(handle) {
            Some(slot) => if slot.vm.module_start_evaluate(mod_id) { 0 } else { -1 },
            None => -1,
        }
    }
}

/// Mark a module's top-level evaluation as completed (`failed == 0`) or failed (`failed != 0`).
#[no_mangle]
pub extern "C" fn vm_module_mark_finished(handle: u32, mod_id: u32, failed: u32) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            slot.vm.module_mark_finished(mod_id, failed != 0);
        }
    }
}

/// Set `has_tla`, the modules to evaluate before `mod_id`, and then its `async_deps` (u32s in `io_buf`).
#[no_mangle]
pub extern "C" fn vm_module_set_deps(handle: u32, mod_id: u32, has_tla: u32, dep_count: u32, async_count: u32) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            let n = dep_count as usize + async_count as usize;
            let mut deps = Vec::with_capacity(n);
            for i in 0..n {
                let off = i * 4;
                if off + 4 > slot.io_buf.len() { break; }
                deps.push(u32::from_le_bytes([
                    slot.io_buf[off],
                    slot.io_buf[off + 1],
                    slot.io_buf[off + 2],
                    slot.io_buf[off + 3],
                ]));
            }
            let async_deps = deps.split_off((dep_count as usize).min(deps.len()));
            slot.vm.module_set_deps(mod_id, has_tla != 0, deps, async_deps);
        }
    }
}

/// Bind a deferred namespace import (`import defer * as local from ...`) on `mod_id`'s `module_env`.
#[no_mangle]
pub extern "C" fn vm_module_bind_deferred_import(
    handle: u32,
    mod_id: u32,
    target_mod_id: u32,
    local_len: u32,
) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            let ll = (local_len as usize).min(slot.io_buf.len());
            let local_name = String::from_utf8_lossy(&slot.io_buf[..ll]).into_owned();
            slot.vm.module_bind_deferred_import(mod_id, target_mod_id, &local_name);
        }
    }
}

// --- Debugger Protocol Exports ---

/// One little-endian u32 per PC. Low 31 bits identify a source range across
/// all programs (zero hides it). The high bit requests a breakpoint.
#[no_mangle]
pub extern "C" fn vm_set_debug_stops(handle: u32, prog_id: u32, count: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return STATUS_ERROR };
        let Some(bytes) = (count as usize).checked_mul(4).and_then(|n| slot.io_buf.get(..n)) else { return STATUS_ERROR };
        let (stops, len) = if prog_id == 0 {
            (&mut slot.vm.main_stops, slot.vm.code_len)
        } else if let Some(p) = slot.vm.extra_programs.get_mut(prog_id as usize - 1) {
            (&mut p.stops, p.code.len())
        } else {
            return STATUS_ERROR;
        };
        stops.clear();
        stops.extend(bytes.chunks_exact(4).take(len).map(|b| u32::from_le_bytes(b.try_into().unwrap())));
        STATUS_DONE
    }
}

/// Equivalent to repeated vm_step(1) until a different visible location at
/// this depth or shallower, a breakpoint, an ordinary VM stop, or no fuel.
#[no_mangle]
pub extern "C" fn vm_step_until_stop(handle: u32, fuel: u32, location: u32, max_depth: u32, breakpoints: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return STATUS_ERROR };
        slot.debug_steps = 0;
        limits::start_slice();
        if !slot.vm.resume_wait() { return STATUS_WAITING; }
        let (result, used) = slot.vm.step_until_stop(fuel, location, max_depth, breakpoints != 0);
        slot.debug_steps = used;
        step_status(slot, result)
    }
}

#[no_mangle]
pub extern "C" fn vm_debug_step_count(handle: u32) -> u32 {
    unsafe { get_slot_mut(handle).map_or(0, |slot| slot.debug_steps) }
}

/// The current source location, including its breakpoint bit.
#[no_mangle]
pub extern "C" fn vm_debug_stop_word(handle: u32) -> u32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return 0 };
        let vm = &slot.vm;
        let stops = match vm.current_prog_id() {
            0 => &vm.main_stops,
            id => match vm.extra_programs.get(id - 1) {
                Some(p) => &p.stops,
                None => return 0,
            },
        };
        stops.get(vm.current_pc()).copied().unwrap_or(0)
    }
}

#[no_mangle]
pub extern "C" fn vm_set_debug_enabled(handle: u32, enabled: u32) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            slot.vm.set_debug_enabled(enabled != 0);
        }
    }
}

#[no_mangle]
pub extern "C" fn vm_current_prog_id(handle: u32) -> u32 {
    unsafe {
        get_slot_mut(handle).map_or(0, |s| s.vm.current_prog_id() as u32)
    }
}

#[no_mangle]
pub extern "C" fn vm_current_pc(handle: u32) -> u32 {
    unsafe {
        get_slot_mut(handle).map_or(0, |s| s.vm.current_pc() as u32)
    }
}

#[no_mangle]
pub extern "C" fn vm_frame_count(handle: u32) -> u32 {
    unsafe {
        get_slot_mut(handle).map_or(0, |s| s.vm.frame_count() as u32)
    }
}

#[no_mangle]
pub extern "C" fn vm_debug_frames_json(handle: u32) -> u32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return 0; };
        let s = slot.vm.debug_frames_json();
        slot.io_buf.clear();
        slot.io_buf.extend_from_slice(s.as_bytes());
        slot.io_buf.len() as u32
    }
}

#[no_mangle]
pub extern "C" fn vm_debug_scopes_json(handle: u32, frame_index: u32) -> u32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return 0; };
        let s = slot.vm.debug_scopes_json(frame_index as usize);
        slot.io_buf.clear();
        slot.io_buf.extend_from_slice(s.as_bytes());
        slot.io_buf.len() as u32
    }
}

#[no_mangle]
pub extern "C" fn vm_debug_object_props_json(handle: u32, obj_id: u32) -> u32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return 0; };
        let s = slot.vm.debug_object_props_json(obj_id);
        slot.io_buf.clear();
        slot.io_buf.extend_from_slice(s.as_bytes());
        slot.io_buf.len() as u32
    }
}

/// What the compiler has to allow in code for `vm_debug_eval_enter`, as `vm_compile_flags`
#[no_mangle]
pub extern "C" fn vm_debug_eval_flags(handle: u32, frame_index: u32) -> u32 {
    unsafe { get_slot_mut(handle).map_or(0, |slot| slot.vm.debug_eval_flags(frame_index as usize)) }
}

/// `vm_has_private_name` for the scope of a frame
#[no_mangle]
pub extern "C" fn vm_debug_has_private_name(handle: u32, frame_index: u32, len: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return 0; };
        let l = (len as usize).min(slot.io_buf.len());
        let Ok(name) = core::str::from_utf8(&slot.io_buf[..l]) else { return 0; };
        slot.vm.debug_has_private_name(frame_index as usize, name) as i32
    }
}

#[no_mangle]
pub extern "C" fn vm_debug_eval_enter(handle: u32, frame_index: u32, end: u32) -> i32 {
    unsafe {
        let Some(slot) = get_slot_mut(handle) else { return STATUS_ERROR; };
        match slot.vm.debug_eval_enter(frame_index as usize, end as usize) {
            Ok(()) => STATUS_DONE,
            Err(_) => STATUS_ERROR,
        }
    }
}

#[no_mangle]
pub extern "C" fn vm_debug_eval_exit(handle: u32) {
    unsafe {
        if let Some(slot) = get_slot_mut(handle) {
            slot.vm.debug_eval_exit();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use crate::heap::{
        Heap, HeapObj, JsArray, JsObject, JsWeakMap, NativeFinalizer, PropDesc, PropKey, StringPool,
    };
    use crate::value::{GcRef, JsValue, StrRef, CANONICAL_NAN_BITS, QNAN_TAG_BASE};
    use crate::vm::{StepResult, Vm};

    #[test]
    fn nan_boxing_bit_layout_is_disjoint() {
        for f in [0.0, -0.0, 1.5, -1.5, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            let v = JsValue::from_f64(f);
            assert!(v.is_f64(), "expected f64 for {f}");
            assert!(v.0 < QNAN_TAG_BASE);
            assert!(!v.is_int32());
            assert!(!v.is_obj());
        }
        assert_eq!(JsValue::from_f64(f64::NAN).0, CANONICAL_NAN_BITS);

        let tagged = [
            JsValue::from_i32(0),
            JsValue::from_i32(-1),
            JsValue::from_i32(i32::MAX),
            JsValue::from_i32(i32::MIN),
            JsValue::FALSE,
            JsValue::TRUE,
            JsValue::NULL,
            JsValue::UNDEFINED,
            JsValue::EMPTY,
            JsValue::from_obj(GcRef(42)),
            JsValue::from_str(StrRef(7)),
            JsValue::from_sym(3),
            JsValue::from_bigint(GcRef(9)),
            JsValue::from_host(11),
        ];
        for (i, &a) in tagged.iter().enumerate() {
            assert!(!a.is_f64());
            assert!(a.0 >= QNAN_TAG_BASE);
            for (j, &b) in tagged.iter().enumerate() {
                if i != j {
                    assert_ne!(a.0, b.0, "tag collision between index {i} and {j}");
                }
            }
        }
    }

    #[test]
    fn nan_boxing_strict_equality_and_both_int32() {
        assert!(JsValue::both_int32(JsValue::from_i32(1), JsValue::from_i32(-99)));
        assert!(!JsValue::both_int32(JsValue::from_i32(1), JsValue::from_f64(1.0)));
        assert!(!JsValue::both_int32(JsValue::NULL, JsValue::from_i32(0)));

        assert!(JsValue::strict_eq(JsValue::from_f64(-0.0), JsValue::from_f64(0.0)));
        assert!(JsValue::strict_eq(JsValue::from_i32(0), JsValue::from_f64(-0.0)));
        assert!(JsValue::strict_eq(JsValue::from_i32(5), JsValue::from_f64(5.0)));
        assert!(!JsValue::strict_eq(JsValue::from_f64(f64::NAN), JsValue::from_f64(f64::NAN)));
        assert!(!JsValue::strict_eq(JsValue::NULL, JsValue::UNDEFINED));
        assert!(JsValue::strict_eq(JsValue::NULL, JsValue::NULL));
    }

    #[test]
    fn gc_sweeps_unreachable_and_runs_native_finalizer() {
        let mut heap = Heap::new();
        let dropped = Rc::new(Cell::new(false));
        let dropped_flag = dropped.clone();

        let kept = heap.alloc(HeapObj::Array(JsArray::new(None)));
        let dead = heap.alloc(HeapObj::Native(NativeFinalizer {
            on_drop: Some(Box::new(move || dropped_flag.set(true))),
        }));
        assert_eq!(heap.live_count(), 2);
        assert!(!dropped.get());

        heap.collect(&mut StringPool::new(), &mut crate::heap::ProgramMarks::new(0), &[], &[kept], false);
        assert_eq!(heap.live_count(), 1);
        assert!(heap.is_live(kept));
        assert!(!heap.is_live(dead));
        assert!(dropped.get(), "native finalizer must run on sweep");
    }

    #[test]
    fn gc_weakmap_ephemeron_fixpoint() {
        let mut heap = Heap::new();
        let key_live = heap.alloc(HeapObj::Array(JsArray::new(None)));
        let val_chained_key = heap.alloc(HeapObj::Array(JsArray::new(None)));
        let val_leaf = heap.alloc(HeapObj::Array(JsArray::new(None)));
        let key_dead = heap.alloc(HeapObj::Array(JsArray::new(None)));
        let val_dead = heap.alloc(HeapObj::Array(JsArray::new(None)));

        let mut wm = JsWeakMap::new(None);
        wm.set(key_live, JsValue::from_obj(val_chained_key));
        wm.set(val_chained_key, JsValue::from_obj(val_leaf));
        wm.set(key_dead, JsValue::from_obj(val_dead));
        let wm_ref = heap.alloc(HeapObj::WeakMap(Box::new(wm)));

        heap.collect(&mut StringPool::new(), &mut crate::heap::ProgramMarks::new(0), &[], &[wm_ref, key_live], false);

        assert!(heap.is_live(wm_ref));
        assert!(heap.is_live(key_live));
        assert!(heap.is_live(val_chained_key));
        assert!(heap.is_live(val_leaf));
        assert!(!heap.is_live(key_dead));
        assert!(!heap.is_live(val_dead));

        match heap.get(wm_ref) {
            HeapObj::WeakMap(wm) => assert_eq!(wm.objects.entries().len(), 2),
            _ => unreachable!(),
        }
    }

    #[test]
    fn string_pool_hash_composes_under_concat() {
        let mut pool = StringPool::new();
        let parts = ["", "a", "ab", "\u{e9}", "\u{4e2d}", "x\u{4e2d}\u{e9}", "\0", "\0\0"];
        for a in parts {
            for b in parts {
                let (ra, rb) = (pool.intern_str(a), pool.intern_str(b));
                let joined = pool.concat(ra, rb);
                assert_eq!(joined, pool.intern_str(&format!("{a}{b}")), "{a:?} + {b:?}");
                assert_eq!(pool.get(joined).to_rust_string(), format!("{a}{b}"));
            }
        }
    }

    #[test]
    fn ropes_intern_like_any_other_string() {
        let mut pool = StringPool::new();
        let long = "x".repeat(100);
        for (l, r) in [(&long[..], "tail"), ("head", &long[..]), (&long, "\u{4e2d}"), ("\u{4e2d}", &long), (&long, "\u{e9}")] {
            let text = format!("{l}{r}");
            let (a, b) = (pool.intern_str(l), pool.intern_str(r));
            let bytes = pool.live_bytes();
            let rope = pool.concat(a, b);
            assert!(pool.live_bytes() - bytes < 100, "the text must not be copied yet");
            assert_eq!(pool.len_of(rope), text.encode_utf16().count());
            assert_eq!(pool.concat(a, b), rope);
            // The same text split elsewhere, joined while the rope is still unread.
            let units: Vec<u16> = text.encode_utf16().collect();
            let (c, d) = (pool.intern_utf16(&units[..50]), pool.intern_utf16(&units[50..]));
            assert_eq!(pool.concat(c, d), rope);
            assert_eq!(pool.intern_str(&text), rope);
            assert_eq!(pool.get(rope).to_rust_string(), text);
        }
    }

    #[test]
    fn gc_keeps_the_pieces_of_unread_ropes_only() {
        let mut heap = Heap::new();
        let mut pool = StringPool::new();
        let mut collect = |pool: &mut StringPool, s| {
            let holder = heap.alloc(HeapObj::Array(JsArray::new(None)));
            if let HeapObj::Array(a) = heap.get_mut(holder) {
                a.elements.push(JsValue::from_str(s));
            }
            heap.collect(pool, &mut crate::heap::ProgramMarks::new(0), &[], &[holder], false);
        };
        // Deep on both sides, and far too deep for a recursive walk.
        let mut s = pool.intern_str(&"-".repeat(1_000_000));
        let (l, r) = (pool.intern_str("l"), pool.intern_str("r"));
        for _ in 0..50_000 {
            s = pool.concat(l, s);
            s = pool.concat(s, r);
        }
        collect(&mut pool, s);
        assert!(pool.len() > 50_000);
        let want = format!("{}{}{}", "l".repeat(50_000), "-".repeat(1_000_000), "r".repeat(50_000));
        assert!(pool.get(s).to_rust_string() == want);
        // Once read, a rope no longer needs its pieces.
        collect(&mut pool, s);
        assert_eq!(pool.len(), 1);
        assert_eq!(pool.live_bytes(), 1_100_000 + 48);
        assert!(pool.get(s).to_rust_string() == want);
    }

    #[test]
    fn gc_sweeps_strings_but_keeps_every_reachable_kind() {
        let mut heap = Heap::new();
        let mut pool = StringPool::new();
        let pinned = pool.intern_str("pinned");
        pool.pin_all();
        let dead = pool.intern_str("dead");
        let key = pool.intern_str("key");
        let val = pool.intern_str("val");
        let weak_val = pool.intern_str("weak-val");
        let weak_dead = pool.intern_str("weak-dead");

        let mut obj = JsObject::new(None);
        obj.props.push((PropKey::Str(key), PropDesc::data(JsValue::from_str(val))));
        let obj = heap.alloc(HeapObj::Object(obj));
        let dead_key = heap.alloc(HeapObj::Array(JsArray::new(None)));
        let mut wm = JsWeakMap::new(None);
        wm.set(obj, JsValue::from_str(weak_val));
        wm.set(dead_key, JsValue::from_str(weak_dead));
        let wm = heap.alloc(HeapObj::WeakMap(Box::new(wm)));

        heap.collect(&mut pool, &mut crate::heap::ProgramMarks::new(0), &[], &[obj, wm], false);

        assert_eq!(pool.len(), 4);
        for (r, s) in [(pinned, "pinned"), (key, "key"), (val, "val"), (weak_val, "weak-val")] {
            assert_eq!(pool.get(r).to_rust_string(), s);
            assert_eq!(pool.intern_str(s), r, "live strings must stay interned");
        }
        // Stress builds keep freed slots vacant to detect stale references.
        let again = pool.intern_str("dead");
        assert_eq!([dead, weak_dead].contains(&again), !cfg!(feature = "gc-stress"));
        assert_eq!(pool.get(again).to_rust_string(), "dead");
        assert_eq!(pool.len(), 5);
    }

    #[test]
    fn single_literals_preserve_zero_sign_stack_growth_and_stop_positions() {
        use crate::bytecode::op;
        let mut vm = Vm::new();
        let lit = op::LITERAL as f64;
        vm.load_words(&[lit, -0.0, lit, 0.0, lit, 42.0, lit, 7.0, op::RETURN as f64]).unwrap();
        vm.stack.truncate(1);
        assert_eq!(vm.step(0), StepResult::Yielded);
        assert_eq!((vm.pc, vm.sp), (0, 0));
        assert_eq!(vm.step(1), StepResult::Yielded);
        assert_eq!((vm.pc, vm.sp), (2, 1));
        assert_eq!(vm.stack[0].to_f64().to_bits(), (-0.0f64).to_bits());
        assert_eq!(vm.step(1), StepResult::Yielded);
        assert_eq!((vm.pc, vm.sp), (4, 2));
        assert_eq!(vm.stack[1], JsValue::ZERO);
        vm.stop_at_pc = 6;
        assert_eq!(vm.step(1), StepResult::Done(JsValue::UNDEFINED));
        assert_eq!((vm.pc, vm.sp), (6, 3));
        assert_eq!(vm.stack[2], JsValue::from_i32(42));
        assert_eq!(vm.step(1), StepResult::Done(JsValue::UNDEFINED));
        assert_eq!((vm.pc, vm.sp), (6, 3));
    }

    #[test]
    fn vm_host_call_trampoline_roundtrip() {
        let mut vm = Vm::new();
        vm.define_global("hostAdd", JsValue::from_host(77));
        // Push host function directly via CallValue:
        // We'll push a host capability via global lookup:
        // Simpler: construct a tiny bytecode calling global `hostAdd(20, 22)`:
        // Put literal pool at offset 12: string "hostAdd"
        let mut prog: Vec<f64> = vec![
            21.0, // 0: GetRecord
            1.0,  // 1: Literal (pool idx 12 -> -2147483636)
            (12u32 | 0x8000_0000) as i32 as f64, // 2
            1.0, 20.0, // 3,4: arg0 = 20
            1.0, 22.0, // 5,6: arg1 = 22
            // code[7] must hold literal pool start! Let's jump over code[7] or place pool at 16
            16.0, // 7: literal pool start
        ];
        // Wait: execution starts at pc=0, so code[7] is executed if we don't jump!
        // Let's put Jump(8) at 0..2, Nops, code[7]=18, then actual program at 8..18:
        prog = vec![
            1.0, 8.0, 8.0, // 0..3: push 8, Jump(8)
            0.0, 0.0, 0.0, 0.0, // 3..7: Nop padding
            20.0, // 7: literal pool offset = 20
            // 8..20:
            21.0, // 8: GetRecord
            1.0, (20u32 | 0x8000_0000) as i32 as f64, // 9,10: push "hostAdd"
            1.0, 20.0, // 11,12: arg0 = 20
            1.0, 22.0, // 13,14: arg1 = 22
            1.0, 2.0,  // 15,16: argc = 2
            51.0,      // 17: Call
            17.0,      // 18: SetEvalResult
            44.0,      // 19: Return
        ];
        // Append encoded string literal "hostAdd" at index 20:
        let encode = |idx: usize, val: i32| -> f64 {
            let iu = idx as u32;
            let x = iu.wrapping_mul(0x9e37_79b9) ^ (iu >> 1) ^ (iu << 3);
            ((val as u32) ^ x ^ (x >> 15) ^ (x << 15)) as i32 as f64
        };
        let name = b"hostAdd";
        prog.push(encode(20, 3)); // tag = String
        prog.push(encode(21, name.len() as i32));
        for (i, &b) in name.iter().enumerate() {
            prog.push(encode(22 + i, b as i32));
        }

        vm.load_words(&prog).unwrap();
        assert_eq!(vm.step(100), StepResult::HostCall(77));
        let hc = vm.pending_host_call().unwrap();
        assert_eq!(hc.host_id, 77);
        assert_eq!(hc.args.len(), 2);
        let sum = hc.args[0].to_f64() + hc.args[1].to_f64();
        vm.resume_host_return(JsValue::from_number(sum)).unwrap();
        match vm.step(100) {
            StepResult::Done(v) => assert_eq!(v.to_f64(), 42.0),
            other => panic!("expected Done(42), got {other:?}"),
        }
    }
}
