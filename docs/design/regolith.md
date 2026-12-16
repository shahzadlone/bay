# Local metadata: Regolith and the Bay CLI

**Decision: keep the file journal authoritative.** A developer opening a second terminal should not need to stop the first terminal's dashboard to save a checkpoint. Build `bay -i` around a generation-checked in-memory index. Do not require a database daemon, a new Rust toolchain or a database per workspace. Keep Regolith on the [execution and Trials roadmap](execution-and-trials.md#regolith-evaluate-the-local-metadata-layer-first) for a different problem: sustained transactional writes by a shared controller.

This is a historical Linux storage experiment, not an integration or a release guarantee. The first useful candidate for a future adapter is a stream of **Trial completion and evaluation receipts** from Harbor or Gents. A fast key lookup alone is not a reason to change who owns recovery.

## Why the workload matters

| Operation | Approved design | Reason |
| --- | --- | --- |
| Short CLI command | Read the authoritative local records required by the operation. | Writable database startup on the tested HDD cost more than a complete `bay list`. |
| Open console | Build an ordered index in memory. Watch for changes, check UUID and generation, periodically reconcile, and rescan after missed events. | The cheapest resident reads did not need a second durable store. |
| Apply, promote, admit a writer, release a pin or remove an object | Revalidate under the appropriate lock against committed state. Refuse stale approval. | A cache hit is neither permission nor proof of ownership. |
| Many concurrent results | First measure actual contention. If material, trial one host-owned batch writer behind the existing typed interface. | A shared Regolith handle improved durable throughput, but independent writable opens conflict. |
| Files, binaries, checkpoint payloads and guest disks | Keep in the filesystem or content store. | Compaction rewrites inline values. A database snapshot does not capture project files. |
| Peer exchange | Keep authorized DefraDB projections, PINC transport and Vera policy separate. | Local transactions do not provide distributed fencing or authorize peers. Never open DefraDB's private store. |

## Test boundary and repeat protocol

