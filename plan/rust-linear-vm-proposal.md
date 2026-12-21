# Proposal: Rust + Linear-Memory Wasm VM Backend for `flat-js`

## 1. Executive Summary

This document proposes building a **Rust + linear-memory WebAssembly (`wasm32`)** execution backend for `flat-js` instead of targeting WasmGC (via Kotlin/WasmGC or handwritten WAT).

### Why Linear-Memory Rust over WasmGC

| Requirement | WasmGC (Kotlin / WAT) | Rust + Linear-Memory Wasm (`wasm32`) |
| --- | --- | --- |
| **Value representation** | Parallel arrays or `i31ref` + boxed `f64` | **NaN-boxed `u64`**: unboxed `f64`, `i32`, `bool`, `null`, `undefined`, and 32-bit heap handles in a single register |
| **GC finalizers & native libs** | None in spec; linear-memory C/Rust handles leak unless wrapped in JS `FinalizationRegistry` or LRU caches | **Native finalizers** directly free Rust `RegExp`, `Intl`, `BigInt`, and buffer allocations |
| **`WeakMap` / `WeakRef`** | Missing from WasmGC spec; must delegate to JS host | **First-class ephemerons & weak refs** inside the VM heap |
| **Existing libraries** | Requires copying across WasmGC ↔ linear-memory boundary | **Direct zero-copy use** of Rust crates (`regress`, `icu4x`, `ryu`, `num-bigint`, `oxc`) |
| **Flat-JS snapshotting** | Must traverse/serialize host-managed GC graphs manually | Explicit heap + stack arrays make **checkpoint/restore** deterministic and portable |
| **Portability** | Full ES requires Browser/Node host glue | Identical semantics on **Browser, Node, standalone WASI, and native Rust** |
| **Binary size** | ~30–300 KB (Kotlin stdlib) or unmaintainable WAT | ~80–250 KB gzipped (`opt-level = "z"`, LTO, `wasm-opt -Oz`), modular feature flags |

> **Key insight:** Because `flat-js` **already maintains its own explicit operand stack, call-frame stack, and lexical scopes**, the biggest historical obstacle to GC in linear-memory Wasm (scanning the non-scannable Wasm call stack) does not apply.

---

## 2. High-Level Architecture

```mermaid
flowchart TD
    Host["JS / WASI Host\n(HostCapabilityRegistry + I/O)"] <-->|"Flat ABI (i32 handles, byte slices)"| API["VM Session API\n(step / run / snapshot / restore)"]
    API --> Loop["Flat Dispatch Loop\n(Non-reentrant, fuel-metered)"]
    Loop --> Stack["Explicit VM Roots\n(Operand Stack, Call Frames, Scopes, Globals)"]
    Loop --> SelfHosted["Self-Hosted Bytecode Builtins\n(Array.map/filter/reduce, Promise, etc.)"]
    Loop --> LeafBuiltins["Leaf Native Builtins\n(Math, String, Map/Set, Object, TypedArray)"]
    LeafBuiltins --> Crates["Rust Crates in Linear Memory\n(regress, icu4x, ryu, num-bigint)"]
    Stack --> Heap["Managed Linear-Memory Heap\n(NaN-boxed u64 Values + Precise GC)"]
    Heap -->|"Finalizers on sweep"| Crates
```

The VM stays **100% non-reentrant**: native leaf builtins never call back into the VM dispatch loop. Any builtin that invokes user JS callbacks (`Array.prototype.map`, `filter`, `sort`, `Promise`, `JSON.stringify` replacer, etc.) is compiled into **self-hosted VM bytecode**, extending the pattern already established in `web/vm-host-redirects.ts`.

---

## 3. Value Representation: NaN-Boxed `u64`

Every JS value fits in a single `u64` (`JsValue(u64)`), copied by value with zero heap allocation for primitives:

