# Rust VM & Project Improvement Suggestions

> **Note:** This is a non-binding backlog of concrete improvement ideas gathered from reviewing the Rust VM (`crates/flat-js-vm`), the embedding layer (`src/embed`), and the project setup (checked 2026-12-26). Treat each item as a suggestion — evaluate trade-offs, scope, and priority before implementing.

---

## 1. Sandbox & Security Hardening

### 1.1 Deterministic fuel & cumulative session budgets
- **Current state:** `limits.timeMs` (`src/embed/session.ts`) measures wall-clock `performance.now()` per job, and `operationUnits` (`crates/flat-js-vm/src/limits.rs`) resets every slice (`start_slice()`).
- **Gap:** Wall-clock limits are non-deterministic under host load, and a guest can keep burning CPU across repeated timers or microtasks without hitting a per-job timeout.
- **Suggestion:**
  - Add optional deterministic instruction / work-unit budgets (both per evaluation and cumulative across the session).
  - Add an optional cumulative session CPU time budget.

### 1.2 Hard cap on WASM linear memory (not just live allocations)
- **Current state:** `Counting` (`crates/flat-js-vm/src/limits.rs`) tracks live Rust heap allocations, triggering `Exceeded::Memory` at 75% after GC and failing allocations at 100%.
- **Gap:** WASM linear memory grows monotonically (`memory.grow` never shrinks back to the OS), and heap fragmentation means actual RSS (`vm.memory.buffer.byteLength`) can exceed `LIVE`.
- **Suggestion:** Also expose/enforce a cap against `vm.memory.buffer.byteLength`, or allow an imported `WebAssembly.Memory` with a `maximum` page count so the WebAssembly engine enforces a hard ceiling.

### 1.3 Host-side DoS guards on IPC decoding & `bytes` module imports
- **Current state:**
  - `decode()` (`src/embed/codec.ts`) checks nesting depth (`MAX_DEPTH`), but not total decoded node/property count or total allocated host bytes. A 16 MB JSON payload with millions of small arrays/objects can still spike host memory/CPU.
  - `bytes` module imports in `src/embed/session.ts` construct a JS source literal ``export default new Uint8Array(new Uint8Array([${source}]).buffer.transferToImmutable())`` and compile it through the TypeScript parser, which balloons memory/time on non-trivial binary assets.
- **Suggestion:**
  - Add a decoded node/size budget in `codec.ts`.
  - Load `bytes` modules directly via a VM/bridge primitive instead of compiling a giant array-literal AST.

### 1.4 Fuzzing & adversarial sandbox test suite
- **Suggestion:** Add fuzz targets (e.g., `cargo-fuzz`) and adversarial tests covering:
  1. Untrusted or corrupted bytecode passed to `vm_prepare_extra` / `deserializeBytecode` (verify no Rust panics or UB).
  2. Prototype-poisoned guest environments against `src/embed/guest/kernel.js` (frozen `Object.prototype`, setters on `Array.prototype[0]`, tampered `Promise.prototype.then`, etc.).
  3. Resource-exhaustion stress cases (exponential `JSON.stringify`, `String.prototype.repeat`, `Array.prototype.join`, `BigInt` exponentiation, ReDoS with backreferences, deeply nested proxies).

---

## 2. Embedding Ergonomics & Capabilities

### 2.1 Ergonomic capability injection & virtual host modules
- **Current state:** `injectHostFunction('foo')` defines `globalThis.host__foo`, requiring every embedder to run defensive privileged setup code to capture the reference, delete the global, and guard against prototype tampering.
- **Suggestion:**
  - Provide a direct capability API that avoids polluting `globalThis` (or auto-wraps safely).
  - Support **virtual host modules** (e.g., `session.defineHostModule('host:net', { fetch })`) so guest ESM can `import { fetch } from 'host:net'` without hand-written wrapper scripts.

### 2.2 Cancellation (`AbortSignal`) & Pause/Resume
- **Current state:** `evaluateSync()` is strictly synchronous, but `evaluate()` and `evaluateModule()` are asynchronous and yield at multiple points (`src/embed/session.ts`):
  1. Every ~10 ms time slice (`TURN_MS = 10` in `#schedule()` via `await nextTurn()`), even during tight loops like `while (true) {}`.
  2. While queued in `#queue` behind earlier work.
  3. During async worker compilation (`createWorkerCompiler`).
  4. During async module graph loading (`options.modules.load`).
  5. While waiting on host calls, timers, or unsettled guest promises.
- **Semantic trade-off to decide:**
  - **Before the job enters the VM** (queued, compiling, or loading modules): cancelling is completely clean — remove the job, reject with `signal.reason`, and keep the session alive.
  - **Once executing inside the VM:** either **end the session** (safest, matching `timeMs`, avoiding half-mutated guest invariants) or implement an uncatchable unwind in the Rust VM if reusable sessions after mid-execution abort are desired.