- **Engine:** [Regolith v0.2.6, commit 6621f2e](https://github.com/sourcenetwork/regolith/tree/6621f2e681e9e49b59c6ba9a5bbbbe9d13611205), matching the [DefraDB.rs fixture pin](https://github.com/sourcenetwork/defradb.rs/blob/9c9d52ae78eb/Cargo.toml#L328-L329). The [manifest](https://github.com/sourcenetwork/regolith/blob/6621f2e681e9e49b59c6ba9a5bbbbe9d13611205/Cargo.toml) requires Rust 1.99; Bay targeted 1.85. The isolated optimized probe used Cargo 1.100.1, not the Bay workspace toolchain. Local release Bay executable SHA-256: `04a1ea4b0141974fc9d0f9e3105397ab631261a131f83575f42b5862bf69a995`.
- **Host:** Linux x86-64, rotational HDD, Btrfs. Use a private disposable `HOME` and absolute `BAY_HOME`. Generate the fixture on tmpfs and copy the registry to disk before timing. Never use a personal registry, credentials, workloads or live VMs. No global cache eviction. Temporary binaries, probes and datasets were removed. This is a protocol for reconstructing the comparison, not a checked-in benchmark executable.
- **Fixture:** `bay init`, then `bay enroll NAME --empty --network off --yes` for 50 unique names. Run `bay checkpoint --id NAME --label LABEL` three times each. Export `bay list --json` and each `bay checkpoint list --id NAME`. The result was 50 real offline Draft summaries and 200 real history points including Beginning. Add 16 synthetic digest-to-workspace tool references. This is not a fleet of running agents or a large project tree.
- **Data:** Compact sorted-key JSON, 266 values, 125,384 bytes. Six-digit ordered keys starting at 100000 for workspaces, 200000 for history in groups of four and 300000 for tools. Check every value byte-for-byte and verify ordered dashboard output before timing. Store initial database rows in one write batch. Repeat byte comparison after the 24 additional writes at 400000–400023.
- **Controls:** One shared-locked file per value, with known keys for reads. Writers take a blocking exclusive directory lock, stage, sync the file, rename and sync the directory. This serializes writes; it is not the complete Bay locking, validation or checkpoint path. The memory control rebuilds an ordered map from all files and protects it with a read/write lock. The packed control reads and splits one precomputed 50-row summary; it does not pay to regenerate or validate it.
- **Engine settings:** Embedded and Standard mean `Options::embedded()` and `Options::default()` respectively, both explicitly using `Immediate`. Eventual means Embedded with `Eventual`. The former waits for synchronization; the latter can acknowledge before durable storage. Compare like guarantees. Measure storage calls inside the probe, not process spawning, except for the separately timed actual CLI.

## Opening a terminal

Fresh processes, warm filesystem caches. Time from opening the store through fetching the first 50 rows, not a reboot or a cold-device measurement. Rotate the five primary configurations across 11 samples. The separate read-only and packed controls used 21 samples, verified 10,200 dashboard payload bytes and ran after adding the receipt records. Compacted writable and tmpfs controls used 11 samples. P95 is nearest rank; with 11 samples it is the slowest observation.

| First page | Median ms | P95 ms |
| --- | ---: | ---: |
| Locked files | 0.402 | 0.468 |
| Rebuild all rows in memory | 2.182 | 2.385 |
| Embedded writable | 105.735 | 369.006 |
| Standard writable | 107.020 | 123.849 |
| Eventual writable | 106.945 | 140.161 |
| Packed summary only | 0.026 | 0.033 |
| Embedded read-only, uncompacted | 0.383 | 0.437 |
| Embedded read-only, compacted | 0.262 | 0.308 |
| Embedded writable, compacted | 32.097 | 40.559 |
| Embedded writable, tmpfs | 0.492 | 0.626 |

Actual CLI wall time across 21 invocations each, including spawn and output: `bay list --json` **5.430 ms median / 5.812 ms P95**; `bay checkpoint list --id NAME` **4.974 / 5.140 ms**. Compare returned JSON with the original fixture. These include more work than the probes and do not measure interactive rendering, Git inspection or hashing a dirty tree.

Storage and database layout matter. The tmpfs result does not predict SSD performance or power-loss durability. Switching to Eventual did not remove writable startup cost. A packed summary is an interesting control, not permission to trust a stale file.

### Two-terminal ownership test

Hold one handle in a child while an independent process attempts another open against the same database. Reader + reader succeeded. Reader + writer, writer + reader and writer + writer all refused with a database lock error. After release the reader succeeded. [Read-only open](https://github.com/sourcenetwork/regolith/blob/6621f2e681e9e49b59c6ba9a5bbbbe9d13611205/src/lib.rs#L556-L568) replays the log without rewriting files but [still takes a lock](https://github.com/sourcenetwork/regolith/blob/6621f2e681e9e49b59c6ba9a5bbbbe9d13611205/src/engine/mod.rs#L945-L955). Do not let the console hold an independent database reader that prevents another terminal from writing. Four threads sharing a handle below are a different case.

## Resident reads and memory

Read 50 ordered summaries, four adjacent points for one workspace, or one tool reference. Median / P95 in microseconds. 41 samples for files, 201 for each other control. RSS is median whole-process resident memory after opening and listing, from `/proc/self/smaps_rollup`, not an engine allocation limit or peak.

| Store | Dashboard µs | History µs | Tool µs | RSS KiB |
| --- | ---: | ---: | ---: | ---: |
| Locked files | 335.305 / 404.336 | 30.021 / 30.400 | 6.541 / 8.120 | 2984 |
| Memory | 1.190 / 1.250 | 0.160 / 0.170 | 0.070 / 0.070 | 3184 |
| Embedded | 11.210 / 12.650 | 1.350 / 1.420 | 0.210 / 0.220 | 4756 |
| Standard | 10.600 / 11.211 | 1.350 / 1.390 | 0.210 / 0.240 | 4788 |
| Eventual | 11.270 / 11.750 | 1.390 / 1.440 | 0.220 / 0.370 | 4732 |

For larger paginated views, pin one snapshot across pages rather than combining unrelated generations. Bound its lifetime: long readers can retain old versions. The pilot read a single page, not a full scrolling console under churn.

## Concurrent completion records

Four threads start at a barrier and write six distinct keys each. Each value is the same exported workspace summary, a size proxy, **not** a signed Trial receipt. Check all 24 keys. After reopening, all three database configurations matched all 290 source values. Total includes worker coordination. I/O is the process `write_bytes` delta during the timed section, not a physical-drive write count or deferred background work.

| Store | Total ms | Median write ms | P95 write ms | Write bytes |
| --- | ---: | ---: | ---: | ---: |
| Serialized durable files | 1722.264 | 283.333 | 350.019 | 1753088 |
| Embedded Immediate | 249.768 | 33.344 | 75.003 | 274432 |
| Standard Immediate | 291.233 | 41.168 | 74.935 | 299008 |
| Embedded Eventual | 0.315 | 0.013 | 0.039 | 8192 |
| Memory only | 0.214 | 0.00069 | 0.017 | 0 |

Embedded Immediate finished this one burst about 6.9 times faster than the serialized file control. This is not a Bay throughput claim: no client transport, authentication, signing, competing hosts or real Trial execution. Compare a batched file journal before attributing all of the advantage to a database. Never substitute Eventual or memory for a durable receipt.

## Space, revisions and compaction

Initially the files occupied 1,064 KiB of allocated file blocks versus 140 KiB for each database. This measures `st_blocks × 512` summed over files, excluding directories and unrelated workspace contents. A projection **adds** storage while the original records remain authoritative; this is not an 87% saving on Bay projects.

After the 24 completions, hold a snapshot while rewriting 32 summary keys in each of 40 batches (1,280 synthetic revisions). Check the old first value in the snapshot, release it, wait for `compact_range(None, None)`, reopen and verify all 32 latest revision suffixes. All configurations passed. The revised values were synthetic payloads, not new workspace manifests.

| Profile | Batch median / P95 / max ms | Explicit compaction ms | Allocated KiB before churn → after compaction | Write bytes incl. compaction |
| --- | ---: | ---: | ---: | ---: |
| Embedded Immediate | 41.64 / 458.11 / 2239.51 | 849.97 | 144 → 68 | 4571136 |
| Standard Immediate | 33.39 / 41.71 / 41.73 | 1333.01 | 144 → 56 | 4079616 |
| Embedded Eventual | 0.018 / 0.053 / 274.24 | 991.57 | 144 → 68 | 2334720 |

The [embedded profile](https://github.com/sourcenetwork/regolith/blob/6621f2e681e9e49b59c6ba9a5bbbbe9d13611205/src/options.rs#L1171-L1196) uses a 256 KiB write buffer, no block cache and inline compaction. The worst write took over two seconds. This run did not isolate its cause. Compare a bounded desktop profile with background compaction and measure tail stalls, write amplification and peak memory before choosing settings. Keep blocking work off the interactive request path.

## Failure and consistency experiments

### Writer terminated without close

Use a fresh database and child writer per case. Each atomic batch writes two separate keys with identical 4 KiB payloads encoding the sequence. Flush a pipe acknowledgment after each successful write. Kill only the disposable writer after receiving the target count. Reopen and inspect the full 300-pair key range for gaps, mismatches and missing acknowledged pairs. Times below measure writable reopen, excluding verification.

| Acknowledgments received | Immediate complete pairs | Reopen ms | Eventual complete pairs | Reopen ms |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 2 | 107.08 | 3 | 106.81 |
| 17 | 18 | 107.07 | 19 | 98.20 |
| 35 | 36 | 107.29 | 38 | 98.81 |
| 57 | 58 | 97.61 | 60 | 115.29 |

All eight runs recovered every acknowledged pair, with no gaps, malformed values or half batches. More batches committed than the parent had consumed acknowledgments for. **A lost response does not mean failure.** Reopen and reconcile by stable operation ID before retrying. Do not repeat an external effect inside a transaction retry. The OS and drive stayed running: neither this nor the sync fault tests prove physical power-loss survival.

### Other controls

- **Storage full:** use a private namespace with a 4 MiB tmpfs, never the host volume. Commit a baseline, exhaust the mount with padding, attempt a 64 KiB write. It returned `StorageFull` (errno 28) with no write latch. Remove padding, reopen, verify the baseline remains and the rejected key is absent, then successfully write again. On failure Bay must preserve existing work and history, report no new checkpoint, explain how to free space and allow a reviewed retry. No silent pruning. This did not test a complete checkpoint on a full Btrfs volume.
- **Conflict:** two optimistic Serializable transactions read generation 1 and both propose generation 2 with different receipts. First commit succeeded; second failed; only the winning receipt existed. Use explicit invariant keys for ownership, generation and uniqueness. [Isolation semantics](https://github.com/sourcenetwork/regolith/blob/6621f2e681e9e49b59c6ba9a5bbbbe9d13611205/README.md#transactions) do not promise detection of every new key inserted into a scanned range.
- **Stale projection:** advance one exported source generation without refreshing its index. Full byte comparison rejected the old projection. Rebuild in a fresh directory and check all 290 records. Both uncompacted and compacted rebuild controls also matched; the original Bay CLI inventory remained unchanged. This was detection by the probe, not automatic invalidation in Bay.
- **Upstream faults:** five selected engine tests passed, not the full upstream suite. In a disposable checkout at the pinned revision run the following with a compatible Rust toolchain:

```sh
cargo test --locked -j 4 --lib -- \
  a_failed_sync_fails_every_commit_it_covers \
  a_close_whose_sync_fails_latches \
  recovery_sync_failure_keeps_original_logs_for_retry \
  a_rollback_that_latches_tells_the_write_a_stall_stopped \
  failed_sync_requires_reopen
```

### Follow-up gates

1. **Prove demand.** Capture sustained real receipt traffic, contention or a cross-record invariant that requires transactions. Compare the existing journal, grouped durable file writes and a single-owner adapter with real concurrent clients. Repeat on SSD and HDD, cold and warm, measuring end-to-end latency, idle and peak memory, disk growth and service restart. No new daemon solely to speed up listing.
2. **Keep the first adapter disposable.** Isolate its toolchain, directory and schema. Rebuild from committed generations, not a second writable outbox. Never expose host storage handles to a workload. Stage, verify and sync files and parent directories before committing references. If a write latches or the outcome is uncertain, stop affected mutations and reconcile after reopen.
3. **Require stronger evidence for authority.** Test power interruption, duplicate requests, missing objects, concurrent collection, interrupted migration, old-client fencing and recovery on a second machine. Verify versioned offline export and restore before upgrades: [0.2 can rewrite 0.1 logs one way](https://github.com/sourcenetwork/regolith/blob/6621f2e681e9e49b59c6ba9a5bbbbe9d13611205/README.md#durability). Prove rollback on an independent copy. Never make an opaque database directory the only portable backup.
4. **Separate secrets from metadata.** [Encryption at rest](https://github.com/sourcenetwork/regolith/blob/6621f2e681e9e49b59c6ba9a5bbbbe9d13611205/README.md#encryption-at-rest) uses a key provider and AES-256-GCM-SIV. Key rotation and recovery were not tested. Encryption does not limit an authorized reader of an unlocked database and cannot replace the credential broker, sandbox or vault.

Until these gates are met, keep the simpler [host persistence contract](practical-architecture.md#1-port-behavior-to-rust-in-stages). A future authority change requires its own review; passing a metadata benchmark is not approval to migrate user state.
