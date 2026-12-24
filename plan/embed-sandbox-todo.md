# Embedding and sandbox to-do

Goal: `flat-js` on the Rust VM can be installed as a library and can run untrusted scripts.
The public API is `src/embed`. `src/rust-vm.ts` stays as the thin wrapper that tests and tools use.

## Sandbox

- [x] **Interruption.** Native work (regular expressions, BigInt, long strings and arrays) counts towards
  the step budget. One operation that exceeds its own limit ends the session.
- [x] **Time limit** per run, checked between short steps.
- [x] **Memory limit** per session. Buffers that do not fit throw `RangeError`, everything else ends the session.
- [x] **Call depth limit** that throws a catchable `RangeError`.
- [x] **Isolation.** Every session has a WebAssembly instance of its own, so a crash cannot reach another one.
  A crashed session reports it and refuses further work.
- [x] **Deep nesting** in regular expressions, JSON, `flat()` and bound functions throws instead of crashing.
- [x] **Snapshots** are an image of the VM's memory, so they are complete (promises, generators, pending calls).
  Damaged ones and those of another build are refused.
- [x] **Compiling** can happen elsewhere: a source length limit, an `eval` switch, bytecode that can be built
  ahead of time, and a worker with time and memory limits.

## Embedding

- [x] **Several scripts per session.** A later script must not overwrite the bytecode of an earlier one.
- [x] **Host functions**, declared as sync or deferred: `injectHostFunction(name, { deferred })`,
  `onHostCall`, `resolveHostCall`, `rejectHostCall`.
- [x] **Values** in both directions: `undefined`, BigInt, `Date`, `Map`, `Set`, bytes, errors, plain data.
- [x] **Host errors** can be caught by the script.
- [x] **Async**: promise callbacks run, `eval` works inside them, unhandled rejections are reported, and the
  host can see how many deferred calls are pending.
- [x] **Host functions after a restore** are matched by name, and pending calls are listed again.
- [x] **Errors** carry a stack with function names and source positions.
- [x] **Modules**, static and dynamic, with a loader supplied by the host.
- [x] **Globals**: `console`, timers, `queueMicrotask`, `structuredClone`, `URL`, `URLSearchParams`,
  `TextEncoder`, `TextDecoder`, `atob`, `btoa`.
- [x] **Package**: working entry points and types, a browser build that does not need `node:fs`, and a runtime
  entry point that does not load TypeScript.

## Left to the embedder

`fetch`, `crypto` and file access are capabilities, so the embedder adds them as host functions.
