# Bay qualification and acceptance evidence

<a id="verify-bay-with-real-guests"></a>

[Delivery queue](planning/README.md) · [Daily test protocol](planning/daily-agent.md) · [Documentation map](README.md)

## Daily agent readiness

**Rust Process Draft + OMP: evaluation only.** No complete same-candidate daily-use pass is recorded here. Keep personal homes, registry data, subscriptions and valuable work outside these drills. This verdict applies to the combined workflow, not every individual capability. A reference guest result, a separate tool pilot or a later integration result cannot close it.

**Next task:** establish the D0–D6 evidence chain on one identified kit. Reuse the existing proof where applicable; first check admission and the whole descendant boundary, then close the integrated OMP, private Herdr, abrupt recovery and host-review gaps. Use the [ordered test card](planning/daily-agent.md#ordered-proof-for-the-same-candidate). Start with an independent inventory and repeat the controls in the actual agent session. Do not start another optional integration to avoid an open daily-use assertion.

| ID | Status | Evidence to reuse and what is still required |
|---|---|---|
| D0 | Partial | [Extracted kit](#rust-preview-qualification-decision) and [explicit enrollment](reference/rust.md#first-open--draft-mode--copy-workspace). Record trust checks, guided creation/cancel, absent known state, stable binding, initial capture and collision refusals on the candidate. |
| D1 | Partial | [Process comparison](design/process-pilot.md) and [launcher tests](../crates/bay-sandbox/tests/confinement.rs) cover parts. Prove host and sibling canaries, no authority leaks, missing-dependency refusal and emergency cleanup for the actual agent, subagent, hooks and MCP path. |
| D2 | Partial | [Storage and source loss](#reproduce-the-storage-and-recovery-checks) are narrower than [the crash matrix](#draft-lifecycle-and-crash-recovery). Verify every retained point plus newer durable files and conversation data against the external oracle. |
| D3 | Partial | [Model and network reference](reference/rust.md#omp-and-network-access) and [broker controls](../crates/bay-broker/tests/broker.rs). Prove actual pinned OMP tool use with scoped service, refusal, revocation and no credential transfer. |
| D4 | Open | The [guest pilot](#daily-workflow-open-one-guest-two-ways) is a protocol reference. Require a real Rust Process OMP task in an isolated Herdr pane, a nested agent, decoy transcript, reattach and a new turn on exact cold resume. |
| D5 | Partial | [Draft operations](reference/rust.md#save-and-bring-back-work) and [reconciliation tests](../crates/bay-reconcile/tests/transfers.rs). Demonstrate status, divergence, Apply, Absorb, Resolve, restore and undo on the same workflow with no accidental host publication. |
| D6 | Open | Record the paired cost and headroom comparison, independent recovery and combined go/no-go review for this exact candidate. No broader feature or real-account approval follows. |

**Maintainer rule:** update this table and the next task when evidence changes. Add a dated, sanitized record with ID, source revision and candidate digest, platform and tools, command or linked protocol, observations and failure controls, recovery and cleanup, remaining exclusions and next owner. Link it from the corresponding row. A test file link is a starting point, not a run result. Reopen affected rows on regression or changed assumptions. [Status and continuation rules](planning/README.md#how-to-continue-without-losing-work).

## Rust preview qualification decision

**Keep the existing release.** The Linux kit is suitable for isolated evaluation. Do not install it over a working controller, expose a remote service or rely on it as the sole copy of a project. This is a qualification report, not a signed release. [Build and verify the private kit](reference/rust.md#build-a-private-preview-kit).

| Area | Observed result | Limit |
|---|---|---|
| Packaged shell | Extracted host and guest, empty registry, Live and Draft terminals, controller loss, Git status, Pi selection and cold migration passed. | Linux x86-64 with the tested local runtimes. No assurance for arbitrary images. |
| Storage and ownership | Restored encrypted archives, tested the historical OMP and Pi images, interrupted upgrade and checked the retired writer. The [route drill](#portable-workspace-qualification) also checked backup history and the cutover receipt on every change. | Not a compatibility guarantee for every historical archive, owner or active guest. No independent physical disaster recovery trial. |
| Exhausted storage | With an 8 MiB private tmpfs, forced `ENOSPC` during encrypted export, journal publication, lock replacement and receipt publication. The original tree, private home and protected and pinned history survived. Retrying after freeing space produced exactly one committed generation. | The test uses `exchange disable` to drive the shared cutover path. It does not fill the host volume or every provider's guest disk. |
| Source loss | Deleted the disposable checkout and source registry. A diskless Q35 guest with no network rejected a wrong key, restored and independently hashed the archive, verified the Git index and all three points, then forked with a new ID and no inherited grants or command. | The key crossed a separate serial channel. Both operating systems still depended on the same physical host. |
| Paired Git status | A new host Draft and the recovered guest exchanged signed clean, dirty and unknown observations. A retry after editing returned identical bytes. Duplicate acceptance failed, a lost receipt was recoverable, and a withdrawn sender refused another retry. Separate journal tests rejected conflicting signed answers. | The recovery test transports JSON over a private serial line, not database replication. Signed answers already released can survive until expiry. |
| Transport and policy | [Two isolated Q35 guests](reference/rust.md#two-guest-network-drill) observed link loss and recovery, completed a single pending PINC handshake, checked Vera decisions and verified a synthetic row in separate DefraDB stores. | Ephemeral peers, not persistent device enrollment or offline authorization. |
| Direct CLI status | With the [pinned PINC route](reference/rust.md#one-status-exchange-over-pinc), two guest registries paired, exchanged an authenticated `unknown` for an empty Draft, shut down the sockets, and refused substituted helpers and withdrawn routes on both ends. The recipient checked Vera before accepting the signed result. | Explicit one-shot commands, not a background service, an authenticated database replica or permission to modify files. |
| Native replication | [Separate native trial](reference/rust.md#native-defradb-replication-trial) with DefraDB.rs `9c9d52ae78eb` matched the document ID and version CID in both guests. Anonymous subscription and network-operator reads were refused. One second after unsubscription only the sender had the second write. | One approved synthetic collection. No proof of long-term replay suppression, expiry across retries, multi-writer conflict handling or authorization of every discovery and history message. |

The route tests ran on the optimized kit from `1de1695` with the expanded checks in `1cda976`. The native trial in `63d1000` used separate Linux kernels, identities and stores on **one physical host**. The QEMU driver enforces a dedicated resource scope; stops triggered by memory pressure are not passes. Raw receipts stay local. Only the synthetic experiments and their outcomes are public.

### Reproduce the storage and recovery checks

Use an unprivileged Linux account with user systemd scopes and rootless bubblewrap. For recovery, also set up [the paired Q35 kernel and shell](reference/rust.md#full-vm--q35-on-linux) and set `BAY_QEMU_BOOT`. The helpers create their own disposable source; do not pass a personal checkout. Storage exhaustion is confined to a private tmpfs, not a free-space target on the actual disk.

```sh
python3 -I scripts/rust-storage.py --bay "$preview/bay"
python3 -I scripts/rust-recovery.py --bay "$preview/bay" --boot "$BAY_QEMU_BOOT"
```

The extracted Linux preview kit (archive SHA-256 `75321ec4acf578a1e49a17128912857f7d95848a5718168b49631485529d8385`) passed the workspace smoke test, storage and source-loss drills, peer tests and expanded route run. The optional helpers and database fixtures are separate artifacts. The combined network lab rejected oversized inputs before boot after an earlier unstripped debug bundle exhausted guest RAM. With stripped private copies, the combined drill passed without increasing the guest allowance. A concurrent route run was stopped by the host pressure guard; the reported pass is a separate, sequential run with cleanup confirmed.

### Historical compatibility of that kit

The packaged Rust controller passed separate `--case historical` runs with the following OMP and Pi **images in shell mode**. Each drill enrolled with the reference controller, preserved its opaque guest for a reference-client restore, refused implicit conversion, then explicitly selected the paired Rust shell for a new Draft. The previous controller could no longer start the retired registration. The staged index, dirty file, untracked file, private home marker and protected origin were checked. This does not convert application credentials, migrate a running terminal or prove conversation resume on an arbitrary guest.

| Input | SHA-256 |
|---|---|
| Reference controller | `0e6720be3bd201a019d800fe653968caf1e209220bd8736d2325290b2614e2f7` |
| Historical OMP image | `0b80e56551b41ff4c23b8a9d0e3b24ad050b6990248630df64b271fdea6ca9eb` |
| Historical Pi image | `f8244a4dec69fc9ea5866fcba92f9dc8b3550fc0507805c3ef49125a0f4d9988` |
| Paired Rust shell image | `e64392cbf214b7be8f9a9801a74ce25aa05f10748c13e854d3b05ec7a0d622dc` |

A separate `--case backup --legacy` run passed the two-client library round trip and owner handoff. To repeat after building the kit, supply absolute paths to the reference executable and both trusted images. The historical fixture takes its replacement shell from the local image build. Check that it matches the kit first.

```sh
cmp "$preview/shell.tar" .build/rust-guest-image/shell.tar || exit 1
for old in "$legacy_omp" "$legacy_pi"; do
    python3 -I scripts/rust-vm.py --case historical --bay "$preview/bay" \
        --legacy "$reference_bay" --image "$old" || exit 1
done
python3 -I scripts/rust-vm.py --case backup --bay "$preview/bay" \
    --legacy "$reference_bay" --image "$preview/shell.tar"
```

Before production promotion, distinguish cold recovery from interruption of live I/O and repeat recovery on independently powered hardware. Treat guest versions outside the tested set as unqualified. Keep native sync disabled for user data until the entire grant lifecycle is enforced. A transport grant cannot authorize Apply or transfer ownership.

## Workspace and Trial release gates

These are required tests for the [execution contract](design/execution-and-trials.md), **not passes**. Use disposable registries, synthetic identities, a local model fixture where needed and the existing resource guard. For every failure, retain sanitized evidence of what happened to the writer, input, output, policy and leases. Never use a personal home, live session or real secret as a test fixture.

| Stage | Required checks |
| --- | --- |
| Daily Process use | Compare paired native and Draft runs on the same project, cold and warm. Open shell and configured harness, detach, reconnect, inspect Git, checkpoint, preview Apply, reject stale changes, resolve, restore, stop and recover after reboot. Repeat crash tests with changing files. Verify Live host effects separately. |
| Immutable tools | Compare otherwise identical workspaces: empty, fixtures only, same large tool in the mutable tree, tool referenced read-only, tool revision change. Measure enrollment, open, command, capture, stop and restore independently. Record hashed bytes, unique allocation, peak RSS and median/tail time. Include multiple Drafts, failed upgrades, missing dependencies, offline restore, concurrent collection and rollback. Never infer savings from logical size alone. |
| Client compatibility | Drive both CLI and an independent client. Test version mismatch, wrong owner, invalid cwd, byte streams and EOF, stderr vs stdout, nonzero exit, PTY differences, partial transfer, truncation, disconnect and reconnect, duplicate requests, deadline, cancellation with children, failed cleanup and interrupted receipt publication. No second execution on retry or lost writer accounting. |
| Trial independence | Create two Trials from one pinned checkpoint, edit the same file, verify parent and peer unchanged. Exercise parent divergence, denied inherited access, expiry, failed evidence collection, refusal to import stale output, retry of promotion, cleanup during interruption and parent recovery after disposal. No grants or peer identity travel with selected data. |
| Runtime and evaluation | Verify the actual Gents node before advertising compatibility. Compare a pinned Harbor fixture with its reference provider: positive solution and negative no-op, missing verifier evidence, timeouts, separate grader and unsupported capabilities. Then use the existing Gents adapter and a local model. Compare native Gents with the same case, tool policy and model through the proposed node adapter. Restart retains identity only for the same Trial. |
| Provider and machine coverage | Repeat compatible tasks on Process, Container, gVisor, microVM and full VM. Classify equivalent, adapted and unsupported independently. Test delegated agents, interruption and recovery, then two physical hosts with revoked policy, duplicate assignment and delayed receipts. No cross-machine claim from two guests on one host. |

Report model and suite revisions, workload digest, runtime and tool versions, effective policy, cold/warm status, planned and graded counts, pass rate with uncertainty, tokens and calls per success, latency, resource peaks, disk charge and cleanup status. Keep infrastructure failures and incomplete grades separate from model failures. Do not compare native vs contained quality when tools, grading or permissions differ without labeling the adaptation.

## Programmable workspace qualification

[Approved stage gates](design/workspace-interoperability.md#implementation-order-and-handoff) separate implementation scope from release evidence. Require the local document-to-Git and compiled-plugin paths first. Test full dirty-state fidelity, multi-store recovery, independent downstream revocation and protected historical search before extending those claims. Require separate evidence for peer replay, reviewed publication and custody transfer.

[Twelve follow-up experiments](design/workspace-stack-lab.md) include a continuous two-identity application handoff through Bay and DefraDB.rs. An installed pack could fail on invocation, and converged replicas could disagree with the intended test. Require a destination execution check on the exact reviewed revision. These controlled studies do not qualify arbitrary Git conversion, automatic deployment or cross-device migration.

[Ten experiments: protocol, results and limitations](design/programmable-workspace-lab.md) · [Approved scope and release gates](design/programmable-workspaces.md#implementation-order-and-release-gates)

The Linux pilot exercised Gents rc8 source builds, a managed Burn broker, a fixture-specific BWF inventory, private Draft reconciliation, independent source and install state, protected DefraDB retrieval, Trial selection, native and managed JS, two local node identities and comparative timings. These separate experiments do **not** ship a package or qualify automatic cross-node moves.

The [resident prototype and qualification commands](../tools/programmable/README.md#qualification) cover a bounded JS application, independent recipient build, cancellation and restart, lost checkpoint reply, revoked step grant and same-turn timing controls. The [Rust BWF profile](../tools/programmable/bwf/PROFILE.md) is source-only. For release, repeat against conflicting writers and an authenticated SDK. Require byte-specific receipts, explicit scope before restore, no implicit install, no host control transport in a workload, no search results after revocation and no silent policy relaxation for index speed. Include distinguishing test cases from outside the Trial. Keep physical handoff and ownership recovery separately gated.

## Local metadata and recovery comparison

The [Regolith v0.2.6 experiment record](design/regolith.md) includes the fixture, timings, resource use, two-terminal locking, compaction, interrupted batches, disk exhaustion, conflicting transactions, stale cache reconstruction and upstream fault-test filters. The file journal remains authoritative. The experiment did not qualify a database backend, physical power-loss durability or automatic dashboard invalidation.

For the console, hold `bay -i` open while a second terminal saves, renames and advances a workspace. Exercise missed notifications, deletion and recreation under the same name, stale approvals and restart. Require reconciliation by UUID and generation without blocking the writer or authorizing from stale data. Any transactional storage proposal must also satisfy the [follow-up gates](design/regolith.md#follow-up-gates).

## Afterburner and Process comparison

Historical Linux x86-64 pilot (kernel 7.3.8, Git 2.56.1). The [Burn 0.3.4 release](https://github.com/afterburner-sh/afterburner/releases/tag/v0.3.4) GNU/Linux x86-64 archive matched published SHA-256 `9b126fdb985fc0dcbde203878fde19174d11e28bd5bec6e5c4840e8ed7992b1b`. Local optimized Rust Bay binary SHA-256 `39078e6477ed325185d8e95004d378eafca9002524d1222317dd0670402d63d3`. No release guarantee. The temporary lab was removed. No personal registry, host account or paid service was used.

**Comparison protocol.** Use a disposable, offline outer test enclosure with an empty home, a synthetic project, separate sibling marker and dummy environment label. This is the non-Bay control, not an unrestricted laptop. Compare with an offline Process Draft in a separate `BAY_HOME`. Use equivalent native shell and managed JavaScript workloads: read a known input, write a result, check unrelated synthetic data and the dummy label. Repeat with a fresh Draft and identical absolute sibling path. Compare default, sealed, explicitly scoped and combined execution. Verify the marker externally. Exercise Git init, local commit, diff and restore. In the Draft save managed output, reopen, checkpoint, overwrite, preview restore and verify the original bytes and untouched host output.

- Explicitly sealed managed JavaScript denied the tested file operations and hid the label. Scoped execution admitted selected input and output, not unrelated files. Default execution and native shell passthrough retained broader surrounding access. Process excluded the sibling from native and combined runs, even when an inner grant named it. The native Git workflow and recovery of generated bytes passed. No claim of live runtime or conversation restoration.
- The separate read/write flags did **not** establish directional isolation in the synthetic check. The finite arithmetic workload returned the same result with a one-unit CLI fuel request and without it. Do not infer a guaranteed budget or generalize either finding to Gents' embedded API. Independently enforce task boundaries until separately qualified.

| Measurement | Non-Bay control | Inside Process Draft |
| --- | ---: | ---: |
| Native shell arithmetic, warm CLI median | 1.033 ms | 1.138 ms |
| Burn arithmetic, first CLI invocation | 477.989 ms | 418.358 ms |
| Burn arithmetic, warm CLI median | 69.652 ms | 66.564 ms |
| Resident single-worker arithmetic, p50 / p99 | 322 / 408 µs | 325 / 457 µs |
| Resident throughput | 3,061/s | 2,972/s |

CLI timings used eleven subsequent invocations inside an open environment. Resident `burn bench` used 60 console-free arithmetic iterations, not model turns. Separately, full Bay batch `true` including stop measured **25.73 ms** for an empty Draft versus **1,086.85 ms** for a Draft with the 114,073,344-byte runtime, Git and fixtures (three measurements after one warmup). These are different trees. The result motivates the controlled storage comparison above; it does not isolate the cause or establish a speedup from sharing. No full agent session, networking, package portability, memory ceiling, production grading or licensing was qualified here.

## Portable workspace qualification

[Interactive experiment and measurements](https://raw.githack.com/shahzadlone/bay/main/docs/artifacts/bay-portability-lab.html) · [Design gates](design/portable-workspaces.md). On 2026-12-16 a disposable experimental build demonstrated all six directed migrations among Process, a restricted OCI userspace and gVisor. The separate five-by-five data probe included microsandbox and a minimal QEMU Q35 guest. **25 payload round trips do not qualify 25 migrations.** Four full-VM outbound routes had no Bay adapter to call. The full VM booted a disposable initramfs, not a persistent development workstation.

**Rust route drill (controller `8562153`).** A separate run on Linux x86-64 completed all 20 ordered cold changes and five same-provider reopens among Process, restricted OCI Container, gVisor, microsandbox and QEMU Q35. One disposable offline Draft carried staged and unstaged Git edits, a deletion, ignored binary, executable, relative symlink, private home, pinned and protected history. Every migration refused missing startup approval and changed inputs. The drill extracted each encrypted backup, compared paths, modes and bytes independently, checked the generation and UUID, then wrote from inside the destination. No host canary changed. Separate KVM drills exercised F6, second-writer refusal, emergency power loss, rejected FIFO capture, repair, scoped peer delivery and selected Apply. These are local shell results, not arbitrary image compatibility, application resume on every route, or two-device qualification.

After preparing [the Rust host, pinned runtimes and Q35 boot directory](reference/rust.md#full-vm--q35-on-linux), set `BAY_MSB`, `BAY_RUNSC` and `BAY_QEMU_BOOT` to the trusted local paths. Run `python3 -I scripts/rust-vm.py --case routes --bay target/release/bay`. Keep the admission guard enabled. Each successful `route` event in the private evidence directory represents one completed edge. Require a final successful cleanup as well. The following stricter release gates still apply.

**Cold recovery matrix (`253ad8d`).** The expanded drill completed every directed migration and same-provider reopen. At each of the 20 changes, it reconstructed the state after publishing the journal, lock, receipt and preferences from the actual transition records. A fresh CLI process recovered each of these **80 on-disk states** with the correct provider, configuration and receipt, and unchanged workspace, home and history inventories. A `route-recovery` event records both generation digests and the four boundaries. This exercises restart semantics, not power failure during an individual filesystem write. A separate trial exhausted real tmpfs storage during publication.

For a new build, record the exact source revision, host and guest architecture, runtime and image digests, storage strategy and resource guard. Exercise each of the 20 ordered provider changes and five same-provider reopens separately. For each supported pair:

1. Use a private registry, synthetic project and unrelated canary. Include simultaneous staged/unstaged changes, ignored binary data, symlinks, executable bits, a deletion, post-checkpoint edits, selected home state, a protected point and pins. Hash the inventory independently and record Git index bytes.
2. Preview without launching or writing. Change a file, policy, provider pin and destination separately; every stale confirmation must fail. Test missing runtime, missing space, incompatible metadata and downgrade quarantine. Check source authority, grants, canary and history after refusal.
3. Complete a fresh confirmation. Independently decrypt and restore the backup, verify the old history and current data, then compare the new provider's UUID, generation, roots, permissions, launch identity and journal. Write inside the target, cold restart it and verify the original is fenced. Reverse the migration including the latest write.
4. Interrupt at each durable transition. Require exactly one writer or an explicit blocked state. Repeat with the source disconnected and a revoked recipient. Test application continuation separately; no implicit latest-conversation selection.
5. For WASM, exercise no imports, selected file reads, denied writes and sibling access, fuel and memory exhaustion, blocked host calls, timeout, malformed and oversized results, revoked peer scope and plugin failure. Inspect the recipient separately. Passing an input check does not prove output confidentiality.

Publish native migration, rejected requests, same-provider restart, byte transport, application recovery and failure recovery as distinct outcomes. No fallback or synthetic success for a missing provider.

## Existing guest scenarios

[Process-level OMP comparison](design/process-pilot.md) is a separate Linux lab: no Bay provider, registry or VM. For everyday performance compare like-for-like native work; historical fleet sizes below are optional stress workloads, not a product requirement.

Run these commands **from this repository’s root**. Use `bin/bay`, `.build/guest-image.tar`, Python 3.11+, Git, unprivileged KVM and sufficient free space. The small scenarios run separately so a broker failure cannot mask a working editor:

```sh
python3 -B tests/e2e/run.py profiles
python3 -B tests/e2e/run.py conversation
```

Each invocation prints its **new** `.build/e…/proof/` directory and returns nonzero on the first unmet requirement. Use `events.jsonl` for the exact public argv, elapsed seconds, resource observations, successful controls and first failure. A timeout, failed dependency, absent image, empty skill list, missing reply or unavailable KVM is **not a skip**. Only a final `result` with `passed:true` counts. These are acceptance protocols, not substitutes for a physical-machine recovery test or a security audit.

If the checkout is on a removable drive with writable ancestors, keep the **writable VM registry and test output** on a trusted filesystem instead. Set `BAY_E2E_RUN_ROOT` to an existing, operator-owned `0700` directory with a short physical path and protected ancestors (for example, `export BAY_E2E_RUN_ROOT=$(mktemp -d "$HOME/bay-qa.XXXXXXXX")`). New `e…/proof/` directories go there. This does not change the image source, the fixture root or the runtime's storage protections. Use the same run root for a fleet continuation. Changing permissions on a shared mount to bypass a refusal is not necessary.

## Draft lifecycle and crash recovery

**Required after implementation, not a passing result.** Run this matrix for each provider supporting the [lifecycle policy](design/console.md#idle-shutdown), prioritizing Draft Mode. Existing cold reopen, Git bundle and recovery kit tests do not prove this contract. Use an isolated disposable registry and owned test workloads only. Never interrupt a user session, power off the operator's host or exhaust a shared disk. Use a disposable nested test machine for simulated host loss and a bounded test volume for space failures.

### Prepare an independent recovery oracle

1. Create a Draft from a dirty synthetic host checkout. Repeat with a folderless clone and a non-Git tree. Record the workspace ID, owner, persistent volume identity, initial host inventory and immutable Beginning. Exercise each supported automatic trigger and multiple manual saves, including duplicate labels and identical trees with distinct IDs. Include a run with only manual saves enabled.
2. Keep expected results **outside** the Bay and its checkpoint store. For every committed point record its ID, sequence, trigger, parent, manifest digest and an independent tree inventory at capture. Include file hashes, paths, permissions, symlinks, empty directories, Git HEAD, index, staged versus unstaged edits, ignored and untracked files. Verify the actual contents, not just a checkpoint count.
3. **After the last checkpoint**, edit a tracked file again, rename another, delete one, add ignored and untracked files and persist a new conversation turn, attachment and private-home marker. Record the exact session ID and current state separately from checkpoint expectations. For crash cases await successful file and directory flushes through the provider's durable storage boundary before acknowledging a numbered marker to the external test harness. Change a different host file independently or make the source unavailable. No checkpoint or backup between the last edit and the fault.

### Exercise every exit path

| Case | Required result |
|---|---|
| Detach, close the pane, lose the transport or exit one of two shells | Same run and intact work on reattach. Verify a detached editor, waiting agent and background server separately. Exit the last shell while a job continues; only completion of the final workload permits an empty stop. |
| Plain Stop, Checkpoint & Stop, and verified empty stop | Confirm actual shutdown and release of runtime resources. Require exactly one verified `stop` point by default, including empty and enabled idle stops. Check the reason, retention order and retry with and without intervening writes. Under Manual only Checkpoint & Stop saves. Cancel leaves the run alone; a failed required save blocks shutdown. A crash must not fabricate a stop point. Repeat with edits written normally without test-only flushes to exercise graceful shutdown. |
| Policy overrides | Test both values of each event policy, profile inheritance, per-Bay overrides, zero and positive timeouts. Check deliberate detach versus disconnect, headless Start, successor shells, unknown census, monitor restart, active jobs at expiry and a racing attach. No stray or duplicate stops. |
| Unexpected loss | Separately interrupt an owned client, controller, agent and runtime. Simulate test-machine power loss after an acknowledged durable marker. Reconcile existing runs before starting another; a lost client or controller is not proof of runtime death. Repeat abrupt loss during an unacknowledged write to a separate file. |
| Interrupted persistence | Inject failure before and after checkpoint manifest commit, during quiesce, after storage flush but before stopped status, and during recovery itself. Exercise low space and partial Apply/Absorb using the [transaction rules](design/checkpoints.md#shared-restore-and-apply-transaction). Incomplete points never appear as verified; a committed point with a lost reply appears exactly once. Preserve all earlier points. |

### Prove recovery, not just startup

- Before enabling new writers, inspect recovered state against the independent inventory. Reopen by binding and by ID where supported. Require the same Bay, newest durable files **including edits newer than the latest checkpoint**, recorded native conversation and attachments. No reseed, automatic restore, host overwrite, accidental Apply/Absorb or replay of a one-shot entry. A verified restart gets a new epoch; reconnecting to a surviving run does not.
- Use `retain = "all"` for the full-history persistence drill. Separately run four graceful stop cycles with defaults and verify exactly Beginning plus the latest three stop points, with the protected host state unchanged. Enumerate the retained history. Verify every manifest and referenced object; extract **each** checkpoint into a separate empty review tree and compare it with its original inventory. Confirm protection stays on Beginning until a verified matching Apply, ordering and provenance are intact, and writable open adds no point under Minimal and exactly one under Frequent without concealing a rollback. Repeat stop/reopen and crash/recover cycles and verify again. For Live Mode use an isolated original folder and expect its direct edits, not Draft separation.
- A crash cannot guarantee RAM, unsaved buffers or writes still in flight. Report the last verified durable marker and any uncertain tail explicitly. Missing committed data, silent rollback or corrupted history fails the drill. An intentionally damaged store must enter recovery, not automatically replace the Draft. Record provider and storage versions, fault boundary, event IDs, expected and observed digests, recovery outcome and cleanup in sanitized receipts. Mark unsupported or untested boundaries as unverified.

### Daily workflow: open one guest two ways

With the same reviewed model, Herdr and MSB fixtures, the pinned public Defra bundle (see **Fixture root** below) and a separately built [Session Map](https://github.com/shahzadlone/session-map), run the following. Replace the example sibling path with your actual executable:

```sh
python3 -B tests/e2e/run.py daypilot --session-map ../session-map/bin/session-map
```

This uses a new private host home, map, Herdr server and Bay registry. First it enrolls a guest against the public Defra revision plus the deterministic fixture commit, applies a reviewed profile, and grants the loopback model. A bare `bay` launched from a **nested bound host folder** must bring the guest OMP terminal into that pane. After a real model reply, a guest Vim window in that terminal applies the reviewed `,v` mapping to Defra's `README.md` and saves the edit. No host checkout is mounted.

Then Bay stops the project with a newer competing native conversation at the same guest cwd. From **outside the binding**, a new pane launches the standalone `session-map` TUI; the runner expands `Work`, selects `Defra DB`, verifies the highlighted Bay ID, stopped status and opaque map entry ID, and presses Enter. There is no direct-open fallback. Success requires the real guest OMP process in that same pane, a new boot ID, `--resume` naming the original conversation, another persisted local assistant reply, the saved README and an identical Git/index/local-file snapshot. The competing conversation's attachment blob must still match its digest. Look for `folder-vim-after.screen.txt`, `picker-selected.screen.txt`, both `native-turn` events, the `daypilot` record and clean teardown. This tests one guest on one host, not model answer quality, fresh enrollment via the picker, or portability to another device.

To retain a kit for a separate [backup and restore drill](reference/transfer.md), pass `--recovery-out /absolute/new/kit` and `--recovery-key /absolute/separate/private.key` together. The kit is cut after the folder edit and first cold stop, **before** the picker adds its second assistant reply. Keep the key outside the kit and outside the source run; a successful picker reopen alone does not demonstrate an independent restore.

### Observed on this Linux/KVM host

**Daypilot safety boundary (not a pass).** An initial admission was refused at host memory PSI `full avg10=3.41%`, before any VM. A separate post-build attempt began after 12 seconds at ≤0.30% (0.08% at launch), pinned Session Map `fe0e2c93…` and image `0b80e565…`, and enrolled a real Defra guest in 14.17 s. The private guest discovered `bay-seal` v1 and refused the ungranted model with HTTP 403. The real standalone CLI created `Work > Defra DB`. At 30.01 s, before the folder/picker handoff, host PSI reached 1.37% with 21,070 MiB available and zero scope OOM kills. The only VM was stopped at 30.42 s; cleanup reported no errors (`elr9rupxx/proof`). This run did not produce a model turn, Vim edit, picker reopen or recovery kit.

A **picker-only** check against that disposable stopped guest did reach the normal standalone TUI in a separate private Herdr: `>   [BAY p5abb22-omp · stopped] Defra DB` was selected and its map entry ID verified (`e7iupc28m/proof/picker-selected.screen.txt`). The check quit without Enter and the project remained stopped; this is navigation evidence, not a guest handoff.

**Protected NVMe daypilot (also not a pass).** A distinct trial used verified fixtures on NVMe, rebuilt Bay `f0ccbe5f…`, Session Map `a01b613f…` and OMP image `5471bc94…`. Admission followed a 12 s quiet window (PSI 0.00–0.01%). At 23.2 s the nested-folder route showed OMP v19.4.11, `qwen` and `repo/subdir` in Herdr and submitted the first prompt. The local model was still processing the prompt (10,240 tokens processed in its last sample) when the host PSI gate reached 1.07% at 92.03 s, with 21,052 MiB available and zero scope OOM kills. Census showed the guest stopped at 92.58 s; cleanup was clean (`eie_tiovm/proof`). No persisted reply, README edit, recovery kit or cold picker handoff was witnessed in that trial. Staging on faster storage is not a host-capacity guarantee.

**Compact-kit recovery drill.** With the old benchmark archive inaccessible, the kit verified the original Defra Git bundle and rebuilt the OMP and Pi guest images offline. Each new image was byte-identical across two current-source builds; compared with the earlier saved images, the rebuilt guest helper differed, so these are not claimed to reproduce the historical image hashes. The newly built OMP image passed profiles (21.40 s) and conversation recovery (209.15 s): one native ID over fresh, cold and relocated boots, three persisted replies, clean shutdown. Separate real guest smoke tests passed for both images. An initial attempt hit the host-pressure guard and the removable drive's registry-path protection; the successful run used a fresh private run root on protected storage with the same safeguards. The 25-live benchmark was not repeated.

**Final binary recheck.** Host `bay` SHA-256 `7b334065f4f4a9e9bee140da72a40a72ddd4b6073a7a390b443b73a6db54f63f`, guest image `0b80e56551b41ff4c23b8a9d0e3b24ad050b6990248630df64b271fdea6ca9eb`, Herdr 0.9.5. Profiles passed in **16.17 s**, including refusal to open normally after a no-refresh recovery boot with conflicting `.vimrc`. Conversation passed in **192.69 s**: three boot IDs, one native omp ID `f05d5c3e-b1db-46ca-8300-ec1c3db6e13c`, three persisted replies, exact `/work/repo/subdir` each time, including after handoff. This small local model answered the arithmetic correctly **0/3**: session continuity passed, task quality did not. Both cleanup reports were empty of errors (`.build/efy1y2zj_/proof` and `.build/e194kt48l/proof`).

Build and `go vet ./...` passed; all Go package tests passed. Race-enabled tests passed for core, policy, profile, picker and transfer. Separate real-KVM checks passed: 4 GiB disk cold round-trip plus refusal to restore at 2 GiB (5.49 s); native network enforcement (3.91 s); checkpoint, opt-in autosave and disposable worker workflow (10.27 s). A separate credential-free host Git fetch verified the pinned public Defra revision. These small pilots are not a substitute for the missing 25-live measurement below.

* **Profiles passed in 15.56 s** (`.build/enk37lcjs/proof`, Herdr 0.9.5). Isolated panes `w1:p1` and `w2:p1` shared tmux `$0 %0`, guest PID 497. The second showed `MAPPED-V1`; a cold folder open printed `/work/repo/subdir/deeper`. Real omp discovery followed `bay-seal` through generations. A followed `28c19422…` → `02113994…` and rolled back; B stayed pinned; C reported `profile conflict at .vimrc` and preserved `PRIVATE-DRIFT`. The synthetic gateway HTTP probe failed and the live witness saw only the host positive control.
* **An earlier attempt stopped safely**, not a VM capacity measurement: host PSI `full avg10` reached 1.03% with 22,009 MiB available. At shutdown all three registered VMs were stopped (`.build/eegf0qnl7/proof`). A subsequent run established that testing for *absence of a NIC* was the wrong criterion (`.build/eni90k4xh/proof/isolation-diagnostic.txt`); this protocol tests actual reachability instead.
* **Native conversation and isolated-registry handoff passed in 184.41 s** (`.build/eu9he_a5n/proof`). Session `e6b254d9-a99c-41c3-9588-881c3fabf00c` produced a local reply on three distinct guest boots; process cwd was `/work/repo/subdir` each time. The cold and relocated argv named the exact same JSONL even though another session at that cwd had a native image blob (`9e50f819…`). The authenticated archive was 483,643,763 bytes. Import restored off/no grants, checked dirty/index/untracked data and identical blob bytes; wrong key, retired source start and missing expected history all failed. After an explicit regrant the destination generated another real reply. Prompt → persisted assistant durations: **59.00 / 33.28 / 6.97 s**, one trial each. On the arithmetic question the tiny model answered `19.0`, `21.0`, `23.0`: lifecycle **3/3**, mathematical correctness **1/3**, not a model quality endorsement.

[Portable, sanitized pilot receipts](../tests/e2e/pilot-receipts.json) retain the actual artifact locks, clock offsets, native IDs, cwd/PID witnesses and the non-padding lines of the Vim and cold-shell Herdr panes, with hashes of the raw displays. Raw disk images, archive keys and model logs are not included.

**Defra capacity: 50 saved, 25 live not demonstrated.** The initial guarded run (`.build/em3wlbeai/proof`) enrolled and verified 50 private copies of fixture commit `eec005cd…`; median enrollment was 8.73 s (nearest-rank p95 12.83 s). Five Herdr opens were issued, not five independently verified successful turns. Before the sixth boot, host PSI `full avg10` was 1.08%, with 21,050 MiB available. The last `doctor` census showed all 50 stopped; total elapsed was 572.37 s. The image lock held throughout; **the public host executable changed** during this first trial (`acab769f…` at start, `0c8dba4f…` later), so do not attribute its times to one binary revision.

A **separate gently paced run** (`.build/em5917hw5/proof`, pinned CLI `27c48be1…`, same image `495fe9eb…`) validated the 50-stopped boundary, excluded the five previously opened projects, and prepared a different 25. Three distinct pane-leader omp processes at `/work/repo/subdir` were individually witnessed at 10.71, 19.89 and 35.13 s. At 38.02 s PSI reached 1.01% with 22,235 MiB host available and 2,776 MiB in scope; zero scope OOM kills. All 50 VMs were stopped by 39.84 s. These are safety stops, **not** estimates of a physical RAM limit. Neither run recorded a 25-concurrent sample, fleet replies, or a migrated wave. [Fleet receipts](../tests/e2e/fleet-receipts.json).

### Taking an existing host session into Bay

`onboard` tests a different, fully offline guest workflow from `daypilot`: **continue an already materialized session**, rather than ask a local model to generate a new reply at open. Use two **synthetic** completed OMP `session pack` archives only, each named `UUID.tar`. The selected session must contain a real persisted assistant response. The competing session must have an externalized native image attachment. Never point the test at a personal session or vault. Create the packs from two stopped throwaway sessions using `omp session pack EXACT_JSONL UUID.tar`.

```sh
python3 -B tests/e2e/run.py onboard --session-map /absolute/path/to/session-map \
  --omp-pack "$PRIMARY_UUID.tar" --omp-pack "$ATTACHMENT_UUID.tar" \
  --recovery-out "$NEW_KIT" --recovery-key "$SEPARATE_KEY"
```

In the [recorded run](../tests/e2e/recovery-receipts.json), host OMP **19.5.1** produced the source journals in a disposable home using the pinned local Qwen fixture; its short synthetic prompt used no tools. Guest OMP **19.4.11** on the standalone image used its normal tools and `--auto-approve`, with `off` networking and **no inference in the guest**. Both native packs were streamed into a private Defra checkout and rebased to `/work/repo/subdir`. Folder-open selected the older conversation; a reviewed Vim mapping edited the public README; cold-open through the real Session Map TUI in Herdr selected the same UUID and agent flags after a distinct kernel boot and retained the edit. `onboard` passed in **33.49 s**, including a 384,683,968-byte encrypted backup.

The [independent restore command](reference/transfer.md#rehearse-losing-the-source-laptop) then passed in **8.46 s** on the same physical machine, in a separate process with a new private home, an empty registry and no source fixtures supplied. It verified both journals and attachment bytes, the dirty working tree, staged content, an ignored private note, guest cache bytes, private settings and tool versions. The regenerated picker entry retained its identity; bare `bay` in a new binding attached to the same OMP ID under a third kernel, network off, zero grants. Both shutdown censuses were clean. The standalone image also passed real native packet/broker controls (5.00 s) and the checkpoint, authenticated synthetic Git publication and reviewed-worker scenario (10.88 s). No real GitHub token or personal Herdr session was used.

These are **not** a 25-live result, a second-physical-laptop test or a fresh model turn through the picker. During the separate balanced daily workload the local model was still processing the full tool prompt (10,240 tokens processed) when the host pressure guard stopped that run. A small CPU-prefill comparison on 768 synthetic tokens measured 2.27 s at four batch threads/512 microbatch and 1.68 s at eight/128. That did not establish end-to-end capacity: the separately tuned trial stopped at 1.12% host memory PSI before a fresh reply. No resource threshold was raised.

### Comparing rootless container runtimes (experimental, not a Bay provider)

[Results and comparison with the VM trials](https://github.com/shahzadlone/notes/blob/main/experiments/bay/elastic-pilot.md). This single-project protocol uses the **same** OMP image, public Defra bundle and native conversation for both runtimes. It never opens a personal registry, forwards an SSH agent, or runs the agent on the bare host. It is not a 25-project launcher.

1. On an operator-provisioned test host with cgroup v2, install distro Podman/crun and verified [runsc](https://gvisor.dev/docs/user_guide/install/). Use an ordinary test user with working subordinate UID/GID mappings. Do not use `sudo podman` or disable inherited confinement. Provide a private, adequately sized test pool; this script samples free space but cannot reserve space for other programs.
2. In a new private `$inputs` stage the verified public `seed.bundle`, the offline OMP `omp.tar` locked by `elastic.py`, and the static probe (`CGO_ENABLED=0 go build -o "$inputs/elastic-probe" tests/e2e/elastic_probe.go`). Supply a **synthetic** completed OMP session pack named `UUID.tar`, its independently recorded `$pack_sha256`, and a fresh absolute `0700` `$runroot`. Never export a personal session as a benchmark fixture.
3. Run one at a time. The engine wrapper uses a separate store per invocation, only local images, no guest networking, explicit OCI runtime, private durable directories and an enclosing budget. `native` runs **only** the file/memory probe, not an unconfined agent. The `--appliance` switch is only for the small QEMU research VM with an independent physical-host watchdog, never a replacement for the desktop reserve.

```sh
for runtime in native runsc crun; do
  systemd-run --user --scope -p Delegate=yes -p MemoryMax=3G -p MemorySwapMax=0 -p TasksMax=512 -- \
    python3 -B tests/e2e/elastic.py "$runtime" --inputs "$inputs" --root "$runroot" \
      --engine "$PWD/tests/e2e/elastic-engine.sh" --pack "$pack" --pack-sha256 "$pack_sha256"
done
```

Read each `events.jsonl` separately: expected input digests and engine identity, guest Git HEAD, synchronized 256 MiB memory/64 MiB file measurements, actual terminal process, recreation and teardown. A missing `pass` is a failed or interrupted pilot, not zero memory use. The lab keeps private stores and receipts for diagnosis; discard the disposable test OS, or reclaim only the newly created stores with the operator's rootless engine once all helpers have stopped. Cold recreation reuses private mounts; it does **not** establish portable export, another machine, a new assistant reply or safe fleet density.

On the measured laptop both engine preflights refused the caller's ID mapping (exit 125). A separately provisioned Linux guest verified ordinary rootless mapping, but the outer watchdog stopped it at 1.22% full memory PSI before either workload started. The native control passed; neither container, nor the 25-session target, passed. Existing Bay projects stay on microsandbox.

### What to look at

| Scenario | Evidence, distinct from merely reaching the prompt |
|---|---|
| `profiles` | Three fresh folder bindings and private Git checkouts. Two Herdr `bay open --id` calls race; two clients must share exactly one guest tmux pane/PID. `herdr-vim-before.screen.txt` is the second client viewing the first editing a synthetic file; `herdr-vim-after.screen.txt` shows the profile's normal-mode mapping changing the line. Independent `bay exec` reads the saved bytes. `omp skill list --json` must actually discover the authored skill and generation. The shell changes to a deeper guest directory; a cold open launched from a nested host binding must paint that exact guest cwd. |
| `profiles`, updates | Publish v2 only after review of captured bytes. Follow A stays at v1 while live (even on reattach), then gets the new mapping **and skill** after cold open. B remains pinned. C replaces its managed link; applying fails, while `exec --no-refresh` witnesses the untouched real file. Rolling back A preserves its local seed and work. Also exercises duplicate ID rejection, isolated host/sibling canaries, nonroot execution, absence of selected management sockets, a symlink source refusal and a synthetic credential refusal. Under `off`, microsandbox **does** present a virtio NIC and default route; the runner instead checks that a live, disposable host HTTP canary cannot be reached through that gateway. No test reads a real credential. |
| `conversation` | In an isolated Herdr pane a guest omp process uses the normal tool and skill set, a real project-scoped broker and a local llama.cpp server. A fresh random marker must appear in a native **user** record followed by actual **assistant** text from the configured `bench/qwen` provider/model; the two roles are not interchangeable. Response correctness is recorded separately. Record kernel boot ID, process PID, actual `/proc` cwd and command line. Cold open must use `--resume` for the expected native ID, despite a newer second conversation at the same cwd. |
| `conversation`, handoff | Generate a PNG, pass it to native omp as a file attachment in the competing conversation, verify its externalized content-addressed blob and verify it again after import. The host fixture repo, bundle, curated profile and source registry become unavailable at their old paths. Transfer an owner-bound archive to a distinct initially empty registry; a wrong key must not enroll a project; the source must reject a new start. Verify cold/off destination, empty grants, process argv/cwd, Git HEAD/index/worktree/untracked data, managed link, local override, native journals, blobs and tool versions. The initial restored open is offline. A subsequent real turn requires an explicit policy change and new grant. A wrong model and a revoked model must get a broker denial. |

The run uses an allowlisted environment rather than the user's shell environment. All host and guest content is synthetic except for reviewed tool/model fixtures. The host `HOME`, XDG roots, Herdr socket/config and source/destination `BAY_HOME` are new private directories. Herdr is launched with its own `--session e`; no existing Herdr server is inspected or controlled. Folder binding is not a VM mount. The generator pins and checks `cache/qwen-verified.gguf` (SHA-256 `1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32`), uses `llama/llama-server` bound only to loopback, `bin/herdr`, and Bay's SHA-pinned `microtools/msb/msb` plus sibling firmware. These paths are relative to the fixture root. No paid calls or downloads. Output paths, VM IDs and nonces intentionally vary per run.

**Fixture root:** the default is the compact, Git-ignored kit at `../notes/experiments/bay/local/fixtures`, relative to the Bay repository root. For a standalone checkout set `BAY_E2E_FIXTURES` to an absolute directory. Profiles need `bin/herdr` and `microtools/msb/{msb,libkrunfw.so.5.6.1}`. Model turns also need `llama/llama-server`, its adjacent runtime libraries and `cache/qwen-verified.gguf`. Fleet comparisons use the exact `microtools/inputs/root/opt/bench/seed.bundle`; the [offline integration image build](reference/guest.md#reproducible-offline-integration-fixture) uses `microtools/msb-image.tar`. Neither ordinary development nor these tests need old experiment disks, live registries, researcher home directories or transcripts.

### Fleet capacity and continuation

Only after the small scenarios pass, run the larger standalone protocol in its own bounded scope; do not run simultaneous cohorts:

```sh
systemd-run --user --scope -p MemoryMax=19G -p MemorySwapMax=0 -p TasksMax=4096 \
  -- python3 -B tests/e2e/run.py fleet
```

The fleet uses the earlier **public** `sourcenetwork/defradb.rs` bundle, SHA-256 `e07e935300000b962cae43730ca2d5abd005bf67fad0a132c0d5ecdd3293cf0f`. Only `HEAD` and `refs/heads/main` at `9ec3af48c07d655bb974ca1f13e332ce1df5bcb3` are accepted. One deterministic fixture commit adds the test PNG and editor file; every guest must verify both its tip and public parent. No original working copy, uncommitted data or personal remotes are copied.

After a **cleanly completed** initial pressure stop with all 50 saved, one separately reported follow-on measurement is supported. Supply the *specific private run folder* and its expected public registry owner (from `bay owner` in that registry). Don't select a home, worktree or general-purpose registry.

```sh
systemd-run --user --scope -p MemoryMax=19G -p MemorySwapMax=0 -p TasksMax=4096 \
  -- python3 -B tests/e2e/run.py fleet --bay /absolute/path/to/built/bay \
  --reuse-stopped-fleet "$BAY_E2E_RUN_ROOT/eRUNNAME" --reuse-owner EXPECTED_OWNER
```

This creates **new** proof, host home, model service and private Herdr session. A continuation takes its **one-shot claim before any new guard or preflight**: setup or admission failure consumes the attempt too. Do not remove the claim to retry. The runner hardlinks the chosen CLI and image before use (copies across filesystems). It checks the prior run's owner, Defra revision, artifact hash, exact project/VM set, private bindings, no existing conversations and both shutdown censuses. Only 25 never-opened IDs are selected. Each boot waits for eight continuous seconds of PSI ≤0.30% and ≥6,400 MiB available, subject to a 40 s deadline and the normal hard stops throughout. It does not reset any histories.

The `fleet` scenario requires a cgroup memory ceiling no higher than 19 GiB. A watchdog also checks host available RAM (5 GiB reserve), physical free disk (4 GiB), host memory stalls and scope headroom. It stops admission/requests cleanup on a failed guard. Plan additional space for **50 independent disks** and their cold archives; no estimate is treated as evidence of actual capacity. Default guest sizing here is 768 MiB and one vCPU. Each of 50 registrations is booted to verify its own Git HEAD and write its own private WIP. Each wave must see 25 distinct live kernel/omp identities before counting it; merely opening 25 panes is insufficient. The same 25 sessions submit real prompts when fresh, after cold reopen, and after scoped owner handoffs plus regrant in the second registry. Requests use a deliberately bounded pair of submitters and a single CPU-inference slot, **not** 25 simultaneous generations. Partial cohorts are failures; don't extrapolate a pilot time or count.

The CLI stops owned VMs; the harness shuts down its private Herdr and model processes. Inspect `cleanup` before discarding a root. The private run directory deliberately retains disks and exact diagnostics for failed-phase investigation. Do not publish a run directory, archive key, disk, whole transcript or raw model log. A sanitized result can quote stage, exit/diagnostic, elapsed time, synthetic IDs, digests and relevant pane lines. A clean same-machine second registry is **not** a second physical device.

### Measuring 25 open project terminals before adding inference

Use `resident` to answer **“can I keep 25 real OMPs open in Herdr?”** without first enrolling 50 disks or loading a model. Use `resident --tasked` to attempt a second milestone in the *same* run. Start with the fixture setup and private run root above; keep the writable registry and reviewed inputs on a protected local filesystem with adequate space.

```sh
systemd-run --user --scope -p MemoryMax=19G -p MemorySwapMax=0 -p TasksMax=4096 \
  -p CPUWeight=25 -p IOWeight=25 -- \
  python3 -B tests/e2e/run.py resident --tasked --image /absolute/path/to/approved-omp-image.tar
```

The runner creates its own Herdr, registry and **25 separate Defra checkouts**, with one vCPU, 512 MiB configured RAM and a 2 GiB writable disk each. It requires an eight-second quiet pre-boot window for each project; the normal hard stops and two-second watchdog stay in force during enrollment, the resident hold and any inference. Each foreground OMP has its normal tools and `--offline --auto-approve`. At each fifth slot the runner checks that every member still has its original boot ID, PID, cwd and argv. At 25 it holds the cohort for ten seconds and repeats that census. This is a resident-terminal test, not a recommended memory size for a Rust build.

Without `--tasked`, guests have network `off`. With `--tasked`, guests start `balanced` with **no grants**. Only after the resident milestone does the runner start a digest-checked local model in the **same capped scope**, grant one project at a time, submit a unique prompt and verify a persisted reply in its native journal. It revokes each grant before the next request and rechecks the full cohort. `resident-pass` records residency; `resident-task-pass` additionally requires 25 distinct conversations. Read the final result **and** cleanup census. Neither milestone demonstrates 25 simultaneous generations, cold restores, arbitrary repository builds or Pi fleet capacity. For those three lifecycle waves use `fleet`, not `resident`.

**Observed on the 31.3 GiB shared desktop:** the [sanitized receipt](../tests/e2e/resident-receipt.json) shows **five simultaneously verified OMP terminals**, not five serial opens. Initial `MemAvailable` was 23,097 MiB and host `full avg10` was 0.00%. The five-member census completed at 105.12 s. During the quiet gate before guest six, host `full avg10` rose to **2.45%** (limit <1%) with **18,204 MiB still available**. The independent scope sample had `full avg10=0.00%`, 2,767 MiB anonymous memory and 312 MiB file cache, with a peak total charge of 4,125 MiB since launch. No scope OOM kills. This distinguishes host stalls from a full 19 GiB fleet scope; it does not identify the cause of those stalls. The model was never started, no prompts or grants were issued, and all five guests stopped at 132.44 s. Do not rerun on the same shared workload to fish for a pass. Use a quieter dedicated host for the next single-host test, or test explicitly overlapping shards on different hosts.

For daily use, keep all saved projects in the picker; open the ones you are using and `bay stop ID` the ones you leave. A detached pane still consumes resources. Bay's ordinary boot checks are **not** a fleet-wide continuous watchdog. If you impose a shared cgroup budget on real work, place the processes that **launch the guests** in it and verify their membership: limiting a client that merely sends commands to an already-running Herdr server does not limit that server's descendants. Don't start a second scope to dodge a full first one.

**Separating setup from residency on the same desktop.** `resident --prestage --tasked` uses the same hard limits. It first requires a full minute with host memory `full avg10 ≤0.30%`, at least 6,400 MiB available, and a responsive Wayland connection. A separate host process samples a compositor protocol round trip once per second without creating a window, enumerating windows, or forwarding a display socket to any guest. A failed probe or two-second compositor call timeout blocks the trial. This measures service latency, not frame rendering or human-perceived responsiveness. It then verifies and stops **all 25 private Defra checkouts before opening the first agent pane**. The per-boot quiet gate, five-member census, 25-member hold and conditional one-at-a-time model wave are unchanged.

In the [prestaged trial](../tests/e2e/prestage-receipt.json) the baseline and entire preparation phase had sampled host `full avg10=0.00%`; all 25 were stopped at 510.98 s. Seven individual OMP pane leaders were witnessed; five were rechecked as a cohort at 572.01 s. Before slot eight, at 649.37 s, host `full avg10=1.07%`, scope `full avg10=0.00%`, 19,556 MiB host memory available, 4,477 MiB charged to the scope, zero scope OOM kills. Compositor round-trip p95 was 0.067 ms at baseline and 0.124 ms during opens; a fast compositor sample is not permission to ignore memory stalls. Source shutdown census: all 25 stopped at 654.46 s. No model was started, no replies, no claim of seven simultaneously verified or 25 live. This was one new, separated workload, not a retry of the claimed continuation. Further live-count attempts need a materially different deployment or workload, not a loop waiting for a favourable result.

**Qualify the guest before measuring density.** Add `--resident-memory-mib 384` to `resident --prestage --tasked` to open one pilot before preparing the other disks. Use `--resident-agent pi --image /absolute/path/to/approved-pi-image.tar` for a separate Pi trial. The pilot must render its model label, retain the same guest boot ID and terminal leader over ten seconds, have at least 64 MiB `MemAvailable` and report zero guest kernel OOM kills at both checks. During the ramp the runner rechecks each member after every new open. The default remains OMP at 512 MiB; 384 is an experiment, not a recommended preset.

[Measured compact trials](../tests/e2e/compact-resident-receipt.json): at 384 MiB the first guest cloned Defra, but its kernel killed OMP at **359,740 KiB anonymous RSS** before the UI was ready. The last host sample showed **21,431 MiB available** and no scope OOM. A VM cannot borrow the host's spare RAM past its configured limit. In a separate 384 MiB Pi-image trial, host `full avg10` reached **1.49%** during the first enrollment, while 18,144 MiB was available and scope `full avg10` was 0.00%. No Pi pane opened: this tells us nothing about Pi's RAM floor. Both runs stopped their only VM and removed its disks; neither started inference. The previous OMP test's five-member census remains the supported simultaneous count, not a maximum.

**Qualify real work first.** In the same protected scope, use `resident --prestage --tasked --resident-memory-mib 640 --work-pilot --image /absolute/path/to/approved-omp-image.tar`. This variant moves local model startup **before** the ramp. It requires a persisted pilot reply, revokes the grant, runs `git grep -l -F 'fn ' -- '*.rs'` at the Defra root via `bay exec`, and checks guest memory after the reply, search and ten-second hold. The search is a separate command, not a model tool call or Rust build. The model stays in the scope. The first project must cold-resume that exact history on a new kernel; the pilot turn does not count toward the 25 subsequent turns. When `/proc/vmstat` omits `oom_kill`, the runner looks for OOM diagnostics in the VM's host-recorded boot console. Missing or incomplete console evidence blocks admission. A clean log is not a numeric kernel counter.

**640 MiB result: unqualified.** The first OMP pane rendered with 387,436 KiB available in the guest, but the missing counter stopped the initial implementation before inference. The revised console check detected the prior 384 MiB kill and accepted the recorded 640 MiB boot log offline. The next scope's **first** host sample was already at 1.43% full memory PSI with 16,985 MiB available and just 17 MiB charged to the scope. No VM or model started in that scope. The one earlier VM stopped cleanly. No turn, search, cold resume or cohort was established by this trial. [Measurements](../tests/e2e/work-pilot-receipt.json).

### Choosing the next 25-live trial

**For a single-host claim, use one host.** The two stops above crossed the **host-wide** memory PSI `full avg10` threshold despite ample available memory. This measures time lost to memory stalls across the host; it neither identifies which workload caused the stalls nor proves that adding a particular amount of RAM would fix them. Do not retry the claimed continuation, raise the guard, or scatter cohorts across scopes to evade it. Use a quiet, preferably dedicated KVM host and a fresh isolated registry. Pin the CLI, image and fixtures; record their digests, host CPU/RAM, free disk, kernel, cgroup limits and idle PSI before admitting guests. Run the small protocols first. A quiet baseline qualifies a host for a trial, not for a capacity claim.

**Keep the budget on every sample.** Require ≥5,120 MiB host available, ≥4,096 MiB physical disk free, memory `full avg10` **<1.00%**, >900 MiB unused under the scope memory ceiling and zero scope OOM kills. Keep swap disabled in scope and the memory/task limits above. The paced continuation's stricter pre-boot window is additional, not a replacement. Record the baseline, ramp, live census, task wave and teardown separately; if a gate trips, stop and preserve its timestamp, admitted count, resource sample and final stopped census. Report that boundary rather than a projected maximum.

**Name the workload in the result.** For *25 live, idle*, collect one timestamped census covering 25 distinct project IDs with live guest boot IDs, expected omp processes and working directories, with no intervening stops; startup messages collected over time do not establish overlap. For *25 live, tasked*, keep the cohort resident, record a unique prompt and matching persisted assistant reply for each session, and report submission concurrency, inference slots, latency and failures. Preserve the guard samples during the work. Use fresh, cold and handoff results separately; neither an idle census nor successful serialized replies demonstrate 25 simultaneous model generations.

**For an aggregate claim, label it sharded.** Bay's fleet runner targets a local registry; it does not schedule a distributed wave or merge host proofs. A sharded experiment needs separate non-overlapping project assignments, registries, resource guards and cleanup on each host, plus an external coordinator or observation protocol. Synchronize clocks and document uncertainty; hold every shard live across a common census window, then join receipts by host and project, counting each exactly once. Collect task receipts during that overlap if claiming tasked capacity. Several non-overlapping pilot peaks do not add to 25 live. Even a successful aggregate is not a single-host pass or evidence of physical-device recovery.
