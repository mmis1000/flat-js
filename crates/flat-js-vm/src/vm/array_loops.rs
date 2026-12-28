//! Dense iterations of the built-in array methods. Recognize the actual
//! instructions at boot. Slot numbers, jump addresses and fuel come from
//! the image, and an unfamiliar loop keeps the normal interpreter.

use super::*;
use super::program::Hint;
use crate::builtins::B_VM_CREATE_DATA;

#[derive(Clone, Copy)]
enum Method {
    Each,
    Map { value: usize, out: usize, create: usize },
    Filter { value: usize, out: usize, create: usize, to: usize, skipped: u32 },
    Reduce { acc: usize },
}

#[derive(Clone, Copy)]
struct Loop {
    start: usize,
    cost: u32,
    k: usize,
    len: usize,
    array: usize,
    callback: usize,
    call: Option<(usize, usize)>,
    method: Method,
}

// Follow just the dense success path, including its taken jumps.
struct Reader<'a> {
    code: &'a [i32],
    pc: usize,
    cost: u32,
}

impl Reader<'_> {
    fn op(&mut self, op: i32) -> Option<()> {
        if self.code.get(self.pc) != Some(&op) { return None; }
        self.pc += 1;
        self.cost += 1;
        Some(())
    }

    fn literal(&mut self) -> Option<usize> {
        self.op(op::LITERAL)?;
        let n = usize::try_from(*self.code.get(self.pc)?).ok()?;
        self.pc += 1;
        Some(n)
    }

    fn expect(&mut self, n: usize) -> Option<()> {
        (self.literal()? == n).then_some(())
    }

    fn binding(&mut self, depth: usize, op: i32) -> Option<usize> {
        self.expect(depth)?;
        let slot = self.literal()?;
        self.op(op)?;
        Some(slot)
    }

    fn local(&mut self) -> Option<usize> { self.binding(0, op::GET_STATIC) }
    fn load(&mut self, slot: usize) -> Option<()> { (self.local()? == slot).then_some(()) }
    fn set(&mut self, slot: usize, op: i32) -> Option<()> {
        (self.binding(0, op)? == slot).then_some(())?;
        self.op(op::POP)
    }

    fn call(&mut self, n: usize) -> Option<()> {
        self.expect(n)?;
        self.op(op::CALL_VALUE)
    }

    fn jump(&mut self) -> Option<usize> {
        let pc = self.literal()?;
        self.op(op::JUMP)?;
        Some(pc)
    }

    fn element(&mut self, array: usize, k: usize) -> Option<()> {
        self.load(array)?;
        self.load(k)?;
        self.op(op::GET)
    }

    fn create(&mut self, value: usize) -> Option<(usize, usize, usize)> {
        let success = self.literal()?;
        let create = self.binding(1, op::GET_STATIC)?;
        let out = self.local()?;
        let index = self.local()?;
        self.load(value)?;
        self.call(3)?;
        self.op(op::PREFIX_EXCLAMATION)?;
        self.op(op::JUMP_IF_NOT)?;
        if success < self.pc { return None; }
        self.pc = success;
        Some((out, create, index))
    }

    fn array_loop(mut self) -> Option<Loop> {
        let start = self.pc;
        let end = self.literal()?;
        let k = self.local()?;
        let len = self.local()?;
        self.op(op::B_LESS_THAN)?;
        self.op(op::JUMP_IF_NOT)?;
        self.literal()?;
        self.load(k)?;
        let array = self.local()?;
        self.op(op::B_IN)?;
        self.op(op::JUMP_IF_NOT)?;
        let (callback, call, method) = if matches!(self.code[self.pc..], [op::LITERAL, 0, ..]) {
            // reduce calls callback(acc, O[k], k, O). filter stores O[k] first.
            let first = self.local()?;
            if matches!(self.code[self.pc..], [op::LITERAL, 0, op::LITERAL, _, op::GET_STATIC, op::GET, ..]) {
                if first != array { return None; }
                self.load(k)?;
                self.op(op::GET)?;
                let value = self.binding(0, op::SET_STATIC)?;
                self.op(op::POP)?;
                let skip = self.literal()?;
                let call = self.binding(1, op::GET_STATIC)?;
                let callback = self.local()?;
                let this = self.local()?;
                self.load(value)?;
                self.load(k)?;
                self.load(array)?;
                self.call(5)?;
                self.op(op::JUMP_IF_NOT)?;
                let before = self.cost;
                let (out, create, to) = self.create(value)?;
                self.set(to, op::POST_FIX_PLUS_PLUS_STATIC)?;
                let join = self.jump()?;
                if join != self.pc || skip != join { return None; }
                let skipped = self.cost - before;
                (callback, Some((call, this)), Method::Filter { value, out, create, to, skipped })
            } else {
                let acc = self.local()?;
                self.element(array, k)?;
                self.load(k)?;
                self.load(array)?;
                self.call(4)?;
                self.set(acc, op::SET_STATIC)?;
                (first, None, Method::Reduce { acc })
            }
        } else {
            let call = self.binding(1, op::GET_STATIC)?;
            let callback = self.local()?;
            let this = self.local()?;
            self.element(array, k)?;
            self.load(k)?;
            self.load(array)?;
            self.call(5)?;
            let method = if self.code.get(self.pc) == Some(&op::POP) {
                self.op(op::POP)?;
                Method::Each
            } else {
                let value = self.binding(0, op::SET_STATIC)?;
                self.op(op::POP)?;
                let (out, create, index) = self.create(value)?;
                if index != k { return None; }
                Method::Map { value, out, create }
            };
            (callback, Some((call, this)), method)
        };
        let tail = self.jump()?;
        if tail < self.pc { return None; }
        self.pc = tail;
        self.set(k, op::POST_FIX_PLUS_PLUS_STATIC)?;
        if self.jump()? != start || self.pc != end { return None; }
        Some(Loop { start, cost: self.cost, k, len, array, callback, call, method })
    }
}

