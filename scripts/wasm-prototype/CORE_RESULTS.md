# Core VM Architecture Benchmark

Node v22.21.0 with V8 12.4.254.21-node.33 on win32 x64.

All five engines execute the exact same `flat-js` bytecode (`compile(src, { evalMode: true })`) and are verified against both Node `vm.runInNewContext` and `lib/runtime.js`.

## Methodology
- **Adaptive batching**: Each (workload, engine) pair is calibrated so every timed batch runs ≥ 10 ms, avoiding both sub-millisecond timer jitter and multi-second stalls.
- **Warm-up & sampling**: 5 warm-up rounds followed by 15 timed rounds, rotating engine order each round.
- **Reporting**: Medians (µs per script) with interquartile spread (`IQR / median %`). Aggregate comparisons use the **geometric mean of per-workload ratios** (true equal weight per workload).
- **Fairness**:
  - `wat-gc` (`core.wat`): Handwritten WasmGC using `i31ref` for unboxed 31-bit ints, `br_table` dispatch, and direct WasmGC structs/arrays.
  - `rust-linear` (`crates/flat-js-vm`): Rust compiled to linear-memory `wasm32-unknown-unknown` with NaN-boxed `u64` values, explicit non-reentrant call frames, fuel-metered flat `match` dispatch, dense `Vec<JsValue>` arrays, inline small `Env` slots, and custom arena mark-and-sweep GC.
  - `kt-tagged` (`Core.kt`, `BOXED = false`): Kotlin/WasmGC with tagged operand stack, tagged `Env` slots, tagged dense JS arrays, and unboxed fast paths (with runtime tag checks) for arithmetic, comparisons, branches, compound assignments, and stack ops.
  - `kt-boxed` (`Core.kt`, `BOXED = true`): Same Kotlin/WasmGC VM with boxed `Any?` stack, `Env` slots, and dense JS arrays.
  - `js-flat` (`lib/runtime.js`): The existing JavaScript `flat-js` runtime.

## Binary Sizes

| Engine | Wasm bytes | Gzip bytes |
| --- | ---: | ---: |
| wat-gc | 4837 | 1765 |
| rust-linear | 319815 | 118238 |
| kt-tagged | 38783 | 17421 |
| kt-boxed | 44469 | 19804 |

## Per-Workload Measurements (µs per script, median ± IQR%)

| Workload | wat-gc | rust-linear | kt-tagged | kt-boxed | js-flat | rust / wat | tagged / rust | js / rust |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| sum128 | 0.46 (±3.6%) | 0.88 (±2.0%) | 5.00 (±2.6%) | 6.20 (±2.0%) | 367.10 (±1.9%) | 1.92× | 5.71× | 419.34× |
| arith32 | 1.04 (±19.6%) | 1.27 (±28.7%) | 8.96 (±10.6%) | 10.01 (±17.9%) | 647.96 (±16.9%) | 1.22× | 7.06× | 510.96× |
| fnSumLoop | 39.39 (±26.1%) | 51.84 (±31.0%) | 499.53 (±13.3%) | 562.95 (±14.8%) | 8664.09 (±11.4%) | 1.32× | 9.64× | 167.15× |
| fnCmpLoop | 33.68 (±7.9%) | 42.31 (±3.5%) | 504.16 (±3.2%) | 544.26 (±4.3%) | 8393.04 (±1.4%) | 1.26× | 11.92× | 198.38× |
| fnArrLoop | 30.09 (±3.9%) | 42.74 (±8.9%) | 452.31 (±7.2%) | 458.23 (±9.1%) | 6947.46 (±3.3%) | 1.42× | 10.58× | 162.57× |
| fnArrMut | 39.97 (±1.2%) | 61.80 (±1.1%) | 588.93 (±1.1%) | 632.21 (±6.8%) | 11418.04 (±1.9%) | 1.55× | 9.53× | 184.77× |
| floatLoop | 12.93 (±4.3%) | 14.96 (±5.0%) | 137.68 (±8.9%) | 139.10 (±3.7%) | 2898.24 (±3.1%) | 1.16× | 9.20× | 193.71× |
| mixedEq | 51.41 (±3.4%) | 79.85 (±5.0%) | 664.31 (±4.2%) | 705.49 (±6.2%) | 13932.30 (±3.4%) | 1.55× | 8.32× | 174.49× |
| fnCallLoop | 22.84 (±2.6%) | 39.12 (±3.9%) | 300.91 (±6.1%) | 295.06 (±3.6%) | 7469.84 (±6.9%) | 1.71× | 7.69× | 190.95× |
| fib15 | 167.08 (±3.5%) | 306.05 (±5.0%) | 2045.07 (±4.5%) | 1901.14 (±2.5%) | 61707.92 (±4.2%) | 1.83× | 6.68× | 201.63× |

