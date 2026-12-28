# Flat JS documentation

| Page | What it covers |
|---|---|
| [Compiler](compiler.md) | Turn source into bytecode: `compile`, `compileModule`, the compiler of the embedding API, worker compilers, stored bytecode, the CLI |
| [Embedding API](embed.md) | Run scripts in the Rust VM: sessions, host functions, limits, modules, snapshots |
| [Rust VM performance](rust-vm-performance.md) | How optimizations interact with stepping and snapshots, how to reproduce performance measurements |
| [TypeScript runtime](typescript-runtime.md) | Run bytecode with the objects of the host: `run`, stepping, module loader, snapshots |

## Which runtime

| | Rust VM | TypeScript runtime |
|---|---|---|
| Entry point | `flat-js-next/embed` | `flat-js-next` |
| Untrusted code | yes, with [limits](embed.md#limits) | **no**, it is not a sandbox |
| Objects of the host | values are copied, and the host adds functions | shared directly |
| Built-ins | its own | those of the host |
| Snapshots | the whole session | only from the repository, for [supported states](typescript-runtime.md#snapshots) |
| Needs | WebAssembly | only JavaScript |

## Entry points

| Import | Contents | Loads TypeScript |
|---|---|---|
| `flat-js-next` | `compile`, `compileModule`, `run`, `getExecution`, `compileAndRun`, `createModuleLoader`, `ModuleLoader` | yes |
| `flat-js-next/embed` in Node.js | `createSession`, `restoreSession`, `Session`, `SessionError`, `GuestError`, `compiler`, `createWorkerCompiler`, `loadWasm`, `serializeBytecode`, `deserializeBytecode` | yes |
| `flat-js-next/embed` elsewhere | the same without `createWorkerCompiler` and `loadWasm`; the option `wasm` is required | yes |
| `flat-js-next/embed/runtime` | `Session`, `SessionError`, `GuestError`, `serializeBytecode`, `deserializeBytecode` | no |
| `flat-js-next/wasm` | the file of the Rust VM | |

The package is CommonJS with TypeScript declarations. Anything else is internal. In a checkout, `lib/compiler`, `lib/runtime` and `lib/serialization` have more functions for debuggers and snapshots, which these pages mark as **repository only**.

## Bytecode and versions

Bytecode belongs to the version of the package that made it, and neither VM verifies it. Compile again after an update, and never run bytecode from someone you do not trust.

## Examples

`src/__tests__/docs.test.ts` runs the examples of these pages and compares what they print with the comments behind `console.log`. Run it after changing one:

```sh
npx jest docs.test
```