- **IEEE-754 `f64`**: Any bit pattern `< 0xFFF8_0000_0000_0000` is a raw `f64` (including `-0.0`, `±Infinity`, and canonical positive `NaN = 0x7FF8_0000_0000_0000`). Any `f64` NaN produced by floating-point arithmetic is canonicalized to `0x7FF8_0000_0000_0000`, so `is_f64()` is a single unsigned comparison (`bits < 0xFFF8_0000_0000_0000`).
- **Tagged non-number payloads** (stored in negative quiet NaN space `0xFFF8_0000_0000_0000 | ((tag as u64) << 32) | (payload as u64)`, giving 19 bits of tag space in bits 32..50 and a full 32-bit payload in bits 0..31 without colliding with the exponent/quiet-NaN prefix):
  - `TAG_INT32`: 32-bit signed integer fast path (avoids `f64` conversion on loop counters, array indices, bitwise ops).
  - `TAG_BOOL` / `TAG_NULL` / `TAG_UNDEFINED` / `TAG_EMPTY` (hole / TDZ sentinel).
  - `TAG_OBJ`: 32-bit arena handle (`GcRef(u32)`) to a GC-managed object (`Object`, `Array`, `Function`, `Env`, `Map`, `Set`, `RegExp`, `ArrayBuffer`, etc.).
  - `TAG_STR`: 32-bit handle to an interned/GC-managed string (WTF-16 with ASCII/Latin-1 fast path).
  - `TAG_SYM`: 32-bit symbol ID.
  - `TAG_BIGINT`: 32-bit handle to a GC-managed `BigInt`.
  - `TAG_HOST`: 32-bit handle into the host capability table (`externref` / `HostCapabilityRegistry` entry).

**Why `u32` heap handles inside the NaN-box are ideal on `wasm32`**:
- `wasm32` pointers/handles are 32-bit, leaving 19 bits of tag space (bits 32..50) cleanly inside a negative quiet NaN (`0xFFF8_...`).
- Using typed `GcRef(u32)` handles (slot index into the GC arena) instead of raw pointers also makes **snapshot serialization and compaction** trivial.

---

## 4. Memory Management & GC Design

### 4.1 Explicit Root Set (No Stack Scanning Needed)
Because the VM is non-reentrant and owns its execution state, the complete GC root set is explicitly known:
1. **Operand stack**: `vm.stack[0..vm.sp]`
2. **Call-frame stack**: `vm.frames[0..vm.fp]` (active `Env`, `this`, `callee`, exception handlers, eval result)
3. **Realm globals & intrinsic prototypes**: `vm.realm`
4. **Short-lived native temp roots**: a small `vm.temp_roots: Vec<JsValue>` (RAII `RootGuard`) for any leaf builtin that allocates more than once before returning.

GC only runs at **explicit safepoints** (allocation sites when heap threshold is exceeded, or loop back-edges), guaranteeing no unrooted Rust local can be invalidated mid-operation.

### 4.2 Collector Choice: Two Viable Options

| Option | Pros | Cons | Best Fit |
| --- | --- | --- | --- |
| **Option A: Custom Arena Mark-and-Sweep (~400–700 LoC)** | Direct fit for NaN-boxed `u64` + `GcRef(u32)`; trivial finalizers; trivial ephemeron `WeakMap` fixpoint loop; **trivially serializable** for `flat-js` snapshots | We own and test the collector code | **Recommended** for `flat-js` (tightest fit with NaN-boxing + snapshots) |
| **Option B: Reuse `boa_gc` crate** | Battle-tested JS GC with `Finalize` and `WeakMap` out of the box | Expects `Gc<T>` pointer types rather than NaN-boxed `u64`; harder to serialize raw heap snapshots cleanly | Good if prioritizing fastest prototype over NaN-boxing & snapshotting |

### 4.3 Finalizers & `WeakMap` / `WeakRef`
With a custom mark-and-sweep (or `boa_gc`):
- **Finalizers**: Each heap object header carries an object-kind tag. During the sweep phase, when an unmarked `RegExp`, `IntlFormatter`, `BigInt`, or `ArrayBuffer` object is reclaimed, its Rust `Drop` runs immediately, freeing any backing Rust allocation.
- **`WeakMap` (Ephemerons)**: During marking, reachable `WeakMap`s are added to a worklist; after normal marking finishes, iterate the worklist to mark values whose keys are marked until a fixed point is reached, then prune unmarked entries.
- **`WeakRef` / `FinalizationRegistry`**: Tracked in a weak-ref list cleared during sweep, queueing cleanup jobs onto the VM's microtask queue per ES spec.

---

## 5. Execution Engine & Bytecode Compatibility

### 5.1 Consuming `flat-js` Bytecode Directly
- Keep the existing TypeScript compiler (`compile()` in `src/compiler.ts`) unchanged initially.
- Load the compiled word buffer into linear memory once (`load_program(ptr, len)`) and decode the literal pool into `Vec<JsValue>` outside execution.
- Use a flat `loop { match op { ... } }` dispatch loop (which LLVM compiles to a `br_table` jump table on `wasm32`) with:
  - **Fuel / step counter**: returns `StepResult::Yielded`, `Completed`, `Paused`, or `Thrown` cleanly—matching `VmAsyncSession` in `src/serialization.ts`.
  - **Dense array storage**: `Vec<JsValue>` for fast packed arrays (falling back to sparse map only when needed), avoiding string-keyed hash lookups.
  - **Hidden classes / shapes (Phase 2 optimization)**: interned property-name shapes (`ShapeId`) + inline `Vec<JsValue>` slots so `o.x` becomes an O(1) indexed load with a 1-instruction shape check.

