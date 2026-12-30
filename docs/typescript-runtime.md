# TypeScript runtime

This runtime is written in JavaScript and shares objects and built-ins with the host. It is small, can be stepped one instruction at a time, and can be shipped inside a script together with its bytecode.

**It is not a sandbox.** Scripts reach everything that the global object and the scopes give them. For untrusted code use the [embedding API](embed.md).

- [Running a program](#running-a-program)
- [Replacing functions](#replacing-functions)
- [Modules](#modules)
- [Stepping](#stepping), [debugging](#debugging)
- [Snapshots](#snapshots), [sessions with their own promises](#sessions-with-their-own-promises)
- [Other realms](#other-realms)

## Running a program

### `compileAndRun(source, global?)`

Compiles and runs a script, and returns the value of its last statement. `eval` and `new Function` work.

```js
const { compileAndRun } = require('flat-js-next')

console.log(compileAndRun('[1, 2, 3].map(n => n * 2)')) // [ 2, 4, 6 ]

const global = Object.create(globalThis)
global.price = 21
console.log(compileAndRun('var total = price * 2; total', global)) // 42
console.log(global.total, 'total' in globalThis) // 42 false
```

`global` is the global object of the script, and by default the one of the host. The object from `Object.create(globalThis)` keeps new variables away from the host, but it does not protect the host. If `global` is not the global object of a realm, constructors for errors, `Array`, `NaN`, `Infinity` and `undefined` are added to it if they are missing.

### `run(program, entryPoint, globalThis, …)`

Runs a program from [`compile`](compiler.md#compile).

```js
const { compile, run } = require('flat-js-next')

const [program] = compile('count += 1; count', { evalMode: true })
const scope = { count: 1 }
console.log(run(program, 0, globalThis, [scope]), scope.count) // 2 2
```

| # | Parameter | Default | |
|---|---|---|---|
| 1 | `program` | | From `compile` |
| 2 | `entryPoint` | `0` | Where to start. Always 0 for a script. |
| 3 | `globalThis` | | The global object of the script |
| 4 | `scopes` | `[]` | Objects whose properties are variables of the script, from the outer to the inner one |
| 5 | `self` | `undefined` | |
| 6 | `args` | `[]` | |
| 7 | `compileFunction` | none | Pass `compile` to allow `eval` and `new Function` |
| 8 | `functionRedirects` | none | See [replacing functions](#replacing-functions) |
| 9 | `getDebugFunction` | none | A function that returns the callback for `debugger` statements, which gets the position. Without one, `debugger` is a `debugger` statement of the host. |

The other parameters are internal, and so are `self` and `args` for a script.

- The result is only there if the program was compiled with `evalMode`.
- Errors of the script are thrown as they are, so the host catches the same object.
- Async functions work, with promises of the host.

## Replacing functions

`functionRedirects` is a `WeakMap` from functions of the host to the functions that scripts call instead:

```js
const { compile, run } = require('flat-js-next')

const redirects = new WeakMap([[Math.random, () => 0.5]])
const [program] = compile('Math.random()', { evalMode: true })
console.log(run(program, 0, globalThis, [], undefined, [], compile, redirects)) // 0.5
```

If the replacement is a function that a script made, it runs on the same VM stack as its caller, so a debugger can step into it and pause there. This is how the web debugger replaces `Array.prototype.forEach` and others that call back.

## Modules

`createModuleLoader(host)` returns a loader for one module graph. The host supplies the source and the IDs.

```js
const { createModuleLoader } = require('flat-js-next')

const files = {
    counter: 'export let n = 0; export function inc() { n++ }',
    main: "import { inc, n } from 'counter'; inc(); export { n }",
}
const loader = createModuleLoader({ load: id => files[id] })
loader.import('main').then(namespace => console.log(namespace.n)) // 1
```

| Property of `host` | |
|---|---|
| `compiler` | Optional `{ compile, compileModule }` for scripts, eval and dependencies. For the [native compiler](compiler.md#native-compiler), use `{ compile: nativeCompile(wasm), compileModule: nativeModule(wasm) }` from `flat-js-next/embed/native-compiler`. |
| `load(id, request)` | Returns the source, a [`CompiledModule`](compiler.md#compilemodule), or `{ default: value }` for data of the host such as JSON. It is synchronous, so fetch the files first. |
| `resolve(specifier, referrer, request)` | Returns the ID of a dependency. By default that is the specifier. Modules are cached by ID, so put import attributes that matter into it. |
| `globalThis` | Global object of the modules, by default the one of the host |
| `initializeImportMeta(meta, id)` | Can change `import.meta`, whose `url` is the ID |
| `createExecution(record)` | For debuggers: returns the execution of a module |

| Member of the loader | |
|---|---|
| `import(id)` | Runs a module and its imports once, and returns a promise of its namespace. Top-level `await` works. |
| `link(id)` | Loads and links the graph without running it |
| `runScript(source, id)` | Runs a script that may use `import()`, and returns its result |

`import defer` is supported. `import source` throws an error.

## Stepping

`getExecution` prepares a program without running it, so that the host can step through it. It takes the parameters of `run` in **another order**:

```ts
getExecution(program, entryPoint, globalThis, scopes, invokeData, args, getDebugFunction, compileFunction, functionRedirects)
```

Pass `undefined` for `invokeData` and `args`.

The members of an execution are named by the numbers of the `const enum` `Fields` in `lib/runtime`. TypeScript puts the numbers into your code when it compiles it. **`Fields` does not exist at run time**, so plain JavaScript cannot import it, and the package does not export it. Stepping is therefore for TypeScript code in this repository. The numbers may change in any version.

```ts
import { compile } from './lib/compiler'
import { Fields, getExecution } from './lib/runtime'

const [program] = compile('let sum = 0; for (let i = 1; i <= 3; i++) sum += i; sum', { evalMode: true })
const execution = getExecution(program, 0, globalThis)

let result = execution[Fields.step]()
while (!result[Fields.done]) result = execution[Fields.step]()
console.log(result[Fields.evalResult]) // 6
```

| Member of the execution | |
|---|---|
| `[Fields.step]()` | Runs one instruction |
| `[Fields.ptr]` | Position of the next instruction. Look it up in [`sourceMap`](compiler.md#debug-information). |
| `[Fields.stack]` | The frames |
| `[Fields.scopes]` | The scopes of the current frame, from the outer to the inner one |
| `[Fields.pushValue](value)` | Goes on after an `await` with this value |
| `[Fields.setPendingThrow](error)` | Goes on after an `await` by throwing this error |

| Result of a step | |
|---|---|
| `[Fields.done]` is `true` | It is over. The completion value is in `[Fields.evalResult]`. |
| `[Fields.await]` is `true` | It waits for the promise or value in `[Fields.value]` |
| `[Fields.yield]` is `true` | A generator gave the value in `[Fields.value]` |
| none of them | Go on |

If the script throws an error that it does not catch, `step` throws it.

### Debugging

**Repository only**, from `lib/runtime`. Compile with `{ range: true }`, so that the names of variables are there.

| Function | |
|---|---|
| `getScopeDebugEntries(scope, names?)` | The variables of a scope as `[name, value, isError]`. `isError` is `true` for a variable that has no value yet; the value is a message then. |
| `getScopeDebugPtr(scope)` | Position of the instruction that opened the scope, the key for `scopeDebugMap` |
| `frameCompileOptions(scopes)` | Options for `compile`, so that code can run in the scopes of a paused frame, with its `super`, `new.target` and private names |
| `materializeScopeStaticBindings(scope)` | Makes variables that are found by position visible as properties. Returns a function that undoes it. |
| `isRuntimeInternalKey(key)` | Whether a property of a scope belongs to the runtime and should be hidden |

`debugger` statements call what `getDebugFunction` returns. The callback only tells the host, which then stops calling `step`:

```ts
import { compile } from './lib/compiler'
import { Fields, frameCompileOptions, getExecution, run } from './lib/runtime'

let isPaused = false
const [program] = compile('function add(a, b) { debugger; return a + b } add(1, 2)', { evalMode: true, range: true })
const execution = getExecution(program, 0, globalThis, [], undefined, [], () => () => { isPaused = true })
while (!isPaused) execution[Fields.step]()

const scopes = execution[Fields.scopes]
const [watch] = compile('a * 10 + b', { ...frameCompileOptions(scopes), range: true })
console.log(run(watch, 0, globalThis, [...scopes])) // 12
```

`web/` has complete debuggers for both VMs.

## Snapshots

**Repository only**, from `lib/serialization`. A paused execution can be saved as text and go on later:

```ts
import { compile } from './lib/compiler'
import { Fields, getExecution } from './lib/runtime'
import { createHostRegistry, parseExecutionSnapshot, restoreExecution, serializeExecutionSnapshot, snapshotExecution } from './lib/serialization'

const hostRegistry = createHostRegistry({ global: globalThis })
const [program] = compile('let list = [1, 2]; debugger; list.length + list[1]', { evalMode: true })
let isPaused = false
const execution = getExecution(program, 0, globalThis, [], undefined, [], () => () => { isPaused = true })
while (!isPaused) execution[Fields.step]()

const text = serializeExecutionSnapshot(snapshotExecution(execution, { hostRegistry }))

const copy = restoreExecution(parseExecutionSnapshot(text), { hostRegistry, compileFunction: compile })
let result = copy[Fields.step]()
while (!result[Fields.done]) result = copy[Fields.step]()
console.log(result[Fields.evalResult]) // 4
```

- Objects of the host cannot be saved. `createHostRegistry({ id: value })` gives them names, and restoring needs a registry with the same names. Changed properties of registered objects are saved with them.
- Everything else that belongs to the host throws an `UnsupportedSerializationError`, with `reason` and `path`. So does a finished execution.
- Objects that host functions such as `JSON.parse` make belong to the host too. Run the script with the redirects from `createSerializableHostObjectRedirects({ globalThis })` to allow the common ones. `createCheckpointableAdmission` checks values early.
- Pending native promises cannot be saved. Use a [session with its own promises](#sessions-with-their-own-promises).
- [`plan/vm-state-serialization-plan.md`](../plan/vm-state-serialization-plan.md) lists the supported states.

`createSnapshotHistory()` starts a tree of checkpoints for undo and branches. `appendExecutionSnapshotCheckpoint(history, execution, options, { label })` returns a new history with one more, `restoreExecutionCheckpoint(history, id, options)` goes back to one, `applySnapshotHistoryRetentionPolicy(history, { maxCheckpoints })` drops old ones without a label, and `serializeSnapshotHistory` and `parseSnapshotHistory` convert it from and to text.

`snapshotModules(loader)` and `restoreModules(snapshot, host)` save and restore linked or evaluated modules of one loader. Pending evaluations, failed modules and data of the host raise an `UnsupportedSerializationError`.

### Sessions with their own promises

**Repository only**, from `lib/serialization`. `createVmAsyncSession`, which returns a `VmAsyncSession`, runs a script with promises, jobs and timers of the VM, which the host drives. So a pause between two of them can be saved.

```js
const { compile } = require('./lib/compiler')
const { createVmAsyncSession } = require('./lib/serialization')

const log = []
const [program] = compile("vmSleep(10, 'later').then(log); log('now')", { range: true })
const session = createVmAsyncSession(program, {
    globalThis: Object.create(globalThis),
    scopes: [{ __proto__: null, log: text => { log.push(text) } }],
    compileFunction: compile,
})
session.runUntilIdleOrPause()
session.advanceTime(10)
session.runUntilIdleOrPause()
console.log(log) // [ 'now', 'later' ]
```

| Member | |
|---|---|
| `runUntilIdleOrPause()` | Runs until nothing is left or a `debugger` statement. Returns `{ paused, mainDone, queuedJobs, pendingTimers }`. |
| `resume()` | Goes on after a pause |
| `advanceTime(ticks)` | Moves the clock and settles timers that are due. Their jobs run with the next `runUntilIdleOrPause()`. |
| `paused`, `pausedPtr`, `pausedExecution` | Where it is paused. The option `onPause` gets the same. |

The session puts its own `Promise` and `vmSleep(ticks, value)` on the global object. Thenables of the host are refused, unless `hostPromisePolicy` says otherwise. `snapshotVmAsyncSession`, `serializeVmAsyncSessionSnapshot`, `parseVmAsyncSessionSnapshot`, `restoreVmAsyncSession`, `appendVmAsyncSessionSnapshotCheckpoint` and `restoreVmAsyncSessionCheckpoint` work like the functions for an execution.

## Other realms

### Async functions

The runtime uses native `await` to keep the timing of promises, without calls of `Promise.prototype.then` that a script could see. In the realm of the host this needs nothing. For another realm, such as a Node.js context, register the helper there before the first script runs, so that async functions get the prototype and promises of that realm:

```js
const vm = require('node:vm')
const { nativeAwait, registerRealmAwait } = require('./lib/runtime') // repository only

const context = vm.createContext(vm.constants.DONT_CONTEXTIFY)
registerRealmAwait(context, vm.runInContext('(' + nativeAwait.toString() + ')', context))
```

### Limitation

The runtime creates some function wrappers in the realm of the host and sets their prototype to `Function.prototype` of the other realm. Their internal `[[Realm]]` remains the one of the host, even when `fn instanceof context.Function` is true.

For example, on V8 a native stack overflow can throw a `RangeError` of the host before the body of the wrapper starts. The runtime converts some errors that its loop catches, but a caller in the host can still receive the original one. Stack overflow behavior differs between engines.
