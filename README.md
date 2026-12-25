# Flat JS

JavaScript bytecode compiler and interpreter: it compiles JS source to a flat opcode stream and runs it with the bundled opcode runtime. The public API is re-exported from `src/index.ts`, with compiler and runtime modules split under `src/compiler/` and `src/runtime/`.

---

## Motivation

1. Learn how JavaScript is implemented end to end.
2. Run user code without relying on host `eval` where that matters (e.g. CSP).
3. Optionally ship bytecode + tiny runtime instead of full source.
4. Experiment with debuggers: stepping, source maps, and a browser UI.

![Example debugger](./example.png)

---

## Repository layout

| Path | Role |
|------|------|
| `src/` | Compiler, opcode runtime, CLI entrypoint, and Jest tests (`npm run build` writes `lib/`). |
| `src/embed/` | Embedding API for the Rust VM. |
| `crates/` | The Rust VM, and the regular expression engine with a work budget added. |
| `web/` | Vue 3 app: Monaco editor, debugger UI, optional **robot arena** (`web/game/sim.ts`, `web/components/game-canvas.vue`). |
| `plan/` | Design notes, Test262 scan summaries, and VM state-serialization planning. |
| `scripts/` | Build/test helpers, including runtime inline assembly and Test262 preprocessing. |
| `example/` | Generated browser loader and bytecode examples from `npm run build-example`. |

Public API (`src/index.ts`): `compile`, `run`, `getExecution`, and `compileAndRun`. Runtime helpers in `src/runtime.ts` also export `Fields`, `FrameType`, debug-scope helpers, and runtime types. `run` / `getExecution` accept optional debug callback, compile, and function-redirect hooks so nested evaluation (e.g. REPL or polyfills) uses the same custom `debugger` / pause path as the main execution.

---

## Current status

**Test262 language suite — 44,342 of 44,354 scenarios passed (99.97%).**

