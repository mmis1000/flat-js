# Rust VM Logical Snapshots & Heap Reclamation — Suggestions

> **Note:** This is a non-binding design note capturing ideas around logical VM serialization, fragmentation probing, and cross-version snapshot stability for `crates/flat-js-vm`. Treat it as a menu of options — weigh against the current raw WASM page-diff snapshots (`src/embed/image.ts`) before deciding what to build.

---

## 1. Why Consider Logical Snapshots Alongside (or Instead of) Raw Page-Diffs

Current snapshots (`saveImage` / `loadImage` in `src/embed/image.ts`) diff 4 KB WASM linear-memory pages against pristine memory. That is remarkably simple and captures 100% of VM state, **but** it has four structural limits tied to WASM linear memory and Rust's `std::alloc::System` (dlmalloc):

1. **Freed memory & allocator fragmentation bloat snapshots:** A session that allocates 300k objects and drops them can leave 141 MB of dirty pages even after GC. Zeroing memory in `Counting::dealloc` helps gzip compression, but dlmalloc still writes free-list chunk headers/pointers into freed blocks, and any single live `std` allocation (`Vec`, `String`, `HashMap`) at a high address prevents coalescing.
2. **Host RAM cannot be reclaimed:** `WebAssembly.Memory` only has `.grow()`, never `.shrink()`. Even if a compact page-diff snapshot skips zeroed middle pages, restoring it still calls `memory.grow()` up to the **highest dirty page** (`memoryPages`), because Rust `std` allocations hold real pointers that cannot be relocated.
3. **Zero cross-build stability:** Any Rust recompile, `wasm-opt` flag change, or struct layout tweak invalidates raw memory snapshots.
4. **Trust boundary:** Raw memory images cannot be safely validated against untrusted input without risking WASM memory corruption.

By contrast, `flat-js-vm` is unusually friendly to **logical serialization**:
- `Heap.slots` and `StringPool` already use integer indices (`GcRef`, `StrRef`), not raw pointers.
- `JsNativeFn` already uses integer `NativeId` tags, not Rust function pointers.
- Almost every variant of `HeapObj` (`crates/flat-js-vm/src/heap.rs`) is plain Rust data (`JsObject`, `JsArray`, `JsEnv`, `JsFn`, `JsMap`, `JsSet`, `JsPromise`, `JsGenerator`, `JsProxy`, `JsBigInt`, `JsArrayBuffer`, `Registry`, etc.).

Only a few fields in `HeapObj` need special handling:
- **`JsRegExp`:** serialize `(pattern, flags)` and recompile `regress::Regex` on restore (or lazily on first match).
- **`StringPool` (`OnceCell<JsString>`):** serialize underlying bytes/rope without forcing unnecessary allocations.
- **`NativeFinalizer` (`Option<Box<dyn FnOnce()>>`):** non-serializable closure; handle by explicit tag or refuse if present.
- **Shared `ArrayBuffer`s** (multi-agent): plain `ArrayBuffer`s are just `Vec<u8>`; shared ones need agent/parcel identity if supported.

---

## 2. Probing Fragmentation & True Snapshot Size Without Allocating

### 2.1 $O(1)$ fragmentation probe (to decide *when* to compact/recycle a session)
No heap scan is required to detect severe fragmentation:
- **Linear memory vs. live bytes:** compare `vm.memory.buffer.byteLength` against `vm.vm_memory_used()` (`limits::live()`) right after a GC. (e.g., 141 MB vs. 3 MB → 47× fragmentation.)
- **Arena slot fragmentation:** compare `heap.slots.capacity()` against `heap.slots.len() - heap.free_list.len()` (and the equivalent for `StringPool`), which catches cases where `live` stays high only because the `slots` vector itself holds hundreds of thousands of empty slots.

### 2.2 Exact zero-allocation snapshot size probe
- **Raw page-diff snapshots:** counting pages where `!isSamePage(memory, base.memory, page)` is already a read-only loop over `Uint32Array` → exact byte size = `32 + extraLen + dirtyPages * 4100 + 8`.
- **Logical snapshots:** run the serializer against a dummy `CountingWriter(usize)` sink that increments a byte counter and discards output.
  - Zero output-buffer allocation, exact byte count, linear in live objects.
  - Caveat: compute lazy rope string lengths without materializing `OnceCell<JsString>` so probing stays strictly allocation-free.

---

## 3. Handling `builtins-js/`, `guest/kernel.js`, and Monkey-Patched Intrinsics

A major subtlety in `flat-js-vm` is that `STDLIB_WORDS` (`prog_id == 0`) and `prelude` (`src/embed/guest/kernel.js`) create thousands of JS closures on the heap (`Array.prototype.map`, `Promise.all`, `URL`, `dispatch`, etc.) whose `JsFn`s point to raw `pc` offsets inside `STDLIB_WORDS` / `prelude`. Even a 1-line edit to `stdlib.js` shifts all of those `pc`s.

