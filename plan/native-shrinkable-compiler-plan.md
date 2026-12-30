# Native Shrinkable Compiler Plan (`crates/flat-js-compiler`)

> The implementation lives in [flat-js-compiler](../crates/flat-js-compiler/README.md). Keep the TypeScript compiler as the default and use it as the reference for every acceptance run. Enable native compilation explicitly.

---

## 1. Motivation & Core Requirements

### Why add a native compiler?
The current compiler in `src/compiler/` (~7,100 LOC) parses every source file **twice**:
1. `acorn` + `acorn-import-phases` + `src/compiler/grammar.ts` for ECMAScript early errors, decorators, `using`/`await using`, import phases, and Annex B rules.
2. `typescript` (`ts.createSourceFile`, after rewriting ambiguous sloppy identifiers and loop-head `in` expressions in `src/compiler/script-grammar.ts`) for the AST consumed by `src/compiler/analysis.ts` and `src/compiler/codegen/`.

The TypeScript parser ships in a large package alongside the type checker, emitter and language services. A dedicated Rust compiler can run without these dependencies and lets embedders omit capabilities at build time.

### Design Requirements
1. **Native Rust crate (`crates/flat-js-compiler`):**
   - Usable as a standalone Rust library (`rlib`), a native CLI binary, and a standalone WebAssembly module (`cdylib` for Node/browser hosts).
   - Optionally linkable into `crates/flat-js-vm` behind a Cargo feature (`compiler`) for in-WASM `eval`/`new Function`/script/module compilation, and completely omitted in AOT-only VM builds.
2. **Shrinkable after compile:**
   - Rust/LLVM LTO (`lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`) + `wasm-opt -Oz` reduce linked size. Measure the resulting code and retained parser features for each build.
   - Fine-grained Cargo feature flags must allow consumers to exclude optional compiler capabilities (`modules`, `debug-info`, `eval-context`, `decorators`, `resources`, `annexb`, `function-table`, `wasm`, `cli`).
   - Avoid dynamic dispatch tables, reflection registries, or runtime feature maps that defeat LLVM dead-code elimination. Use static `match` dispatch and `#[cfg(feature = "...")]`.
3. **Existing Rust parser crate for fast bring-up:**
   - Primary choice: **`oxc_parser`** (`oxc_allocator`, `oxc_ast`, `oxc_span`, `oxc_syntax`).
   - Benchmarked in Phase 0 against **`boa_parser`** for `wasm32-unknown-unknown` binary size (after `wasm-opt -Oz`) and ES2025/2026 syntax coverage before committing to Phase 1.
4. **100% Bytecode & Test262 Parity:**
   - Emit the exact bytecode format consumed by `crates/flat-js-vm` and `src/runtime/`.
   - Match the current Rust VM Test262 baseline: **46,535 / 46,535** on `test/language` + `test/annexB`, and **99,895 / 99,915** across `language`, `annexB`, `built-ins`, and `intl402`.

---

### Acceptance contract

Compare each native compile against the original with identical options. Require identical words (Object.is including -0), literal order, source, spans, code length, ranges, internal flags, scope names, function table and module records. Compare thrown error type and phase, then execute both outputs in both VMs. Preserve runtime names independently of debug-info for modules, eval, explicit requests and portable builds.

Run the original and native suites against the same checkout. Compare scenario IDs and phases including negative tests, with no newly failing or skipped cases. Counts are reference values. The runner now includes four CanBlockIsFalse scenarios. Route every compile site through the selected implementation including agents, preludes, module dependencies, dynamic functions and eval. Fail native runs on any TypeScript fallback. Provide a test bridge in Phase 1 before the final packaging work.

## 2. Repository and crate layout

