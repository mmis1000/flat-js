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

| Work | What the runtime can do | When it uses another path |
|---|---|---|
| Arithmetic | Combine local reads with arithmetic, shifts, bitwise operations or a store. Convert booleans, null and undefined directly for numeric operators. Recheck a property write after the right-hand side. Preserve negative zero and unsigned shift results. | Conversions that call user code, symbols, BigInt and protected bindings |
| Loops | Combine local reads, comparisons, assignments and branches. Batch simple numeric updates in source order. | An escaping binding, an observable conversion, a pending collection, insufficient fuel or a debugger stop |
| Arrays | Read and overwrite present dense elements directly. Run complete iterations of `map`, `filter`, `forEach`, `reduce` and stable merges when the callback is simple. | Holes, custom iterators, setters and callbacks that can call user code |
| Typed arrays | Check current view bounds for indexed operations. Compare groups of four elements in exact fixed-width searches. | Observable value conversions, detached buffers and out-of-bounds views follow their individual rules. Floating-point zero and NaN use numeric comparison. |
| Calls and construction | Keep private caller bindings off the heap during ordinary calls. Reuse prologue layouts and forward short argument lists. Read a checked `this` binding and initialize simple receiver fields directly. | Escaped scopes, observable frames, mapped parameters, accessors, cross-realm calls and custom prototype behavior |
| Objects | Store up to four values inside the object and share layouts through 64 ordinary data properties. Recheck cached positions on the live prototype chain. | Deletion, non-default descriptors and larger layouts use the general property representation. |
| Regular expressions | Cache up to 64 compiled patterns while keeping `lastIndex` and properties separate. Match Latin-1 text directly, reuse capture spans and run bounded literal replacements in Rust. | Altered flag accessors, custom methods, callbacks, dollar substitutions, sticky patterns and potentially large replacements use the ordinary replacement path. |
| Startup | Pack the standard library into Wasm. Reuse a prepared image for sessions created from the same `WebAssembly.Module`. | A new module pays the first initialization cost. Each session gets its own memory. |

Each property site remembers positions for up to four layouts. A hit reads the current value. A miss can continue at the current prototype, preserving the original receiver. Replacing a method, changing a prototype or introducing an accessor takes effect on the next access.

A plain call can defer allocating the caller’s private environment until another operation needs a handle to it. The VM publishes these environments in groups of up to 64 and counts them when deciding whether to collect. The debugger, garbage collector and snapshot code see ordinary heap handles. Each call that needs an `arguments` object still gets its own.

## Batch 2 measurements on Windows x86-64

These tests compare `86abb6e` with `c0437eb` on an AMD Ryzen AI 9 HX 370. The two builds use the same compiler, bytecode format, guest standard library and portable snapshot schema. Both include Intl and Temporal. I ran the starting build again alongside the updated build to account for changes in machine load.

### V8 Benchmark Suite v7

I ran complete suites under each of the six orders of the earlier VM, the updated VM and QuickJS 2026-06-04. The native Rust wrapper and the official QuickJS x86-64 binary ran on the same logical processor. Chrome 159 and Firefox 162 each ran all three Wasm builds in a worker. Each browser round used a fresh profile.

The table uses median suite scores. Higher is faster. Speedup divides the updated score by the earlier one. The last column divides the updated score by the QuickJS score. For example, 657 is 41.2% of 1,595.5, so the native QuickJS score is 2.43 times the updated native score.

| Host | Earlier Flat JS | Updated Flat JS | Speedup | QuickJS | QuickJS / updated Flat JS | Updated Flat JS share |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Native x86-64 | 454.5 | 657 | 1.45× | 1595.5 | 2.43× | 41.2% |
| Chrome Wasm | 279.5 | 376 | 1.35× | 1091 | 2.90× | 34.5% |
| Firefox Wasm | 431.5 | 553.5 | 1.28× | 1623.5 | 2.93× | 34.1% |

The updated VM scored higher in all 18 paired runs. All eight component medians increased on every host. RegExp gained the most, followed by RayTrace. The four Chrome components that lost ground in the first batch all improved relative to the starting build here. Individual results varied. Chrome’s Richards score fell in two of six rounds.

The reference VM scored 279.5 in Chrome in this run. The same interpreter scored 354 in the first batch. Each speedup uses the reference score measured alongside the updated build.

| Workload | Native x86-64 speedup | Chrome Wasm speedup | Firefox Wasm speedup |
| --- | ---: | ---: | ---: |
| Richards | 1.41× | 1.35× | 1.16× |
| DeltaBlue | 1.33× | 1.27× | 1.10× |
| Crypto | 1.13× | 1.10× | 1.07× |
| RayTrace | 1.65× | 1.52× | 1.43× |
| EarleyBoyer | 1.35× | 1.20× | 1.17× |
| RegExp | 2.47× | 2.31× | 2.46× |
| Splay | 1.24× | 1.24× | 1.29× |
| NavierStokes | 1.10× | 1.08× | 1.09× |

The suite combines component scores within each run. The table shows the six resulting scores for each engine in measurement order.