#[derive(Default)]
pub(super) struct Plans {
    arrays: Vec<Loop>,
    merge: Option<Merge>,
}

#[derive(Clone, Copy)]
struct Merge {
    start: usize,
    exit: usize,
    body: usize,
    head_cost: u32,
    cost: u32,
    helper: usize,
    state: usize,
    items: usize,
    scratch: usize,
    order: usize,
    cmp: usize,
}

impl Reader<'_> {
    fn merge(mut self) -> Option<Merge> {
        let start = self.pc;
        let exit = self.literal()?;
        let helper = self.binding(1, op::GET_STATIC)?;
        let state = self.local()?;
        let items = self.local()?;
        let scratch = self.local()?;
        let order = self.local()?;
        self.call(4)?;
        self.op(op::JUMP_IF_NOT)?;
        let body = self.pc;
        let head_cost = self.cost;
        let cmp = self.local()?;
        for index in 0..2 {
            self.load(state)?;
            self.expect(index)?;
            self.op(op::GET)?;
        }
        self.call(2)?;
        self.op(op::PREFIX_UNARY_PLUS)?;
        self.set(order, op::SET_STATIC)?;
        if self.jump()? != start || self.pc != exit { return None; }
        Some(Merge { start, exit, body, head_cost, cost: self.cost, helper, state, items, scratch, order, cmp })
    }
}

pub(super) fn install(p: &mut CompiledProgram) -> Plans {
    let mut plans = Plans::default();
    let code = &p.code[..p.hints.len()];
    for (pc, hint) in p.hints.iter_mut().enumerate() {
        let reader = Reader { code, pc, cost: 0 };
        if *hint == Hint::CompareLocals {
            if let Some(plan) = reader.array_loop() {
                *hint = Hint::ArrayLoop;
                plans.arrays.push(plan);
            }
        } else if *hint == Hint::Integer && plans.merge.is_none() && code.get(pc + 3) == Some(&1) {
            if let Some(plan) = reader.merge() {
                *hint = Hint::MergeLoop;
                plans.merge = Some(plan);
            }
        }
    }
    plans
}