| Location | Responsibility |
|---|---|
| `crates/flat-js-bytecode/src/lib.rs` | Shared opcode numbers, flags, sentinels, small integer checks and literal pool mask |
| `crates/flat-js-compiler/probe` | Independent size and syntax comparison of Oxc and Boa |
| `crates/flat-js-compiler/src/lib.rs`, `eval.rs`, `offsets.rs` | Rust entry points, Oxc parsing, early errors, eval permissions, original UTF-16 text and positions |
| `analysis.rs` | Binding order, scope parents, function roots, hoisting, dynamic lookups and hidden slots |
| `codegen.rs`, `codegen/` | Bytecode emission, control flow, scope access, source maps and internal flags |
| `encoding.rs`, `fn_table.rs`, `module.rs` | Label resolution, literal pool, portable identities and module records |
| `wire.rs`, `bin/flat_js_compile.rs` | Shared result format, standalone WebAssembly API and CLI |
| `crates/flat-js-vm/src/vm/compiler.rs` | Optional in-process compilation of pending eval and dynamic function requests |
| `src/embed/native-compiler.ts`, `compiler-adapter.ts` | Decode compiler output and expose the same session API as the default compiler |

### Shared Bytecode Contract (`crates/flat-js-bytecode`)
- Move the contents of `crates/flat-js-vm/src/bytecode.rs` into `crates/flat-js-bytecode/src/lib.rs`, and re-export from `crates/flat-js-vm/src/bytecode.rs` (`pub use flat_js_bytecode::*;`) and make literal_pool_word_mask public. Add the three missing shared definitions for the small-number predicate and the two sentinels. Refresh Cargo lockfiles for locked builds.
- Update `src/__tests__/rust-bytecode.test.ts` to read `crates/flat-js-bytecode/src/lib.rs` (it regex-parses `pub mod op { ... }`, `fn_type`, `var_type`, `set_flag`, `literal_kind`, `resolve_type`, `eval_flag` and asserts equality against `src/compiler/shared.ts`).
- Keep `literal_pool_word_mask(i: usize) -> u32` bit-exact with JS `f64` rounding:
  ```rust
  let prod_f64 = (i as f64) * (0x9e37_79b9_u32 as f64);
  let prod_u32 = (prod_f64 as i64) as u32;
  let iu = i as u32;
  let x = prod_u32 ^ (iu >> 1) ^ (iu << 3);
  x ^ (x >> 15) ^ (x << 15)
  ```
- Keep `is_small_number` and `TEXT_DADA_MASK` bit-exact with `src/compiler/shared.ts` including immediate negative zero. Carry its word indices alongside i32 words and restore the sign on JS output and VM load.

---

## 3. Cargo Feature Matrix (Shrinkability)

In `crates/flat-js-compiler/Cargo.toml`:

```toml
[features]
default = [
  "modules",
  "debug-info",
  "eval-context",
  "decorators",
  "resources",
  "annexb",
  "function-table",
]
modules = []
debug-info = []
eval-context = []
decorators = []
resources = []
annexb = []
function-table = []
wasm = []
cli = []
```

### Feature Boundaries
| Feature | When enabled | When disabled |
|---|---|---|
| *(core)* | Script parsing, scope analysis, core ES bytecode, literal pool, function spans | Always compiled |
| `modules` | `compile_module`, ESM `import`/`export`, `import defer`, import attributes, top-level `await`, `ModuleLink` output | Module entry point omitted, explicit requests return an unsupported-feature error |
| `debug-info` | `sourceMap` / `lines`, `internals`, `scopeDebugMap` | No source maps or scope debug tables |
| `eval-context` | `EvalContext` (`EvalFlag::RuntimeEval`, `Strict`, `NewTarget`, `SuperProperty`, `SuperCall`, `InClassInitializer`, `private_names`, `dynamic_body_start`) | Standard script-only compilation |
| `decorators` | Class and class-element decorators + auto-accessors | Decorator codegen & helper calls compiled out |
| `resources` | `using` / `await using` with VM resource instructions | Resource-management branches compiled out |
| `annexb` | HTML comments (`<!--`, `-->`), block-level function hoisting, sloppy call-expression assignment targets | Annex B passes compiled out |
| `function-table` | `describe_functions` (`builtin_functions.txt` format for portable cross-build snapshots) | Omitted completely |
| `wasm` | `#[no_mangle] pub extern "C"` entrypoints + linear I/O buffer for standalone WASM | Omitted when linked as an `rlib` |
| `cli` | `src/bin/flat_js_compile.rs` | Omitted from library/WASM builds |

