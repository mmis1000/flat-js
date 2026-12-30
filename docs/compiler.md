# Compiler

The compiler turns JavaScript into flat bytecode. Both VMs run the same bytecode, but take it in different forms:

| Function | Result | For |
|---|---|---|
| [`compile`](#compile) | `[program, debugInfo]` | scripts in the TypeScript runtime |
| [`compileModule`](#compilemodule) | `CompiledModule` | modules in the TypeScript runtime |
| [`compiler`](#the-compiler-of-the-embedding-api) | `Bytecode` | the Rust VM |
| [`createNativeCompiler`](#native-compiler) | `Bytecode`, synchronously | the Rust VM with a WebAssembly compiler |
| [`createWorkerCompiler`](#createworkercompiler) | `Bytecode`, in a promise | the Rust VM, for untrusted source |
| [CLI](#cli) | a file | the TypeScript runtime, in a build |

If you only call `session.evaluate(source)`, you need none of them, because a session compiles source itself.

## Native compiler

Pass a compiled WebAssembly module to `createNativeCompiler` and use the resulting synchronous compiler in `createSession` or `restoreSession`. The default session still uses the TypeScript compiler. A native session can run without loading TypeScript or Acorn.

```js
const { readFileSync } = require('node:fs')
const { createSession, createNativeCompiler } = require('flat-js-next/embed')
const bytes = readFileSync(require.resolve('flat-js-next/wasm/compiler'))
const compiler = createNativeCompiler(new WebAssembly.Module(bytes))
const session = createSession({ compiler })
try {
    console.log(session.evaluateSync('let x = 41; eval("x + 1")')) // 42
} finally {
    session.close()
}
```

For a browser bundle, import `Session` from `flat-js-next/embed/runtime` and `createNativeCompiler` from `flat-js-next/embed/native-compiler`. Serve the VM and compiler files with the `application/wasm` media type. The two imports keep the default parser out of the bundle.

```ts
import { Session } from 'flat-js-next/embed/runtime'
import { createNativeCompiler } from 'flat-js-next/embed/native-compiler'

async function main() {
    const wasm = await WebAssembly.compileStreaming(fetch('/core-rust-linear.wasm'))
    const compiler = createNativeCompiler(await WebAssembly.compileStreaming(fetch('/flat-js-compiler.wasm')))
    const session = new Session({ wasm, compiler })
    try {
        console.log(session.evaluateSync('6 * 7')) // 42
    } finally {
        session.close()
    }
}
main()
```

In a checkout, `npm run build:rust-compiler` builds the full binary. Adding `-- --slim` also builds a script-only binary. The [Rust compiler guide](../crates/flat-js-compiler/README.md) lists feature flags and the native CLI.

To link the compiler into one VM, run `npm run build:rust-vm -- --compiler`. Supply the compiled `lib/wasm-lab/core-rust-compiler.wasm` as `wasm` and set `compileInVm: true`. The linked compiler takes precedence over `compiler` and handles guest eval requests internally. `allowEval: false` disables guest code generation.

Temporary allocations in the linked compiler count toward the session’s `memoryBytes` limit. The compiler releases the input before packing the result. The adapter releases the result before returning or reporting a syntax error.

Native compilation is synchronous. The session checks source length. A worker compiler supports independent cancellation and time limits. Native syntax errors expose one-based `line` and `column` fields. Their wording can differ from the default compiler.

## Which source it accepts

- Current JavaScript, with decorators, auto-accessors, `using` and `await using`. Nothing is lowered to older syntax.
- Invalid source throws a `SyntaxError`. Its message has the line and column, both counted from 1, and usually the code and text of a TypeScript diagnostic.
- Scripts and modules are different: `import` and `export` declarations need the module functions.
- Scripts can only use `await` in async functions. At the top level it needs a module.
- **TypeScript is not supported.** Scripts are parsed with the TypeScript parser, so some type annotations are ignored instead of refused. Others fail, and so do `interface` and `enum`. Remove types before you compile.

## `compile`

```ts
import { compile } from 'flat-js-next'

function compile(source: string, options?: CompileOptions): [program: number[], debugInfo: DebugInfo]
```

```js
const { compile, run } = require('flat-js-next')

const [program] = compile('price * 2', { evalMode: true })
console.log(run(program, 0, globalThis, [{ price: 21 }])) // 42
```

| Option | Default | Effect |
|---|---|---|
| `evalMode` | `false` | Keep the completion value, which is the value of the last statement. Without it `run` returns `undefined`. |
| `range` | `false` | Fill `sourceMap`, `internals` and `scopeDebugMap` of the debug information, and keep variable names. |
| `withStrict` | `false` | Compile as strict mode code, even without `'use strict'`. |
| `preserveRuntimeBindingNames` | `false` | Keep the names of variables that are found by position. `range` does so too. |
| `debug` | `false` | Keep variable names and fill `scopeDebugMap`. |

For code that runs inside of a function, as direct `eval` does, these options say what the place allows. A debugger gets all of them from [`frameCompileOptions`](typescript-runtime.md#debugging).

| Option | Allows |
|---|---|
| `runtimeEval` | Declare variables as direct `eval` does |
| `allowDirectEvalNewTarget` | `new.target` |
| `allowDirectEvalSuperProperty` | `super.x` |
| `allowDirectEvalSuperCall` | `super()` |
| `hasPrivateName(name)` | Private names, such as `#count`, for which it returns `true` |
| `inClassInitializer` | Set it in a field initializer, where `arguments` is an error |

The other options of the type are internal.

### Debug information

| Property | Contents |
|---|---|
| `codeLength` | Number of words that are code. The constants follow. |
| `sourceMap` | For each word of the code `[startLine, startColumn, endLine, endColumn]`, counted from 0. Empty without `range`. |
| `internals` | For each word whether it belongs to an instruction that a stepping debugger should skip. Empty without `range`. |
| `scopeDebugMap` | Variable names of the scopes, by the position of the instruction that opens them. |

```js
const { compile } = require('flat-js-next')

const [, info] = compile('let a = 1\na + 1', { range: true })
console.log(info.sourceMap.length === info.codeLength) // true
```

### Storing the program

A program is a list of 32-bit integers, so an `Int32Array` holds it and `run` accepts one:

```js
const { compile, run } = require('flat-js-next')

const bytes = new Uint8Array(Int32Array.from(compile('6 * 7', { evalMode: true })[0]).buffer)
console.log(run(new Int32Array(bytes.buffer), 0, globalThis)) // 42
```

For TypeScript the parameter of `run` is `number[]`, so an `Int32Array` needs a cast there. The [CLI](#cli) writes the same words with `--bin`.

### Used instructions

**Repository only.** `collectUsedOpcodes(program, debugInfo.codeLength)` from `lib/compiler` returns the numbers of the instructions that a program uses. The CLI removes the others from the runtime with `--strip-runtime`.

## `compileModule`

```ts
import { compileModule } from 'flat-js-next'

function compileModule(source: string, options?: { range?: boolean }): CompiledModule
```

```js
const { compileModule } = require('flat-js-next')

const compiled = compileModule("import { a } from './a.js'; export const b = a + 1")
console.log(compiled.requests.map(request => request.specifier)) // [ './a.js' ]
console.log([...compiled.exports.keys()]) // [ 'b' ]
```

| Property | Contents |
|---|---|
| `source`, `program` | The source, and the bytecode |
| `requests` | Imported modules, each with `specifier`, `attributes` and `phase`: `'evaluation'`, `'defer'` or `'source'` |
| `imports` | Map of local names to `{ request, name }`. The `name` is `null` for the namespace. |
| `exports` | Map of exported names to a local name, or to `{ request, name }` for a re-export |
| `stars` | The requests of `export * from` |
| `hasAwait` | Whether it uses top-level `await` |
| `bodyOffset` | Where the body starts, after functions and variables are set up |
| `debugInfo` | As for `compile`, only with `range` |

The [module loader](typescript-runtime.md#modules) takes such an object instead of source.

## The compiler of the embedding API

`compiler` from `flat-js-next/embed` makes the `Bytecode` that [sessions](embed.md) run.

```ts
interface Compiler {
    script(source: string, name: string): Bytecode | Promise<Bytecode>
    module(source: string, url: string): Bytecode | Promise<Bytecode>
    eval(source: string, context: EvalContext): Bytecode | Promise<Bytecode>
}
```

- `name` and `url` appear in error stacks.
- `eval` is for `eval` and `new Function` of scripts, and only sessions call it.
- To put a cache or a server in between, pass an object with these three functions as the option `compiler` of a session. If one of them returns a promise, `evaluateSync` does not work for what it compiles.

`Bytecode` is a plain object with `name`, `words`, `source` for `Function.prototype.toString`, `spans`, `lines` for error stacks, and `module` for modules. Treat its contents as internal.

### Compile ahead of time

`serializeBytecode` turns bytecode into bytes, and `deserializeBytecode` turns them back. A session that only runs bytecode does not need TypeScript:

```js
// In the build
const { compiler, serializeBytecode } = require('flat-js-next/embed')
const bytes = serializeBytecode(compiler.script('[1, 2, 3].map(x => x * x)', 'squares.js'))

// Later, without the compiler
const { Session, deserializeBytecode } = require('flat-js-next/embed/runtime')
const { loadWasm } = require('flat-js-next/embed')
const session = new Session({ wasm: loadWasm() })
console.log(session.evaluateSync(deserializeBytecode(bytes))) // [ 1, 4, 9 ]
session.close()
```

`loadWasm` is only there to keep the example short, because it is in the entry point that loads TypeScript. An application gets the file [on its own](embed.md#browsers).

- Such a session has no `eval` and no `new Function`. For modules, the `load` function has to return bytecode too.
- The bytes contain the source text. `deserializeBytecode` throws an error for another format, but it cannot tell every difference between versions. Store the version of the package with the bytes.

## `createWorkerCompiler`

The compiler runs in the host, outside the limits of the session. For untrusted source, let a worker thread do it. It exists in Node.js only.

```js
const { createSession, createWorkerCompiler } = require('flat-js-next/embed')

const compiler = createWorkerCompiler({ timeoutMs: 5000, memoryMb: 256 })
const session = createSession({ compiler, allowEval: false })
session.evaluate('6 * 7').then(result => {
    console.log(result) // 42
    session.close()
    compiler.close()
})
```

| Option | Default | |
|---|---|---|
| `timeoutMs` | 5,000 | Time for one source text |
| `memoryMb` | 256 | Heap of the worker |
| `entry` | in the package | Path of `lib/embed/worker-entry.js`, if you bundle the package |

- It compiles one text at a time, so sessions that share it wait for each other.
- When a limit is exceeded, the promise fails with a `RangeError`, and the next text gets a new worker.
- `close()` stops the worker and fails what is waiting. An idle worker does not keep the process alive.

## CLI

**Repository only.** It makes files for the TypeScript runtime.

```sh
node ./lib/cli.js [flags] <input-file> > <output-file>
```

| Flag | Description |
|---|---|
| *(none)* | Write a self-contained, minified script with the runtime and the bytecode. |
| `--strip-runtime` | Remove instructions that the program does not use from that runtime. |
| `--merge-opcodes-from <file>` | With `--strip-runtime`: keep the instructions of another input file too. It can be repeated. |
| `--json` | Write `{ "p": "<base64>" }` instead. |
| `--bin` | Write the program as little-endian `Int32` words. |
| `--gzip` | With `--bin`: compress it with gzip. |
| `--pretty` | Do not minify the input or the output. |
| `--debug` | Format the output, and print the minified input to stderr. |

Flags come before the file. The input is minified first, which fails if nothing is left of it, as for a file that only contains `1 + 1`. `--pretty` avoids that.

```sh
node ./lib/cli.js ./src/__tests__/fixures/loader.js > ./example/loader.js
node ./lib/cli.js --bin --gzip ./src/__tests__/fixures/bad-code.js > ./example/bad-code.bin.gz
```

A stripped runtime can only run other programs if their instructions were kept with `--merge-opcodes-from`. `npm run build-example` shows this: its loader fetches two more programs.