## Geometric Mean Summary (Equal Weight per Workload)

| Comparison | Geomean ratio | Interpretation |
| --- | ---: | --- |
| `rust-linear / wat-gc` | **1.47×** | Rust linear-memory Wasm relative to handwritten WAT (`<1` favors Rust) |
| `kt-tagged / rust-linear` | **8.44×** | Rust linear-memory speedup over tagged Kotlin/WasmGC |
| `js-flat / rust-linear` | **220.98×** | Rust linear-memory speedup over JS `flat-js` |
| `kt-boxed / kt-tagged` | **1.06×** | Proper tagging speedup over boxed Kotlin |
| `kt-tagged / wat-gc` | **12.43×** | Handwritten WAT (`i31ref` + `br_table`) speedup over tagged Kotlin |
| `kt-boxed / wat-gc` | **13.18×** | Handwritten WAT speedup over boxed Kotlin |
| `js-flat / wat-gc` | **325.33×** | Handwritten WAT speedup over JS `flat-js` |
| `js-flat / kt-tagged` | **26.18×** | Tagged Kotlin speedup over JS `flat-js` |

## Workload Sources

```js
// sum128 (arithmetic)
1+2+3+4+5+6+7+8+9+10+11+12+13+14+15+16+17+18+19+20+21+22+23+24+25+26+27+28+29+30+31+32+33+34+35+36+37+38+39+40+41+42+43+44+45+46+47+48+49+50+51+52+53+54+55+56+57+58+59+60+61+62+63+64+65+66+67+68+69+70+71+72+73+74+75+76+77+78+79+80+81+82+83+84+85+86+87+88+89+90+91+92+93+94+95+96+97+98+99+100+101+102+103+104+105+106+107+108+109+110+111+112+113+114+115+116+117+118+119+120+121+122+123+124+125+126+127+128
// arith32 (float-arith)
((1*7-3)/2)+((2*7-3)/2)+((3*7-3)/2)+((4*7-3)/2)+((5*7-3)/2)+((6*7-3)/2)+((7*7-3)/2)+((8*7-3)/2)+((9*7-3)/2)+((10*7-3)/2)+((11*7-3)/2)+((12*7-3)/2)+((13*7-3)/2)+((14*7-3)/2)+((15*7-3)/2)+((16*7-3)/2)+((17*7-3)/2)+((18*7-3)/2)+((19*7-3)/2)+((20*7-3)/2)+((21*7-3)/2)+((22*7-3)/2)+((23*7-3)/2)+((24*7-3)/2)+((25*7-3)/2)+((26*7-3)/2)+((27*7-3)/2)+((28*7-3)/2)+((29*7-3)/2)+((30*7-3)/2)+((31*7-3)/2)+((32*7-3)/2)
// fnSumLoop (int-loop)
function run(n){let i=0;let s=0;while(i<n){s+=i;i++}return s}run(500)
// fnCmpLoop (cmp-branch)
function run(n){let i=0;let s=0;while(i<n){if((i&1)===0)s+=i;else s-=i;i++}return s}run(500)
// fnArrLoop (array-read)
function run(n){let a=[1,2,3,4,5,6,7,8];let i=0;let s=0;while(i<n){s+=a[i&7];i++}return s}run(500)
// fnArrMut (array-write)
function run(n){let a=[0,1,2,3,4,5,6,7];let i=0;while(i<n){a[i&7]=a[i&7]+(i&3);i++}return a[0]+a[1]+a[2]+a[3]+a[4]+a[5]+a[6]+a[7]}run(500)
// floatLoop (float-loop)
function run(n){let i=0;let s=0.5;while(i<n){s=s*1.001+0.25;i++}return s}run(200)
// mixedEq (mixed-types)
function run(n){let a=[1,2,null,4];let i=0;let s=0;while(i<n){let v=a[i&3];if(v!==null)s+=v;i++}return s}run(500)
// fnCallLoop (calls)
function f(x){return x*3+1}function run(n){let i=0;let s=0;while(i<n){s+=f(i);i++}return s}run(200)
// fib15 (recursion)
function fib(n){return n<2?n:fib(n-1)+fib(n-2)}fib(15)
```