### Release Profiles
```toml
[profile.release]
opt-level = 3
lto = true
codegen-units = 1
panic = "abort"
strip = true

[profile.release-small]
inherits = "release"
opt-level = "z"
```

---

## 4. Mapping From `src/compiler/` to `crates/flat-js-compiler/`

The TypeScript compiler is ~7,100 LOC across 24 files. Porting module-by-module preserves all battle-tested Test262 semantics without reinventing lowering rules.

### 4.1 Parser & Early Errors (`lib.rs`, `eval.rs` and `offsets.rs` ← `grammar.ts` + `script-grammar.ts`)
Key invariants from `src/compiler/grammar.ts` and `src/compiler/script-grammar.ts` that **must** be preserved:
1. **UTF-16 offsets vs UTF-8 offsets:**
   - JavaScript source spans (`Function.prototype.toString` spans in `spans: Vec<u32>` and `sourceMap` columns) are **UTF-16 code unit offsets** (matching JS `string.length` and `vm_set_program_source`).
   - `oxc_parser` produces UTF-8 byte spans (`u32`). Provide a fast sparse `Offsets` map (identity for ASCII without parser edits) to convert function spans and line/column offsets to UTF-16 code units.
2. **HTML-like comments (`#[cfg(feature = "annexb")]`):**
   - In non-module scripts, `<!--` and `-->` (at line start) act as single-line comments without shifting source offsets. Check whether `oxc_parser` handles Annex B HTML comments natively in `SourceType::script()`, and verify against Test262 `test/annexB/language/comments/`.
3. **Direct `eval` context flags (`#[cfg(feature = "eval-context")]`):**
   - `EvalFlag::Strict`: parse as strict mode even without `"use strict"`.
   - `EvalFlag::NewTarget`: allow `new.target` at top level of eval.
   - `EvalFlag::SuperProperty`: allow `super.x` / `super[x]` at top level (and inside arrows, NOT inside non-arrow functions).
   - `EvalFlag::SuperCall` works with `SuperProperty` to authorize `super()` at top level and inside arrows.
   - `EvalFlag::InClassInitializer`: forbid `arguments` identifier at top level (and inside arrows).
   - `private_names: &[String]`: validate that any `#name` not declared by an enclosing class inside the eval text is present in `private_names`, otherwise throw `SyntaxError`.
4. **`CreateDynamicFunction` split validation (`dynamic_body_start`):**
   - Mirror `checkDynamicFunction` in `src/compiler/script-grammar.ts`: for `(function anonymous(<params>\n) {\n<body>\n})`, verify that both `<params>` with an empty body AND `<body>` with empty params parse as a single `FunctionExpression` spanning the whole wrapper without leaking out of `)` or `}`.
5. **Annex B sloppy call-expression assignment target (`#[cfg(feature = "annexb")]`):**
   - In sloppy mode, `f() = 1` or `++f()` is a runtime `ReferenceError`, NOT an early `SyntaxError` (except in logical assignments and destructuring patterns). Check how `oxc_parser` handles this; if `oxc_parser` rejects it at parse time, check parser options or document/handle the exact Test262 cases.
6. **Error format:**
   - Return `CompileError::Syntax { message, line, column }` (1-based line & column) so JS callers can throw `new SyntaxError(...)`.