- **Suggestion:** Support `{ signal?: AbortSignal }` on `evaluate()` / `evaluateModule()` (and/or `createSession({ signal })`), plus `pause()`, `resume()`, and an async `requestSnapshot()` that waits for the next slice boundary instead of throwing `'The session is running'`.

### 2.3 Built-in membrane / handle helper
- **Current state:** `codec.ts` rejects functions across the boundary. Passing callbacks or live host object proxies requires the `WeakRef` + `FinalizationRegistry` + `__host__.createUncheckedProxy` pattern demonstrated in `example/dom-bridge`.
- **Suggestion:** Promote a small, audited bidirectional handle/membrane helper into an optional subpath export (e.g., `flat-js-next/embed/membrane`).

### 2.4 Expose existing Rust VM capabilities in `Session`
- **Debugger & telemetry:** `crates/flat-js-vm/src/debug.rs` exists, but `VmStatus.DebuggerPause` is currently a no-op in `src/embed/session.ts`. Exposing debugger hooks and/or lightweight telemetry (instructions executed, native work spent, GC count, peak memory, pending calls/timers/imports) would help embedders and devtools.
- **Multi-agent / `SharedArrayBuffer`:** `crates/flat-js-vm/src/lib.rs` and `agents.rs` already implement multi-VM slots, `vm_set_can_block`, and `vm_host_call_arg_shared` / `vm_host_return_shared`, while `Session` hardcodes `const VM = 0`. Either expose multi-agent sub-VMs in `embed` or feature-gate them out of single-VM builds.

### 2.5 Worker compiler scaling & browser support
- **Current state:** `createWorkerCompiler` (`src/embed/worker-compiler.ts`) is Node-only and uses a single worker thread with a FIFO queue (one slow/malicious compile blocks all sessions up to `timeoutMs`).
- **Suggestion:** Support a configurable worker pool size and a browser `Worker` implementation.

---

## 3. Performance, Binary Size & Snapshots

### 3.1 Replace JSON-over-string IPC & per-word FFI loops
- **Binary IPC:** `src/embed/codec.ts` and `src/embed/guest/kernel.js` convert binary buffers (`ArrayBuffer` / `TypedArray`) byte-by-byte into Latin-1 strings, `JSON.stringify` them (up to 6× expansion on control bytes), UTF-8 encode them into WASM memory, and parse them back byte-by-byte. A compact binary framing format with raw byte slices would dramatically speed up buffer transfers and chatty bridges like `dom-bridge`.
- **Bulk bytecode transfer:** `src/embed/session.ts` and `src/embed/modules.ts` call `vm_put_extra_word` once *per bytecode word*. Copying the entire `Float64Array` into `io_buf` in one `TypedArray.set()` and loading it in a single WASM FFI call will speed up script/module loading and `eval()`.
- **Binary `serializeBytecode`:** `src/embed/bytecode.ts` currently JSON-serializes `words: number[]` plus a `negativeZeros` patch array. A binary format would be smaller, faster, and preserve `-0` natively.

### 3.2 Smaller, faster, safer snapshots (`src/embed/image.ts`)
- Trigger a GC pass before `saveImage()` so dead heap pages are not serialized.
- Add optional compression (gzip/deflate/zstd — WASM memory pages typically compress 5–10×).
- Add an optional cryptographic signature/MAC hook for embedders storing or round-tripping snapshots through untrusted storage.

### 3.3 WASM binary size optimization (currently ~4.73 MB)
- **Current breakdown:** `precompiled_builtins.rs` (1.97 MB source), `intl_data.bin` (840 KB), `time_data.rs` (283 KB), `locale_data.rs` (58 KB).
- **Suggestions:**
  - Run `wasm-opt` (`-O3` or `-Oz`) in `scripts/build-rust-vm.js` instead of copying the raw `cargo build --release` output.
  - Add Cargo feature flags (`intl`, `temporal`, `annexb`) so embedders who only need core ES can build/ship a slim `.wasm`.
  - Store `precompiled_builtins` in compact binary form (or compressed) rather than a giant Rust `i32` array literal.

---

## 4. JS Standard Library & Web/WinterCG Globals

### 4.1 Boot speed & memory of `crates/flat-js-vm/builtins-js/`
- **Lazy-initialize `Intl` and `Temporal`:** Every `Vm::new()` eagerly runs all ~605 KB of precompiled JS builtins (`stdlib.js` 256 KB, `intl.js` 151 KB, `temporal.js` 140 KB, `fallbacks.js` 28 KB, `regexp.js` 22 KB, `annexb.js` 8 KB). Putting `Intl` and `Temporal` behind lazy getters (similar to `lazyGlobal` in `stdlib.js`) so their bytecode only runs on first access will speed up cold starts and cut baseline memory for sessions that don't use them.
- **Boot sessions from a cached post-prelude snapshot:** `src/embed/image.ts` already caches `pristineMemory(module)`. Caching a post-boot (after `STDLIB_WORDS` + `prelude`) memory image per `WebAssembly.Module` (then re-seeding `Math.random` and applying limits) could make `createSession()` sub-millisecond.