The December 16, 2026 run covered 23,646 files. Twelve comment and regular expression stress scenarios exceeded the ten-second limit. There were **no other failures and no skips**. See the [scan details](plan/test262-language-fix-tracker.md#language-scan-on-2026-12-16).

| Focused Test262 suite | Scenarios passed | Files |
|---|---:|---:|
| Modules and imports | 2,574 / 2,574 | 1,723 |
| Class elements and static initialization | 5,955 / 5,955 | 2,991 |
| Resource management | 358 / 358 | 185 |
| Decorator syntax | 34 / 34 | 20 |

- The web app includes the Monaco debugger plus the robot arena simulation, deterministic browser `Math.random`, and VM-compiled host polyfills for callback-heavy array methods.
- Optional execution and module snapshots are available through `lib/serialization`. See `plan/vm-state-serialization-plan.md` for supported states.

---

## Setup

```sh
npm install
npm run build:tsc    # type-check/compile src TypeScript
npm run build        # assemble bundled runtime + compile TypeScript to lib/
npm run build:compiler-bundle
npm run check:selfhost-compiler
npm run watch        # compile TypeScript in watch mode
```

---

## Self-host compiler bundle

`npm run build:compiler-bundle` first runs the normal TypeScript build so `const enum` values are inlined by `tsc`, then webpack bundles `lib/compiler.js` and the full `typescript` package into `lib/compiler-with-typescript.cjs`. The bundle target is Node CJS: TypeScript is included in the output file, while Node built-ins such as `fs`, `path`, and `os` still come from the host.

`npm run check:selfhost-compiler` builds that bundle, requires it natively, compiles the bundled compiler with Flat JS, runs the compiled bundle inside the VM, and calls the VM-exported `compile('1+1', { evalMode: true })`.

---

## ECMAScript modules

After `npm run build`, create one loader per module graph. The host supplies source and canonical IDs. In this example each specifier already matches an ID.

```js
const { createModuleLoader } = require('./lib')
const files = {
    counter: 'export let n = 0; export function inc() { n++ }',
    main: "import { inc, n } from 'counter'; inc(); export { n }"
}
const loader = createModuleLoader({ load: id => files[id] })
loader.import('main').then(ns => console.log(ns.n)) // 1
```

- `compileModule(source)` parses the Module goal and returns VM bytecode, dependency requests and binding metadata. `compile` and `compileAndRun` remain script entry points.
- `resolve(specifier, referrer, request)` returns the cache key for a dependency. Include any distinguishing attributes in that key. The default uses the literal specifier. The synchronous `load(id, request)` hook can return source, a compiled module, or `{ default: value }` for host data such as JSON.
- `loader.link(id)` initializes the graph through declaration instantiation. `loader.import(id)` evaluates it once and returns a promise for the namespace. Top-level await suspends the VM through its existing await and resume operations. The host realm supplies promises.
- `loader.runScript(source, id)` enables dynamic import in a script. `initializeImportMeta(meta, id)` can customize the per-module metadata object. Its default URL is the module ID.
- `snapshotModules(loader)` and `restoreModules(snapshot, host)` from `lib/serialization` preserve linked or evaluated source modules in one graph. The host supplies the global object on restore. Pending evaluations, failed modules, host data modules and unsupported VM state raise `UnsupportedSerializationError`.

Run `node --js-immutable-arraybuffer scripts/test262-modules.js` on Node 26 after building to include the five byte-import cases. Hosts without immutable buffers report these separately. To target a directory, use `node scripts/test262-modules.js test/language/module-code`.

## Embedding and sandboxing

`flat-js-next/embed` runs scripts in the Rust VM. Each session is a WebAssembly instance of its own, and the VM has no access to the host except through what you add. Build it with `npm run build` and `npm run build:rust-vm`.

```js
const { createSession } = require('flat-js-next/embed')

const session = createSession({
  globals: true, // or some of 'console', 'timers', 'queueMicrotask', 'structuredClone', 'encoding', 'url'
  limits: { timeMs: 1000, memoryBytes: 64 * 1024 * 1024 },
})
await session.evaluate('Promise.resolve(6 * 7)') // 42
session.evaluateSync('[1, 2].map(x => x * 2)') // [2, 4]
session.close()
```

Values are copied in both directions: plain objects, arrays, `Date`, `RegExp`, `Map`, `Set`, buffers, errors, BigInt and all other primitives except symbols. Errors that the script throws arrive as `GuestError` with the script's own stack.

### Host functions

```js
session.injectHostFunction('random') // the script waits for the answer
session.injectHostFunction('sleep', { deferred: true }) // the script gets a promise and goes on

session.onHostCall(({ name, args, callId }) => {
  if (name === 'random') session.resolveHostCall(callId, Math.random())
  if (name === 'sleep') setTimeout(() => session.resolveHostCall(callId), args[0])
})

// They are globals named host__<name>. Take them away before untrusted code runs.
session.evaluateSync(`(() => {
  const sleep = globalThis.host__sleep
  delete globalThis.host__sleep
  globalThis.sleep = ms => sleep(Number(ms))
})()`)
```

A sync call may also be answered later: the script stays paused until then, and what `evaluate` starts waits behind it. `rejectHostCall(callId, error)` throws the error in the script. `session.pendingHostCalls` lists the calls without an answer, and `await session.idle()` waits until nothing is pending. Arguments come from the script, so check them. Setup code should also keep the built-ins it uses in local constants, because later scripts can replace them. `fetch`, `crypto` and files are left to you.

### Private state and arguments

```js
session.evaluateSync(`(() => {
  const { apply } = Reflect
  const handlers = { __proto__: null }
  let count = 0
  __host__.trigger = args => {
    for (let i = 0; i < count; i++) apply(handlers[i], undefined, args)
  }
  globalThis.onEvent = handler => { handlers[count++] = handler }
})()`, { privileged: true })

session.evaluateSync('onEvent(e => { /* untrusted */ })')
session.evaluateSync('__host__.trigger(__args__)', { privileged: true, args: [{ type: 'click' }] })
```

`args` passes values to a script, which sees them as the array `__args__`. With `privileged` it also sees `__host__`, one object that all privileged scripts of the session share. Both are constants of that script, not globals, so other scripts, `eval` and `new Function` cannot reach them. Never set `privileged` for untrusted code, and do not hand `__host__` to a guest function. Variables that a privileged script declares at its top level are still global, so wrap it in a function.

The example is careful because the guest can change built-ins: `push`, array iterators or a setter on `Array.prototype` would reveal a normal array, and `handlers[i]()` would pass `handlers` as `this`. `handler(...args)` is not safe either, because the spread calls `Array.prototype[Symbol.iterator]`. A rest parameter such as `(...args) => {}` does not.

`__host__.markHTMLDDA(object)` makes an object, function or proxy behave like `document.all` in browsers: `typeof` says `'undefined'`, it is falsy, and it equals `null` and `undefined` with `==`. Everything else still sees an object. The mark cannot be removed, and the host receives such an object as `undefined`.

### Calling the script from a host call

While a script waits for a sync host call, `evaluateSync` can run other code in the session, also from `onHostCall`. So the host can call a function of the script before it answers:

```js
session.injectHostFunction('sort')
session.onHostCall(({ callId, args: [list] }) => {
  const compare = (a, b) => session.evaluateSync('compare(...__args__)', { args: [a, b] })
  session.resolveHostCall(callId, list.sort(compare))
})
session.evaluateSync('globalThis.compare = (a, b) => b - a; host__sort([1, 3, 2])') // [3, 2, 1]
```

- Promise jobs wait until the outer script is done, as they do in a callback in JavaScript. So no promise settles inside, and `evaluateSync` throws if the result is a promise.
- Sync host calls of the inner code must be answered before `onHostCall` returns, and the inner calls before the outer ones.
- The outer script and the inner code share `timeMs` and `callDepth`, and calls can nest 64 deep.

### Proxies that stand for host objects

`__host__.createUncheckedProxy(target, handler)` creates a proxy whose traps may contradict `target`. A normal proxy cannot report a non-configurable property or a non-extensible object unless its target has the same properties, so one that stands for a frozen host object needs a copy of the whole property list. An unchecked proxy does not, and can fetch what the script asks for:

```js
session.injectHostFunction('read')
session.evaluateSync(`(() => {
  const read = globalThis.host__read
  delete globalThis.host__read
  const no = () => false
  const own = (target, key) => {
    const found = typeof key === 'string' ? read(target.id, key) : undefined // [value], or undefined
    return found && { value: found[0], writable: false, enumerable: true, configurable: false }
  }
  const handler = {
    __proto__: null,
    get: (target, key) => own(target, key)?.value,
    has: (target, key) => own(target, key) !== undefined,
    getOwnPropertyDescriptor: own,
    ownKeys: target => read(target.id),
    isExtensible: no, preventExtensions: () => true,
    set: no, defineProperty: no, deleteProperty: no, setPrototypeOf: no,
  }
  // The scripts never see the target, so it can hold the data of the proxy
  globalThis.settings = __host__.createUncheckedProxy({ __proto__: null, id: 1 }, handler)
})()`, { privileged: true })

const objects = { 1: Object.freeze({ theme: 'dark', size: 12 }) }
session.onHostCall(({ callId, args: [id, key] }) => {
  const object = objects[id]
  session.resolveHostCall(callId, key === undefined ? Object.keys(object) : Object.hasOwn(object, key) ? [object[key]] : undefined)
})
session.evaluateSync('[settings.size, Object.isFrozen(settings)]') // [12, true]
```

- Only the comparison with the target is skipped. The results still need the right type: `ownKeys` must give strings and symbols without duplicates, `getOwnPropertyDescriptor` a valid descriptor or `undefined`, `getPrototypeOf` an object or `null`, and `construct` an object.
- It is a property of the new proxy, and nothing else changes. `new Proxy` and existing proxies are checked as always. A missing trap uses the target, `Array.isArray` looks at the target, and only a proxy of a function can be called.
- Scripts can no longer rely on a frozen object staying the same if your traps change their answers, so return the same value for the same property every time.
- Every trap above is a call to the host. Keep the answers for objects that cannot change.
- To give the same host object the same proxy again, keep its proxies in `WeakRef`s, and let a `FinalizationRegistry` tell the host when it can forget an object. Both follow the garbage collector, which runs after enough allocations and not at a set time. The callbacks run after the promise jobs of a script.

### Limits

| Limit | Default | When exceeded |
|---|---|---|
| `timeMs`, for each script, module or callback | none | the session ends |
| `memoryBytes` | 256 MB | the session ends; large buffers throw a `RangeError` first |
| `operationUnits`, native work of one operation such as a regular expression match | 4e8, about a second | the session ends |
| `callDepth` | 10,000 | `RangeError` in the script |
| `sourceLength`, `messageBytes`, `pending` | 5,000,000, 16 MB, 10,000 | an error |

Set `timeMs` for untrusted code. `evaluate` gives the host's event loop a turn about every 10 ms, while `evaluateSync` blocks. A session that ended fails with a `SessionError`, whose `code` is `time`, `memory`, `work`, `crash` or `closed`. Other sessions are not affected.

A script is removed from memory once nothing it created is in use. Modules stay until the session closes, because later code can import them.

The compiler runs in the host, outside these limits. For untrusted source, let a worker thread do it, with limits of its own. `evaluateSync` cannot be used then:

```js
const compiler = createWorkerCompiler({ timeoutMs: 5000, memoryMb: 256 }) // share it between sessions
const session = createSession({ compiler, allowEval: false })
```

### Modules

```js
const session = createSession({ modules: { load: url => readModule(url) } }) // source text, or a promise of it
await session.evaluateModule('import { a } from "./a.js"', { url: 'app:/main.js' })
```

`modules.resolve(specifier, referrer)` replaces the default URL resolution. Imports `with { type: 'json' }` and `'text'` need the text of the file from `load`, and `'bytes'` needs a `Uint8Array`.

### Snapshots

```js
const image = session.snapshot()
const copy = restoreSession(image, options)
copy.pendingHostCalls // answer these; the evaluations that waited for them are in copy.unfinished
```

A snapshot holds everything, including paused scripts, promises, timers and modules. Pass the same options again. Damaged snapshots are refused, but the check is not a signature: only restore snapshots from a source you trust. They work only with the same build of the VM.

### Browsers and bytecode

Outside Node.js, pass the VM yourself: `createSession({ wasm: await WebAssembly.compileStreaming(fetch(url)) })`, where the file is `flat-js-next/wasm`.

`flat-js-next/embed/runtime` has no compiler and does not load TypeScript. It runs bytecode that was built before:

```js
const bytes = serializeBytecode(compiler.script(source, 'name.js')) // from flat-js-next/embed
new Session({ wasm }).evaluateSync(deserializeBytecode(bytes)) // from flat-js-next/embed/runtime
```

---

## CLI

```sh
node ./lib/cli.js [flags] <input-file>
```

| Flag | Description |
|------|-------------|
| *(none)* | Emit a self-contained, minified JS file (runtime + bytecode). |
| `--json` | Emit bytecode as JSON (`{ "p": "<base64>" }`). |
| `--bin` | Emit raw bytecode only: little-endian `Int32` words (length × 4 bytes). |
| `--gzip` | With `--bin`: gzip-compress that output (browser: `DecompressionStream('gzip')` then `Int32Array`). |
| `--debug` | Keep output readable; print minified source to stderr. |
| `--pretty` | Skip minification of the input before compiling. |
| `--strip-runtime` | Remove unused runtime opcode handlers from emitted self-contained output. |
| `--merge-opcodes-from <file>` | With `--strip-runtime`: keep opcodes needed by another input file too. |

```sh
node ./lib/cli.js ./src/__tests__/fixures/loader.js > ./example/loader.js
node ./lib/cli.js --bin --gzip ./src/__tests__/fixures/bad-code.js > ./example/bad-code.bin.gz
npm run build-example   # regenerate example outputs (loader.js + *.bin.gz)
npm run build-example:opcode-kitchen-sink
```

---

## Web app (debugger + game)

```sh
npm run dev-web      # webpack dev server
npm run build-web    # production bundle → dist-web/
npm run serve-web    # static server for dist-web/
```

### Multi-file playgrounds

Both playgrounds open a module project. Use **＋ File** to add a JavaScript file such as `lib/math.js`, then import it from `main.js` with `import { sum } from './lib/math.js'`. The entry file stays fixed. Update import paths when renaming a file. Each tab keeps its own editing history and cursor.

- **Robot pilot** opens in the web debugger. Choose **Run and pause** and use **Step in** to follow the calls from `main.js` into `pilot.js` and `radar.js`. Breakpoints belong to individual files. The snippet menu also includes the single-file programs.
- **Live counter** opens in the [serialization playground](./example/serialization-playground.html). Choose **Start**, **Save**, **Load**, then **Continue**. The live binding in `counter.js` resumes at 2 and reaches 5. Snapshots, saved URLs and checkpoints include the project files.
- **Modules · Async timers** pauses inside an imported async function. Save and reload the pause to see the function resume before the later timer fires. The original single-file timer demo remains available.

The step debuggers follow static imports within the in-memory project. Use explicit file extensions. Top-level await and deferred imports require the standalone module loader. In the serialization playground, put asynchronous work inside an async function and use `vmSleep` for scheduled pauses.

The web shell drives `execution[Fields.step]` for run, pause and step. It uses the selected frame's program and instruction pointer to find the file and Monaco highlight.

**Game mode** (when enabled in the UI): builtins talk to a 2D sim (`web/game/sim.ts`): `clear`, `print`, `rotate`, `move`, `lastMoveDistance`, `shoot`, `scan`, `won`, etc. World time advances on a fixed tick cadence; `move`, `rotate`, and `shoot` enqueue sim actions while the VM keeps running, and `scan` / `lastMoveDistance` pause VM progress until queued actions and read timing finish. See snippets and comments in `web/game/code-snippets.ts` for the user-facing game API.

**Host behavior (browser only)**

- **`Math.random`** is redirected to a deterministic PRNG (`web/vm-deterministic-math.ts`); call `resetVmMathRandom()` before each run so runs replay the same sequence.
- **Common `Array.prototype` methods that take callbacks** are redirected to VM-compiled polyfills (`web/vm-host-redirects.ts`): `forEach`, `map`, `filter`, `find`, `findIndex`, `some`, `every`, `reduce`, `reduceRight`, and `flatMap` when present on the host. Redirects are rebuilt in `setupExecution` so `debugger` and the custom pause path match the main program. Polyfill bytecode runs on the **same VM stack** as user code (native builtins are not used for those calls).
- **Editor highlights** ignore host polyfill programs: their bytecode buffers are tracked in `hostPolyfillProgramSet` so the UI does not map polyfill `ptr` values into the user’s source (avoids bogus ranges while stepping through `forEach` and similar).

### Debugger controls

| State | Actions |
|-------|---------|
| Idle | **Run**, **Run and pause** |
| Running | **Pause**, **Kill** |
| Paused | **Resume**, **Step**, **Step in**, **Kill** |

When paused, a REPL at the bottom of the result pane evaluates expressions in the current VM scope (`compile` with `evalMode: true`).

---

## Async execution in another realm

The runtime uses native `await` to preserve promise timing and avoid observable calls to `Promise.prototype.then`. When embedding Flat JS in a separate Node VM context, register the helper in that realm before running scripts. This gives async functions the realm's own prototype and promise intrinsics. Same-realm execution uses the built-in helper automatically.

```js
const vm = require('node:vm')
const { nativeAwait, registerRealmAwait } = require('./lib/runtime')
const context = vm.createContext(vm.constants.DONT_CONTEXTIFY)
registerRealmAwait(context, vm.runInContext('(' + nativeAwait.toString() + ')', context))
```

## Cross-realm limitation

Flat JS creates some function wrappers in the host realm and sets their `[[Prototype]]` to the VM realm's `Function.prototype`. Their internal `[[Realm]]` remains the host realm, even when `fn instanceof vmGlobal.Function` is true.

For example, on V8 a native stack overflow can throw a host-realm `RangeError` before the wrapper body starts. Flat JS remaps some errors caught by its execution loop, but a direct host caller can still receive the original error. Stack overflow behavior varies by engine.

**The TypeScript runtime does not provide a security sandbox.** It shares objects with the host. For untrusted code use the [embedding API](#embedding-and-sandboxing), which runs scripts in WebAssembly.

## Testing

```sh
npm test                  # Jest, all suites
npm run test:slow         # Jest with RUN_SLOW_TESTS=1
npm run test:bench        # visual stepping benchmark suite
npm run test:coverage     # coverage
npm run serve-coverage    # open HTML coverage report
npm run test262:resources       # using, await using and loop heads
npm run test262:decorators      # class and element decorators
npm run test262:language        # full language tree with isolated worker timeouts
npm run test262:class-elements  # class elements and static initialization
npm run test262:modules   # module and import language scenarios
npm run test262:smoke     # one small Test262 smoke case
npm run test262           # broad Test262 harness run
```

To reproduce the language scan, run `npm run build` followed by `node --js-immutable-arraybuffer scripts/test262-language.js` on Node 26.15.0. The flag enables the five byte-import cases. The runner returns a nonzero exit code for timeouts.

---

## Design (implementation)

### Compilation pipeline

1. Parse with the TypeScript compiler API.
2. Discover functions and scopes; resolve variable references.
3. Emit opcodes (lengths first; offsets fixed after concatenation).
4. Output program + text sections; optional range metadata for debugging.

### Runtime

Execution is a flat opcode interpreter (no parser at run time). Supported features include closures, `var`/`let`/`const`, destructuring, arrow functions, `async`/`await`, generators and async generators (`yield` / `yield*`), classes (including `super`, public and private fields, private methods and accessors, static blocks, optional private access, auto-accessors and decorators), `using` and `await using`, `try`/`catch`/`finally`, `with`, labeled control flow, loops, `switch`, `new`, prototypes, `Proxy`, compiled `eval`, and `debugger` (honors a host-provided pause callback when installed). **`functionRedirects`**: host may replace native functions (e.g. `Math.random`, `Array.prototype.forEach`) with other functions; when the replacement is itself a VM function, calls use the normal in-VM call path (same stack) rather than always going through `Reflect.apply` into a nested runner.