### 4.2 Scope & Static Resolution (`analysis.rs` and `codegen.rs`)
Direct port of `src/compiler/analysis.ts` (654 LOC) and `src/compiler/runtime-scopes.ts` (51 LOC):
- Assign each AST node an integer `NodeId` (or pointer/index key in a `FxHashMap` / dense `Vec`) instead of JS `Map<ts.Node, ...>`.
- Compute:
  - `functions: Vec<NodeId>` / `FxHashSet<NodeId>` (roots: `Program`, `Function`, `ArrowFunction`, `Method`, `Constructor`, `Getter`/`Setter`, `ClassProperty` initializer, `StaticBlock`).
  - `scopes`: per-scope ordered map (`IndexMap` or `Vec<(String, VariableDecl)>`) preserving exact slot order! **Slot order is semantically visible** to `GetStatic`/`SetStatic`/`DeTdzStatic` and `describeFunctions`.
  - `eval_tainted_functions`: any function containing direct `eval(...)` (and its ancestors up to the root) disables static slot resolution (`static_resolution_enabled = false`) and preserves runtime binding names.
  - `hoisted_block_functions` (`#[cfg(feature = "annexb")]`): Annex B B.3.3 block-level function declaration hoisting (`wrapIfFunctions`).
  - `runtime_scopes`: exact count of hidden scopes and runtime slot names for each lexical/function scope.

### 4.3 Code generation

Emit words directly to one `Encoder` in function order. Reserve labels for branches and function entries. Record references for a final patching pass, and stamp source ranges and internal flags at the current word offset. The function table and the VM must agree on the first executable word of every function body.

- `functions.rs` emits parameter initialization, hoisting, strictness, function entry and body offsets.
- `statements.rs` and `loops.rs` track lexical scopes, completions, branch targets, iterators, exception regions and disposal.
- `expressions.rs`, `references.rs` and `chains.rs` implement expressions, calls, references, update operators, optional chains, async operations, generators and templates.
- `bindings.rs` preserves evaluation order and iterator cleanup for binding and assignment patterns.
- `classes.rs` handles class elements, private names, derived constructors, static initialization, decorators and auto-accessors.

### 4.4 Encoding & Literal Pool (`encoding.rs` ← `src/compiler/encoding.ts`)
- Count words as they are emitted. Record executable length before appending literals.
- Emit `words: Vec<i32>`:
  - Resolve `NodeOffset` → `op::LITERAL` + offset word (small int or literal pool slot).
  - Resolve `NodeFunctionType` → `op::LITERAL` + `fn_type` discriminant.
  - Record function spans `(entry_offset, utf16_start, utf16_end)` for `Function.prototype.toString`. Emit CreateClass spans first, then function entry spans in order, using the enclosing class span for explicit constructors.
- Append XOR-masked literal pool tail:
  - `Boolean`: `[LITERAL_BOOLEAN, 1, 0|1]`
  - `Number`: `[LITERAL_NUMBER, 2, lo_i32, hi_i32]` (IEEE-754 `f64::to_bits()`, preserving `-0.0` and `NaN`)
  - `String`: `[LITERAL_STRING, utf16_len, code_units...]`
  - `BigInt`: `[LITERAL_BIGINT, ascii_len, decimal_ascii_chars...]`
  - Every pool word at absolute index `pos` is XOR'd with `literal_pool_word_mask(pos) as i32`.
  - Patch every `op::LITERAL` referencing a pool slot `slot` to `(TEXT_DADA_MASK | slot_position) as i32`.

### 4.5 Modules (`module.rs` ← `src/compiler/module.ts`, `#[cfg(feature = "modules")]`)
- Parse with module source type (`SourceType::mjs()`).
- Deduplicate requests by specifier, the full attribute set and phase. Preserve the first request object for references in imports, exports and stars.
- Reject unsupported `source` phase or unknown import attributes at the embed layer (matching `src/embed/compiler.ts`).
- Extract `imports`, `exports`, `stars`, `has_await`, `body_offset`, and `anonymous_default` handling (`export default function() {}`, `export default class {}`, `export default <expr>`).

### 4.6 Debug Info & Function Table (`codegen.rs`, `fn_table.rs`)
- `#[cfg(feature = "debug-info")]`:
  - `lines`: run-length encoded `(offset, line_1based, col_1based)` triples derived from the source map by `src/embed/compiler-adapter.ts` or the linked VM.
  - `source_map`: per-word `[startLine, startCol, endLine, endCol]` (0-based) when requested by the debugger.
  - `internals`: per-word boolean flags.
  - `scope_debug_map`: mapping from scope-opening PC to binding names.
