# Embedding API

`flat-js-next/embed` runs scripts in the Rust VM. Each session is a WebAssembly instance of its own with its own heap and built-ins, and scripts have no access to the host except through what you add.

```js
const { createSession } = require('flat-js-next/embed')

const session = createSession({ limits: { timeMs: 1000, memoryBytes: 64 * 1024 * 1024 } })
console.log(session.evaluateSync('[1, 2].map(x => x * 2)')) // [ 2, 4 ]
session.close()
```

- [Sessions](#sessions): [options](#options), [members](#members)
- [Running code](#running-code): [values](#values), [errors](#errors)
- [Host functions](#host-functions): [modules of the host](#modules-of-the-host), [private state](#private-state-and-arguments), [calling back](#calling-the-script-from-a-host-call), [proxies for host objects](#proxies-that-stand-for-host-objects)
- [Limits](#limits) and [a list for untrusted code](#untrusted-code)
- [Modules](#modules)
- [Snapshots](#snapshots)
- [Browsers](#browsers)

## Sessions

| Function | |
|---|---|
| `createSession(options?)` | A new session with the default compiler. `compiler: null` leaves the compiler out. |
| `restoreSession(image, options?)` | A session from a [snapshot](#snapshots) |
| `new Session(options)`, `Session.restore(image, options)` | The same without a default compiler, also in `flat-js-next/embed/runtime` |
| `loadWasm()` | The VM of the package as a `WebAssembly.Module`, compiled once. Node.js only. |

### Options

| Option | Default | |
|---|---|---|
| `wasm` | in Node.js, the VM of the package | The compiled VM. [Browsers](#browsers) have to pass it. |
| `parallel` | none | [Worker attachment](parallel.md) from `ParallelGroup.add` for shared guest memory. |
| `compiler` | the one of the package | See [the compiler](compiler.md#the-compiler-of-the-embedding-api). Without one the session runs only bytecode. |
| `allowEval` | `true` | Whether scripts may use `eval` and `new Function` |
| `globals` | none | Web APIs to add: `true` for all, or a list of [names](#globals) |
| `limits` | see [limits](#limits) | |
| `modules` | none | `{ load, resolve }`, see [modules](#modules) |
| `now` | `Date.now` | Clock of the scripts in milliseconds since 1970. Timers do not follow it; they use `setTimeout` of the host. |
| `timeZone` | `'UTC'` | Time zone of `Date`, `Intl` and `Temporal.Now`, such as `'Europe/Berlin'`. A restored session keeps its own. |
| `randomSeed` | random | Seed of `Math.random`, a BigInt |
| `randomBytes` | `crypto.getRandomValues` of the host | `(length) => Uint8Array` for `crypto` of the scripts |
| `onHostCall` | none | Receives [calls of host functions](#host-functions) |
| `onConsole` | the console of the host | `(level, args)`, where the level is `debug`, `log`, `info`, `warn`, `error` or `trace` |
| `onUnhandledError` | `console.error` | Receives rejections without a handler, and errors in timers, as `GuestError` |

For runs that can be repeated exactly, set `now`, `randomSeed` and `randomBytes`.

### Globals

A session always has the built-ins of the language, with `Intl` and `Temporal`. These are added on request:

| Name | Adds |
|---|---|
| `'console'` | `console` with `debug`, `log`, `info`, `warn`, `error`, `trace` and `assert` |
| `'timers'` | `setTimeout`, `setInterval`, `clearTimeout`, `clearInterval` |
| `'queueMicrotask'` | `queueMicrotask` |
| `'structuredClone'` | `structuredClone` |
| `'encoding'` | `TextEncoder`, `TextDecoder`, `atob`, `btoa` |
| `'url'` | `URL`, `URLSearchParams` |
| `'events'` | `EventTarget`, `Event`, `CustomEvent`, `AbortController`, `AbortSignal` |
| `'performance'` | `performance.now()` and `performance.timeOrigin`, on the clock of the session |
| `'crypto'` | `crypto.getRandomValues` and `crypto.randomUUID` |

Some of them add `DOMException` as well. `fetch` and files are left to you, as [host functions](#host-functions).

### Members

| Member | |
|---|---|
| `evaluate(source, options?)` | Run a script, and return a promise of its result |
| `evaluateSync(source, options?)` | Run a script, and return its result |
| `evaluateModule(source, options?)` | Run a [module](#modules) |
| `injectHostFunction(name, { deferred }?)` | Add the global function `host__<name>` |
| `injectHostModule(url, functions)` | Add a [module of host functions](#modules-of-the-host) |
| `onHostCall(handler)` | Replace the handler of the options |
| `resolveHostCall(callId, value?)` | Answer a call |
| `rejectHostCall(callId, error)` | Answer a call with an error |
| `pendingHostCalls` | The calls without an answer |
| `snapshot({ portable }?)` | Save the session as a `Uint8Array` |
| `unfinished` | In a restored session, promises of the evaluations that had not finished |
| `idle()` | A promise that resolves when nothing runs, and no call, import or timer is pending |
| `memoryUsed` | Bytes in use, about 7 MB in a new session |
| `timeUsed` | Milliseconds that the session ran so far, as `totalMs` counts them |
| `close()` | End the session and free its memory. What has not finished fails. |
| `closed` | Whether the session is over, also because of a limit |

## Running code

| | `evaluate` | `evaluateSync` |
|---|---|---|
| Result | a promise | the value |
| Script returns a promise | waits for it | takes its value if it settles without the host, or else throws an error |
| Sync host call | may be answered later | must be answered inside of `onHostCall` |
| Host | gets a turn about every 10 ms | is blocked |
| Compiler that returns a promise | works | throws an error |

| Option | |
|---|---|
| `name` | Name of the script in error stacks |
| `args` | Values that the script sees as the array [`__args__`](#private-state-and-arguments) |
| `privileged` | Lets the script see [`__host__`](#private-state-and-arguments). Never set it for untrusted code. |
| `signal` | An `AbortSignal`, for `evaluate` and `evaluateModule` only |

- The result is the completion value of the script, which is the value of its last statement.
- Scripts share the global scope, so a later one sees the `let`, `const` and functions of an earlier one. Modules have their own scope.
- What `evaluate` starts runs in order. While one waits for a promise, the next can run. While one waits for a sync host call, the others wait too.
- Both also take [bytecode](compiler.md#compile-ahead-of-time) instead of source.
- Scripts have no top-level `await`. Use a module or an async function.
- `debugger` statements do nothing.
- Aborting while the code waits for its turn, its compiler or its modules only removes it, and the promise fails with the reason of the signal. Once the code started, aborting ends the session.

### Values

Results, `args`, and arguments and answers of host functions are copied. These arrive as the same kind of value:

- all primitives except symbols, with BigInt, `-0` and `NaN`
- arrays and plain objects, `Map` and `Set`
- `Date`, `RegExp`, `ArrayBuffer`, typed arrays and `DataView`
- errors, with `name`, `message` and `cause`. The host also gets the `stack`, but scripts do not get the one of the host.

An instance of a class arrives as a plain object with its own enumerable properties, and objects that appear twice arrive as two copies. Functions, symbols, circular structures and more than 200 levels cannot be copied:

| Where | What happens |
|---|---|
| result of a script | the whole result is `undefined` |
| argument of a host function | the script gets an error |
| `args`, or the answer to a call | the host gets an error |
| `console` | arrives as a text such as `[Function: f]` |
| thrown value | the same |

```js
const { createSession } = require('flat-js-next/embed')

const session = createSession()
console.log(session.evaluateSync('new Map([["a", 1n]])')) // Map(1) { 'a' => 1n }
console.log(session.evaluateSync('__args__[0].size', { args: [new Set([1, 2])] })) // 2
console.log(session.evaluateSync('({ f() {} })')) // undefined
session.close()
```

### Errors

| Error | Meaning | Session afterwards |
|---|---|---|
| `GuestError` | The script threw something, or could not be compiled, linked or loaded | goes on |
| `SessionError` | A limit was exceeded, or the session was closed | is over |
| others | The call was wrong, for example `evaluateSync` for a script that has to wait | goes on |

A `GuestError` has the `name`, `message`, `stack` and `cause` of the script's error. If the script threw something else, it is in `value`. `code` of a `SessionError` is `'time'`, `'memory'`, `'work'`, `'crash'`, `'closed'` or `'aborted'`.

```js
const { createSession, GuestError, SessionError } = require('flat-js-next/embed')

const session = createSession({ limits: { timeMs: 50 } })
try {
    session.evaluateSync('null.x', { name: 'main.js' })
} catch (error) {
    console.log(error instanceof GuestError, error.name) // true TypeError
    console.log(error.stack.includes('at main.js:1:1')) // true
}
try {
    session.evaluateSync('for (;;);')
} catch (error) {
    console.log(error instanceof SessionError, error.code) // true time
}
console.log(session.closed) // true
```

## Host functions

```js
const { createSession } = require('flat-js-next/embed')

const session = createSession()
session.injectHostFunction('add') // the script waits for the answer
session.injectHostFunction('load', { deferred: true }) // the script gets a promise and goes on

session.onHostCall(({ name, args, callId }) => {
    if (name === 'add') session.resolveHostCall(callId, Number(args[0]) + Number(args[1]))
    if (name === 'load') Promise.resolve('content of ' + args[0]).then(text => session.resolveHostCall(callId, text))
})

// They are globals named host__<name>. Take them away before untrusted code runs.
session.evaluateSync(`(() => {
    const { host__add: add, host__load: load } = globalThis
    delete globalThis.host__add
    delete globalThis.host__load
    globalThis.add = (a, b) => add(a, b)
    globalThis.load = name => load(String(name))
})()`)

console.log(session.evaluateSync('add(1, 2)')) // 3
session.evaluate('load("a.txt")').then(text => {
    console.log(text) // content of a.txt
    session.close()
})
```

A call has `callId`, `name`, `args` and `deferred`.

- **Sync.** The script stays paused until `resolveHostCall` or `rejectHostCall`. With `evaluate` the answer may come later, and what else was started waits behind it.
- **Deferred.** The script gets a promise at once, and goes on.
- `rejectHostCall` throws the error in the script, or rejects the promise. If `onHostCall` throws, the script gets that error. If there is no handler, it gets an error too.
- Answers for a session that is over are ignored. An answer for a call that is not pending is an error.
- **Arguments come from the script, so check them.** Setup code should also keep the built-ins it uses in local constants, because later scripts can replace them.

### Modules of the host

Modules can import host functions, so nothing is global:

```js
const { createSession } = require('flat-js-next/embed')

const session = createSession()
session.injectHostModule('host:net', { fetch: { deferred: true }, now: {} })
session.onHostCall(({ name, args, callId }) => {
    if (name === 'host:net/fetch') session.resolveHostCall(callId, 'page ' + args[0])
    if (name === 'host:net/now') session.resolveHostCall(callId, 0)
})
session.evaluateModule("import { fetch } from 'host:net'; globalThis.page = await fetch('/')").then(() => {
    console.log(session.evaluateSync('page')) // page /
    session.close()
})
```

Every module and `import()` in the session can use them, but no `ShadowRealm`.

### Private state and arguments

```js
const { createSession } = require('flat-js-next/embed')

const session = createSession({ globals: ['console'], onConsole: (level, args) => console.log(level, ...args) })
session.evaluateSync(`(() => {
    const { apply } = Reflect
    const handlers = { __proto__: null }
    let count = 0
    __host__.trigger = args => {
        for (let i = 0; i < count; i++) apply(handlers[i], undefined, args)
    }
    globalThis.onEvent = handler => { handlers[count++] = handler }
})()`, { privileged: true })

// Untrusted code can add a handler, but it cannot trigger one
session.evaluateSync('onEvent(event => { console.log(event.type) })')
session.evaluateSync('__host__.trigger(__args__)', { privileged: true, args: [{ type: 'click' }] })
// prints: log click
session.close()
```

`args` passes values to a script, which sees them as the array `__args__`. With `privileged` it also sees `__host__`, one object that all privileged scripts of the session share. Both are constants of that script, not globals, so other scripts, `eval` and `new Function` cannot reach them.

- Never set `privileged` for untrusted code, and do not hand `__host__` to a function of such code.
- Variables that a privileged script declares at its top level are still global, so wrap it in a function.
- Scripts can change built-ins, which is why the example is careful: `push`, array iterators or a setter on `Array.prototype` would reveal a normal array, and `handlers[i]()` would pass `handlers` as `this`. `handler(...args)` is not safe either, because the spread calls `Array.prototype[Symbol.iterator]`. A rest parameter such as `(...args) => {}` does not.

`__host__` starts with two functions:

| Function | |
|---|---|
| `createUncheckedProxy(target, handler)` | See [below](#proxies-that-stand-for-host-objects) |
| `markHTMLDDA(object)` | Makes an object, function or proxy behave like `document.all` in browsers: `typeof` says `'undefined'`, it is falsy, and it equals `null` and `undefined` with `==`. Everything else still sees an object. The mark cannot be removed, and the host receives such an object as `undefined`. |

### Calling the script from a host call

While a script waits for a sync host call, `evaluateSync` can run other code in the session, also from `onHostCall`. So the host can call a function of the script before it answers:

```js
const { createSession } = require('flat-js-next/embed')

const session = createSession()
session.injectHostFunction('sort')
session.onHostCall(({ callId, args: [list] }) => {
    const compare = (a, b) => session.evaluateSync('compare(__args__[0], __args__[1])', { args: [a, b] })
    session.resolveHostCall(callId, list.sort(compare))
})
console.log(session.evaluateSync('globalThis.compare = (a, b) => b - a; host__sort([1, 3, 2])')) // [ 3, 2, 1 ]
session.close()
```

- Promise jobs wait until the outer script is done, as they do in a callback in JavaScript. So no promise settles inside, and `evaluateSync` throws if the result is a promise.
- Sync host calls of the inner code must be answered before `onHostCall` returns, and the inner calls before the outer ones.
- The outer script and the inner code share `timeMs` and `callDepth`, and calls can nest 64 deep.

### Proxies that stand for host objects

`__host__.createUncheckedProxy(target, handler)` creates a proxy whose traps may contradict `target`. A normal proxy cannot report a non-configurable property or a non-extensible object unless its target has the same properties, so one that stands for a frozen host object needs a copy of the whole property list. An unchecked proxy does not, and can fetch what the script asks for:

```js
const { createSession } = require('flat-js-next/embed')

const session = createSession()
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
console.log(session.evaluateSync('[settings.size, Object.isFrozen(settings)]')) // [ 12, true ]
session.close()
```

- Only the comparison with the target is skipped. The results still need the right type: `ownKeys` must give strings and symbols without duplicates, `getOwnPropertyDescriptor` a valid descriptor or `undefined`, `getPrototypeOf` an object or `null`, and `construct` an object.
- It is a property of the new proxy, and nothing else changes. `new Proxy` and existing proxies are checked as always. A missing trap uses the target, `Array.isArray` looks at the target, and only a proxy of a function can be called.
- Scripts can no longer rely on a frozen object staying the same if your traps change their answers, so return the same value for the same property every time.
- Every trap above is a call to the host. Keep the answers for objects that cannot change.
- To give the same host object the same proxy again, keep its proxies in `WeakRef`s, and let a `FinalizationRegistry` tell the host when it can forget an object. Both follow the garbage collector, which runs after enough allocations and not at a set time. The callbacks run after the promise jobs of a script.
- [`example/dom-bridge`](../example/dom-bridge/README.md) shows the whole way in both directions: scripts use the DOM of a page, and the page calls their functions.

## Limits

| Limit | Default | When exceeded |
|---|---|---|
| `timeMs`, for each script, module or callback | none | the session ends with `'time'` |
| `totalMs`, for all of them together | none | the session ends with `'time'` |
| `memoryBytes`, with about 7 MB for the VM itself | 256 MB | the session ends with `'memory'`. Large single requests, such as buffers, throw a `RangeError` in the script first. |
| `operationUnits`, native work of one operation such as a regular expression match | 4e8, about a second | the session ends with `'work'` |
| `callDepth` | 10,000 | `RangeError` in the script |
| `sourceLength`, characters in one source text, also for `eval` | 5,000,000 | an error |
| `messageBytes`, one message to the host, such as the arguments of a call | 16 MB | `RangeError` in the script |
| `pending`, deferred calls, imports and timers at a time | 10,000 | `RangeError` in the script |

- `timeMs` and `totalMs` count only the time that the VM runs, not the time that a script waits for the host.
- Set `totalMs` if the code has timers, because it can start one after the other.
- `messageBytes` counts for results as well. If one is longer, `evaluate` and `evaluateSync` fail with a `RangeError`, and the session goes on.
- Other sessions are not affected when one ends.
- A script is removed from memory once nothing it created is in use. Modules stay until the session closes, because later code can import them.

### Untrusted code

1. Set `timeMs`, and `totalMs` if the code has timers. Neither has a default. Choose `memoryBytes`.
2. Use `evaluate`, so that your event loop goes on.
3. Compile in a [worker](compiler.md#createworkercompiler). The compiler runs in the host, outside of these limits.
4. Set `allowEval: false`, unless the code needs `eval`.
5. Delete the `host__` globals before the code runs, and check the arguments of every call.
6. Never set `privileged`, and accept source only, not [bytecode](README.md#bytecode-and-versions) or [snapshots](#snapshots).

## Modules

```js
const { createSession } = require('flat-js-next/embed')

const files = {
    'app:/lib/math.js': 'export const twice = n => n * 2',
    'app:/config.json': '{ "size": 21 }',
}
const session = createSession({ modules: { load: url => files[url] } })
session.evaluateModule(`
    import { twice } from './lib/math.js'
    import config from './config.json' with { type: 'json' }
    globalThis.result = twice(config.size)
`, { url: 'app:/main.js' }).then(() => {
    console.log(session.evaluateSync('result')) // 42
    session.close()
})
```

| Hook | |
|---|---|
| `load(url, type)` | The source or [bytecode](compiler.md#compile-ahead-of-time) of a module, or a promise of it. With `with { type: 'json' }` and `'text'` it returns the text of the file, and with `'bytes'` a `Uint8Array`. The VM reads all three itself, so they need no compiler. |
| `resolve(specifier, referrer)` | The URL of a module. By default, specifiers that start with `/`, `./` or `../` are resolved against the referrer. Others are taken as they are. |

- `evaluateModule` resolves with nothing once the module and its imports ran, also with top-level `await`. Use `globalThis` or a host function to get a value out.
- `url` is the name of the module for its imports, `import.meta.url` and error stacks. Without it the module gets a name such as `flat-js:main/1`, against which nothing can be resolved.
- Each URL and type is loaded once for the session. A module that failed to load can be tried again.
- `import()` works in scripts too, and `import defer` is supported. `import source` is not.
- Without the option `modules` only [modules of the host](#modules-of-the-host) can be imported.

## Snapshots

For parallel workers, use [group snapshots](parallel.md#group-snapshots) to save all the sessions, their shared buffers, waiters and outstanding parcels together. The single-session API below applies to the ordinary VM.

A snapshot holds everything, including paused scripts, promises, timers and modules:

```js
const { createSession, restoreSession } = require('flat-js-next/embed')

const session = createSession()
session.injectHostFunction('ask')
session.onHostCall(() => queueMicrotask(save)) // save after the handler returns
session.evaluate('"Hello " + host__ask("Name?")').catch(() => {}) // fails when the session closes

function save() {
    const image = session.snapshot()
    session.close()

    const copy = restoreSession(image)
    const [call] = copy.pendingHostCalls
    console.log(call.args) // [ 'Name?' ]
    copy.resolveHostCall(call.callId, 'Ada')
    copy.unfinished[0].then(result => {
        console.log(result) // Hello Ada
        copy.close()
    })
}
```

- Pass the same options again. Limits, handlers and hooks are not in the snapshot, and neither is a clock. The time zone and the state of `Math.random` are.
- Host functions keep working by name. Answer what is in `pendingHostCalls`.
- `snapshot` throws an error while the session runs, so also inside of a handler, and while scripts are queued that did not start.
- Damaged snapshots are refused, but the check is not a signature. **Only restore snapshots from a source you trust.**

| | `snapshot()` | `snapshot({ portable: true })` |
|---|---|---|
| Works with | the same build of the VM | also other builds, for example after an update that fixes or adds built-ins |
| Size for a new session | about 0.9 MB, or 0.2 MB with gzip | less than 1 KB |
| Speed | faster | slower to make and to restore |

Snapshots are not compressed, so that you can choose how. Garbage is collected first and takes little space.

A *portable* snapshot names the built-ins instead of containing them, and the restored session has the built-ins of the new version. `restoreSession` accepts both kinds. For a portable one it throws an error that says why, before any code runs, if

- the new version lacks a built-in, or an internal function or variable of one, that the snapshot refers to;
- the script was paused inside of a built-in that is written in JavaScript, such as `sort` with a callback, or in a call of a host function that is not `deferred`, and these built-ins changed. At an `await`, or while it waits for a timer or a `deferred` host function, a session is not inside of one;
- the format or the bytecode changed in a way that does not fit. There are no conversions for old snapshots.

A session with a pending `Atomics.waitAsync` has no portable snapshot; `snapshot` throws an error then.

## Browsers

Outside of Node.js, pass the VM yourself. The file is `flat-js-next/wasm`:

```ts
import { createSession } from 'flat-js-next/embed'

const wasm = await WebAssembly.compileStreaming(fetch(wasmUrl))
const session = createSession({ wasm })
```

How you get `wasmUrl` depends on your bundler. Compile the file once and use the module for all sessions.

`flat-js-next/embed` contains TypeScript, which is large. A page that only runs [bytecode that was built before](compiler.md#compile-ahead-of-time) can import `flat-js-next/embed/runtime` instead.