| Host | Earlier scores | Updated scores | QuickJS scores |
| --- | ---: | ---: | ---: |
| Native x86-64 | 443, 458, 470, 468, 451, 448 | 649, 654, 661, 667, 660, 645 | 1611, 1589, 1602, 1624, 1582, 1558 |
| Chrome Wasm | 289, 274, 300, 285, 259, 265 | 404, 381, 378, 355, 374, 339 | 1123, 1168, 1029, 1168, 1043, 1059 |
| Firefox Wasm | 432, 437, 388, 430, 431, 445 | 546, 583, 549, 558, 545, 580 | 1615, 1639, 1590, 1672, 1604, 1632 |

### Project programs and debugging

Both builds ran the same 26 programs on each host. The overall speedup is the geometric mean of the per-program ratios. The “Faster” column counts ratios above 1 at the precision of the harness. A ratio divides the earlier time by the updated time. The strongest and weakest results are individual program ratios.

| Host | Overall speedup | Faster | Strongest result | Weakest result |
|---|---:|---:|---|---|
| Native x86-64 | 0.995× | 13 of 26 | Global methods 1.114× | Properties 0.854× |
| Chrome Wasm | 1.039× | 19 of 26 | Global methods 1.236× | `for…of` 0.879× |
| Firefox Wasm | 1.056× | 20 of 26 | Global methods 1.282× | Joins 0.975× |
| Node Wasm | 1.053× | 21 of 26 | Callbacks 1.22× | Joins 0.96× |

The native run used eight pairs of processes with five timed executions per build after two warm-ups. The browsers alternated nine pairs of five-run blocks after three warm-ups and repeated them with the other build first. Each ratio uses the median of the block averages on each build.

The native property case alternates one write with two reads of a six-field object. The slowdown also appeared with both smaller and larger objects, while isolated reads and writes stayed close to the earlier build. Rebuilding identical Rust source in another directory recovered part of the difference. A trial separated read-only cache hits from lookups that update the cache. Both versions continued a miss from the first unresolved object. The trial improved the native case by 9% against the control, but throughput across seven larger Wasm workloads fell 4.8%. I kept the existing lookup in `c0437eb`.

The main Node 24.18.0 comparison alternated builds on one logical processor over three passes with a million instructions per call. Each pass timed 21 executions per build after two warm-ups and compared the median times. The table gives the median, minimum and maximum of the three ratios. All results matched Node.

| Workload | Median speedup | Minimum | Maximum |
| --- | ---: | ---: | ---: |
| numeric loop | 0.97× | 0.96× | 0.98× |
| global methods | 1.20× | 1.19× | 1.20× |
| recursive calls | 1.03× | 1.03× | 1.05× |
| small calls | 1.03× | 1.03× | 1.09× |
| closure | 1.04× | 1.03× | 1.08× |
| properties | 1.01× | 0.93× | 1.05× |
| mixed layouts | 1.05× | 0.93× | 1.07× |
| methods | 1.11× | 1.07× | 1.18× |
| allocations | 1.12× | 1.10× | 1.14× |
| for of | 1.08× | 0.92× | 1.59× |
| callbacks | 1.22× | 1.12× | 1.26× |
| sort | 0.98× | 0.84× | 1.28× |
| typed arrays | 1.08× | 1.02× | 1.15× |
| strings | 1.04× | 0.93× | 1.07× |
| JSON round trip | 0.98× | 0.90× | 1.00× |
| retained objects | 1.06× | 1.01× | 1.09× |
| typed bulk | 1.02× | 0.95× | 1.06× |
| array copies | 1.08× | 1.05× | 1.11× |
| joins | 0.96× | 0.93× | 1.09× |
| map and set | 1.00× | 0.98× | 1.11× |
| string building | 1.09× | 1.04× | 1.14× |
| numeric casts | 1.05× | 1.04× | 1.08× |
| map lookups | 1.07× | 1.06× | 1.12× |
| string indexing | 1.02× | 0.86× | 1.08× |
| function values | 1.03× | 0.94× | 1.27× |
| collection churn | 1.09× | 1.06× | 1.12× |

The numeric loop ran slower in all three passes. Sorting, JSON round trips and joins also had lower medians. With a 100,000-instruction budget the geometric mean was 1.024×. With a single instruction per call and debugging off, seven programs averaged 0.996×. Under normal processor scheduling, two more passes with reversed build order measured 1.05× in bulk and 0.98× for single instructions.

More focused tests in Node show where the runtime saves work. Compound indexed updates ran 1.81× as fast on arrays and 1.85× as fast on typed arrays. Forwarding arguments ran 1.76× as fast. Constructing 64-field objects reached 2.10×. Looking up a missing property on a prototype measured 0.91×. Four small literal RegExp replacements measured 9.58× to 13.27×. The full RegExp benchmark includes other operations and had a smaller gain. Each focused result combines two orders of 13 measurements per build.

The next table compares the updated VM with QuickJS on the same programs and measures the cost of debugging. The native comparison used a QuickJS timing wrapper and five processes per mode. Each process ran two warm-ups and three timed executions. The browser and Node comparisons interleaved seven timed runs after three warm-ups per mode.