### 5.2 Self-Hosted Bytecode Builtins + Unforgeable Intrinsics
Callback-taking builtins (`Array.prototype.map`, `filter`, `reduce`, `forEach`, `some`, `every`, `find`, `sort`, `flatMap`, `String.prototype.replace` with replacer fn, `Promise` combinators) are compiled into VM bytecode and bundled with the VM image.

To preserve strict ES262 conformance even if user code mutates prototypes (`Function.prototype.call`, `Array.prototype.push`):
- Reserve an internal opcode range (e.g., `IntrinsicCall`, `CreateDataProperty`, `ToObject`, `ToLength`, `SpeciesCreate`) only emitted when compiling trusted self-hosted builtins.
- Because these builtins run as normal VM frames, **stepping, breakpoints, fuel limits, GC rooting, and mid-callback snapshots all work automatically**.

---

## 6. Native Rust Library Integration

All heavy spec algorithms run directly inside linear memory with zero FFI marshaling overhead:

- **ES RegExp**: `regress` (pure Rust, ECMAScript-spec regex engine including lookbehind, Unicode properties, named groups) — owned by a GC'd `JsRegExp` struct and freed automatically on sweep.
- **Number formatting & parsing**: `ryu-js` / `fast-float2` — stateless, spec-compliant `Number.prototype.toString` and `parseFloat`.
- **`BigInt`**: `num-bigint` or custom `Vec<u32>` limbs — owned by a GC'd `JsBigInt` struct.
- **`Intl` (optional feature flag)**: `icu4x` — modular locale data, compiled out by default to keep core binary small.
- **Strings / Unicode**: `unicode-normalization` + `icu_casemap` (optional feature flag for full Unicode).

---

## 7. Snapshotting & Serialization Synergy

`flat-js` has first-class execution snapshotting (`snapshotExecution`, `restoreExecution`, `HostCapabilityRegistry` in `src/serialization.ts`).

A Rust linear-memory VM with `GcRef(u32)` handles makes snapshotting dramatically cleaner:
- **Logical graph snapshot** (portable across versions/platforms): walk the reachable heap from VM roots (reusing the exact same `Trace` logic as the GC!) and emit a compact binary/JSON snapshot of objects, frames, scopes, and `HostCapabilityRegistry` IDs.
- **Fast binary checkpoint** (for undo/rewind in the web playground): serialize the compact heap arenas + `stack` + `frames` directly as a byte buffer — orders of magnitude faster than JS object-graph traversal.

---

## 8. Host Interop Boundary

To stay portable across Browser, Node, and standalone WASI:
- Keep the Wasm ABI minimal:
  - `vm_new() -> u32`
  - `vm_load_program(vm, ptr, len) -> u32`
  - `vm_step(vm, fuel) -> i32` (returns status: `DONE`, `YIELD_FUEL`, `HOST_CALL`, `ERROR`)
  - `vm_host_call_info(...)` / `vm_host_return(...)` (trampoline for invoking host capabilities without re-entering Wasm)
  - `vm_snapshot(vm) -> Slice` / `vm_restore(ptr, len) -> u32`
- **Trampoline host calls** instead of recursive Wasm → JS → Wasm re-entry: when VM code calls a host-provided capability (`HostCapabilityRegistry`), `vm_step` pauses with `Status::HostCall`, the host executes the capability, pushes the return value back, and resumes `vm_step`. This keeps the Wasm stack flat and lets host calls be async (`Promise`-backed) cleanly.

---

## 9. Phased Implementation Roadmap

### Phase 1: Core Prototype & Benchmark (1–2 weeks)
- Create a Rust crate (`crates/flat-js-vm`, target `wasm32-unknown-unknown`) implementing the 32 core opcodes from the benchmark suite.
- NaN-boxed `JsValue(u64)`, flat `match` dispatch loop, dense `Vec<JsValue>` arrays, simple mark-and-sweep GC.
- Benchmark directly against `js-flat`, `kt-tagged`, `kt-boxed`, and `wat-gc` on the same 10+ core workloads to validate speed and binary size before investing further.