impl Vm {
    /// The loop plan belongs to the private built-in program. Both paths
    /// stop before a call could require VM services or a collection.
    #[inline(never)]
    pub(super) fn run_array_loop(&mut self, scope: GcRef, pc: usize, hint: Hint, fuel: u32,
        counters: &crate::limits::Counters<'_>) -> Option<(usize, u32)>
    {
        if self.prog_id != self.stdlib_prog_count || self.native_depth >= MAX_NATIVE_DEPTH
            || self.pending_new_target.is_some() || counters.slice_is_over() || counters.collection_is_due()
            || self.heap.should_collect() || self.strings.should_collect()
        {
            return None;
        }
        match hint {
            Hint::MergeLoop => self.merge_iterations(scope, pc, fuel, counters),
            Hint::ArrayLoop => self.array_iterations(scope, pc, fuel, counters).map(|rest| (pc, rest)),
            _ => None,
        }
    }

    /// The comparator has no writes. If a pair needs a conversion or any
    /// other observable operation, resume at the original comparison with
    /// the two arguments already selected by mergeNext.
    #[inline(never)]
    fn merge_iterations(&mut self, scope: GcRef, start: usize, fuel: u32, counters: &crate::limits::Counters<'_>) -> Option<(usize, u32)> {
        let plan = self.builtin_loops.merge.as_ref()?;
        if plan.start != start || fuel < plan.cost { return None; }
        let env = self.heap.get_env(scope);
        if env.get_flag(plan.order) & (SLOT_FROZEN | SLOT_TDZ | SLOT_FN_NAME) != 0 { return None; }
        let (leaf, capture) = self.inline_leaf(env.get_slot(plan.cmp), None)?;
        if !leaf.read_only() { return None; }
        self.check_loop_intrinsic(env, plan.helper, crate::builtins::B_VM_MERGE_NEXT)?;
        let state = env.get_slot(plan.state).as_obj()?;
        let items = env.get_slot(plan.items).as_obj()?;
        let scratch = env.get_slot(plan.scratch).as_obj()?;
        let n = self.heap.array_len(items);
        // The first call creates and charges the private merge buffer.
        if self.heap.array_len(state) != 6 || self.heap.array_len(scratch) != n { return None; }
        let mut order = env.get_slot(plan.order);
        let mut pc = start;
        let mut left = fuel;
        while let Some(budget) = left.checked_sub(plan.cost) {
            // One call can finish a run and copy an unpaired run. These
            // tails are disjoint, so at most n elements are charged.
            if n >= crate::limits::LONG && !counters.fits_work(n as u64 * 8) { break; }
            let Some(more) = crate::sort::merge_next(&mut self.heap, state, items, scratch, order) else { break };
            left -= plan.head_cost;
            if !more {
                pc = plan.exit;
                break;
            }
            let HeapObj::Array(pair) = self.heap.get(state) else { unreachable!() };
            let args = [pair.elements[0], pair.elements[1]];
            let call = leaf.result(&mut self.heap, self.root_env, capture, JsValue::UNDEFINED, &args, budget);
            let Some((value, rest)) = call.filter(|(v, _)| v.is_number()) else {
                pc = plan.body;
                break;
            };
            self.new_target = JsValue::UNDEFINED;
            order = value;
            left = rest;
            if cfg!(feature = "gc-stress") { break; }
        }
        if fuel == left { return None; }
        self.heap.get_env_mut(scope).set_slot(plan.order, order);
        Some((pc, left))
    }

    fn check_loop_intrinsic(&self, env: &JsEnv, slot: usize, id: u16) -> Option<()> {
        let f = self.heap.get_env(env.parent?).get_slot(slot);
        match self.heap.get(f.as_obj()?) {
            HeapObj::NativeFn(n) if n.id == id && n.realm_id == self.cur_realm_id && n.fb_mode == 0 => Some(()),
            _ => None,
        }
    }

    /// A private JS loop and its non-suspending callback. Hold just the
    /// changing slots locally. Publish them at the back edge before yielding,
    /// collecting, or falling back for a hole, accessor or conversion.
    #[inline(never)]
    fn array_iterations(&mut self, scope: GcRef, pc: usize, fuel: u32, counters: &crate::limits::Counters<'_>) -> Option<u32> {
        let plan = self.builtin_loops.arrays.iter().find(|p| p.start == pc)?;
        if fuel < plan.cost { return None; }
        let env = self.heap.get_env(scope);
        let val = |slot| env.get_slot(slot);
        let (leaf, capture) = self.inline_leaf(val(plan.callback), None)?;
        let index = |slot| {
            let v = val(slot);
            if v.is_int32() { usize::try_from(v.as_i32_unchecked()).ok() } else { None }
        };
        let writable = |slot| (env.get_flag(slot) & (SLOT_FROZEN | SLOT_TDZ | SLOT_FN_NAME) == 0).then_some(());
        writable(plan.k)?;
        let mut k = index(plan.k)?;
        let len = index(plan.len)?;
        if k >= len { return None; }
        let array = val(plan.array);
        let src = array.as_obj()?;
        let HeapObj::Array(a) = self.heap.get(src) else { return None };
        if a.sparse.is_some() || a.props.is_some() { return None; }
        let receiver = if let Some((call, this)) = plan.call {
            self.check_loop_intrinsic(env, call, B_VM_CALL)?;
            val(this)
        } else {
            JsValue::UNDEFINED
        };
        let mut stored = JsValue::UNDEFINED;
        let mut pos = k;
        let output = match plan.method {
            Method::Map { out, create, value } => {
                writable(value)?;
                Some((out, create))
            }
            Method::Filter { out, create, value, to, .. } => {
                writable(value)?;
                writable(to)?;
                pos = index(to)?;
                if pos > k { return None; }
                Some((out, create))
            }
            Method::Reduce { acc } => {
                writable(acc)?;
                stored = val(acc);
                None
            }
            Method::Each => None,
        };
        let dest = if let Some((out, create)) = output {
            self.check_loop_intrinsic(env, create, B_VM_CREATE_DATA)?;
            let r = val(out).as_obj()?;
            let HeapObj::Array(a) = self.heap.get(r) else { return None };
            if !a.extensible || a.props.is_some() || a.sparse.is_some() || pos > a.elements.len() { return None; }
            Some((r, a.elements.len()))
        } else { None };
        let first = if matches!(plan.method, Method::Reduce { .. }) { 0 } else { 1 };
        let mut left = fuel;
        // The only possible allocation between back edges is a push to
        // the result array. A leaf can also update a captured numeric slot.
        while k < len {
            let Some(budget) = left.checked_sub(plan.cost) else { break };
            let HeapObj::Array(a) = self.heap.get(src) else { unreachable!() };
            let Some(item) = a.get_present(k) else { break };
            // vmCreateData charges work on the resulting length. If that call
            // could end the slice, let the interpreter stop at its exact PC.
            let cost = dest.map_or(0, |(_, n)| Self::native_call_cost(n.max(pos + 1)));
            if cost != 0 && !counters.fits_work(cost) { break; }
            let args = [stored, item, JsValue::from_i32(k as i32), array];
            let Some((result, rest)) = leaf.result(&mut self.heap, self.root_env, capture, receiver, &args[first..], budget)
                else { break };
            left = rest;
            k += 1;
            let write = match plan.method {
                Method::Each => false,
                Method::Reduce { .. } => { stored = result; false }
                Method::Map { .. } => { stored = result; true }
                Method::Filter { skipped, .. } => {
                    stored = item;
                    let keep = self.is_truthy(result);
                    if !keep { left += skipped; }
                    keep
                }
            };
            if write {
                let HeapObj::Array(a) = self.heap.get_mut(dest.unwrap().0) else { unreachable!() };
                if pos == a.elements.len() { a.elements.push(stored); } else { a.elements[pos] = stored; }
                pos += 1;
                if cost != 0 { crate::limits::spend(cost); }
                if counters.collection_is_due() || counters.slice_is_over() { break; }
            }
            if cfg!(feature = "gc-stress") { break; }
        }
        if fuel == left { return None; }
        self.new_target = JsValue::UNDEFINED;
        let env = self.heap.get_env_mut(scope);
        env.set_slot(plan.k, JsValue::from_i32(k as i32));
        match plan.method {
            Method::Each => {}
            Method::Map { value, .. } | Method::Reduce { acc: value } => env.set_slot(value, stored),
            Method::Filter { value, to, .. } => {
                env.set_slot(value, stored);
                env.set_slot(to, JsValue::from_i32(pos as i32));
            }
        }
        Some(left)
    }
}

#[test]
fn recognize_the_shipped_callback_loops() {
    let plans = Vm::new().builtin_loops;
    assert!(plans.merge.is_some());
    assert!(plans.arrays.iter().any(|p| matches!(p.method, Method::Map { .. })));
    assert!(plans.arrays.iter().any(|p| matches!(p.method, Method::Filter { .. })));
    assert!(plans.arrays.iter().any(|p| matches!(p.method, Method::Each)));
    assert!(plans.arrays.iter().any(|p| matches!(p.method, Method::Reduce { .. })));
}
