# Runtime reuse lab: bounded tasks, resident calls and automation

Experiments 1–3, 2026-12-19. Local synthetic data only. No workspace operations, accounts, paid services or production changes. These are small functional comparisons, not release benchmarks.

| Question | Observation | Decision supported |
|---|---|---|
| One runner for everything? | Three paths returned `28`. Only the embedded `.afb` call reported exhaustion at a 10-unit fuel request; the same package via Burn CLI still returned `28`. Bay has a different ABI and a fixed budget. | Keep `bay-wasm` for import-free pinned tasks. Evaluate `run_afb_bytes` for packaged commands, not the CLI as a substitute for its limits. |
| Keep a worker resident? | With empty per-runner caches, 11 CLI launches finished in less measured time than engine creation, registration and 11 Thrust calls. With populated caches the ordering reversed. | Make residency conditional on demonstrated repetition and an explicit lifecycle; don't start an engine for every workspace by default. |
| Replace the workflow controller? | Flow ran two linked modules, including a bundled rule. The Rust caller supplied triggers, order, state merging, stopping on error and replay. | Reuse Flow for computation of proposals, not as the authority that approves, persists or executes them. |

## Reproduction envelope

- Bay checkout `ba90be0c726681b2a6558830d470b49f8b7226de`, Linux x86-64. [Afterburner 0.3.4](https://github.com/afterburner-sh/afterburner/tree/3b05159f6945331919cc90e026759225fbb6d44e) from `.build/rust/cargo/git/checkouts/afterburner-80f5b7cf1fcabdd5/3b05159`. The checkout is a source pin; released executables below are pinned separately, not asserted to be built from that commit.
- `.build/delivery-tools.0ouXSVYo/burn` 0.3.4 SHA-256 `83f55281a7dba585916a064fc01d20b3b5c195d4814e0bbc4d9c6836f4c79422`; sibling `javy` 8.1.1 `b139108d434a0ccb658a7b83e5e82f6945c6e4c26f25fd74cb4a3ac681bb3fa6` (only for the unsuccessful JS package route). `.build/bay-wasm/target/debug/bay-wasm` `3cd54060ab0e0a94b9531fec8a315b861c170f7e2e8c2ade159028b54e2bbe6b`; target metadata rustc `1.100.0-nightly (f7d782a3b 2026-08-19)`.
- Used `mktemp -d` under `.build` and a disposable `HOME`, clean environment (`env -i`, `/usr/bin:/bin`, explicit tool paths), one job and `RAYON_NUM_THREADS=1`. All experiment commands ran under `systemd-run --user --scope -q -p CPUQuota=150% -p MemoryMax=3G -p MemorySwapMax=0 -p TasksMax=256`. Checked PSI, memory and disk; delayed linking during high pressure. For timed batches required memory PSI `full avg10 < 1` and ≥8 GiB available at admission. No concurrent load generation. The host was shared, not CPU-isolated.
- For the main series, create **separate empty `TMPDIR`s** for the embedded command, Burn command, resident Thrust, Burn UDF and Flow. Reuse each only within its own series. Afterburner's `wasm_engine::private_cache_dir` uses the temporary directory, not `HOME`. The Thrust, CLI UDF and Flow directories each occupied about 13 MiB after use. Earlier exploratory runs used the OS default temp location, without clearing caches. Empty temp directories do not imply cold OS page caches.
- No dependency rebuild. Used rustc `1.100.0 (0ef1bc386 2026-11-09)` from `.build/rust/rustup/toolchains/1.100.0-x86_64-unknown-linux-gnu/bin`, debug rlibs under `.build/gents-lab/full-check/debug/build` (`D`), Gents `1.0.0-rc8` lock: Wasmtime 51.0.1, `wat` 1.263.0, `serde_json` 1.0.157, `fastrace` 0.7.18, Kovan 0.2.6. Bay's own lock also pins Wasmtime 51.0.1. The existing `afterburner-bf7943e3753ca060` fingerprint has **`afb-run-slim`, `wasm-slim`, `compile`, `ts`**; this is a real slim-path invocation, not a minimal-features size or compile-time measurement. `afterburner-wasi-524207b228411e2a` had no optional features.

To reproduce the linking approach, use Bash in the disposable directory (`A` and `D` absolute as above), with rustc on PATH. The snippets below specify the driver logic; no installed provider, patched dependency or permanent test harness is needed.

```bash
opts=(--edition=2024 -Cdebuginfo=0 -Clink-arg=-Wl,--threads=1 -Clink-arg=-Wl,--strip-debug -Ldependency=.)
for d in "$D"/*/*/out; do opts+=(-Ldependency="$d"); done
for c in afterburner-core afterburner-wasi afterburner afterburner-afb kovan-map kovan-channel kovan-queue fastrace libc wat; do
  n=${c//-/_}; f=("$D/$c"/*/out/lib$n-*.rlib); opts+=(--extern "$n=${f[0]}")
done
opts+=(--extern serde_json="$D/serde_json/69ae1fb15eeac655/out/libserde_json-69ae1fb15eeac655.rlib")
for n in flow thrust; do
  rustc "${opts[@]}" --crate-type=rlib --crate-name afterburner_$n "$A/crates/afterburner-$n/src/lib.rs"
  opts+=(--extern afterburner_$n=libafterburner_$n.rlib)
done
rustc "${opts[@]}" probe.rs
```

Only one matching rlib per loop dependency in this cache; `serde_json` is selected explicitly to match `afterburner-core-3131bf23b1daa841`. Artifact hashes are local build identifiers, not portable package versions. `afterburner-flow` and `afterburner-thrust` were compiled directly from their pinned sources against the cached slim backend, not enabled via a full default-feature facade build.

## 1. Same computation, different interfaces

Use the **same WAT function** in both modules, no external input. Sum 1 through 10,007 inclusive, modulo 100. Independent oracle `10007 * 10008 / 2 = 50075028`, hence `28`. No overflow or host work inside the loop. This isolates the command and task interfaces, not arbitrary data transport.

```wat
(func $k (result i32) (local $i i32) (local $s i32)
  (loop $l
    (local.set $i (i32.add (local.get $i) (i32.const 1)))
    (local.set $s (i32.add (local.get $s) (local.get $i)))
    (br_if $l (i32.lt_u (local.get $i) (i32.const 10007))))
  (i32.rem_u (local.get $s) (i32.const 100)))
```

Build each with `wat::parse_str(format!(...))`, substituting the function text for `{K}`. The WASI wrapper prints exactly two decimal digits for this fixture; it is not a general number formatter.

```wat
(module (import "wasi_snapshot_preview1" "fd_write" (func $w (param i32 i32 i32 i32)(result i32)))
  (memory (export "memory") 1) {K}
  (func (export "_start") (local $n i32) (local.set $n (call $k))
    (i32.store (i32.const 0) (i32.const 16)) (i32.store (i32.const 4) (i32.const 2))
    (i32.store8 (i32.const 16) (i32.add (i32.const 48) (i32.div_u (local.get $n) (i32.const 10))))
    (i32.store8 (i32.const 17) (i32.add (i32.const 48) (i32.rem_u (local.get $n) (i32.const 10))))
    (drop (call $w (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8)))))

(module (memory (export "memory") 1) {K}
  (func (export "bay_task_v1") (param i32) (result i64) (i64.extend_i32_u (call $k))))
```

1. Package the first module following `crates/afterburner/src/afb_run/tests.rs::build_compiled_afb("c", wasm_bytes)` at the pin. This is **WAT**, using the fixture's compiled-language tag, not a C build. Manifest `test/fixture@0.1.0`, format `1.0`, entry `source/main`, runtime min `0.1.0`, target `wasm32-wasip1`, empty dependency/extra tables, optional fields absent. `afterburner_afb::pack::Builder::new(manifest, afterburner_core::Manifold::sealed()).precompiled("precompiled/wasm32-wasip1/main.wasm", wasm_bytes).build()?.0` produced `k.afb` (520 bytes, SHA-256 `3efc21a3c3dc115377a3033051be190dca426f98b90899b108fedcecf386087f`). Read once into memory; call `afterburner::run_afb_bytes(&bytes, req)` six times in one process. Construct a fresh `AfbRunRequest` with `fuel: Some(5_000_000)`, `memory_bytes: Some(4_194_304)`, `timeout: Some(Duration::from_secs(5))`, remaining fields default. Time only the call with `Instant`.
2. Alternate six pairs of new processes, Burn first: `burn --sandbox --fuel 5000000 --memory 4194304 --timeout 5000 run k.afb`, then `bay-wasm task-v1`. Python `perf_counter_ns` around `subprocess.run(input=..., capture_output=True, timeout=15)` includes startup, pipes and exit. Burn input empty. For Bay use the second module (`k.wasm`, 134 bytes, SHA-256 `f8e120cd67f90fee893e0d3eb3649f28fc93c2f03c0d2f3772ae8cf8d4d38197`); send the raw 32-byte pin, 4-byte big-endian module size, module bytes and no payload. See [protocol and fixed limits](../../tools/bay-wasm/README.md). The lab driver calculated the digest from the synthetic module before timing; real approvals must pin it independently.

| Path | First (µs) | Next five in order (µs) | Median of next five (µs) |
|---|---:|---|---:|
| `run_afb_bytes` | 9,787 | 664, 332, 325, 326, 322 | 326 |
| Burn `run` | 678,556 | 35,588, 38,344, 33,264, 38,653, 29,871 | 35,588 |
| Bay `task-v1` | 232,625 | 12,566, 10,526, 11,317, 10,959, 11,697 | 11,317 |

All 18 results: exit 0, stdout bytes `32 38` hex, empty stderr. Embedded reported 120,116 fuel each. First-launch outliers are not repeatable startup costs: in the earlier default-temp series first times were 8,915 / 38,415 / 10,409 µs respectively. The embedded timing excludes host startup and file read; neither the binaries' build profiles nor their interfaces are identical. Do not interpret ratios as engine throughput.

**Limits are not interchangeable.** Replacing only the fuel value with `10` yielded `OutOfFuel`, 10 consumed, empty streams in the embedded call. Burn `run` still exited 0 with `28` in both series. The pinned [CLI command path](https://github.com/afterburner-sh/afterburner/blob/3b05159f6945331919cc90e026759225fbb6d44e/crates/afterburner/src/cli/run.rs#L285-L307) constructs options with argv and calls `run_command` with `None`; flag acceptance is not evidence of enforcement. Bay has no per-call fuel override. No inference about enforcement of the other CLI flags, timeout precision, or equivalent fuel accounting across engines.

**Failed route:** `burn --sandbox new lab`, replace `source/main.js` with `module.exports = d => d.length;`, then `burn --sandbox package lab -o plain.afb`. `run plain.afb` refused the missing precompiled member. `burn --sandbox compile lab -o len.afb` with Javy succeeded (411,958 bytes), but piping JSON `"hello"` into `burn --sandbox run len.afb` produced an `unreachable` command trap. `burn --sandbox --mode wasm thrust lab/source/main.js` with the JSON string returned `5`. This does not establish the trap's cause or that all compiled JS fails. Do not assume a packaged command consumes the Thrust JSON protocol.

## 2. Resident Thrust versus one launch per request

Use the following `udf.js` with a final LF (SHA-256 `e00cb1ebe3202ad2619545dde93bc348436bdf4a8e89e5da0c6de5149a7884db`):

```js
module.exports=d=>{let s=0;for(let i=1;i<=d.n;i++)s+=i;return s%100}
```

Send `{ "n": n }` sequentially for `10007, 0, 1, 42, 10007, 10, 100, 10007, 42, 1, 10007`. Expected `28, 0, 1, 3, 28, 55, 50, 28, 3, 1, 28`, checked against integer `n*(n+1)/2 % 100`. No parallelism or artificial wait between calls.

- Resident: `afterburner_thrust::ThrustEngine::new(ThrustEngineConfig { compute_workers: 1, io_workers: 0, ..Default::default() })?`; `register(include_str!("udf.js"))?` once. Time each `engine.thrust_sync(&id, value, afterburner_flow::default_fuel_gauge(), None)?` after constructing the JSON value. Inspect `stats()` then `shutdown()`. Time construction and registration separately. Start another fresh driver process reusing the same temp directory for series two.
- One-shot: invoke `burn --sandbox --mode wasm --fuel 1000000000 --memory 67108864 --timeout 30000 thrust udf.js` each time. Python `json.dumps` input, captured output with trailing whitespace stripped, same external timing as experiment 1. Flags match the requested gauge, not a proof of equal enforcement. Repeat all 11 with the CLI's own populated temp directory.

| Series | Create + register (ms) | First call (ms) | Median calls 2–11 (ms) | Sum of 11 calls (ms) | Including measured setup (ms) |
|---|---:|---:|---:|---:|---:|
| Thrust, empty cache | 2932.402 + 19.000 | 3.255 | 0.610 | 13.003 | 2964.405 |
| CLI, empty cache | included | 1792.265 | 66.108 | 2456.652 | 2456.652 |
| Thrust, populated cache | 21.422 + 15.250 | 2.648 | 0.639 | 11.749 | 48.421 |
| CLI, populated cache | included | 67.919 | 66.982 | 738.775 | 738.775 |

All 44 outputs matched. Each resident series reported 11 queued and completed, zero rejected or overloaded. The in-process totals omit process creation, shutdown, any IPC and external authorization; the CLI totals include process and pipe overhead. This compares actual integration choices, not just scheduler cost. The CLI is a UDF launch, not a full managed application session. The cache and startup effect matters more here than the arithmetic. No claim about multi-tenant isolation, concurrency, sustained memory, cancellation, update rollout or a universal break-even count. A resident service would need an owner for shutdown, idle eviction, admission, invalidation and per-request authorization.

## 3. FlowEngine: workspace cost-review proposal

A synthetic workspace trigger carries projected operation costs and a cap. No real action takes place. Use `afterburner_flow::FlowEngine::new()` once; default per-step gauge 1 billion fuel, 64 MiB, 30 s. Load the first line twice with `load`; compare IDs. Use the second line as the entry of `load_bundle` and the third as its only named module, `./rule`.

```js
module.exports=c=>{if(!Array.isArray(c.$trigger.costs))throw Error('missing costs');return c.$trigger.costs.reduce((a,b)=>a+b,0)}
module.exports=c=>({action:require('./rule')(c.$last,c.$trigger.cap),sum:c.total})
module.exports=(n,cap)=>n>cap?'review':'record'
```

Initialize `c = json!({"$trigger":{"costs":costs,"cap":cap}})` afresh each time. Call `execute(&a,&c)`, stop that chain on error; otherwise `c = afterburner_flow::chain::merge(c,"total",value)`. Execute `b` with the updated chain, merge under `proposal`. `merge` also updates `$last`. Measure both executions and merges, excluding input creation and printing.

| Costs | Cap | Observed proposal or stop | µs |
|---|---:|---|---:|
| `[4,7]` | 10 | `{"action":"review","sum":11}` | 1,270 |
| `[3,7]` | 10 | `{"action":"record","sum":10}` | 888 |
| `null` | 5 | Step 1 trapped (`unreachable`, stderr `Error: missing costs`); caller skipped step 2 | not timed |
| `[]` | 0 | `{"action":"record","sum":0}` | 918 |
| `[4,7]` | 10 | Same proposal as first run | 989 |

Fresh-cache engine creation took 3.015 s, excluding loads. Duplicate load returned the same ID. `cache_stats()` was `(1 hit, 2 misses)` both after loading and after executing; these are not per-step execution counters. Outputs retained `$trigger`, `total` and identical `proposal`/`$last`. After `unload(&a)`, calling it with valid `[1]` returned `Err(ScriptNotFound)`. The error did not prevent the next independent chain. Repeating a trigger **recomputed** a proposal; this is not evidence of deduplication or exactly-once effects.

The example validates only that `costs` is an array. A real caller must validate schema, numeric ranges, permitted destinations and the current approval before acting. Nothing here exercised durable state, recovery after process loss, rollback or external effects. The host still needs to own those semantics. Finally, review the pinned [Business Source License and additional-use terms](https://github.com/afterburner-sh/afterburner/blob/3b05159f6945331919cc90e026759225fbb6d44e/LICENSE) before deciding on commercial embedding or hosted distribution. This non-production experiment grants no deployment clearance.