### Phase 2: Full Synchronous ES Core + Self-Hosted Builtins (3–5 weeks)
- Complete the `flat-js` opcode table (exceptions, `try/catch/finally`, prototypes, accessors, classes, iterators, closures, destructuring).
- Integrate `regress` (RegExp), `ryu-js`, `Map`/`Set`, `TypedArray`/`ArrayBuffer`, and `WeakMap`/`WeakRef` ephemerons.
- Port self-hosted callback builtins (`Array.prototype.*`) with internal intrinsic opcodes.
- Wire into the existing Jest & `test262` test suites (`npm run test262:smoke`).

### Phase 3: Async Sessions, Host Trampoline, & Snapshots (2–3 weeks)
- Implement `VmAsyncSession` fuel stepping and non-reentrant host-call trampolines (`HostCapabilityRegistry`).
- Implement `snapshot` / `restore` over the GC-traced heap and explicit frame stack.
- Add optional Cargo feature flags (`intl`, `unicode-full`, `bigint`) so embedders can trade conformance vs. `.wasm` size.

### Phase 4: Performance Optimization (Ongoing)
- Hidden classes (`ShapeId`) + inline property caches (PICs) on `GetProp`/`SetProp`.
- String interning for property keys.
- Incremental / generational GC tuning if pause times matter for interactive workloads.

---

## 10. Design Decisions (Resolved for Phase 1)

1. **GC implementation**: **Custom arena mark-and-sweep** (Option A) — directly owns `GcRef(u32)` slots, supports immediate Rust `Drop` finalizers on sweep, avoids `boa_gc` pointer-layout impedance with NaN-boxed `u64`, and keeps binary snapshots trivial.
2. **String encoding**: **WTF-16** with a **Latin-1 / ASCII fast path** (interned/GC-managed string pool).
3. **Target binary size budget**: Keep `Intl` / full Unicode normalization / `BigInt` as opt-in Cargo feature flags so the core `.wasm` stays small.
4. **Compiler coupling**: Consume the existing `flat-js` bytecode format as-is in Phase 1; reserve internal intrinsic opcodes for Phase 2 self-hosted builtins.

---

## 11. Revision: Unified `FrameType` & In-VM Trampoline for Re-entrant Builtins

### Motivation
During implementation, re-entrant native-to-JS callbacks diverged from the non-reentrant design into several ad-hoc mechanisms in `crates/flat-js-vm/src/vm.rs`:
- Separate side-stacks with magic `pc` sentinels (`ArrayCallbackFrame` with `pc == usize::MAX`, `ClassInitFrame` with `pc == usize::MAX - 1`),
- Instruction-replay state (`coerce_stage` / `coerce_orig` for `ToPrimitive`),
- Recursive `self.step(fuel)` calls (`YieldStar`, `ArraySpread`, `ApplyDecorators`).

This creates sentinel collisions (e.g. `usize::MAX` shared between nested `step()`, callback returns, and generator prologues), breaks fuel yielding and mid-callback snapshotting inside recursive `step()` calls, and forces every new callback-taking or implicitly coercing feature (`String.prototype.replace(re, fn)`, `JSON.stringify` with `toJSON`/replacer/getters, `Array.prototype.sort(cmp)`, `Map`/`Set.forEach`, `Iterator` helpers, `Proxy` traps) to invent another custom continuation.

### Required Architecture
1. **Explicit `FrameType` on `CallFrame` (no magic `pc` sentinels)**
   - Add a `FrameType` tag to `CallFrame` (mirroring `FrameType` in `src/runtime/execution.ts`), distinguishing normal JS frames, top-level/eval frames, generator/async boundaries, and in-VM native continuations.
   - Remove all `pc == usize::MAX` / `pc == usize::MAX - 1` sentinel checks.
2. **Single In-VM Trampoline (`NativeContinuation` enum)**
   - Replace `callback_frames`, `class_init_frames`, `coerce_stage`, and all recursive `self.step(fuel)` calls with a single `NativeContinuation` enum stored on `FrameType::NativeContinuation(...)` (or an indexed arena referenced by the frame).
   - When any VM opcode or builtin needs to call user JS (including `Array`/`Map`/`Set`/`TypedArray` callbacks, `String.prototype.replace` replacer functions, `Array.prototype.sort` comparators, `JSON.stringify` `toJSON`/replacer/getters, `[Symbol.toPrimitive]`/`valueOf`/`toString`, `Proxy` traps, `ClassInit`, `YieldStar`, `ArraySpread`, `ApplyDecorators`, `Iterator` helpers), it pushes its continuation state as a `CallFrame` and pushes the target JS `CallFrame` above it, returning control to the **single top-level `step()` loop**.