The ratios are geometric means across programs. The first ratio reports QuickJS’s lead in throughput. The percentage shows Flat JS throughput as a share of QuickJS throughput. The debugging columns show the time cost of keeping observable frames, then returning to the host after each instruction.

| Host | QuickJS throughput / Flat JS | Flat JS share | Debugger time / ordinary time | Single-step time / debugger time | Flat JS faster |
| --- | ---: | ---: | ---: | ---: | ---: |
| Native x86-64 | 1.14× | 88.1% | 2.39× | 9.57× | 7 of 26 |
| Chrome Wasm | 1.69× | 59.1% | 2.25× | 4.38× | 6 of 26 |
| Firefox Wasm | 1.47× | 67.8% | 2.24× | 4.17× | 7 of 26 |
| Node Wasm | 1.58× | 63.2% | 2.22× | 4.94× | 7 of 26 |

With one breakpoint, checking source positions inside Wasm was 3.22× to 7.41× faster in Chrome and 2.84× to 7.57× faster in Firefox than returning to JavaScript after every instruction. Both methods kept bindings and frames visible. The four cases covered a numeric loop, properties, recursive calls and array iteration. Both methods reached the same instruction counts, source changes and breakpoint hits. The timings exclude rendering and simulation.

### Startup, size and memory

The startup test used already compiled modules and normal processor scheduling. It alternated revisions for seven warm-ups and 95 timed operations per build. The table shows medians. All three operations took 3–4% longer in this run. In a separate run on one logical processor, the two cached operations were 4–5% faster and fresh initialization took 3% longer.

| Operation | Earlier median | Updated median |
| --- | ---: | ---: |
| Fresh instance and vm_new | 5.204 ms | 5.398 ms |
| RustVmSession | 0.676 ms | 0.697 ms |
| createSession | 0.803 ms | 0.831 ms |

The release module went from 4,947,880 to 4,946,140 bytes. At gzip level 9 it grew from 2,122,579 to 2,129,594 bytes. At Brotli quality 9 it grew from 1,898,085 to 1,903,832 bytes.

The table shows the increase in VM-accounted memory for 30,000 retained objects and the array holding them. Each measurement included compaction before and after allocation. Objects with five to sixteen fields already shared their layouts in the starting build. Objects with more than 64 fields still use the general property representation.

| Fields per object | Earlier | Updated |
|---|---:|---:|
| 4 | 4.43 MB | 3.47 MB |
| 10 | 7.31 MB | 7.31 MB |
| 17 | 48.59 MB | 11.15 MB |
| 25 | 54.47 MB | 11.15 MB |
| 64 | 104.64 MB | 18.85 MB |
| 65 | 181.44 MB | 181.44 MB |

With 5,000 active calls and ten additional local bindings per call, the memory in use at a host request fell from 5.09 MB to 4.83 MB during bulk execution. With one instruction per slice it rose from 5,671,849 to 5,677,932 bytes. Uncached activations keep private lists of names and flags. Repeated calls can share these lists while keeping each invocation’s values separate.

### Batch 2 behavior checks

- Test262 passed 102,843 of 102,941 scenarios on each revision. All 98 failures matched by file, mode and message. Both runs used five workers with a 1,536 MiB Node heap setting. With one worker and 6,144 MiB, both modes of `staging/sm/regress/regress-610026.js` passed on both revisions. The other 96 failures matched in the 65-file replay. The separate module suite passed all 2,574 scenarios.
- All 2,033 Jest tests passed with the slow and benchmark cases enabled. All 38 Rust VM tests passed with normal and forced collection. The vendored matcher passed 25 tests in each of three feature configurations.
- In 1,310 executions of 131 programs, both builds agreed at 3,439,898 stops, including host calls, compilation, pauses and debugger inspections. Repeating the comparison with forced collection on the updated VM gave the same results. Additional tests restored raw snapshots within a build and portable snapshots across builds while calls, constructors and callbacks were suspended.
- The Chrome and Firefox arena comparisons matched in all ten cases per browser. They covered visible stops, breakpoints, simulation barriers, pacing and replay.
- The review found an inherited difference for a non-strict function expression named `arguments`. In `const f = function arguments() { return typeof arguments }; f()`, both revisions return `"function"`. [FunctionDeclarationInstantiation](https://tc39.es/ecma262/multipage/ordinary-and-exotic-objects-behaviours.html#sec-functiondeclarationinstantiation) requires the inner arguments object. The existing declaration check treats the function’s self-name as a body declaration and bypasses the new cache.
- At 5,000 active calls, 20 extra locals per call and a single instruction per slice, both builds reached the Wasm allocator limit with quotas of 5.5, 6 and 6.5 MiB. The updated build preserved all 247 successful outcomes in the 270-case comparison and completed eight additional cases. A separate 548-case test varied the starting allocation count near a collection threshold, the stack depth and the slice length. The updated VM retained every previous success and completed 184 more cases under the same limits.

## Batch 1 measurements on Windows x86-64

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

### Batch 1 checks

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
