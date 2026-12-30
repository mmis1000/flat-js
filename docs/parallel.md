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

The host engine must support multiple Wasm memories, shared memory, Wasm atomic instructions, `Atomics.waitAsync` and `BroadcastChannel`. Each worker receives its own attachment and the same compiled module. Send these by structured clone without a transfer list. Keep the attachment and the shared Wasm memory in trusted host code since they give access to the entire group.

The `ParallelAgent` attachment carries the arena `memory`, `group` identifier, `agent` ID, `canBlock` policy and `heartbeatMs` interval. Pass these fields unchanged. Each `SharedParcel` has the same `group` identifier, a `recipient` agent ID and a single-use `id`.

| Coordinator API | Behavior |
|---|---|
| `new ParallelGroup(wasm, options?)` | Initialize a fresh arena. Options are `pages`, `watchdogMs` and `onFailure(error)`. |
| `group.add(worker, { canBlock, signal }?)` | Register one worker and return `{ wasm, parallel }` to send to it. `parallel.agent` is its recipient ID. The default `canBlock` is true. Aborting the signal cancels this agent. |
| `await group.release(parcel)` | Drop a message that will never be delivered. A consumed or already released parcel has no remaining pin. |
| `await group.stats()` | Read `live` logical bytes, `reserved` payload bytes including future growth, and total payload `capacity`. Aliases count once. Alignment gaps consume capacity. |
| `await group.cancel(agent)` | Signal cancellation and wake any waits. A running VM checks cancellation between slices. The worker closes its session and releases its pins. |
| `await group.snapshot()` | Pause the workers together, take a [group snapshot](#group-snapshots) and resume them. |
| `await ParallelGroup.restore(wasm, image, start, options?)` | Create a separate group from an image. The host starts a worker for each saved agent. |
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

## Group snapshots

Use `group.snapshot()` for a group of parallel sessions. Each worker pauses outside the VM at a fuel boundary, at a host suspension or while idle. A parked wait wakes for the checkpoint and keeps its place in the FIFO queue. The coordinator copies the shared arena once and resumes the group. Taking a snapshot of just one parallel session or restoring an ordinary session into a group still throws.

```ts
const image = await group.snapshot()
const workers = new Map()
const copy = await ParallelGroup.restore(wasm, image, (id, init, inbox) => {
    const worker = new Worker(workerUrl)
    workers.set(id, worker)
    worker.postMessage({ init, inbox })
    return worker
})
```

The worker receives the usual `init` object with an opaque `parallel.resume` field. Pass it to `createSession(init)` or `new Session(init)` with the same module loader and host callbacks. Reinstall shared senders and receivers by name with the same destinations before yielding to the event loop. Use the supplied `inbox` for any parcels that a resumed job could consume right away. Read `session.unfinished` for pending evaluations and `session.pendingHostCalls` for calls awaiting an answer. The VM continues the saved jobs automatically. A loaded import keeps its position in the queue. A dynamic import still loading asks the loader again.

The restored group has its own identity. It keeps the original agent IDs, retired IDs, shared descriptor generations, memory capacity, limits, `allowEval` and `canBlock`. Restored timers and waits use their remaining time, excluding storage and worker startup. `copy.restoredParcels` lists all SAB references pending at capture in send order, including those supplied in each worker's `inbox`. Deliver each token once, or pass unwanted tokens to `copy.release`. A parcel for a future agent can wait for that registration. The host owns any application messages outside the VM and should pause its own dispatch during capture.

A `ParallelSnapshot` is a structured-cloneable object for the same Wasm build and embedding kernel. Store it with a format that preserves typed arrays and maps, such as IndexedDB. Its `version`, `build`, `pages`, `next`, `arena`, `sum` and `agents` fields describe the format, build, arena capacity, next agent ID, shared bytes through the high-water mark, checksum and private worker images. **Only restore trusted snapshots.** A raw image contains the private heaps and may include bytes from released allocations.

Wait for every registered worker to attach. A second capture or new registration during capture fails. A nested synchronous host evaluation, an uncompiled queued script or an outstanding root module load also rejects capture. The group releases the other workers on a rejected capture. A failed restore discards the new group.

## Fork demo

Open the [live fork demo](https://mmis1000.me/flat-js/fork-demo) or build both Wasm modules and run `npm run dev-web` to open [the local demo](http://localhost:9000/fork-demo). On an isolated page, **Shared workers** runs each pane in a dedicated worker. Choose **Shared memory + fork()**, click **Run**, type a message in the parent, and click **Submit**. The child prints your message, the parent confirms delivery and both panes finish automatically.

The parent writes up to 1,024 UTF-16 code units into a shared `Uint16Array`, publishes the length with `Atomics.store`, then calls `Atomics.notify`. The initial length is −1 so an empty string is a valid message. A child already waiting wakes on submission. A child that reaches `Atomics.wait` later sees the published length and reads the message immediately. The child acknowledges receipt through the parent's pre-fork `waitAsync`. If you choose **Fork here** at the prompt, the first pane to claim the single message slot wins.

The parent holds its shared allocations until the child has attached and acquired its own pins. The child copies the private heap and discards inherited wait registrations. If isolation or shared Wasm is unavailable, **Private copies** runs the ordinary fork examples on the page.

The browser compiles the standalone Rust compiler module once and passes it to each fork worker. Private copies use the same compiler on the page. In addition to the parallel build above, run `npm run build:rust-compiler` and `npm run build:rust-vm`.

For static hosting, run `npm run build-web` and serve `dist-web` over HTTPS or localhost. Hosts that support extensionless URLs can serve `fork-demo.html` at `fork-demo` too. On GitHub Pages, the first visit registers a service worker and reloads once. Its scope is the URL prefix `/flat-js/fork-demo`, covering both page URLs and the VM and Monaco worker entry scripts. It adds the isolation headers to these responses. The Wasm and editor bundles stay at the project root. Visiting the demo also retires its previous project-wide registration.

### Reloading the demo

Try a refresh while the parent asks for a message and the child says **Waiting on Atomics**. The draft returns, the child keeps waiting, and **Submit** delivers the message once. You can also refresh while stopped at a breakpoint and continue with **Step** or **Resume**.

The page saves a checkpoint in IndexedDB for this tab when every pane is idle, paused, waiting, finished or stopped with an error. A refresh during execution or a fork handoff returns to the last completed save. **Reset** clears the saved workers and console and keeps the first pane’s code and breakpoints.

Shared workers save one group image with the shared arena and each worker’s private heap. Private copies save one image per live pane. The page records pane order, parent IDs, source, breakpoints, debugger selections, output and question drafts separately so typing does not copy the heaps again. On a normal refresh, finite waits keep their remaining time and exclude time away from the page.

If the browser cannot save, the toolbar shows **Not saved**. If a different Wasm build or missing isolation prevents resuming a saved group, the demo explains the problem and keeps the code and console available.

## Verification

Run `npm run build:rust-vm` as well as the builds above for the ordinary-module comparison. Then run

```sh
npm run test:parallel
npm run test262:parallel
cargo test --manifest-path crates/flat-js-vm/Cargo.toml --locked --features parallel --lib
node scripts/bench-parallel.cjs
```

With Playwright Chromium installed, run `node scripts/test-parallel-browser.cjs` for group restore and isolation checks. After building the web demo, run `npm run test:fork-demo` to exercise the static-host service worker and private fallback. Use `npm run test:fork-demo -- --headers` for server-supplied headers. Set `PLAYWRIGHT_CORE` to the package path if `playwright-core` is outside this checkout.
