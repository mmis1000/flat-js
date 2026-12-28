# Measuring the Rust VM

The Rust VM uses the existing Flat JS compiler and bytecode format. When it loads a program, it recognizes common instruction sequences. At run time it checks the inputs, fuel and debugger before combining any of those instructions. The interpreter can still start at any instruction in the sequence.

## Execution and observation

- `vm_step(handle, fuel)` can stop for a host request, compilation, a debugger pause or exhausted fuel. A combined sequence deducts the cost of the instructions it actually executes. A short budget can leave execution inside the original sequence.
- When the budget is one instruction, the VM can skip the dispatch loop for a cached literal, a checked local read, a primitive numeric operation or a simple stack operation. A pending stop or an operation that needs more work takes the ordinary path. Zero fuel still leaves the next instruction pending.
- A single instruction can call a built-in that does substantial work in Rust. The VM meters this native work separately. The private instructions of a built-in can change between builds. Compare fuel boundaries within one build and compare observable JavaScript behavior across versions.
- The arena sends each program's source locations and breakpoints to Wasm. The host checks the starting position. After execution starts, `vm_step_until_stop` stops before the next requested breakpoint or visible source change. It honors the requested frame depth and reports how many instructions ran. Debugging keeps real frames and inspectable bindings for calls that could otherwise run without a frame.
- The arena allows up to 200,000 instructions per tick. A library operation that reaches the guard may use fewer ticks with shorter built-ins. In two tests, a default sort of 5,000 elements went from 20 ticks to 17, and mapping 6,000 elements went from 29 to 26. The host handles pending services and simulation events.
- A raw snapshot contains the memory of one build. A portable snapshot records logical state. The receiving VM reconstructs the program and its caches. It checks the code of active built-ins, so a snapshot taken inside a changed library function can require the original build. The [embedding guide](embed.md#snapshots) describes these checks.

## Which programs benefit

| Work | What the runtime can do | Conditions that require other paths |
|---|---|---|
| Arithmetic | Convert booleans, null and undefined directly for numeric operators. Preserve integer and floating-point representations, including negative zero. | String concatenation, object conversion, symbols and BigInt |
| Loops | Combine local reads, comparisons, assignments and branches. Batch simple numeric updates in source order. | Observable conversions, a binding that can escape, a pending collection, a short budget or a debugger stop |
| Arrays | Read present dense elements directly. Run complete iterations of `map`, `filter`, `forEach`, `reduce` and stable merges when the callback is simple. | A custom iterator, a hole, a getter, a callback that can call user code or a changed result layout |
| Typed arrays | Compare four elements per branch for exact fixed-width searches. Find the first or last match in the selected group. | Floating-point zero and NaN use numeric comparison. Values that cannot be represented exactly cannot match. |
| Calls and construction | Read arguments on the caller's stack, evaluate simple accessors and initialize simple receiver fields together. | Observable frames, custom prototype behavior, dynamic scope or a function outside the recognized patterns |
| Objects | Share layouts for up to 16 ordinary data properties. Remember positions for up to four layouts per property site. A known absence starts lookup on the receiver's current prototype. | Deletion, non-default descriptors and other layouts use the general property representation |
| Regular expressions | Cache up to 64 compiled patterns. Keep each object's properties and `lastIndex` separate. | Conversions that run user code and changes to the receiver, methods or flag accessors that require observable lookups |
| Startup | Pack the standard library into Wasm. Reuse a prepared image for sessions created from the same `WebAssembly.Module`. | A new module pays the first initialization cost. Each session gets its own memory. |

## Measurements on Windows x86-64

These measurements compare `e4a1d40` and `5e37c5b` on an AMD Ryzen AI 9 HX 370. The tests ran one at a time while other applications were active. The results depend on the workload and the machine.

### V8 Benchmark Suite v7

The native comparison used the official QuickJS 2026-06-04 x86-64 binary. Chrome 159 and Firefox 162 ran both Flat JS builds and a Wasm build of the same QuickJS release in a worker. Scores are medians of three complete runs per engine on native x86-64, six in Chrome and three in Firefox. Each build ran first, second and last equally often. Higher scores indicate higher throughput.

| Host | Earlier Flat JS | Updated Flat JS | Speedup | QuickJS | QuickJS / Flat JS | Flat JS share |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Native x86-64 | 278 | 389 | 1.40× | 1489 | 3.83× | 26.1% |
| Chrome Wasm | 260.5 | 354 | 1.36× | 1136.5 | 3.21× | 31.1% |
| Firefox Wasm | 312 | 414 | 1.33× | 1583 | 3.82× | 26.2% |

Speedup compares the two Flat JS median scores. The last column divides the updated score by the QuickJS score. Native tests used the same logical processor.

In the first two Chrome rounds, the same QuickJS build scored 1,101 and 1,779. Three additional rounds in reverse order covered all six orderings. The Chrome median includes all six rounds. The following scores appear in the order of measurement, with corresponding rounds in each column.

| Host | Earlier Flat JS | Updated Flat JS | QuickJS |
|---|---|---|---|
| Native x86-64 | 278, 258, 334 | 389, 419, 374 | 1489, 1490, 1403 |
| Chrome Wasm | 207, 278, 263, 241, 258, 319 | 277, 264, 394, 314, 398, 458 | 1101, 1779, 1126, 1147, 1064, 1272 |
| Firefox Wasm | 318, 312, 297 | 414, 422, 411 | 1584, 1570, 1583 |

RegExp had the largest speedup on native x86-64 (3.50×). EarleyBoyer had the largest speedup in both browsers (3.31× in Chrome and 2.79× in Firefox).

Some component scores fell. On native x86-64, Crypto scored 0.87× its earlier median. In Chrome, Richards scored 0.83×, DeltaBlue 0.79×, Crypto 0.80× and NavierStokes 0.90×. Each of these cases ran faster in at least one round and slower in another. The suite calculates its overall score within each run, so it can differ from the geometric mean of the eight component medians.

### Project programs and debugging

In Node 24.18.0, the geometric mean speedup over 26 Wasm programs was **2.07×**. Each pass alternated the two builds, ran two warm-ups and measured 21 executions per build with a budget of one million instructions per call. Each case uses the median of three ratios, one for each pass. A ratio divides the earlier median time by the updated median time.

| Workload | Speedup |
|---|---:|
| Numeric loop | 16.88× |
| Dense `for…of` | 21.77× |
| Array callbacks | 17.25× |
| Sort with comparator | 15.55× |
| Small calls | 2.49× |
| Mixed object layouts | 1.46× |
| String indexing | 2.53× |
| Typed array bulk operations | 1.18× |
| JSON round trip | 1.02× |
| Array copies | 0.95× |
| String building | 0.99× |

The table shows selected cases, including both median slowdowns. Across three passes the array copy ratio ranged from 0.94× to 1.04×, and string building ranged from 0.97× to 1.02×.

QuickJS ran the project cases 1.12× as fast on native x86-64, 1.73× as fast in Chrome and 1.57× as fast in Firefox, using the geometric mean of the time ratios. The project cases give short loops and library operations more weight than the standard suite does.

The Rust interpreter can combine instructions during bulk execution even when every program position remains addressable. Enabling the debugger keeps bindings and frames observable and limits which operations can be combined. Across the project cases this multiplied bulk execution time by 2.40× in Chrome and 2.28× in Firefox. Returning from Wasm after every instruction multiplied those times by another 4.17× and 3.86×, respectively.

With one breakpoint, checking source changes in Wasm improved stepping by 3.26× to 7.86× in Chrome and 2.83× to 7.09× in Firefox. Each test compared both stepping methods on the same build and verified the result, instruction count, visible changes and breakpoint hits. The four programs covered a numeric loop, property accesses, recursive calls and array iteration. These timings exclude rendering and simulation.

With the debugger off and a budget of one instruction, the geometric mean speedup over the earlier build was 1.29× across seven cases. Callbacks and sorting improved the most. Recursive calls, small calls and `for…of` took longer in this mode. Each pass included seven measured executions per build.

### Startup, size and memory

The startup test used already compiled modules under normal processor scheduling. Each figure is the median of 95 creations after seven warm-ups. Fresh instantiation and `vm_new` rose from 3.87 ms to 5.42 ms. This path unpacks and initializes the library. Repeated `RustVmSession` creation fell from 3.90 ms to 0.79 ms through image reuse. The public `createSession()` API already cached its initialized bridge. It went from 1.09 ms to 1.05 ms.

The release Wasm shrank from 5.88 MB to 4.95 MB (15.9%). At gzip level 9 the reduction was 6.8%. Both builds include Intl and Temporal.

Retaining 30,000 ordinary objects with ten fields each increased VM-accounted memory by 22.67 MB on the earlier build and 7.31 MB on the updated build. The measurement includes the array holding those objects, with collection before and after. With 17 fields the objects used the general representation and the two totals were nearly identical.

## Checking behavior

For these revisions the Rust Test262 runner passed 102,843 of 102,941 scenarios. The same 98 failures had identical messages on both revisions. The separate module runner passed all 2,574 scenarios. The Rust tests passed with ordinary collection and with forced collection.

The arena comparison used the same VM build with the previous JavaScript stepping loop and with source checks inside Wasm. Step, Step In, breakpoints, barriers and pacing reached the same stops and ticks in Chrome and Firefox. Snapshot tests included paused calls, host and compiler requests, and restores between builds.

## Reproduce a comparison

With dependencies installed and the `wasm32-unknown-unknown` Rust target available, run `npm run build` and `npm run build:rust-vm`. Save a copy of `lib/wasm-lab/core-rust-linear.wasm` before switching builds. Rebuild after switching, then run the following commands.

```sh
node scripts/bench-rust-runtime.cjs path/to/earlier.wasm
node scripts/bench-rust-v8.cjs path/to/tests/bench-v8/combined.js path/to/qjs
```

The first command alternates the two Wasm builds on the same words and checks every result against Node. It reports median elapsed milliseconds, where lower is faster. Set `ROUNDS` to change the sample count, `FILTER` to select names by regular expression and `FUEL` to set the budget per call. `FUEL=1` measures returning to JavaScript after each instruction. Arena timing also depends on source stops, host services and rendering.

The second command runs the V8 Benchmark Suite v7 from the [QuickJS extras archive](https://bellard.org/quickjs/) in a release build of the native Rust VM and the specified QuickJS executable. Set `ROUNDS=3` or higher for alternating runs. Higher scores are faster. Compare the medians of the suite's overall scores. The suite varies the amount of work during each run, so total process time measures a different quantity.

The project cases isolate particular operations. Use both sets of results when judging an optimization. A loop that sums numbers can run much faster than one that allocates objects or calls user code on each iteration.
