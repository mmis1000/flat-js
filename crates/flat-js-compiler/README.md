# Flat JS native compiler

Compile ECMAScript to the bytecode shared by both Flat JS runtimes. The Rust library, CLI and standalone WebAssembly module share the parser, scope analysis, emitter and literal encoding. The TypeScript compiler remains the reference implementation and the default in JavaScript sessions.

## Build and use

The repository’s `rust-toolchain.toml` selects Rust 1.101.0 and the `wasm32-unknown-unknown` target for the compiler, VM and parser probe. With rustup, run these from the compiler crate directory.

```sh
cargo test --locked --all-features
cargo test --locked --no-default-features
cargo build --release --locked --features cli
```

```rust
use flat_js_compiler::{compile_script, CompileOptions};

let program = compile_script("6 * 7", CompileOptions {
    eval_mode: true,
    ..Default::default()
}).unwrap();
assert!(program.code_length as usize <= program.words.len());
```

Use `compile_script_utf16` for input that can contain unpaired surrogates. `compile_module` returns a program with a module record. `compile_eval` takes code units, an `EvalContext` and compile options. The context carries the VM flags, private names and dynamic function body offset. For an in-process VM, `eval::compile_with_resolver` can look up private names on demand.

The CLI reads UTF-8 from stdin and writes a binary result to stdout. Options are `--module`, `--strict`, `--eval-mode`, `--range` and `--preserve-names`. Modules always use module completion rules, including when `--eval-mode` is supplied. Compilation errors use the same result format and exit status 1. Usage errors exit with status 2.

From the repository root, build the standalone compiler with `npm run build:rust-compiler`. Add `-- --slim` to also produce the minimal script compiler. The script uses `wasm-opt -Oz` when available. Set `WASM_OPT` to a Binaryen executable or JS entry point to select one. See the [embedding examples](../../docs/compiler.md#native-compiler) for Node and browser hosts.

## Features and size

Defaults include `modules`, `debug-info`, `eval-context`, `decorators`, `resources`, `annexb` and `function-table`. Select `wasm` for the buffer API and `cli` for the command line. A minimal WASM build uses `--no-default-features --features wasm`. It retains core scripts, literal encoding, UTF-16 spans and the negative zero index list. Requests for disabled functionality fail explicitly. The Oxc parser and semantic checks account for most of the binary in both configurations.

Measured with Rust 1.101.0, the `release-small` profile, Binaryen 134.0.0 and Node gzip. Sizes are bytes.

| Build | Raw | Raw gzip | Optimized | Optimized gzip |
|---|---:|---:|---:|---:|
| Full | 1,055,283 | 358,884 | 835,172 | 353,914 |
| Minimal | 1,022,384 | 346,960 | 809,813 | 342,018 |

The VM has an independent optional `compiler` feature. The ordinary VM has no compiler or parser dependency. `npm run build:rust-vm -- --compiler` builds a separate `core-rust-compiler.wasm` with script, module and eval support. A Rust host can call `Vm::compile_pending` when stepping returns a compilation request. The WebAssembly VM also exposes `vm_internal_compiler` to select internal compilation and its source length limit. Compilation is synchronous.

## Result format

The CLI and WASM host use version 1 of the little-endian word format in `src/wire.rs`. The CLI writes the words as bytes. The WASM host calls `compiler_input` with a UTF-16 unit count, fills memory, and calls `compiler_compile_script`, `compiler_compile_module` or `compiler_compile_eval`. The return value counts 32-bit words at `compiler_output()`. Compilation consumes the input buffer. Read the current memory buffer after compilation, copy the result and call `compiler_release_output()` in a `finally` block, including on errors. The next `compiler_input` also invalidates any previous result. The JavaScript adapter handles both steps.

Each result starts with version and status. A success has status 0 and includes the executable length, total word count, negative zero indices, function spans, optional debug data, portable function names and optional module links. Strings in the output use one word per UTF-16 unit, preceded by a unit count. Status 1 carries a syntax error with one-based line and column. Status 2 carries an unsupported operation and its parser byte offset. The JS decoder attaches the original input as the source. The compiler output envelope is separate from the VM's serialized bytecode file format.

## Verification

From the repository root, run `npm run test:native-compiler`. It builds the compiler and both VM variants, compares output with TypeScript, checks the shipped built-ins and embed prelude, and runs Jest with the native compiler. The embedding tests cover standalone and linked sessions without loading the default parser. They check that compiler buffers leave no bytes charged to the VM after decoding.

Use `node scripts/test262-rust.cjs --native-compiler` with the desired Test262 folders to run with native compilation. `--compare-compiler` also compares the unmodified test inputs with default options and with debug metadata, then compares every runtime compilation against the original. In a checkout, `plan/native-shrinkable-compiler-plan.md` lists the complete commands. After building the CLI, `node scripts/bench-native-compiler.cjs` verifies the built-ins and kernel and reports median times. Pass a V8 benchmark source file as the first argument to include it.

## Parser selection

The separate `probe/` crate and its lockfile reproduce the parser comparison below. Only the probe depends on Boa. The compiler uses Oxc, and the default VM uses neither parser. Generated files go to the ignored `probe/target/` directory.

The WASM probe uses Rust 1.101.0, wasm32-unknown-unknown, release-small and Binaryen 134.0.0 with -Oz. Run `node probe/measure.cjs` with wasm-opt on PATH or set WASM_OPT to the executable. Each probe parses host-supplied text with a selectable script or module goal.

| Probe | Raw bytes | gzip | Optimized bytes | Optimized gzip |
|---|---:|---:|---:|---:|
| Empty | 18,409 | 7,630 | 15,355 | 6,884 |
| Oxc 0.165.1 | 740,682 | 252,113 | 588,776 | 250,028 |
| Oxc with semantic checks | 903,464 | 305,335 | 714,801 | 301,938 |
| Boa 0.22.0 | 1,070,060 | 331,884 | 937,997 | 328,448 |

Oxc with semantic checks is the smallest candidate that rejects duplicate lexical declarations and strict with statements. It accepted decorators with accessors, using, await using, deferred imports, import attributes and script HTML comments. Boa rejected the decorator example, deferred import and script HTML comments. Both rejected the sloppy call assignment, which needs separate handling to defer the ReferenceError to execution.

The measurements cover parsing and diagnostics. They exclude Flat JS code generation.