### 4.2 Native fast paths for JS-implemented stdlib & Web globals
- **`TextEncoder`, `TextDecoder`, `atob`, `btoa` (`src/embed/guest/kernel.js`):** Currently implemented as pure interpreted JS byte-by-byte loops building arrays and concatenating strings character by character. Backing them with small Rust primitives (UTF-8 + Base64) would be 50–100× faster and prevent moderate payloads from tripping `timeMs`.
- **Self-contained `URL` parsing:** Currently every `new URL()` and property setter (`url.pathname = ...`, `url.searchParams.set(...)`) performs a synchronous JSON round-trip to the host's `URL`. Moving URL parsing into Rust (optionally feature-gated) eliminates IPC overhead and host-to-host discrepancies.
- **Hot ES builtins:** Following the pattern of native `$1` replacement (`850b93a`) and native default `sort` (`da20f23`), consider Rust fast paths for plain-input `JSON.stringify`/`parse` (no replacer/reviver/`toJSON`), `Object.assign`/`entries`/`values`, and dense `Array.prototype.join`/`flat`.

### 4.3 Missing WinterCG / Web-standard globals (pure JS, no host I/O required)
Currently `globals: true` installs `console`, `timers`, `queueMicrotask`, `structuredClone`, `encoding`, and `url`. Good additions for modern JS compatibility:
- **`AbortController` / `AbortSignal` / `DOMException`** — needed by async host APIs like `fetch` and cancellable timers.
- **`EventTarget` / `Event` / `CustomEvent`** — widely expected by libraries and DOM/plugin bridges.
- **`performance.now()`** — backed by the session's `now` clock (optionally coarsened to reduce timing side-channels).
- **`crypto.getRandomValues` / `crypto.randomUUID`** — opt-in, backed by either the seeded PRNG (deterministic mode) or host CSPRNG.
- **`structuredClone` `{ transfer }` & `DataView`** — `clone()` in `src/embed/guest/kernel.js` does not yet support `{ transfer: [...] }` (buffer detachment) or `DataView`.

### 4.4 Hardening & spec polish
- **Audit `src/embed/guest/kernel.js` with `scripts/check-vm-builtins.cjs`:** `check-vm-builtins.cjs` statically checks `builtins-js/*.js` for prototype-tampering hazards, but `guest/kernel.js` is not currently checked despite sharing a realm with untrusted guest code (e.g., `URLSearchParams` uses `for-of`). Including `kernel.js` in that check will catch tampering bugs automatically.
- **Configurable `Date` time zone:** `Date` in `fallbacks.js` is hardcoded to UTC even though `time_data.rs` already embeds IANA time zone data for `Temporal`/`Intl`. Adding an optional `timeZone` in `SessionOptions` (defaulting to `'UTC'` for determinism) reuses data already in the binary.
- **Remaining 20 Test262 failures:** `%AbstractModuleSource%` (16), Manx plural rules (2), and Islamic pre-era name (2) — niche, lower priority unless targeting 100% or `import source`.

---

## 5. Architecture, Packaging & Project Engineering

### 5.1 Decouple compiler dependencies from the runtime package
- `package.json` lists `typescript`, `acorn`, and `terser` as hard `dependencies`, so even consumers of `flat-js-next/embed/runtime` pull in the full TypeScript compiler.
- **Suggestion:** Make compiler dependencies optional or split into separate runtime/compiler packages. Longer-term, migrating the compiler parser from TypeScript to Acorn (already a dependency) or a Rust/WASM parser (e.g., `oxc_parser`) would also let `eval()` compile safely inside the sandbox without a separate Node worker thread.

### 5.2 Native Rust embedding crate
- `crates/flat-js-vm` already builds as an `rlib` with no hard dependency on a JS host. Wrapping it in a safe, idiomatic Rust `Session` API would make it directly usable from Rust (and via FFI from Python/Go/C) as a high-compliance, snapshottable JS sandbox.

### 5.3 Codebase maintainability & CI
- **Split large Rust files:** `crates/flat-js-vm/src/vm.rs` (~867 KB) and `builtins.rs` (~420 KB) are monolithic; breaking them into focused submodules will improve incremental Rust compile times and navigability.
- **Modernize CI (`.github/workflows/npm.yml`):**
  - Upgrade `actions/checkout@v2` and `actions/setup-node@v2` to `v4`.
  - Add `cargo test` (including `--features gc-stress`), `cargo clippy`, and `npm run check:selfhost-compiler` to CI.