- `#[cfg(feature = "function-table")]`:
  - Exact port of `src/compiler/function-table.ts` (`describeFunctions`) including the FNV-1a hash (`0x811c9dc5`, `0x01000193`) so `crates/flat-js-vm/src/builtin_functions.txt` and `scripts/check-other-build.cjs` stay compatible.

### 4.7 Standalone WASM ABI

Use the versioned word format in [wire.rs](../crates/flat-js-compiler/src/wire.rs) for WASM and the CLI. Keep the original source with the caller.

- Write UTF-16 units to `compiler_input(len)`. For eval, append nul-separated private names and pass the source length separately.
- Call `compiler_compile_script(flags)`, `compiler_compile_module(flags)` or `compiler_compile_eval(source_len, flags, eval_flags, body_start)`. The return value is the word count of the result at `compiler_output()`.
- Compilation consumes the input. Reacquire memory after compilation and copy the result. Call `compiler_release_output()` in `finally` so success and error results both leave the linked VM’s memory budget available.
- A success contains executable length, total words, negative zero indices, function spans, debug metadata, the function table and module links. Lengths and flags distinguish empty strings, namespace references and absent records.
- Syntax errors carry one-based positions. Unsupported features use a separate status. Host memory limits and WASM execution errors remain distinct from syntax errors.
- The native JS adapter requires no TypeScript or Acorn parser. Use the runtime and native compiler entry points for a browser bundle.

### 4.8 Optional Integration Into `crates/flat-js-vm`
- In `crates/flat-js-vm/Cargo.toml`:
  ```toml
  [dependencies]
  flat-js-bytecode = { path = "../flat-js-bytecode" }
  flat-js-compiler = { path = "../flat-js-compiler", optional = true, default-features = false, features = ["eval-context", "modules", "decorators", "resources", "annexb", "debug-info", "wasm"] }

  [features]
  compiler = ["dep:flat-js-compiler"]
  ```
- When `compiler` is enabled, `flat-js-vm` can compile `eval`, `new Function`, scripts, and modules directly inside WASM without calling back to the host (retain worker isolation for untrusted input until time, memory, stack and cancellation limits cover compilation too).
- When `compiler` is disabled (default for AOT-only builds), **zero bytes** of `flat-js-compiler` or `oxc_parser` are linked into `core-rust-linear.wasm`.

---

## 5. Execution and verification

