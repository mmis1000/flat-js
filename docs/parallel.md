# Parallel sessions

The experimental parallel build runs each guest in its own dedicated Web Worker or Node worker thread. Every guest has a private heap, stack, globals and garbage collector. Guests in one group can share the bytes of a guest `SharedArrayBuffer` (SAB). The host creates workers and routes references between them. The ordinary build still supports cooperative agents in one instance.

## Run the example

From a checkout with the dependencies and Rust's `wasm32-unknown-unknown` target installed, run

```sh
npm run build
npm run build:parallel
node example/parallel-agents.cjs
```

The [producer and consumer](../example/parallel-agents.cjs) print `Consumer read 42`. The producer passes a buffer to the consumer, writes the payload and publishes a flag with `Atomics.store`. The consumer waits only while the flag is zero. If the producer publishes before the consumer enters `Atomics.wait`, the wait sees the changed value and returns immediately.

## Coordinator

Use `ParallelGroup` from `flat-js-next/embed` or `flat-js-next/embed/runtime`. In Node, `loadParallelWasm()` from `flat-js-next/embed` returns the compiled worker module. In a browser, compile the `flat-js-next/wasm/parallel` file once with `WebAssembly.compileStreaming`. The browser needs a secure context with cross-origin isolation. The [browser test](../scripts/test-parallel-browser.cjs) serves its page and worker with `Cross-Origin-Opener-Policy: same-origin` and `Cross-Origin-Embedder-Policy: require-corp`.

```ts
import { ParallelGroup } from 'flat-js-next/embed/runtime'

const wasm = await WebAssembly.compileStreaming(fetch(wasmUrl))
const group = new ParallelGroup(wasm, { pages: 256 })
const worker = new Worker(workerUrl)
const init = group.add(worker)
worker.postMessage(init)
```

The host engine must support multiple Wasm memories, shared memory, Wasm atomic instructions and `Atomics.waitAsync`. Startup checks reject unsupported configurations. Each worker receives its own attachment and the same compiled module. Send these by structured clone without a transfer list. Keep the attachment and the shared Wasm memory in trusted host code since they give access to the entire group.

The `ParallelAgent` attachment carries the arena `memory`, `group` identifier, `agent` ID, `canBlock` policy and `heartbeatMs` interval. Pass these fields unchanged. Each `SharedParcel` has the same `group` identifier, a `recipient` agent ID and a single-use `id`.

| Coordinator API | Behavior |
|---|---|
| `new ParallelGroup(wasm, options?)` | Initialize a fresh arena. Options are `pages`, `watchdogMs` and `onFailure(error)`. |
| `group.add(worker, { canBlock, signal }?)` | Register one worker and return `{ wasm, parallel }` to send to it. `parallel.agent` is its recipient ID. The default `canBlock` is true. Aborting the signal cancels this agent. |
| `await group.release(parcel)` | Drop a message that will never be delivered. A consumed or already released parcel has no remaining pin. |
| `await group.stats()` | Read `live` logical bytes, `reserved` payload bytes including future growth, and total payload `capacity`. Aliases count once. Alignment gaps consume capacity. |
| `await group.cancel(agent)` | Signal cancellation and wake any waits. A running VM checks cancellation between slices. The worker closes its session and releases its pins. |
| `group.close()` | Stop remaining workers and discard this arena. `closed` becomes true. After a failure, `failure` holds the error. |

A normal departure calls `session.close()` before the worker exits. Other agents keep running. Once the session has closed, the host can reuse the worker or close its message port so it can exit.

A worker that exits abruptly can leave a shared lock held. A worker error, unexpected Node exit or missed progress deadline ends the group and calls `onFailure`. The watchdog defaults to 30 seconds and covers startup and host callbacks. A worker continues to report progress while parked in a guest wait. Browser workers have no general exit event, so a silent termination is detected by the watchdog. Start a new group after a failure.

## Worker

Call `createSession(init)` inside the worker, or `new Session(init)` for precompiled bytecode. The `parallel` option must come from `group.add`. A worker may have one active parallel session. A browser UI thread or Node main thread cannot attach. The host controls the operations available to each guest.

- `session.injectSharedSender(name, recipient, send)` installs `host__<name>(sab)`. The host callback receives a `SharedParcel` with a group identifier, recipient and single-use ID. Dispatch the parcel synchronously, for example with `postMessage`. Throwing in this callback releases the parcel. If later delivery fails, call `group.release`.
- `session.injectSharedReceiver(name, receive)` installs `host__<name>()`. The host callback returns the next parcel synchronously. The guest gets a new wrapper referencing the same bytes. Wrong-group, wrong-recipient, stale and duplicate parcels fail. A sender keeps access after sending. For broadcast, send a separate parcel per recipient.
- Passing ordinary values through `onHostCall` still uses the existing value codec. Only the two explicit functions above transfer references to the shared bytes.

A parcel keeps the allocation alive even after the creator closes. The last wrapper, waiter or undelivered parcel releases its pin on collection, completion or cancellation. Closing the receiver discards any parcels addressed to it. Never reuse a recipient ID in the same group.

## Limits and waiting

The arena has a fixed size of 3 to 65,535 pages of 64 KiB. The default 256 pages give 16 MiB including two metadata pages. Each growable SAB reserves its full `maxByteLength` up front. It can grow without moving, and newly visible bytes start at zero. A session's `memoryBytes` counts each distinct attached reservation once. A request can fail when the session limit is reached, no contiguous extent fits, or a table is full.

| Resource | Group limit |
|---|---:|
| Agent IDs over the group's lifetime | 4,096 |
| Simultaneous SAB allocations | 1,024 |
| Outstanding parcels | 1,024 |
| Outstanding waiters | 2,048 |

`Atomics.wait` stops guest execution and counts toward `timeMs` and `totalMs`. An asynchronous evaluation leaves the host worker able to handle an abort or `session.close()`. During `evaluateSync` the worker itself blocks, so use `group.cancel` from the coordinator. Setting `canBlock: false` makes synchronous waits throw while `Atomics.waitAsync` remains available. Parallel wait deadlines use a monotonic host clock independent of the guest's `Date.now`.

Both snapshot formats and restoration into a parallel session are rejected. A private heap image cannot describe concurrent mutations, outstanding parcels and waiters in other workers.

## Verification

Run `npm run build:rust-vm` as well as the builds above for the ordinary-module comparison. Then run

```sh
npm run test:parallel
npm run test262:parallel
cargo test --manifest-path crates/flat-js-vm/Cargo.toml --locked --features parallel --lib
node scripts/bench-parallel.cjs
```

For browser coverage, run `node scripts/test-parallel-browser.cjs` with Playwright Chromium installed. Set `PLAYWRIGHT_CORE` to the package path if `playwright-core` is outside this checkout. The test exercises actual dedicated workers and checks startup rejection on a page without isolation.