- **Repo hygiene:** Add `*.log` to `.gitignore` (there are stray `*.log` files in the working tree root).

---

## 6. High-Impact Native Fast Paths (Like `850b93a` & `da20f23`) & Profiling

Recent commits (`da20f23` native default `sort`, `850b93a` native `$1` replacement) use an effective pattern: **handle the common plain/unmodified case in Rust, and bail out to the existing spec-compliant JS builtin on proxies, getters, custom species, or side-effecting conversions.**

### 6.1 Biggest remaining JS-loop hotspots in `builtins-js/`
1. **`JSON.stringify` on objects & arrays (`stdlib.js:2301-2383`)**
   - Currently `nativeJsonStringify` only runs for top-level primitives (`value === null || (!isObj(value) && typeof value !== "bigint")`).
   - Every `JSON.stringify(objOrArray)` runs a recursive interpreted JS `ser()` loop (calling `full.keys`, `arrPush`, `arrJoin`, `nativeJsonStringify(k)` per key, and scanning `stack` linearly).
   - **Fast path:** Walk plain objects and dense arrays natively in Rust (with optional string/number `space`), bailing out to JS only if a `toJSON`, `rawJSON`, `Proxy`, getter, `BigInt`, or function `replacer` is encountered.
2. **TypedArray bulk operations (`stdlib.js:1343-1504`)**
   - `TypedArray.prototype.set`, `slice`, `fill`, `copyWithin`, `reverse`, `toReversed`, `indexOf`, `lastIndexOf`, `includes`, and `join` are all currently interpreted JS loops over indices.
   - Because TypedArrays sit on contiguous memory, native Rust slice ops (`copy_from_slice`, `copy_within`, `fill`, `reverse`, `iter().position`) when buffers are not detached / types match will be orders of magnitude faster (especially `set()` and `slice()` on large buffers).
3. **`Array.prototype` non-callback bulk operations (`stdlib.js:2626-3081`)**
   - `Array.prototype.indexOf` already uses a native fast path (`nativeArrIndexOf` returning `-2` to bail out), but its siblings are still pure JS loops:
     - `includes`, `lastIndexOf` (mirror `nativeArrIndexOf`).
     - `slice`, `concat`, `splice`, `fill`, `copyWithin`, `toReversed`, `toSpliced`, `with`, `flat` (native `Vec` ops when `this` is a plain dense array with default species).
     - `Array.from` (native copy when `items` is a dense array, TypedArray, `Set`, `Map`, or string with default iterator and no `mapfn`).
4. **`String.prototype.replace` / `replaceAll` with plain string search (`regexp.js:459-492`)**
   - `850b93a` accelerated `RegExp.prototype[@@replace]`, but string-search `str.replace("a", "b")` and `str.replaceAll("a", "b")` still loop in JS calling `strIndexOf`, `strSlice`, `getSubstitution`, and repeated `out += ...` concatenation.
   - **Fast path:** Native string search + replacement (reusing the `$` replacement logic from `850b93a`, plus a trivial no-`$` fast path).
5. **Other easy wins**
   - `String.prototype.isWellFormed` / `toWellFormed` (`stdlib.js:2452-2485`) — single linear UTF-16 scan in Rust instead of JS charCode loop.
   - `Set.prototype` set-algebra methods (`union`, `intersection`, `difference`, `symmetricDifference`, `isSubsetOf`, `isSupersetOf`, `isDisjointFrom`, `stdlib.js:2534-2620`) when `other` is a plain `Set` with unmodified `has`/`keys`.
   - `TextEncoder`, `TextDecoder`, `atob`, `btoa` in `src/embed/guest/kernel.js` (currently pure JS byte loops).

### 6.2 How to systematically find more slow operations
- **Bytecode-step microbenchmark suite:** Add a small benchmark script (running inside the Rust VM) covering common real-world idioms: JSON round-trips, array transforms (`slice`/`concat`/`splice`/`includes`/`sort`/`flat`), string ops (`replace`/`replaceAll`/`split`/`join`), TypedArray copies (`set`/`slice`/`fill`), `Object.keys`/`entries`/`assign`, `Map`/`Set` iteration, and `TextEncoder`/`Base64`. Track both wall time and `vm_step` instruction counts to spot operations spending thousands of bytecode steps where a single native call suffices.
- **Hot-builtin step counter (dev/bench mode):** Record how many bytecode instructions execute inside `prog_id == 0` (the precompiled `STDLIB_WORDS`) grouped by function entry PC during representative workloads (e.g., running `check-selfhost-compiler` or `dom-bridge`). The top PCs immediately reveal which JS builtins dominate real execution time.

