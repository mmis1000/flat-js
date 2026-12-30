# Parallel agents and SharedArrayBuffer in the Rust VM

Implemented as the opt-in parallel Rust VM. See the [host API](../docs/parallel.md), [worker example](../example/parallel-agents.cjs) and [integration tests](../scripts/test-parallel.cjs). The inline review comments are preserved below.

## Implementation notes

- [The build helper](../crates/parallel-glue/src/main.rs) checks 39 intrinsic signatures, replaces stub bodies in place and validates the resulting module with the locked wasmparser and wasm-encoder crates. Memory 0 stays private. [The native backend](../crates/flat-js-vm/src/mem1.rs) uses atomic words for the same arena operations.
- [The arena](../crates/flat-js-vm/src/arena.rs) finds free space between reserved extents. Removing a reservation coalesces adjacent gaps. The high-water mark skips zeroing first-use bytes. [The owner table](../crates/flat-js-vm/src/parallel.rs) deduplicates aliases and charges capacity while a wait retains the buffer. Descriptor or extent exhaustion triggers the existing GC retry.
- Aligned typed-array accesses use atomic instructions for all widths, including floating point. This is stronger than the [ECMAScript no-tear requirement](https://tc39.es/ecma262/multipage/structured-data.html#sec-isnotearconfiguration), which covers unclamped integers and sequentially consistent BigInt accesses. DataView supports bytewise unaligned access. Shared copies preserve element width.
- [The worker runtime](../src/embed/parallel.ts) checks for a dedicated worker and probes blocking support. [Session](../src/embed/session.ts) parks synchronous evaluations with host Atomics.wait and suspends asynchronous evaluations with host Atomics.waitAsync, allowing cancellation. Waiter generations guard delayed callbacks. Local notify resolves immediately and remote notify queues work on the owner.
- The coordinator checks progress and uses nonblocking cancellation. An abrupt exit may leave a lock held, so the coordinator terminates peers and discards the arena. Parallel sessions require a [whole-group snapshot](../docs/parallel.md#group-snapshots). Both single-session formats remain disabled for them.
- [Test262 agents](../scripts/test262-parallel.cjs) run in independent Node workers. The cooperative runner remains available. [Browser tests](../scripts/test-parallel-browser.cjs) use actual Chromium workers and check rejection without isolation.

## Outcome and decisions

Dedicated Web Workers or Node worker threads run separate flat-js sessions concurrently. One guest creates a SharedArrayBuffer (SAB), the host routes a reference to another guest, and both access the same bytes. They can publish data with Atomics, block one worker, wake another and resolve waitAsync promises. The host owns worker creation and messaging. Guest Worker and general structured clone are separate APIs.

Keep the default standalone Wasm artifact, cooperative agents, virtual time and existing embedding behavior. Parallel mode is explicit and must report unsupported configurations at startup. The earlier Node probe verified atomic addition on memory 1 with private memory 0. It did not test the patched Rust binary or browser integration.

The implemented public behavior follows these choices.

- One bounded shared arena per group, one parallel session per dedicated worker and a coordinator outside those workers. Fix physical capacity at startup. Reserve each growable SAB's maximum extent immediately. This costs capacity but keeps all addresses stable. Report reserved and live bytes separately.
- Use allocator and waiter locks for metadata only. Guest data operations bypass those locks. An abrupt worker loss ends the group because an interrupted critical section can leave inconsistent metadata. Graceful departure leaves the other workers running.
- Capture a parallel group together so heaps, shared bytes, pending parcels and waiter queues describe the same execution point.
- Use a separate threaded artifact and explicit host operations for passing SABs. Compiling a module once must never implicitly join unrelated sessions.

## 1. Build and instantiation

Extend [the build script](../scripts/build-rust-vm.js) with a Rust feature and separate output. Define typed intrinsic stubs with a checked signature manifest. Use a structured Wasm parser and encoder to lower calls or replace stub bodies before computing flat-js-build. Preserve optimizer-visible side effects. Reject unexpected imports, signatures, memory layouts and unresolved stubs.

> **Review comment (Build & testability):**
> 1. **Avoid function-index renumbering:** Prefer replacing the bodies of `#[inline(never)]` stub functions in-place (keeping an opaque compiler barrier so LLVM cannot fold/reorder calls) rather than turning imports into defined functions, which shifts every defined function index (`call`, `ref.func`, `elem`, `export`).
> 2. **Keep build self-contained:** Specify the Wasm parser/encoder dependency (e.g., a small Rust helper crate using `wasmparser` + `wasm-encoder` in `crates/` rather than requiring a globally installed CLI).
> 3. **Native `cargo test` backend:** Put `memory 1` operations behind a clean Rust module/trait boundary with a native `std::thread` + atomic-backed implementation so the allocator, generation/pinning logic, `Bytes`, and FIFO waiter queue can be stress-tested under `cargo test` before/alongside patched-Wasm worker tests.

Convert the original defined memory to the first import, preserving its limits and export. Import the shared arena second with a declared maximum. Preserve memory 0 for active data segments, stack, Rust allocation, VM I/O and existing instructions. Never initialize memory 1 from a data segment. Preserve function indices or remap all references including tables. Validate the output and inspect targeted instructions in CI.

Centralize instance creation in [image.ts](../src/embed/image.ts) and [session.ts](../src/embed/session.ts), covering pristine images and boot caches. Boot parallel sessions fresh. Supply a new private memory 0 per instance. The coordinator initializes memory 1 once and sends the module and shared WebAssembly.Memory by structured clone. Check the group ABI and capacity on attach.

Probe the actual artifact, memory cloning, multi-memory atomics and host wait primitives. Browser worker sharing requires a secure cross-origin-isolated context [MDN](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/SharedArrayBuffer).

**Gate** Boot two patched Rust instances. Grow private heaps independently, verify a common counter alongside distinct private sentinels and join a late worker without resetting the arena. The ordinary artifact must still instantiate without imports.

## 2. Concurrent allocator and ownership

- Lay out a versioned header, agent slots, bounded descriptor and parcel tables, waiter storage and aligned payload extents. Check offset arithmetic in a wider type before narrowing to wasm32. Align payloads to eight bytes. Guest views can only address their own logical payload.
- Start with a coalescing free list under a compare-exchange lock. Park contenders with Wasm wait, notify on unlock and retry acquisition. Bound critical sections by table capacities. Never nest locks, invoke guest code, allocate Rust objects or await a host response while locked. Internal blocking is confined to dedicated workers.
- Under lock reserve a descriptor and extent. Zero the entire reservation outside the lock before publishing it. Record state, generation, base, maximum, growable flag, atomic logical length and pin count. Distinguish fixed and growable zero-length buffers. Roll back exhaustion, overflow and failed construction without publishing partial state.

> **Review comment (Allocator & attach):**
> 1. **Enforce worker-only attach:** Since internal metadata locks use blocking Wasm `memory.atomic.wait`, explicitly probe/reject attaching a parallel session on a non-blocking thread (e.g., browser main thread) at startup so it fails cleanly instead of trapping inside a lock.
> 2. **Skip redundant zeroing on fresh tail memory:** Fresh Wasm `memory 1` pages are already zero-initialized; tracking a high-water mark lets first-time allocations skip zeroing and only zero recycled freed extents, avoiding startup latency for large `maxByteLength` reservations.
> 3. **Local alias table:** Clarify the per-VM map from `(slot, generation)` to local owner handle so receiving the same SAB twice preserves backing identity and charges `memoryBytes` only once per distinct attached allocation.
- Extend [Bytes](../crates/flat-js-vm/src/agents.rs) with a private owner of a group-scoped descriptor handle. Keep Rust pointers, Rc and Vec private. Local aliases may share one owner. Each independent owner, outstanding wait and in-flight message pins the allocation. Validate generation and acquire under the same lock. Prevent count overflow, retire slots on generation exhaustion and reclaim only after the final pin drops.
- Charge reserved payload once per distinct attached allocation per session against memoryBytes, including imported buffers, and once physically per group. Account for metadata and outstanding messages separately. Preserve guest RangeError and session memory-limit behavior. Roll back charges on import failure and release them on GC or close.

### Host contract

Extend the pending host-call path in [lib.rs](../crates/flat-js-vm/src/lib.rs) and [vm/host.rs](../crates/flat-js-vm/src/vm/host.rs). Proposed flow with illustrative names follows.

1. Coordinator creates a group and issues a worker attachment for each session. Bind the agent identity and generation before running guest code.
2. During a guest host call, exportShared(argument, recipient) creates a single-use parcel and pins the allocation before returning. Broadcast creates one parcel per recipient. The coordinator tracks delivery until consumption or cancellation.
3. returnShared(parcel) validates group, destination and generation, acquires the receiver's ownership and consumes the parcel atomically. Build a local wrapper with the receiver's realm prototype. Preserve backing identity across distinct wrappers. The sender stays attached.
4. releaseParcel cancels undelivered messages exactly once. Graceful close cancels waits and messages destined for the departing agent, releases local owners and unregisters it. Already dispatched outgoing parcels survive sender close.
5. On trap, unexpected exit or watchdog failure, the coordinator stops dispatch, terminates peers and discards the group. Supervise silent browser worker loss using explicit parked states and progress deadlines. Never reuse a failed arena.

**Gate** Stress parallel allocation, GC, coalescing, reuse, late joins, cancelled delivery and delayed receivers. Check live ranges for overlap and reused payloads for zeroing. Exercise table exhaustion, stale, duplicate and cross-group parcels, generation rollover and termination while holding each lock. Verify bounded shutdown.

## 3. ECMAScript memory semantics

Use [structured data](https://tc39.es/ecma262/multipage/structured-data.html) and the [memory model](https://tc39.es/ecma262/multipage/memory-model.html) as acceptance criteria. Map each access path to its order, width, alignment, bounds check and test.

- Replace shared Deref and DerefMut to Vec with length, identity, scalar, copy and atomic operations. Audit [heap fast paths](../crates/flat-js-vm/src/heap.rs), [buffer builtins](../crates/flat-js-vm/src/builtins/buffers.rs), typed arrays, DataView, slice, set, copyWithin, sorting, codecs and host conversions. Memory 1 offsets must never become Rust references. Preserve private fast paths.
- Start with aligned width-matched atomic accesses for integer typed arrays including ordinary reads and writes that require tear freedom. Use explicit bytes for unaligned DataView operations with correct endianness. Preserve floating-point bit patterns where required. Use bulk copies only where element-level guarantees permit them. Handle overlapping aliases by backing identity and the specified copy order or temporary snapshot.

> **Review comment (No-tear & 64-bit widths):**
> 1. **Include aligned float TypedArrays in tear-free accesses:** Per ECMAScript `IsNoTearConfiguration`, aligned `Float32Array` (4-byte) and `Float64Array` (8-byte) — and 2-byte aligned `Float16Array` — also require tear-free reads/writes (use `i32.atomic.load/store` and `i64.atomic.load/store` with `from_bits`/`to_bits`), not just integer TypedArrays.
> 2. **64-bit intrinsics:** Ensure the `memory 1` intrinsic manifest covers all 8/16/32/64-bit widths (`i64.atomic.*` for `BigInt64Array`, `BigUint64Array`, and `Float64Array`) and never falls back to `memory.copy` for `TypedArray.prototype.set` / `copyWithin` on shared buffers.
- Replace ordinary indexing in Atomics.load/store and the check-then-copy swap in [guest builtins](../crates/flat-js-vm/builtins-js/stdlib/buffer.js) and Rust. Use sequentially consistent Wasm atomic loads, stores, exchange, compare-exchange and arithmetic/bitwise read-modify-write for all legal widths. Preserve signed and unsigned results, BigInt conversion, store return values, coercion order, reentrancy, isLockFree and pause. Retain valid operations on private arrays.
- Implement grow with a sequentially consistent length compare-exchange loop after coercion. Equal succeeds, smaller or above maximum throws RangeError, failed exchange retries against observed length. Pre-zeroing prevents a racing grower clearing published writes. Follow witness-record rules for fixed and tracking views and revalidation after callbacks.

**Gate** Compare deterministic results against native JS. Run contention, message passing, sequentially consistent store buffering, mixed-width aliasing, no-tear and racing growth tests. Assert only required or forbidden outcomes. Stress tests supplement review of ordering.

## 4. Wait, notify and scheduling

- Replace instance-local waiter lists for parallel buffers. Key FIFO queues by allocation generation, slot and absolute byte position within the allocation. Int32 and BigInt64 views at the same position share a queue, as do synchronous and asynchronous waits.
- Pin a waiter before queue entry. Under the queue lock perform the expected-value atomic read and either return immediately or enqueue. Notify selects the oldest eligible waiters up to count and returns the actual number selected. Timeout, notification or cancellation wins exactly once under that lock. Release allocation pins outside the lock.
- Give each waiter an aligned state word. Publish terminal state and signal before permitting reuse. Park only on the pending value so a signal before parking cannot be lost. Recheck after waking. Keep the slot pinned until both queue and observer finish. Validate generation on delayed callbacks.
- Integrate [VM suspension](../crates/flat-js-vm/src/vm/calls.rs) with [the session pump](../src/embed/session.ts). A blocking agent parks its worker outside vm_step using host Atomics.wait on the waiter word. Enforce AgentCanSuspend. For waitAsync use host Atomics.waitAsync on the word, handle immediate results and queue completion into the owning VM at a safe boundary. Resolve the guest promise in the correct realm exactly once. Never reenter a running VM.
- Use monotonic deadlines. Handle zero, NaN, infinity and long timeouts. Arbitrate expiry with notify. Preserve host time accounting across suspension. Use shared cancellation and wakeup so close works while the worker cannot process messages. Keep cooperative virtual time unchanged.

> **Review comment (Cancellation & host callbacks):**
> 1. **Wake parked workers on `AbortSignal` / `timeMs` / group teardown:** Confirm that the coordinator transitions the waiter's state word to a terminal `CANCELLED` state and calls `Atomics.notify` on it for `AbortSignal`, `close()`, and group failure (not only `close()`), so blocked workers never hang.
> 2. **Guard delayed `Atomics.waitAsync` completions:** Ensure host `waitAsync` promise `.then(...)` handlers ignore stale completions after VM close or group teardown before touching any waiter slot or VM handle.

**Gate** Force notify before park, notify during timeout, mixed sync/async FIFO, mismatches, finite and indefinite waits, cancellation, nested host calls, promise ordering and slot reuse. Verify an independent worker progresses while another blocks.

## 5. Snapshots, conformance and release

- Write rejection tests first for both public snapshot formats, restore into parallel mode and mismatched artifacts. Reject before emitting any bytes or attaching handles. Keep [portable serialization](../crates/flat-js-vm/src/heap/schema.rs) and ordinary image round trips working, including sole-owner SABs. Preserve existing refusals for shared or waiting state where applicable.
- Add a real-worker variant of [the Test262 harness](../scripts/test262-rust.cjs) alongside cooperative mode. Implement agent start, broadcast, receiveBroadcast, report, sleep, monotonic time and leaving across workers. Run applicable Atomics, SAB, growable buffer, TypedArray, DataView and agent tests with per-case process deadlines. List unsupported cases and compare both modes with baseline.
- Run Rust and embedding tests, TypeScript build, existing regression suites, isolated browser integration and rejection without isolation. Benchmark private access overhead, shared scalar operations, contended atomics, allocator throughput, reservation costs and wake latency. Publish host API, deployment requirements, limits, failure behavior and a runnable example.

**Release gate** Run a guest producer/consumer test without host payload copies. Close the creator after sending, grow from a receiver, wake a third agent, release all owners and prove the extent is reclaimed. Repeat with forced GC and failure injection.

The parallel entry point remains experimental. Run the checks in [Verification](../docs/parallel.md#verification) after changes to either build.

## Verification results

The broad parallel run passed 99,895 of 99,915 scenarios in language, Annex B, built-ins and Intl. All 20 failures reproduced in cooperative mode and match the documented module source and Intl limitations. Both modes passed 6,820 targeted scenarios covering buffer and typed-array suites and other files referring to shared memory or Atomics.

Node integration passed 19 tests, including abrupt exit while holding either shared lock, growth and ordinary read races, mixed waits, late attachment, quota rollback, GC retry, aliasing and cancellation. Chromium passed the isolated worker test and rejected an unisolated page and main-thread attachment. The native suite passed 47 tests with parallel support and 38 in the default release configuration.

## 6. Post-release extension plan

Both extensions are implemented. The original review and release gates above describe the initial experimental release. The extension checks below cover the new APIs and demo.

The extension run passed 39 Node integration tests, 48 native tests with the parallel feature and 38 in the default release build. Both VM modes passed 6,820 targeted Test262 scenarios. The source Jest run passed 2,037 tests with six skipped. Chromium passed the group restore and fork demo tests using the production web build for the demo.

### 6.1 Quiescent (stop-the-world) group snapshots

Enable snapshotting and restoring an entire parallel group consistently (single-agent snapshots remain rejected while a group is live).

- **Quiesce barrier:** Add a group-wide `pause_requested` atomic flag in the `memory 1` header so running workers yield at their next fuel/safepoint outside `vm_step` and outside any allocator/waiter lock.
- **Waking parked `Atomics.wait` workers without polling timeouts:** Add a `PAUSE` wake state/bit on each dedicated waiter state word so the coordinator can `Atomics.notify` parked workers immediately while leaving their logical waiter entries intact in the FIFO queue. Drain or queue in-flight coordinator/worker messages at the barrier.
- **Capture:** Once every active worker is quiescent, capture:
  1. Each worker's `memory 0` image (or portable heap) and `Session` host state (including whether it is parked on a waiter slot).
  2. The shared arena (`memory 1`) — raw bytes up to the high-water mark for same-build image snapshots, or logical SAB payloads, descriptor table, FIFO waiter queues, and undelivered parcels for portable snapshots.
  3. Relative waiter deadlines (`deadline - snapshot_now` as remaining milliseconds), matching existing `Session` timer serialization.
- **Restore:** Recreate `memory 1` with the saved capacity and contents, restore each worker with its original `(agent_id, generation)`, re-arm host `Atomics.waitAsync` watchers, re-park `Atomics.wait` workers with their remaining durations, and release the barrier.

**Gate** Snapshot and restore a multi-worker group while one worker is blocked in `Atomics.wait`, one has a pending `Atomics.waitAsync`, and one holds an undelivered SAB parcel; verify FIFO wake order, remaining timeout, and shared payload identity after restore.

**Implemented and verified.** [ParallelGroup](../src/embed/parallel.ts) uses two barrier phases. Every worker acknowledges a pause before any private heap is copied. The checkpoint preserves each worker's monotonic wait clock, including a deadline calculated on the stack before its waiter is enqueued. [Session](../src/embed/session.ts) saves queued jobs, loaded module graphs, limits, pending calls and relative timers. A fresh group identity separates restored parcels from their original tokens. The restore callback gets each worker's inbox in send order.

This implements the same-build image option. The arena is saved once through its high-water mark. The host supplies worker creation, hooks and application message routing. See [group snapshots](../docs/parallel.md#group-snapshots) for the API and unsupported capture states. [Node tests](../scripts/test-parallel-snapshot.cjs) cover the three-worker gate, delayed restore, serialized images, repeated pauses, a full waiter table and failure paths. [Chromium tests](../scripts/test-parallel-browser.cjs) continue the original and restored groups independently.

### 6.2 Fork demo (`web/fork-demo.vue`) with real `SharedArrayBuffer` (`MAP_SHARED`)

Upgrade [fork-demo.vue](../web/fork-demo.vue) so parent and child panes forked via `fork()` share any pre-fork `SharedArrayBuffer` (POSIX `fork()` + `mmap(MAP_SHARED)` semantics) while keeping private `memory 0` heaps isolated.

- **`vm_post_fork` hook in Rust:** Because the calling parent is already paused at the `fork()` host call outside any metadata lock, clone only the parent's private `memory 0` into a new worker session attached to the same `memory 1`, then run `vm_post_fork(new_agent_id, new_generation)` in the child before resuming:
  1. Bind the child's fresh `(agent_id, generation)` so it never collides with the parent's agent slot.
  2. Re-pin (`pin_count += 1`) every inherited `Bytes::Shared` descriptor in the child's local owner table (and apply `memoryBytes` accounting) so parent GC/close does not reclaim extents still referenced by the child.
  3. Clear inherited `waitAsync` waiter registrations in the child so pending parent async waits do not double-settle or corrupt agent state.
- **Dedicated worker panes:** Run each forked pane's parallel session in a dedicated Web Worker (required by internal blocking metadata locks) with a preset demonstrating `fork()` + `Int32Array(new SharedArrayBuffer(...))` + `Atomics.add` / `Atomics.wait` / `Atomics.notify` across panes.
- **GitHub Pages cross-origin isolation:** Add a `coi-serviceworker` setup (injecting `COOP: same-origin` and `COEP: require-corp` or `credentialless`) for the GitHub Pages build so `window.crossOriginIsolated` enables `SharedArrayBuffer`, with graceful fallback to the existing single-threaded non-shared fork mode when `!window.crossOriginIsolated` (e.g. private browsing where Service Workers are disabled).

**Gate** In an isolated browser page, fork a pane that allocated a `SharedArrayBuffer` before `fork()`, verify private JS variables diverge while `Atomics.add`/`wait`/`notify` synchronize across parent and child workers, close the parent while the child continues using the SAB, and verify fallback mode still works without isolation.

**Implemented and verified.** The [pane driver](../web/fork-pane.ts) suspends the parent until [vm_post_fork](../crates/flat-js-vm/src/parallel.rs) has rebound the worker and pinned the copied owner table. Agent IDs are never reused within the arena generation. The child drops copied asynchronous registrations without unlinking the parent's waits. The [production demo test](../scripts/test-fork-demo.cjs) checks a real synchronous wake, parent-only async resolution, independent private values, shared mutations after parent exit and a separate allocation in the child. It also exercises debugger stops, the pane limit, server-supplied headers, static hosting under a repository path and the private fallback.

### 6.3 Reload the fork demo

Save the last settled group in this tab. Execution and a fork handoff keep the preceding checkpoint available. Keep the existing loader and runtime exports unchanged.

**Gate** Reload the shared preset twice while the parent has a draft and the child waits. Submit once and observe a single wake and receipt. Preserve pane order, IDs, output, breakpoints and debugger stops across reload, including a fork after restore and a closed parent. Restore finite waits with the time they had left, and repeat the prompt and debugger cases with private copies. Reset must retire old images. An incompatible image must leave the source and console available with an explanation. A storage failure must leave the demo usable.

**Implemented and verified.** The [pane driver](../web/fork-pane.ts) resumes each original agent at the group barrier and re-arms its waits. The [tab store](../web/fork-storage.ts) commits the pane list and images together. The [browser tests](../scripts/test-fork-demo.cjs) exercise repeated reloads with the scoped service worker, host isolation headers and private copies, including incompatible images and disabled storage.