3. **Unified Return, Exception, GC, and Snapshot Handling**
   - `execute_return` and `unwind_exception` dispatch on `frame.kind` in one place, invoking `resume_native_continuation(cont, Ok(val) | Err(err))` so continuations can either push the next JS call, finish with a result, or propagate/intercept exceptions (e.g. `IteratorClose`).
   - All `JsValue` / `GcRef` fields inside `NativeContinuation` are traced in a single `mark_roots` pass and serialized in a single snapshot path — guaranteeing 100% non-reentrant execution, accurate fuel metering, and mid-callback snapshotting.
4. **Relationship to Section 5.2 (Build-Time Precompiled JS Builtins)**
   - The `FrameType` in-VM trampoline is mandatory for all implicit language hooks (`ToPrimitive`, getters/setters, `Proxy` traps, `YieldStar`, `ArraySpread`, `ClassInit`, `ApplyDecorators`) and Rust-backed re-entrant builtins.
   - Section 5.2 JS builtins (`Array`/`Map`/`Set` callbacks, `sort`, `replace` with replacer fn, `JSON.stringify`, `Iterator` helpers, `Promise` combinators) do **not** require the Rust VM to run the compiler: the existing Node.js/TS compiler (`src/compiler/`) runs at build time and emits a static `i32[]` bytestream embedded directly into the `.wasm` image (e.g. via `include_bytes!` / generated Rust array). Both mechanisms can be wired immediately without waiting on compiler self-hosting.

---

## 12. JS-Runtime Parity Checklist (Semantics Simplified During Initial Port)

The following semantics existed in the original JS runtime (`src/runtime/`, `src/modules.ts`) and were simplified or omitted during the initial Rust VM port. All items must be restored to full parity for complete ES262 / `test262` conformance:

1. **`eval` var bindings (`runtimeEval` / `EvalSourceFileInPlace`)**:
   - Compile `eval` sources with `runtimeEval: true` (not just `{ evalMode: true }`) in all host compile trampolines (`src/rust-vm.ts`, `scripts/wasm-prototype/test262-rust-full.cjs`).
   - Handle `FunctionTypes.EvalSourceFileInPlace` in `vm.rs` `EnterFunction` (`op 11`) matching `src/runtime/opcodes/function.ts`: place `var`/`function` bindings directly on `var_env` (and `global_obj` when global), place only lexical (`let`/`const`/`class`) bindings on `eval`'s own `JsEnv`, and eliminate duplicate-slot mirroring in `SetStatic`.
2. **Direct `eval` compiler context flags**:
   - Pass `withStrict`, `allowDirectEvalNewTarget`, `allowDirectEvalSuperProperty`, `hasPrivateName`, and `inClassInitializer` through the compile trampoline (`vm_compile_flags` + private-name query if needed), matching `src/runtime/execution.ts:1514-1526`.
3. **`globalThis` vs `root_env` unification**:
   - Match `src/runtime/execution.ts:696-755`: route non-lexical global reads/writes/deletes directly through `realm.global_obj` instead of maintaining two stores (`root_env` + `realm.global_obj`) mirrored via `sync_global_name`, eliminating accessor, descriptor, and `delete` desyncs.
4. **Sloppy-mode mapped `arguments` object**:
   - Match `src/runtime/opcodes/function.ts:215-295`: live-link `arguments[i]` to simple parameters in sloppy mode (reading/writing parameter slots on mutation) and attach `%ThrowTypeError%` for strict `arguments.callee`.
5. **ES Modules (`ModuleRecord` + live namespaces)**:
   - Match `src/modules.ts:36-140`: execute compiled module bytecode with real live module bindings (TDZ on uninitialized exports, circular dependency graphs, `import.defer`, top-level `await`) and exotic Module Namespace objects instead of regex IIFE rewrites + `globalThis` getters in `test262-rust-full.cjs`.
6. **`Function.prototype.toString()` source text**:
   - Preserve program source / span metadata for compiled user JS functions so `Function.prototype.toString()` returns exact source text instead of `"function <name>() { [bytecode] }"`.
7. **`with` statement (`[Symbol.unscopables]` getters & `Proxy` traps) & multi-Realm support**:
   - Invoke `[Symbol.unscopables]` getters and `Proxy` `has`/`get`/`set` traps non-reentrantly inside `with` environments (replacing static data-property-only `is_unscopable()`).
   - Support multiple independent `Realm` instances inside `Vm` so `$262.createRealm()` creates a genuine isolated realm with its own intrinsics and `globalThis`.