### 3.1 Logical IDs assigned at boot (like the TS runtime serializer)
- During `Vm::new()` + `prelude` boot, assign every registered builtin object/function/accessor/prototype a stable logical ID keyed by **`(realm_id, builtin_id)`** (e.g., via `def(...)` / `vmDefineBuiltin(...)` / `setFallback(...)`, supporting `ShadowRealm`s cleanly).
- On **restore:** boot a fresh VM (which runs the *new* version's `STDLIB_WORDS` + `prelude` and populates the `(realm_id, builtin_id) -> GcRef` table), then resolve `BuiltinRef(realm_id, id)` to the fresh VM's `GcRef`.
- **Benefits:**
  1. Snapshots survive edits to `builtins-js/` and `guest/kernel.js`.
  2. Snapshots shrink dramatically because `STDLIB_WORDS`, `prelude`, and thousands of boot closures + boot `JsEnv`s are omitted completely.

### 3.2 Preserving user mutations (monkey-patching) with a `pristine` bit
Rather than diffing every intrinsic against a second pristine VM at save time, add a **1-bit `pristine` flag** on `HeapSlot`:
1. Right after boot completes, mark all initial builtin slots `pristine = true`.
2. On any mutation (`define_prop`, `set_prop`, `delete_prop`, `set_proto`, `prevent_extensions`), clear `slot.pristine = false`.
3. During serialization (walking reachable `GcRef`s as usual):
   - **`pristine == true`:** emit only `BuiltinRef(realm_id, id)` and **skip its property table completely** ($O(1)$ for the 99%+ of intrinsics the script never touched).
   - **`pristine == false`:** emit `BuiltinPatched(realm_id, id, proto, extensible, own_props)` using the **same property-table serializer** used for ordinary objects — while still omitting the version-dependent `JsFn` `pc` / boot `JsEnv`.
4. On restore: apply `(proto, extensible, own_props)` onto the freshly booted VM's corresponding `GcRef`.

*Design choice — full `own_props` vs. property diff on patched builtins:*
- **Full `own_props` (recommended default):** zero diffing cost, no pristine reference VM needed during `snapshot()`, only paid for the few intrinsics actually touched, and strictly deterministic across upgrades (new ES methods added in v2 won't unexpectedly appear on a restored patched object).
- **Property diff (`+added/changed`, `-deleted`):** slightly smaller when a user adds one property to `globalThis`/`Object.prototype`, and exposes new v2 methods on restored intrinsics, at the cost of diffing against pristine metadata.

### 3.3 Four edge cases to account for
1. **Mutable state closed over by `builtins-js/` and `guest/kernel.js`:**
   - Examples: `iterState` (`WeakMap` in `regexp.js`), `rawJsonSet` (`WeakSet` in `stdlib.js`), and `pending`, `timers`, `readyModules`, `privateState` (`__host__`), `nextId` in `guest/kernel.js`.
   - **Solution:** Register these containers with logical IDs too (e.g., `__vm__.markBuiltin(id, container)`) so their *contents* are serialized and repopulated into the freshly booted VM's containers.
   - Similarly, give `PrivateBrand`s created by builtin classes (`URL`, `URLSearchParams`, `TextDecoder`) stable logical IDs so private fields remap cleanly.
2. **Dynamically created host/builtin closures:**
   - `host__<name>` wrappers from `defineHostFunction` can be recreated by `(name, deferred)` on restore (matching `session.ts`'s existing name-based host function re-binding).
3. **Mid-flight builtin closures & `FrameType::NativeContinuation`:**
   - If a snapshot is taken while paused *inside* a `builtins-js` frame (e.g., mid-`Array.prototype.map`, an unsettled `Promise.all` internal closure, or a `NativeContinuation`), live `pc`s / continuation variants still depend on the exact builtin bytecode / VM version.
   - **Pragmatic split:**
     - **Idle / top-level `await` / deferred-host-call snapshots** → fully cross-version stable via logical IDs.
     - **Mid-builtin-frame / mid-`NativeContinuation` snapshots** → either reject for cross-version restore, or fall back to pinning the `STDLIB_WORDS` + VM version hash.
4. **User bytecode (`CompiledProgram`) & ISA:**
   - User closures (`JsFn`), `CallFrame`s, and `JsGenerator`s store `pc` offsets into user `CompiledProgram`s. Keeping opcodes **append-only** (never renumbering existing opcodes or changing operand layouts) keeps saved user bytecode valid across versions.

---

## 4. Expected Cross-Version Stability Matrix

| Change between VM versions | Stable with logical snapshots? | Notes |
|---|---|---|
| Rust compiler / `wasm-opt` / allocator / struct layout changes | **Yes** | Big upgrade over raw page-diff snapshots |
| Native Rust ↔ WASM portability | **Yes** | Same binary schema |
| Pure-Rust perf optimizations (e.g. native `sort`, `JSON.stringify`) | **Yes** | As long as `NativeId`s stay stable |
| Edits to `builtins-js/` or `guest/kernel.js` | **Yes** (at idle / `await` boundaries) | Via `(realm_id, builtin_id)` + `pristine` bit |
| Additive VM/Heap fields or new opcodes appended at end | **Yes** | With versioned schema + append-only `NativeId` & ISA |
| Renumbering opcodes or changing operand encodings | **No** | Breaks saved user `CompiledProgram`s and live `pc`s |
| Refactoring `FrameType::NativeContinuation` variants | **No** (only for mid-continuation pauses) | Idle / `await` snapshots unaffected |

---

## 5. Trade-offs & Incremental Path

- **Short-term (minimal risk, keeps raw page-diff):** GC before `saveImage` + zero freed memory in `Counting::dealloc` + host-side gzip compression. Solves most snapshot file-size bloat without touching VM internals, but does **not** reclaim peak host WASM linear memory or survive rebuilds.
- **Long-term (logical snapshots + session recycling):** Implement a binary logical serializer (e.g., `serde` + `postcard` or a compact custom binary codec) with `(realm_id, builtin_id)` + `pristine` bit. Combined with the $O(1)$ fragmentation probe (§2.1), this enables:
  - True host RAM reclamation (snapshot → restore into a fresh `WebAssembly.Instance`),
  - Minimal uncompressed & compressed snapshots,
  - Cross-build and cross-target portability, and
  - Safe validation of untrusted snapshot inputs.