1. **Parser selection and shared definitions.** Reproduce the [parser measurements](../crates/flat-js-compiler/README.md#parser-selection) with `node crates/flat-js-compiler/probe/measure.cjs` and Binaryen. Keep syntax and semantic diagnostics enabled. Check the shared constants with the Rust bytecode Jest suite.
2. **Core pipeline.** Run the Rust compiler tests and the differential harness. Include closures, static slots, direct eval, negative zero, lone surrogates, control flow, iterators and binding patterns. Execute focused cases on both VMs.
3. **Language coverage.** Compare original source, bytecode, source maps, internal flags, portable function identities and early error types across the four Test262 folders below. Run both front ends through the same runtime harness and require identical scenario IDs, pass status, error phase and failures.
4. **Module linking and portable output.** Run the Test262 module loader with both front ends. Verify the shipped built-in binary, function table and embed prelude. Move portable snapshots between two builds, in both directions.
5. **Packaging and size.** Check the default build, no defaults, each individual feature and all features. Build both standalone WASM configurations and the optional VM. Inspect the default VM dependency tree and exports. Exercise the packed npm module in a fresh process. Benchmark the CLI and WASM against TypeScript on the built-ins, embed kernel and V8 benchmark input.

### Repository checks

Run from the repository root with dependencies installed. Use Node 24 for Jest and the repository’s Node 26 environment for the Test262 module and language commands. The root `rust-toolchain.toml` selects the same toolchain for direct Cargo commands and npm builds.

```sh
cargo test --locked --manifest-path crates/flat-js-vm/Cargo.toml --features compiler
npm run build
npm run build:rust-vm
npm run build:rust-compiler -- --slim
npm run typecheck:web
npm test
npm run test:native-compiler
node scripts/check-other-build.cjs --native-compiler
node scripts/check-other-build.cjs --keep
node --js-immutable-arraybuffer scripts/test262-modules.js
node --js-immutable-arraybuffer scripts/test262-modules.js --native-compiler
node --js-immutable-arraybuffer scripts/test262-language.js
node --js-immutable-arraybuffer scripts/test262-language.js --native-compiler
```

### Full comparison in PowerShell

The original VM currently fails 20 scenarios. Each broad run reports those failures with a nonzero exit code. The last command compares the full reports and fails on any difference, including a missing test or changed failure phase. Store reports outside the source tree.

```powershell
$paths = 'test/language', 'test/annexB', 'test/built-ins', 'test/intl402'
$reference = Join-Path $env:TEMP 'flat-js-reference.jsonl'
$candidate = Join-Path $env:TEMP 'flat-js-native.jsonl'
$env:TEST262_REPORT = $reference
node scripts/test262-rust.cjs @paths
$env:TEST262_REPORT = $candidate
node scripts/test262-rust.cjs --compare-compiler @paths
Remove-Item Env:TEST262_REPORT
node scripts/compare-compiler.cjs $reference $candidate
```

Use `--native-compiler` in place of `--compare-compiler` to run without the reference compiler. The comparison mode runs native output in the VM. It also checks bare sources with both default and portable debug options and compares all compile requests made during execution.

### Measured results on 2026-12-30

The native-only run and the differential run matched the reference report across all 99,915 scenarios. Each of the 8,726 parse negatives, 67 resolution negatives and 74 runtime negatives failed with the expected phase and error type. The 20 shared failures consist of 16 `AbstractModuleSource` cases and four Intl cases.

| Suite | TypeScript compiler | Rust compiler |
|---|---:|---:|
| Rust VM language | 45,158 / 45,158 | 45,158 / 45,158 |
| Rust VM Annex B | 1,377 / 1,377 | 1,377 / 1,377 |
| Rust VM built-ins | 46,716 / 46,732 | 46,716 / 46,732 |
| Rust VM Intl | 6,644 / 6,648 | 6,644 / 6,648 |
| JavaScript module loader | 2,574 / 2,574 | 2,574 / 2,574 |
| Jest with slow and benchmark tests | 2,045 / 2,045 | 2,045 / 2,045 |
| Parallel Atomics and SharedArrayBuffer | 972 / 972 | 972 / 972 |
| Parallel worker and snapshot integration | 39 / 39 | 39 / 39 |

Set both `RUN_SLOW_TESTS=1` and `RUN_BENCHMARK_TESTS=1` to include all 64 Jest suites. The two runs matched by suite path, test name and result. The 40 Rust VM tests with the compiler feature passed. A two-worker run with `npm run build:rust-vm -- --parallel --compiler` also verified direct eval, dynamic functions, private names and modules inside the VM.

The JavaScript runtime also passed all 44,354 language scenarios after isolated reruns. The ten-second worker watchdog recorded 12 timeouts with TypeScript and 11 with native compilation in consecutive runs. See the [language scan](test262-language-fix-tracker.md#compiler-comparison-on-2026-12-30).

The focused differential suite matched 1,055 cases. The standalone compiler reproduced the 392,909 stored built-in words, the portable function table and the embed prelude. All twelve compiler feature configurations built and passed their tests. The default VM contains no compiler exports or parser dependencies. Both the standalone compiler and the optional linked VM ran an embedding session without loading TypeScript or Acorn.

The [compiler measurements](../crates/flat-js-compiler/README.md#features-and-size) include raw, optimized and compressed bytes. The following timings are medians of five local runs on Windows, including output conversion and CLI startup. Run `node scripts/bench-native-compiler.cjs <path-to-bench-v8-combined.js>` after a release CLI build to compare the three outputs and repeat the measurements.

| Input | Words | TypeScript ms | WASM ms | Rust CLI ms |
|---|---:|---:|---:|---:|
| VM built-ins | 392,909 | 1,649.3 | 119.9 | 74.5 |
| Embed kernel | 44,297 | 124.1 | 12.2 | 23.4 |
| V8 benchmark | 254,467 | 864.6 | 66.9 | 54.5 |

### Review checks on 2026-12-31

The compiler and VM share the repository’s Rust 1.101.0 pin. Running `cargo test --locked --features compiler` inside `crates/flat-js-vm` passed all 40 tests on a machine whose default Rust version was 1.99.0.

The [linked compiler test](../scripts/test-native-embed.cjs) measures live bytes before and after decoding, without loading the bytecode into the VM. Compiling 20,000 copies of `1;` previously left 3,280,768 bytes allocated. A syntax error after a comment containing 1 MiB of ASCII text left 2,097,292 bytes. Both cases now return to the starting count. In a 12 MiB session, a 6 MiB `ArrayBuffer` allocation after that syntax error now succeeds.

On Node 24.18.0, both compilers passed all 2,045 Jest tests, including the optional slow and benchmark tests. On Node 22.21.0, both compilers failed the same five host comparisons in `rust-linear-vm.test.ts` and `rust-vm.test.ts`. The tests use `node:vm` to compute expected results.

The cross-build snapshot test now pauses at five explicit host calls. Both compilers moved 65 snapshots successfully, including when the host polled every 18 ms and the guest timer fired after 5 ms.

The standalone native Test262 run took 271.6 seconds on Windows with Node 24.18.0 and eight workers. The process working set was 1.36 GiB at the median and 2.23 GiB at its peak. This includes the workers, harness, compiler and VMs. All 99,915 outcomes matched the TypeScript reference, including the same 20 failures.

## 6. Key Pitfalls & Invariants to Watch

1. **Negative zero (`-0.0`)**: Preserve the sign of immediate zero with the existing negativeZeros side table, including for serialized bytecode and eval.
2. **UTF-16 string & span indexing**: JS strings, `Function.prototype.toString` spans, and `sourceMap` columns use UTF-16 code units, whereas Rust `&str` and `oxc_span::Span` use UTF-8 byte offsets. Keep original UTF-16 units for source and literals including lone surrogates. Use a reversible parser view with offset mapping and test escaped and raw unpaired units, templates, eval and function source.
3. **Completion values (`evalMode`)**: Statement completion values (`SetEvalResult`) have subtle ECMAScript rules for loops, `try/catch/finally`, `switch`, `if/else`, and empty blocks. Port `src/compiler/codegen/handlers/control-flow.ts` and `loops.ts` carefully rather than approximating them.
4. **Scope slot ordering**: `scopes` insertion order determines static slot indices (`GetStatic`, `SetStatic`, `DeTdzStatic`, `FreezeVariableStatic`) and `describeFunctions` output. Use an insertion-ordered map (or `Vec` + index lookup), never an unordered `HashMap`, when iterating scope bindings.
5. **Direct `eval` & `with` deoptimization**: Any function containing direct `eval` (and its enclosing functions) must disable static slot resolution and preserve runtime binding names; `with` statements require runtime lookup inside the `with` body and may pass the `with` object as `this` for bare identifier calls (`mayHaveWithObject`).
6. **`rust-bytecode.test.ts` regex coupling**: Keep `pub const NAME: i32 = N;` formatting in `crates/flat-js-bytecode/src/lib.rs` compatible with `src/__tests__/rust-bytecode.test.ts`.
7. **Windows & sandbox notes**: In this repo's Windows environment, run `cargo test` and `node` scripts directly; `wasm-opt` may or may not be on `PATH`, so make `wasm-opt` optional with a clear log message if not installed.
